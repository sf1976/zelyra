use crate::{HostHttpResponse, HostServices, MailPolicy, NetworkPolicy, RuntimeError, Value};
use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine;
use ring::hmac;
use std::collections::BTreeMap;
use zelyra_ast::Span;
use zelyra_mail::{MailAttachment, MailMessage, SmtpClient, SmtpConfig, SmtpSecurity};
use zeroize::Zeroize;

type DecodedAttachment = (String, String, Vec<u8>);

/// Verify a Mailchimp Transactional (Mandrill) webhook signature.
///
/// Mandrill signs the exact configured callback URL followed by every
/// URL-decoded form key and value in key order. The callback URL is therefore
/// supplied from trusted server configuration, never reconstructed from the
/// incoming Host header or request target.
pub fn verify_mandrill_webhook_signature(
    configured_webhook_url: &str,
    form_body: &str,
    signature_base64: &str,
    signing_key: &str,
) -> bool {
    if configured_webhook_url.len() > 2048
        || !configured_webhook_url.starts_with("https://")
        || configured_webhook_url.contains(['#', '\r', '\n'])
        || form_body.len() > 2 * 1024 * 1024
        || signing_key.is_empty()
        || signing_key.len() > 512
        || signature_base64.len() > 128
    {
        return false;
    }
    let parameters = url::form_urlencoded::parse(form_body.as_bytes())
        .map(|(key, value)| (key.into_owned(), value.into_owned()))
        .collect::<Vec<_>>();
    if parameters.is_empty() || parameters.len() > 32 {
        return false;
    }
    let mut sorted = BTreeMap::new();
    for (key, value) in parameters {
        if sorted.insert(key, value).is_some() {
            return false;
        }
    }
    if !sorted.contains_key("mandrill_events") {
        return false;
    }
    let mut signed = configured_webhook_url.as_bytes().to_vec();
    for (key, value) in sorted {
        signed.extend_from_slice(key.as_bytes());
        signed.extend_from_slice(value.as_bytes());
    }
    let Ok(signature) = BASE64.decode(signature_base64) else {
        return false;
    };
    let key = hmac::Key::new(hmac::HMAC_SHA1_FOR_LEGACY_USE_ONLY, signing_key.as_bytes());
    hmac::verify(&key, &signed, &signature).is_ok()
}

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

pub fn prepare_mail_queue_query_for_account(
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
            Some(Value::Bytes(bytes)) => ("application/pdf".into(), bytes.clone()),
            Some(Value::String(calendar)) => {
                let content_type =
                    calendar_attachment_content_type(calendar).map_err(|_| RuntimeError {
                        message: "mail_queue received an unsupported iCalendar METHOD property"
                            .into(),
                        span: argument_spans.get(start + 1).copied().unwrap_or(call_span),
                    })?;
                (content_type, calendar.as_bytes().to_vec())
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

fn calendar_attachment_content_type(calendar: &str) -> Result<String, ()> {
    let mut method = None;
    for line in calendar.lines() {
        let line = line.trim_end_matches('\r');
        if line
            .get(..7)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("METHOD:"))
        {
            if method.is_some() {
                return Err(());
            }
            method = Some(&line[7..]);
        }
    }
    match method {
        None => Ok("text/calendar; charset=utf-8".into()),
        Some(method) => match method.to_ascii_uppercase().as_str() {
            "PUBLISH" | "REQUEST" | "CANCEL" => Ok(format!(
                "text/calendar; method={}; charset=utf-8",
                method.to_ascii_uppercase()
            )),
            _ => Err(()),
        },
    }
}

pub(crate) fn deliver_outbox_message(
    event_id: &str,
    payload_json: &str,
    mail: Option<&MailPolicy>,
    network: Option<&NetworkPolicy>,
    host_services: &dyn HostServices,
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
    match mail.security.as_deref() {
        Some("mailjet_api") => {
            return deliver_api_message(
                ApiMailContent {
                    event_id,
                    to,
                    subject,
                    text_body,
                    html_body,
                    attachments: &attachments,
                },
                mail,
                host_services,
                ApiProvider::Mailjet,
            );
        }
        Some("mandrill_api") => {
            return deliver_api_message(
                ApiMailContent {
                    event_id,
                    to,
                    subject,
                    text_body,
                    html_body,
                    attachments: &attachments,
                },
                mail,
                host_services,
                ApiProvider::Mandrill,
            );
        }
        _ => {}
    }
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

#[derive(Clone, Copy)]
enum ApiProvider {
    Mailjet,
    Mandrill,
}

struct ApiMailContent<'a> {
    event_id: &'a str,
    to: &'a str,
    subject: &'a str,
    text_body: &'a str,
    html_body: Option<&'a str>,
    attachments: &'a [MailAttachment<'a>],
}

