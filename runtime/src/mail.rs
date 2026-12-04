use crate::{HostServices, MailPolicy, NetworkPolicy, RuntimeError, Value};
use zelyra_ast::Span;
use zelyra_mail::{MailAttachment, MailMessage, SmtpClient, SmtpConfig, SmtpSecurity};

type DecodedAttachment = (String, String, Vec<u8>);

pub fn supports_mail_outbox_database(database_url: &str) -> bool {
    database_url.starts_with("mariadb://")
        || database_url.starts_with("mysql://")
        || zelyra_database::is_postgres_url(database_url)
}

/// Build the transactional outbox INSERT for an already evaluated
/// `mail_queue(...)` call. Capability and database-backend checks belong to the
/// interpreter before this helper is called.
pub fn prepare_mail_queue_query(
    values: &[Value],
    argument_spans: &[Span],
    call_span: Span,
    host_services: &dyn HostServices,
) -> Result<zelyra_database::Query, RuntimeError> {
    prepare_mail_queue_query_for_tenant(values, argument_spans, call_span, host_services, None)
}

/// Build an outbox INSERT carrying a tenant only when supplied by trusted
/// runtime context. Caller-provided message fields cannot choose an account.
pub fn prepare_mail_queue_query_for_tenant(
    values: &[Value],
    argument_spans: &[Span],
    call_span: Span,
    host_services: &dyn HostServices,
    trusted_tenant_id: Option<i64>,
) -> Result<zelyra_database::Query, RuntimeError> {
    prepare_mail_queue_query_for_account(
        values,
        argument_spans,
        call_span,
        host_services,
        trusted_tenant_id,
        None,
    )
}

pub(crate) fn prepare_mail_queue_query_for_account(
    values: &[Value],
    argument_spans: &[Span],
    call_span: Span,
    host_services: &dyn HostServices,
    trusted_tenant_id: Option<i64>,
    selected_account_id: Option<&str>,
) -> Result<zelyra_database::Query, RuntimeError> {
    let argument_offset = usize::from(selected_account_id.is_some());
    if !matches!(values.len().saturating_sub(argument_offset), 3..=6) {
        return Err(RuntimeError {
            message: if selected_account_id.is_some() {
                "mail_queue_account expects account ID, recipient, subject, text body, optional HTML body, and optional PDF or iCalendar attachment".into()
            } else {
                "mail_queue expects recipient, subject, text body, optional HTML body, and optional PDF or iCalendar attachment".into()
            },
            span: call_span,
        });
    }
    let string_argument = |index: usize| -> Result<String, RuntimeError> {
        match values.get(index) {
            Some(Value::String(value)) => Ok(value.clone()),
            Some(value) => Err(RuntimeError {
                message: format!("mail_queue expects String argument, found {}", value.ty()),
                span: argument_spans.get(index).copied().unwrap_or(call_span),
            }),
            None => Err(RuntimeError {
                message: "mail_queue is missing a required argument".into(),
                span: call_span,
            }),
        }
    };
    let to = string_argument(argument_offset)?;
    let subject = string_argument(argument_offset + 1)?;
    let text_body = string_argument(argument_offset + 2)?;
    let content_argument_count = values.len() - argument_offset;
    let html = match content_argument_count {
        4 | 6 => Some(string_argument(argument_offset + 3)?),
        _ => None,
    };
    let attachment_start = match content_argument_count {
        5 => Some(argument_offset + 3),
        6 => Some(argument_offset + 4),
        _ => None,
    };
    let attachment_storage = if let Some(start) = attachment_start {
        let filename = string_argument(start)?;
        let (content_type, bytes) = match values.get(start + 1) {
            Some(Value::Bytes(bytes)) => ("application/pdf", bytes.clone()),
            Some(Value::String(calendar)) => {
                ("text/calendar; charset=utf-8", calendar.as_bytes().to_vec())
            }
            Some(value) => {
                return Err(RuntimeError {
                    message: format!(
                        "mail_queue attachment expects PDF Bytes or iCalendar String, found {}",
                        value.ty()
                    ),
                    span: argument_spans.get(start + 1).copied().unwrap_or(call_span),
                });
            }
            None => {
                return Err(RuntimeError {
                    message: "mail_queue is missing PDF attachment bytes".into(),
                    span: call_span,
                });
            }
        };
        Some((filename, content_type, bytes))
    } else {
        None
    };
    let attachment_refs = attachment_storage
        .as_ref()
        .map(|(filename, content_type, bytes)| {
            vec![MailAttachment {
                filename,
                content_type,
                bytes,
            }]
        })
        .unwrap_or_default();
    let message = MailMessage {
        to: &to,
        subject: &subject,
        text_body: &text_body,
        html_body: html.as_deref(),
        message_id: None,
        attachments: &attachment_refs,
    };
    zelyra_mail::validate_message(&message).map_err(|_| RuntimeError {
        message: "mail_queue received an invalid message".into(),
        span: call_span,
    })?;

    let attachments = attachment_storage
        .as_ref()
        .map(|(filename, content_type, bytes)| {
            vec![serde_json::json!({
                "filename": filename,
                "content_type": content_type,
                "content": super::base64_encode_bytes(bytes),
            })]
        })
        .unwrap_or_default();
    let mut payload = serde_json::json!({
        "to": &to,
        "subject": &subject,
        "text": &text_body,
        "html": html,
        "attachments": attachments,
    });
    if let Some(tenant_id) = trusted_tenant_id {
        payload["tenant_id"] = serde_json::json!(tenant_id);
    }
    if let Some(account_id) = selected_account_id {
        if !is_safe_email_account_id(account_id) {
            return Err(RuntimeError {
                message: "mail_queue_account received an invalid account ID".into(),
                span: argument_spans.first().copied().unwrap_or(call_span),
            });
        }
        payload["account_id"] = serde_json::json!(account_id);
    }
    let payload = payload.to_string();
    if payload.len() > zelyra_database::outbox::MAX_EVENT_PAYLOAD_BYTES {
        return Err(RuntimeError {
            message: "mail_queue payload exceeds the outbox size limit".into(),
            span: call_span,
        });
    }

    let mut random = [0_u8; 16];
    host_services
        .fill_random(&mut random)
        .map_err(|_| RuntimeError {
            message: "mail_queue could not create a unique event ID".into(),
            span: call_span,
        })?;
    let event_id = random
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    Ok(zelyra_database::Query {
        sql: "INSERT INTO `_zelyra_outbox` (`event_id`, `event_type`, `payload`) VALUES (:event_id, :event_type, :payload)".into(),
        params: vec![
            ("event_id".into(), zelyra_database::QueryValue::String(event_id)),
            ("event_type".into(), zelyra_database::QueryValue::String("zelyra.mail.send".into())),
            ("payload".into(), zelyra_database::QueryValue::String(payload)),
        ],
    })
}

