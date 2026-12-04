use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use zelyra_runtime::{verify_mandrill_webhook_signature, MailPolicy};
use zelyra_web::{ApiRoute, Response};
use zeroize::Zeroize;

const MAX_WEBHOOK_BODY_BYTES: usize = 1_048_576;
const MAX_WEBHOOK_EVENTS: usize = 1_000;

#[derive(Clone)]
struct SigningAccount {
    tenant_id: i64,
    account_id: String,
    webhook_url: String,
    webhook_key: String,
}

impl Drop for SigningAccount {
    fn drop(&mut self) {
        self.webhook_key.zeroize();
    }
}

pub(super) fn api_route(
    mail_policy: Option<&MailPolicy>,
    database_url: Option<String>,
) -> Option<ApiRoute> {
    let policy = mail_policy?;
    let signing_accounts = policy
        .tenant_accounts
        .iter()
        .flat_map(|(tenant_id, accounts)| {
            accounts.iter().filter_map(move |(account_id, account)| {
                if account.security != "mandrill_api" {
                    return None;
                }
                Some(SigningAccount {
                    tenant_id: *tenant_id,
                    account_id: account_id.clone(),
                    webhook_url: account.mandrill_webhook_url.clone()?,
                    webhook_key: account.mandrill_webhook_key.clone()?,
                })
            })
        })
        .collect::<Vec<_>>();
    if signing_accounts.is_empty() {
        return None;
    }
    let database_url = database_url?;
    Some(
        ApiRoute::new("POST", "/__zelyra/mail/webhooks/mandrill", move |request, _| {
            if request.body.len() > MAX_WEBHOOK_BODY_BYTES
                || !request
                    .headers
                    .iter()
                    .find(|(name, _)| name.eq_ignore_ascii_case("content-type"))
                    .is_some_and(|(_, value)| {
                        value
                            .split(';')
                            .next()
                            .is_some_and(|media_type| {
                                media_type.trim().eq_ignore_ascii_case(
                                    "application/x-www-form-urlencoded",
                                )
                            })
                    })
            {
                return no_store(Response::json(
                    400,
                    r#"{"error":{"code":"InvalidWebhookRequest","message":"invalid webhook request"}}"#,
                ));
            }
            let signature = request
                .headers
                .iter()
                .find(|(name, _)| name.eq_ignore_ascii_case("x-mandrill-signature"))
                .map(|(_, value)| value.as_str());
            let Some(signature) = signature else {
                return no_store(webhook_unauthorized());
            };
            let matching = signing_accounts
                .iter()
                .filter(|account| {
                    target_matches_configured_url(&request.target, &account.webhook_url)
                        && verify_mandrill_webhook_signature(
                            &account.webhook_url,
                            &request.body,
                            signature,
                            &account.webhook_key,
                        )
                })
                .collect::<Vec<_>>();
            if matching.len() != 1 {
                return no_store(webhook_unauthorized());
            }
            let account = matching[0];
            let form = match unique_form_fields(&request.body) {
                Some(form) => form,
                None => {
                    return no_store(Response::json(
                        400,
                        r#"{"error":{"code":"InvalidWebhookRequest","message":"invalid webhook request"}}"#,
                    ));
                }
            };
            let Some(events_json) = form.get("mandrill_events") else {
                return no_store(Response::json(
                    400,
                    r#"{"error":{"code":"InvalidWebhookRequest","message":"invalid webhook request"}}"#,
                ));
            };
            let events: Value = match serde_json::from_str(events_json) {
                Ok(events) => events,
                Err(_) => {
                    return no_store(Response::json(
                        400,
                        r#"{"error":{"code":"InvalidWebhookRequest","message":"invalid webhook request"}}"#,
                    ));
                }
            };
            let Some(events) = events.as_array().filter(|events| events.len() <= MAX_WEBHOOK_EVENTS)
            else {
                return no_store(Response::json(
                    400,
                    r#"{"error":{"code":"InvalidWebhookRequest","message":"invalid webhook request"}}"#,
                ));
            };
            let delivery_events = events
                .iter()
                .filter_map(|event| delivery_event(event, account))
                .collect::<Vec<_>>();
            match zelyra_database::outbox::record_mandrill_delivery_events(
                &database_url,
                &delivery_events,
            ) {
                Ok(accepted) => no_store(Response::json(
                    200,
                    serde_json::json!({"accepted": accepted}).to_string(),
                )),
                Err(_) => {
                    eprintln!("zelyra mandrill webhook: event recording failed");
                    no_store(Response::json(
                        503,
                        r#"{"error":{"code":"WebhookUnavailable","message":"webhook processing is temporarily unavailable"}}"#,
                    ))
                }
            }
        })
        .with_auth(false, Vec::new())
        .with_metadata(
            Some("v1".into()),
            false,
            Some(zelyra_ast::ApiRateLimit {
                requests: 120,
                window_seconds: 60,
            }),
        ),
    )
}