fn deliver_api_message(
    content: ApiMailContent<'_>,
    mail: &MailPolicy,
    host_services: &dyn HostServices,
    provider: ApiProvider,
) -> Result<(), &'static str> {
    if content.event_id.is_empty()
        || content.event_id.len() > 64
        || !content
            .event_id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    {
        return Err("mail outbox event ID is invalid");
    }
    let from = mail
        .from
        .as_deref()
        .ok_or("mail sender is not configured")?;
    let (from_email, from_name) =
        zelyra_mail::parse_mailbox_parts(from).map_err(|_| "mail sender is invalid")?;
    let (to_email, to_name) =
        zelyra_mail::parse_mailbox_parts(content.to).map_err(|_| "mail recipient is invalid")?;
    let message = MailMessage {
        to: content.to,
        subject: content.subject,
        text_body: content.text_body,
        html_body: content.html_body,
        message_id: None,
        attachments: content.attachments,
    };
    zelyra_mail::validate_message(&message).map_err(|_| "mail message is invalid")?;

    let (url, mut headers, mut body) = match provider {
        ApiProvider::Mailjet => {
            let public_key = mail
                .username
                .as_deref()
                .filter(|value| !value.is_empty())
                .ok_or("mail provider credentials are incomplete")?;
            let private_key = mail
                .password
                .as_deref()
                .filter(|value| !value.is_empty())
                .ok_or("mail provider credentials are incomplete")?;
            let mut credentials = format!("{public_key}:{private_key}");
            let mut encoded_credentials = super::base64_encode_bytes(credentials.as_bytes());
            credentials.zeroize();
            let authorization = format!("Basic {encoded_credentials}");
            encoded_credentials.zeroize();
            let headers = vec![
                ("authorization".into(), authorization),
                ("content-type".into(), "application/json".into()),
            ];
            let mut message = serde_json::Map::new();
            let mut sender = serde_json::Map::new();
            sender.insert("Email".into(), serde_json::json!(from_email));
            if let Some(name) = from_name {
                sender.insert("Name".into(), serde_json::json!(name));
            }
            message.insert("From".into(), serde_json::Value::Object(sender));
            let mut recipient = serde_json::Map::new();
            recipient.insert("Email".into(), serde_json::json!(to_email));
            if let Some(name) = to_name {
                recipient.insert("Name".into(), serde_json::json!(name));
            }
            message.insert(
                "To".into(),
                serde_json::Value::Array(vec![recipient.into()]),
            );
            message.insert("Subject".into(), serde_json::json!(content.subject));
            message.insert("CustomID".into(), serde_json::json!(content.event_id));
            message.insert("TextPart".into(), serde_json::json!(content.text_body));
            if let Some(html) = content.html_body {
                message.insert("HTMLPart".into(), serde_json::json!(html));
            }
            if !content.attachments.is_empty() {
                message.insert(
                    "Attachments".into(),
                    serde_json::Value::Array(
                        content
                            .attachments
                            .iter()
                            .map(|attachment| {
                                serde_json::json!({
                                    "ContentType": attachment.content_type,
                                    "Filename": attachment.filename,
                                    "Base64Content": super::base64_encode_bytes(attachment.bytes),
                                })
                            })
                            .collect(),
                    ),
                );
            }
            let body = serde_json::to_vec(&serde_json::json!({"Messages":[message]}))
                .map_err(|_| "could not encode mail request")?;
            ("https://api.mailjet.com/v3.1/send", headers, body)
        }
        ApiProvider::Mandrill => {
            let key = mail
                .password
                .as_deref()
                .filter(|value| !value.is_empty())
                .ok_or("mail provider credentials are incomplete")?;
            let mut message = serde_json::Map::new();
            message.insert("from_email".into(), serde_json::json!(from_email));
            if let Some(name) = from_name {
                message.insert("from_name".into(), serde_json::json!(name));
            }
            let mut recipient = serde_json::Map::new();
            recipient.insert("email".into(), serde_json::json!(to_email));
            if let Some(name) = to_name {
                recipient.insert("name".into(), serde_json::json!(name));
            }
            recipient.insert("type".into(), serde_json::json!("to"));
            message.insert(
                "to".into(),
                serde_json::Value::Array(vec![recipient.into()]),
            );
            message.insert("subject".into(), serde_json::json!(content.subject));
            message.insert(
                "metadata".into(),
                serde_json::json!({"zelyra_outbox_event_id": content.event_id}),
            );
            message.insert("text".into(), serde_json::json!(content.text_body));
            if let Some(html) = content.html_body {
                message.insert("html".into(), serde_json::json!(html));
            }
            if !content.attachments.is_empty() {
                message.insert(
                    "attachments".into(),
                    serde_json::Value::Array(
                        content
                            .attachments
                            .iter()
                            .map(|attachment| {
                                serde_json::json!({
                                    "type": attachment.content_type,
                                    "name": attachment.filename,
                                    "content": super::base64_encode_bytes(attachment.bytes),
                                })
                            })
                            .collect(),
                    ),
                );
            }
            let body = serde_json::to_vec(&serde_json::json!({"key":key,"message":message}))
                .map_err(|_| "could not encode mail request")?;
            (
                "https://mandrillapp.com/api/1.4/messages/send.json",
                vec![("content-type".into(), "application/json".into())],
                body,
            )
        }
    };
    let response =
        host_services.http_request_public("POST", url, &headers, Some(&body), 10_000, 32 * 1024);
    for (_, value) in &mut headers {
        value.zeroize();
    }
    body.zeroize();
    let response = response.map_err(|_| "mail provider request failed")?;
    if api_response_accepted(provider, response) {
        Ok(())
    } else {
        Err("mail provider rejected the message")
    }
}