pub(crate) fn deliver_outbox_message(
    event_id: &str,
    payload_json: &str,
    mail: Option<&MailPolicy>,
    network: Option<&NetworkPolicy>,
) -> Result<(), &'static str> {
    let payload: serde_json::Value =
        zelyra_ast::json::parse(payload_json).map_err(|_| "invalid mail outbox payload")?;
    let field = |name: &str| payload.get(name).and_then(serde_json::Value::as_str);
    let to = field("to").ok_or("invalid mail outbox payload")?;
    let subject = field("subject").ok_or("invalid mail outbox payload")?;
    let text_body = field("text").ok_or("invalid mail outbox payload")?;
    let html_body = field("html");
    let attachment_storage = parse_attachments(&payload)?;
    let attachments = attachment_storage
        .iter()
        .map(|(filename, content_type, bytes)| MailAttachment {
            filename,
            content_type,
            bytes,
        })
        .collect::<Vec<_>>();

    validate_mail_network_policy(mail, network)?;
    let mail = mail.ok_or("SMTP configuration is incomplete")?;
    let host = mail.host.as_deref().unwrap_or_default();
    let security_mode = SmtpSecurity::parse(mail.security.as_deref().unwrap_or("implicit_tls"))
        .map_err(|_| "SMTP configuration is invalid")?;
    let port = match mail.port {
        Some(port) if port > 0 => port,
        Some(_) => return Err("SMTP configuration is invalid"),
        None => match security_mode {
            SmtpSecurity::ImplicitTls => 465,
            SmtpSecurity::StartTls => 587,
            SmtpSecurity::LocalPlaintext => 25,
        },
    };
    let from = mail
        .from
        .as_deref()
        .filter(|value| !value.trim().is_empty())
        .ok_or("SMTP configuration is incomplete")?;
    let client = SmtpClient::new(SmtpConfig {
        host,
        port,
        security: security_mode,
        username: mail.username.as_deref(),
        password: mail.password.as_deref(),
        ca_certificate_pem: mail.ca_certificate_pem.as_deref(),
        from,
    })
    .map_err(|_| "SMTP configuration is invalid")?;
    let message_id = format!("{event_id}@zelyra.local");
    client
        .send(MailMessage {
            to,
            subject,
            text_body,
            html_body,
            message_id: Some(&message_id),
            attachments: &attachments,
        })
        .map_err(|_| "SMTP delivery failed")
}