fn delivery_event(
    event: &Value,
    account: &SigningAccount,
) -> Option<zelyra_database::outbox::MandrillDeliveryEvent> {
    let event_kind = event.get("event")?.as_str()?;
    let status = match event_kind {
        "delivered" => "delivered",
        "hard_bounce" | "soft_bounce" => "bounced",
        "reject" => "rejected",
        "spam" => "spam",
        _ => return None,
    };
    let occurred_at = i64::try_from(event.get("ts")?.as_u64()?).ok()?;
    let message = event.get("msg")?;
    let recipient = message.get("email")?.as_str()?.to_owned();
    let event_id = message
        .get("metadata")?
        .get("zelyra_outbox_event_id")?
        .as_str()?
        .to_owned();
    if !safe_event_id(&event_id)
        || recipient.is_empty()
        || recipient.len() > 254
        || !recipient.is_ascii()
    {
        return None;
    }
    let identity = serde_json::to_vec(&(
        &event_id,
        status,
        occurred_at,
        recipient.to_ascii_lowercase(),
    ))
    .ok()?;
    let fingerprint = format!("{:x}", Sha256::digest(identity));
    Some(zelyra_database::outbox::MandrillDeliveryEvent {
        event_id,
        tenant_id: account.tenant_id,
        account_id: account.account_id.clone(),
        recipient,
        status: status.to_owned(),
        occurred_at_unix_seconds: occurred_at,
        fingerprint,
    })
}

fn unique_form_fields(body: &str) -> Option<BTreeMap<String, String>> {
    let fields = url::form_urlencoded::parse(body.as_bytes());
    let mut result = BTreeMap::new();
    for (key, value) in fields {
        if result
            .insert(key.into_owned(), value.into_owned())
            .is_some()
        {
            return None;
        }
        if result.len() > 32 {
            return None;
        }
    }
    (!result.is_empty()).then_some(result)
}

fn target_matches_configured_url(target: &str, configured_url: &str) -> bool {
    let Ok(url) = url::Url::parse(configured_url) else {
        return false;
    };
    let mut expected = url.path().to_owned();
    if let Some(query) = url.query() {
        expected.push('?');
        expected.push_str(query);
    }
    target == expected
}

fn safe_event_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

fn webhook_unauthorized() -> Response {
    Response::json(
        401,
        r#"{"error":{"code":"InvalidWebhookSignature","message":"webhook signature is invalid"}}"#,
    )
}