fn api_response_accepted(provider: ApiProvider, response: HostHttpResponse) -> bool {
    let successful_status = match provider {
        ApiProvider::Mailjet => (200..300).contains(&response.status),
        ApiProvider::Mandrill => response.status == 200,
    };
    if !successful_status {
        return false;
    }
    let Ok(value) = serde_json::from_slice::<serde_json::Value>(&response.body) else {
        return false;
    };
    match provider {
        ApiProvider::Mailjet => {
            value
                .get("Messages")
                .and_then(serde_json::Value::as_array)
                .and_then(|messages| messages.first())
                .and_then(|message| message.get("Status"))
                .and_then(serde_json::Value::as_str)
                == Some("success")
        }
        ApiProvider::Mandrill => value
            .as_array()
            .and_then(|messages| messages.first())
            .and_then(|message| message.get("status"))
            .and_then(serde_json::Value::as_str)
            .is_some_and(|status| matches!(status, "sent" | "queued")),
    }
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
        .filter(|value| !value.trim().is_empty());
    let required_host = match mail.security.as_deref() {
        Some("mailjet_api") if mail.port == Some(443) => "api.mailjet.com",
        Some("mandrill_api") if mail.port == Some(443) => "mandrillapp.com",
        Some("mailjet_api" | "mandrill_api") => {
            return Err("mail provider API configuration is invalid");
        }
        _ => host.ok_or("SMTP configuration is incomplete")?,
    };
    if host.is_some_and(|host| host != required_host) {
        return Err("mail provider host is invalid");
    }
    if !network.is_some_and(|policy| {
        policy
            .allowed_hosts
            .iter()
            .any(|allowed| allowed == required_host)
    }) {
        return Err("mail host is not allowed by the project network policy");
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
    use std::sync::Mutex;

    type CapturedRequest = (String, Vec<(String, String)>, Vec<u8>);

    #[test]
    fn calendar_attachment_media_type_matches_itip_method() {
        assert_eq!(
            calendar_attachment_content_type(
                "BEGIN:VCALENDAR\r\nMETHOD:REQUEST\r\nEND:VCALENDAR\r\n"
            ),
            Ok("text/calendar; method=REQUEST; charset=utf-8".into())
        );
        assert_eq!(
            calendar_attachment_content_type(
                "BEGIN:VCALENDAR\r\nMETHOD:CANCEL\r\nEND:VCALENDAR\r\n"
            ),
            Ok("text/calendar; method=CANCEL; charset=utf-8".into())
        );
        assert_eq!(
            calendar_attachment_content_type("BEGIN:VCALENDAR\r\nEND:VCALENDAR\r\n"),
            Ok("text/calendar; charset=utf-8".into())
        );
        assert_eq!(
            calendar_attachment_content_type(
                "BEGIN:VCALENDAR\r\nMETHOD:REQUEST\r\nMETHOD:CANCEL\r\nEND:VCALENDAR\r\n"
            ),
            Err(())
        );
        assert_eq!(
            calendar_attachment_content_type("BEGIN:VCALENDAR\r\nMETHOD:RUN\r\nEND:VCALENDAR\r\n"),
            Err(())
        );
    }

    #[test]
    fn mandrill_webhook_signature_verifies_decoded_sorted_form_fields() {
        let webhook_url = "https://mail.example.test/__zelyra/mail/webhooks/mandrill";
        let signing_key = "operator-controlled-webhook-key";
        let body = "opaque=ab%2Bcd&mandrill_events=%5B%7B%22event%22%3A%22send%22%7D%5D";
        let mut canonical = webhook_url.as_bytes().to_vec();
        canonical.extend_from_slice(b"mandrill_events[{\"event\":\"send\"}]");
        canonical.extend_from_slice(b"opaqueab+cd");
        let key = hmac::Key::new(hmac::HMAC_SHA1_FOR_LEGACY_USE_ONLY, signing_key.as_bytes());
        let signature = BASE64.encode(hmac::sign(&key, &canonical).as_ref());

        assert!(verify_mandrill_webhook_signature(
            webhook_url,
            body,
            &signature,
            signing_key,
        ));
        assert!(!verify_mandrill_webhook_signature(
            "https://other.example.test/__zelyra/mail/webhooks/mandrill",
            body,
            &signature,
            signing_key,
        ));
        assert!(!verify_mandrill_webhook_signature(
            webhook_url,
            "mandrill_events=%5B%5D&mandrill_events=%5B%5D",
            &signature,
            signing_key,
        ));
        assert!(!verify_mandrill_webhook_signature(
            webhook_url,
            "opaque=ab%2Bcd",
            &signature,
            signing_key,
        ));
    }

    #[derive(Default)]
    struct ApiTestHost {
        request: Mutex<Option<CapturedRequest>>,
        status: u16,
        response_body: Vec<u8>,
    }

    impl HostServices for ApiTestHost {
        fn unix_time_millis(&self) -> Result<i64, String> {
            Ok(0)
        }

        fn environment_variable(&self, _name: &str) -> Result<Option<String>, String> {
            Ok(None)
        }

        fn fill_random(&self, output: &mut [u8]) -> Result<(), String> {
            output.fill(0);
            Ok(())
        }

        fn http_request_public(
            &self,
            method: &str,
            url: &str,
            headers: &[(String, String)],
            body: Option<&[u8]>,
            timeout_ms: u64,
            max_response_bytes: usize,
        ) -> Result<HostHttpResponse, String> {
            assert_eq!(method, "POST");
            assert_eq!(timeout_ms, 10_000);
            assert_eq!(max_response_bytes, 32 * 1024);
            *self.request.lock().unwrap() = Some((
                url.to_owned(),
                headers.to_vec(),
                body.unwrap_or_default().to_vec(),
            ));
            Ok(HostHttpResponse {
                status: self.status,
                headers: Vec::new(),
                body: self.response_body.clone(),
            })
        }
    }

    fn account_mail(security: &str) -> MailPolicy {
        let (host, username, password) = match security {
            "mailjet_api" => (
                "api.mailjet.com",
                Some("mailjet-public".to_owned()),
                Some("mailjet-private".to_owned()),
            ),
            "mandrill_api" => ("mandrillapp.com", None, Some("mandrill-secret".to_owned())),
            _ => unreachable!(),
        };
        let mut mail = MailPolicy::default();
        mail.host = Some(host.into());
        mail.port = Some(443);
        mail.security = Some(security.into());
        mail.username = username;
        mail.password = password;
        mail.from = Some("Billing <billing@example.test>".into());
        mail
    }

    fn api_test_host(response: &str) -> ApiTestHost {
        ApiTestHost {
            status: 200,
            response_body: response.as_bytes().to_vec(),
            ..ApiTestHost::default()
        }
    }

    #[test]
    fn mailjet_api_uses_fixed_https_request_with_bounded_message_and_auth() {
        let host = api_test_host(r#"{"Messages":[{"Status":"success","To":[{"MessageID":123}]}]}"#);
        let mail = account_mail("mailjet_api");
        let pdf = b"%PDF-1.4\ninvoice\n%%EOF";
        let attachments = [MailAttachment {
            filename: "invoice.pdf",
            content_type: "application/pdf",
            bytes: pdf,
        }];
        deliver_api_message(
            ApiMailContent {
                event_id: "mailjet-event-123",
                to: "Customer <customer@example.test>",
                subject: "Invoice 12",
                text_body: "Invoice attached",
                html_body: Some("<p>Invoice attached</p>"),
                attachments: &attachments,
            },
            &mail,
            &host,
            ApiProvider::Mailjet,
        )
        .unwrap();
        let (url, headers, body) = host.request.lock().unwrap().take().unwrap();
        assert_eq!(url, "https://api.mailjet.com/v3.1/send");
        let auth = headers
            .iter()
            .find(|(name, _)| name == "authorization")
            .unwrap();
        assert_eq!(
            auth.1,
            format!(
                "Basic {}",
                super::super::base64_encode_bytes(b"mailjet-public:mailjet-private")
            )
        );
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        let message = &payload["Messages"][0];
        assert_eq!(message["From"]["Email"], "billing@example.test");
        assert_eq!(message["From"]["Name"], "Billing");
        assert_eq!(message["To"][0]["Email"], "customer@example.test");
        assert_eq!(message["To"][0]["Name"], "Customer");
        assert_eq!(message["TextPart"], "Invoice attached");
        assert_eq!(message["HTMLPart"], "<p>Invoice attached</p>");
        assert_eq!(message["CustomID"], "mailjet-event-123");
        assert_eq!(message["Attachments"][0]["Filename"], "invoice.pdf");
        assert_eq!(
            message["Attachments"][0]["Base64Content"],
            super::super::base64_encode_bytes(pdf)
        );
        assert!(!String::from_utf8_lossy(&body).contains("mailjet-private"));
    }

    #[test]
    fn mandrill_api_accepts_queued_and_rejects_provider_errors_without_echoing_them() {
        let host = api_test_host(
            r#"[{"email":"customer@example.test","status":"queued","_id":"provider-id"}]"#,
        );
        let mail = account_mail("mandrill_api");
        deliver_api_message(
            ApiMailContent {
                event_id: "mandrill-event-123",
                to: "customer@example.test",
                subject: "Status",
                text_body: "Text",
                html_body: None,
                attachments: &[],
            },
            &mail,
            &host,
            ApiProvider::Mandrill,
        )
        .unwrap();
        let (url, headers, body) = host.request.lock().unwrap().take().unwrap();
        assert_eq!(url, "https://mandrillapp.com/api/1.4/messages/send.json");
        assert!(headers
            .iter()
            .any(|(name, value)| { name == "content-type" && value == "application/json" }));
        let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(payload["key"], "mandrill-secret");
        assert_eq!(payload["message"]["from_email"], "billing@example.test");
        assert_eq!(payload["message"]["from_name"], "Billing");
        assert_eq!(
            payload["message"]["metadata"]["zelyra_outbox_event_id"],
            "mandrill-event-123"
        );
        assert_eq!(payload["message"]["to"][0]["type"], "to");

        let rejected = ApiTestHost {
            status: 200,
            response_body: br#"[{"email":"customer@example.test","status":"rejected","reject_reason":"private provider detail"}]"#.to_vec(),
            ..ApiTestHost::default()
        };
        assert_eq!(
            deliver_api_message(
                ApiMailContent {
                    event_id: "mandrill-event-123",
                    to: "customer@example.test",
                    subject: "Status",
                    text_body: "Text",
                    html_body: None,
                    attachments: &[],
                },
                &mail,
                &rejected,
                ApiProvider::Mandrill,
            ),
            Err("mail provider rejected the message")
        );
    }

    #[test]
    fn provider_api_rejects_an_invalid_outbox_correlation_id_before_sending() {
        let host = api_test_host(r#"[{"email":"customer@example.test","status":"queued"}]"#);
        let mail = account_mail("mandrill_api");
        assert_eq!(
            deliver_api_message(
                ApiMailContent {
                    event_id: "contains spaces",
                    to: "customer@example.test",
                    subject: "Status",
                    text_body: "Text",
                    html_body: None,
                    attachments: &[],
                },
                &mail,
                &host,
                ApiProvider::Mandrill,
            ),
            Err("mail outbox event ID is invalid")
        );
        assert!(host.request.lock().unwrap().is_none());
    }

    #[test]
    fn provider_network_allowlist_is_exact_and_provider_hosts_cannot_be_overridden() {
        let mailjet = account_mail("mailjet_api");
        let network = NetworkPolicy {
            allowed_hosts: vec!["api.mailjet.com".into()],
            timeout_ms: 10_000,
            max_response_bytes: 32 * 1024,
        };
        assert_eq!(
            validate_mail_network_policy(Some(&mailjet), Some(&network)),
            Ok(())
        );
        let wrong_host = NetworkPolicy {
            allowed_hosts: vec!["evil.example".into()],
            ..network.clone()
        };
        assert_eq!(
            validate_mail_network_policy(Some(&mailjet), Some(&wrong_host)),
            Err("mail host is not allowed by the project network policy")
        );
        let mut overridden = mailjet;
        overridden.host = Some("evil.example".into());
        assert_eq!(
            validate_mail_network_policy(Some(&overridden), Some(&wrong_host)),
            Err("mail provider host is invalid")
        );
    }

    #[test]
    fn outbox_selects_distinct_api_providers_only_for_the_verified_tenant() {
        let account =
            |host: &str, security: &str, username: Option<&str>, password: &str, from: &str| {
                crate::MailAccount {
                    host: host.into(),
                    port: 443,
                    security: security.into(),
                    username: username.map(str::to_owned),
                    password: Some(password.into()),
                    ca_certificate_pem: None,
                    from: from.into(),
                    mandrill_webhook_url: None,
                    mandrill_webhook_key: None,
                }
            };
        let mut policy = MailPolicy::default();
        policy.tenant_accounts = std::collections::HashMap::from([
            (
                17,
                std::collections::HashMap::from([(
                    "billing".into(),
                    account(
                        "api.mailjet.com",
                        "mailjet_api",
                        Some("tenant-17-public"),
                        "tenant-17-private",
                        "billing-17@example.test",
                    ),
                )]),
            ),
            (
                18,
                std::collections::HashMap::from([(
                    "default".into(),
                    account(
                        "mandrillapp.com",
                        "mandrill_api",
                        None,
                        "tenant-18-secret",
                        "billing-18@example.test",
                    ),
                )]),
            ),
        ]);
        let network = NetworkPolicy {
            allowed_hosts: vec!["api.mailjet.com".into(), "mandrillapp.com".into()],
            timeout_ms: 10_000,
            max_response_bytes: 32 * 1024,
        };
        let mailjet_host = api_test_host(r#"{"Messages":[{"Status":"success"}]}"#);
        let mandrill_host = api_test_host(r#"[{"email":"customer@example.test","status":"sent"}]"#);
        let payload = |tenant_id, account_id| {
            serde_json::json!({
                "tenant_id": tenant_id,
                "account_id": account_id,
                "to": "Customer <customer@example.test>",
                "subject": "Invoice",
                "text": "Your invoice is ready."
            })
            .to_string()
        };

        let tenant_17_payload = payload(17, "billing");
        let tenant_17_mail = mail_policy_for_delivery(Some(&policy), &tenant_17_payload, Some(17))
            .unwrap()
            .unwrap();
        deliver_outbox_message(
            "event-17",
            &tenant_17_payload,
            Some(&tenant_17_mail),
            Some(&network),
            &mailjet_host,
        )
        .unwrap();
        let (tenant_17_url, tenant_17_headers, tenant_17_body) =
            mailjet_host.request.lock().unwrap().take().unwrap();
        assert_eq!(tenant_17_url, "https://api.mailjet.com/v3.1/send");
        assert!(tenant_17_headers.iter().any(|(name, value)| {
            name == "authorization"
                && value
                    == &format!(
                        "Basic {}",
                        super::super::base64_encode_bytes(b"tenant-17-public:tenant-17-private")
                    )
        }));
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&tenant_17_body).unwrap()["Messages"][0]
                ["From"]["Email"],
            "billing-17@example.test"
        );

        let tenant_18_payload = payload(18, "default");
        let tenant_18_mail = mail_policy_for_delivery(Some(&policy), &tenant_18_payload, Some(18))
            .unwrap()
            .unwrap();
        deliver_outbox_message(
            "event-18",
            &tenant_18_payload,
            Some(&tenant_18_mail),
            Some(&network),
            &mandrill_host,
        )
        .unwrap();
        let (tenant_18_url, _, tenant_18_body) =
            mandrill_host.request.lock().unwrap().take().unwrap();
        assert_eq!(
            tenant_18_url,
            "https://mandrillapp.com/api/1.4/messages/send.json"
        );
        let tenant_18_body: serde_json::Value = serde_json::from_slice(&tenant_18_body).unwrap();
        assert_eq!(tenant_18_body["key"], "tenant-18-secret");
        assert_eq!(
            tenant_18_body["message"]["from_email"],
            "billing-18@example.test"
        );

        assert_eq!(
            mail_policy_for_delivery(Some(&policy), &tenant_17_payload, Some(18)).unwrap_err(),
            "mail outbox tenant does not match the verified session"
        );
    }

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