/// Resolve the SMTP account using the tenant supplied independently from the
/// message fields. In tenant-account mode, the trusted context and outbox claim
/// must match, and there is no project-account fallback.
pub(crate) fn mail_policy_for_delivery(
    mail: Option<&MailPolicy>,
    payload_json: &str,
    trusted_tenant_id: Option<i64>,
) -> Result<Option<MailPolicy>, String> {
    let Some(mail) = mail else {
        return Ok(None);
    };
    if mail.tenant_accounts.is_empty() {
        return Ok(Some(mail.clone()));
    }
    let tenant_id = trusted_tenant_id
        .ok_or_else(|| "tenant SMTP delivery requires trusted tenant context".to_owned())?;
    if tenant_id <= 0 {
        return Err("tenant SMTP delivery requires a positive tenant ID".into());
    }
    let payload: serde_json::Value = zelyra_ast::json::parse(payload_json)
        .map_err(|_| "invalid mail outbox payload".to_owned())?;
    if payload.get("tenant_id").and_then(serde_json::Value::as_i64) != Some(tenant_id) {
        return Err("mail outbox tenant does not match the verified session".into());
    }
    let account_id = payload
        .get("account_id")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("default");
    if !is_safe_email_account_id(account_id) {
        return Err("invalid mail outbox account ID".into());
    }
    let account = mail
        .tenant_accounts
        .get(&tenant_id)
        .and_then(|accounts| accounts.get(account_id))
        .ok_or_else(|| {
            "no SMTP account is configured for the verified tenant and selected account".to_owned()
        })?;
    Ok(Some(MailPolicy {
        host: Some(account.host.clone()),
        port: Some(account.port),
        security: Some(account.security.clone()),
        username: account.username.clone(),
        password: account.password.clone(),
        ca_certificate_pem: account.ca_certificate_pem.clone(),
        from: Some(account.from.clone()),
        tenant_accounts: Default::default(),
    }))
}

pub fn is_safe_email_account_id(value: &str) -> bool {
    let bytes = value.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= 64
        && bytes[0].is_ascii_alphanumeric()
        && bytes
            .iter()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
}

pub(crate) fn validate_mail_network_policy(
    mail: Option<&MailPolicy>,
    network: Option<&NetworkPolicy>,
) -> Result<(), &'static str> {
    let mail = mail.ok_or("SMTP configuration is incomplete")?;
    let host = mail
        .host
        .as_deref()
        .filter(|value| !value.trim().is_empty())
        .ok_or("SMTP configuration is incomplete")?;
    if !network.is_some_and(|policy| policy.allowed_hosts.iter().any(|allowed| allowed == host)) {
        return Err("SMTP host is not allowed by the project network policy");
    }
    Ok(())
}

fn parse_attachments(payload: &serde_json::Value) -> Result<Vec<DecodedAttachment>, &'static str> {
    let mut decoded = Vec::new();
    if let Some(attachments) = payload.get("attachments") {
        let attachments = attachments
            .as_array()
            .ok_or("invalid mail outbox payload")?;
        if attachments.len() > 1 {
            return Err("invalid mail outbox attachment");
        }
        for attachment in attachments {
            let filename = attachment
                .get("filename")
                .and_then(serde_json::Value::as_str)
                .ok_or("invalid mail outbox payload")?;
            let content_type = attachment
                .get("content_type")
                .and_then(serde_json::Value::as_str)
                .ok_or("invalid mail outbox payload")?;
            let content = attachment
                .get("content")
                .and_then(serde_json::Value::as_str)
                .ok_or("invalid mail outbox payload")?;
            let bytes = super::base64_decode_bytes(content)
                .map_err(|_| "invalid mail outbox attachment")?;
            decoded.push((filename.to_owned(), content_type.to_owned(), bytes));
        }
    }
    Ok(decoded)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outbox_claim_uses_only_the_supplied_verified_tenant() {
        let values = [
            Value::String("recipient@example.test".into()),
            Value::String("Subject".into()),
            Value::String("Body".into()),
        ];
        let spans = [Span::default(); 3];
        let query = prepare_mail_queue_query_for_tenant(
            &values,
            &spans,
            Span::default(),
            &crate::SystemHostServices,
            Some(42),
        )
        .unwrap();
        let payload = query
            .params
            .iter()
            .find_map(|(name, value)| {
                (name == "payload").then(|| match value {
                    zelyra_database::QueryValue::String(value) => value,
                    _ => panic!("mail payload must be a String"),
                })
            })
            .unwrap();
        let payload: serde_json::Value = serde_json::from_str(payload).unwrap();
        assert_eq!(payload["tenant_id"], 42);

        let query =
            prepare_mail_queue_query(&values, &spans, Span::default(), &crate::SystemHostServices)
                .unwrap();
        let payload = query
            .params
            .iter()
            .find_map(|(name, value)| {
                (name == "payload").then(|| match value {
                    zelyra_database::QueryValue::String(value) => value,
                    _ => panic!("mail payload must be a String"),
                })
            })
            .unwrap();
        let payload: serde_json::Value = serde_json::from_str(payload).unwrap();
        assert!(payload.get("tenant_id").is_none());
    }

    #[test]
    fn decodes_bounded_pdf_attachment_payloads() {
        let payload = serde_json::json!({
            "attachments": [{
                "filename": "invoice.pdf",
                "content_type": "application/pdf",
                "content": super::super::base64_encode_bytes(b"%PDF-1.4\n%%EOF")
            }]
        });
        let decoded = parse_attachments(&payload).unwrap();
        assert_eq!(decoded[0].0, "invoice.pdf");
        assert_eq!(decoded[0].1, "application/pdf");
        assert_eq!(decoded[0].2, b"%PDF-1.4\n%%EOF");

        let invalid = serde_json::json!({
            "attachments": [{
                "filename": "invoice.pdf",
                "content_type": "application/pdf",
                "content": "$$$"
            }]
        });
        assert_eq!(
            parse_attachments(&invalid),
            Err("invalid mail outbox attachment")
        );
    }
}