fn no_store(mut response: Response) -> Response {
    response
        .headers
        .push(("Cache-Control".into(), "no-store".into()));
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn mandrill_event_extraction_keeps_only_final_correlated_states() {
        let account = SigningAccount {
            tenant_id: 7,
            account_id: "billing".into(),
            webhook_url: "https://mail.example.test/__zelyra/mail/webhooks/mandrill".into(),
            webhook_key: "signing-key".into(),
        };
        let delivered = serde_json::json!({
            "event": "delivered",
            "ts": 1_800_000_000_u64,
            "msg": {
                "email": "buyer@example.test",
                "metadata": {"zelyra_outbox_event_id": "event-123"}
            }
        });
        let converted = delivery_event(&delivered, &account).unwrap();
        assert_eq!(converted.event_id, "event-123");
        assert_eq!(converted.tenant_id, 7);
        assert_eq!(converted.account_id, "billing");
        assert_eq!(converted.status, "delivered");
        assert_eq!(converted.occurred_at_unix_seconds, 1_800_000_000);

        let opened = serde_json::json!({"event": "open", "msg": {}});
        assert!(delivery_event(&opened, &account).is_none());
        let malformed = serde_json::json!({
            "event": "hard_bounce",
            "ts": 1_800_000_000_u64,
            "msg": {"email": "buyer@example.test", "metadata": {"zelyra_outbox_event_id": "bad id"}}
        });
        assert!(delivery_event(&malformed, &account).is_none());
    }

    #[test]
    fn mandrill_callback_url_matches_the_exact_configured_target() {
        assert!(target_matches_configured_url(
            "/__zelyra/mail/webhooks/mandrill?tenant=7",
            "https://mail.example.test/__zelyra/mail/webhooks/mandrill?tenant=7"
        ));
        assert!(!target_matches_configured_url(
            "/__zelyra/mail/webhooks/mandrill?tenant=8",
            "https://mail.example.test/__zelyra/mail/webhooks/mandrill?tenant=7"
        ));
    }

    #[test]
    fn mandrill_route_rejects_missing_or_invalid_signatures_without_authentication() {
        let webhook_url = "https://mail.example.test/__zelyra/mail/webhooks/mandrill";
        let mut policy = MailPolicy::default();
        policy.tenant_accounts = HashMap::from([(
            7,
            HashMap::from([(
                "billing".into(),
                zelyra_runtime::MailAccount {
                    host: "mandrillapp.com".into(),
                    port: 443,
                    security: "mandrill_api".into(),
                    username: None,
                    password: Some("api-key".into()),
                    ca_certificate_pem: None,
                    from: "billing@example.test".into(),
                    mandrill_webhook_url: Some(webhook_url.into()),
                    mandrill_webhook_key: Some("signing-key".into()),
                },
            )]),
        )]);
        let route = api_route(Some(&policy), Some("mariadb://127.0.0.1/unused".into())).unwrap();
        assert_eq!(route.path, "/__zelyra/mail/webhooks/mandrill");
        assert!(!route.requires_auth);
        let app = zelyra_web::WebApp::new(Vec::new(), Vec::new()).with_apis(vec![route]);
        let body = "mandrill_events=%5B%5D".to_owned();
        let mut headers = HashMap::from([(
            "content-type".into(),
            "application/x-www-form-urlencoded".into(),
        )]);
        let missing = app.dispatch(&zelyra_web::Request {
            method: "POST".into(),
            target: "/__zelyra/mail/webhooks/mandrill".into(),
            path: "/__zelyra/mail/webhooks/mandrill".into(),
            headers: headers.clone(),
            body: body.clone(),
            remote_addr: None,
        });
        assert_eq!(missing.status, 401);
        headers.insert("x-mandrill-signature".into(), "invalid".into());
        let invalid = app.dispatch(&zelyra_web::Request {
            method: "POST".into(),
            target: "/__zelyra/mail/webhooks/mandrill".into(),
            path: "/__zelyra/mail/webhooks/mandrill".into(),
            headers,
            body,
            remote_addr: None,
        });
        assert_eq!(invalid.status, 401);
        assert!(invalid.headers.iter().any(|(name, value)| {
            name.eq_ignore_ascii_case("cache-control") && value == "no-store"
        }));
    }
}
