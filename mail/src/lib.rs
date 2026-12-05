//! Shared, bounded SMTP delivery used by Zelyra's web and language runtimes.
//!
//! Errors intentionally omit transport diagnostics and credentials. Applications
//! can report failure without leaking SMTP server responses into user output.

use lettre::{
    message::{header::ContentType, Attachment, Mailbox, MultiPart, SinglePart},
    transport::smtp::authentication::Credentials,
    transport::smtp::client::{Certificate, Tls, TlsParameters},
    Message, SmtpTransport, Transport,
};
use std::sync::OnceLock;
use std::time::Duration;

pub const MAX_MAIL_BODY_BYTES: usize = 64 * 1024;
pub const MAX_MAIL_ATTACHMENT_BYTES: usize = 2 * 1024 * 1024;
pub const SMTP_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SmtpSecurity {
    ImplicitTls,
    StartTls,
    LocalPlaintext,
}

impl SmtpSecurity {
    pub fn parse(value: &str) -> Result<Self, MailError> {
        match value {
            "implicit_tls" => Ok(Self::ImplicitTls),
            "starttls" => Ok(Self::StartTls),
            "local_plaintext" => Ok(Self::LocalPlaintext),
            _ => Err(MailError::Configuration),
        }
    }
}

pub struct SmtpConfig<'a> {
    pub host: &'a str,
    pub port: u16,
    pub security: SmtpSecurity,
    pub username: Option<&'a str>,
    pub password: Option<&'a str>,
    pub ca_certificate_pem: Option<&'a [u8]>,
    pub from: &'a str,
}

pub struct MailMessage<'a> {
    pub to: &'a str,
    pub subject: &'a str,
    pub text_body: &'a str,
    pub html_body: Option<&'a str>,
    pub message_id: Option<&'a str>,
    pub attachments: &'a [MailAttachment<'a>],
}

pub struct MailAttachment<'a> {
    pub filename: &'a str,
    pub content_type: &'a str,
    pub bytes: &'a [u8],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MailError {
    Configuration,
    Message,
    Delivery,
}

impl std::fmt::Display for MailError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::Configuration => "SMTP configuration is invalid or incomplete",
            Self::Message => "email message is invalid or exceeds its size limit",
            Self::Delivery => "SMTP delivery failed",
        })
    }
}

impl std::error::Error for MailError {}

#[derive(Clone)]
pub struct SmtpClient {
    transport: SmtpTransport,
    from: Mailbox,
}

impl std::fmt::Debug for SmtpClient {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("SmtpClient")
            .field("from", &self.from)
            .field("credentials", &"<redacted>")
            .finish()
    }
}

impl SmtpClient {
    pub fn new(config: SmtpConfig<'_>) -> Result<Self, MailError> {
        let SmtpConfig {
            host,
            port,
            security,
            username,
            password,
            ca_certificate_pem,
            from,
        } = config;
        if host.is_empty() || host.contains(['/', '\\', '@', '?', '#', '\r', '\n']) || port == 0 {
            return Err(MailError::Configuration);
        }
        if username.is_some() != password.is_some() {
            return Err(MailError::Configuration);
        }
        if security == SmtpSecurity::LocalPlaintext
            && (!matches!(host, "localhost" | "127.0.0.1" | "::1") || username.is_some())
        {
            return Err(MailError::Configuration);
        }
        if ca_certificate_pem.is_some() && security == SmtpSecurity::LocalPlaintext {
            return Err(MailError::Configuration);
        }
        if security != SmtpSecurity::LocalPlaintext {
            ensure_ring_crypto_provider();
        }
        let mut builder = if let Some(ca_certificate_pem) = ca_certificate_pem {
            let certificate = parse_ca_certificate(ca_certificate_pem)?;
            let tls = TlsParameters::builder(host.to_owned())
                .add_root_certificate(certificate)
                .build()
                .map_err(|_| MailError::Configuration)?;
            let mode = match security {
                SmtpSecurity::ImplicitTls => Tls::Wrapper(tls),
                SmtpSecurity::StartTls => Tls::Required(tls),
                SmtpSecurity::LocalPlaintext => unreachable!("rejected above"),
            };
            SmtpTransport::builder_dangerous(host).tls(mode)
        } else {
            match security {
                SmtpSecurity::ImplicitTls => SmtpTransport::relay(host),
                SmtpSecurity::StartTls => SmtpTransport::starttls_relay(host),
                SmtpSecurity::LocalPlaintext => Ok(SmtpTransport::builder_dangerous(host)),
            }
            .map_err(|_| MailError::Configuration)?
        }
        .port(port)
        .timeout(Some(SMTP_TIMEOUT));
        if let (Some(username), Some(password)) = (username, password) {
            builder =
                builder.credentials(Credentials::new(username.to_owned(), password.to_owned()));
        }
        let from = parse_mailbox(from)?;
        Ok(Self {
            transport: builder.build(),
            from,
        })
    }

    pub fn send(&self, message: MailMessage<'_>) -> Result<(), MailError> {
        validate_message(&message)?;
        let email = build_message(&self.from, &message)?;
        self.transport
            .send(&email)
            .map(|_| ())
            .map_err(|_| MailError::Delivery)
    }
}

fn ensure_ring_crypto_provider() {
    static INSTALLATION: OnceLock<()> = OnceLock::new();
    INSTALLATION.get_or_init(|| {
        let _ = rustls::crypto::ring::default_provider().install_default();
    });
}

fn build_message(from: &Mailbox, message: &MailMessage<'_>) -> Result<Message, MailError> {
    let to = parse_mailbox(message.to)?;
    let mut builder = Message::builder()
        .from(from.clone())
        .to(to)
        .subject(message.subject);
    if let Some(id) = message.message_id {
        builder = builder.message_id(Some(format!("<{id}>")));
    }
    if !message.attachments.is_empty() {
        let body = if let Some(html) = message.html_body {
            MultiPart::alternative()
                .singlepart(SinglePart::plain(message.text_body.to_owned()))
                .singlepart(SinglePart::html(html.to_owned()))
        } else {
            MultiPart::alternative().singlepart(SinglePart::plain(message.text_body.to_owned()))
        };
        let mut multipart = MultiPart::mixed().multipart(body);
        for attachment in message.attachments {
            let content_type =
                ContentType::parse(attachment.content_type).map_err(|_| MailError::Message)?;
            multipart = multipart.singlepart(
                Attachment::new(attachment.filename.to_owned())
                    .body(attachment.bytes.to_vec(), content_type),
            );
        }
        builder.multipart(multipart).map_err(|_| MailError::Message)
    } else if let Some(html) = message.html_body {
        builder
            .multipart(
                MultiPart::alternative()
                    .singlepart(SinglePart::plain(message.text_body.to_owned()))
                    .singlepart(SinglePart::html(html.to_owned())),
            )
            .map_err(|_| MailError::Message)
    } else {
        builder
            .header(ContentType::TEXT_PLAIN)
            .body(message.text_body.to_owned())
            .map_err(|_| MailError::Message)
    }
}

fn parse_mailbox(address: &str) -> Result<Mailbox, MailError> {
    if address.is_empty() || address.len() > 320 || address.contains(['\r', '\n', '\0']) {
        return Err(MailError::Message);
    }
    address.parse::<Mailbox>().map_err(|_| MailError::Message)
}

/// Parse a configured mailbox into the provider-neutral address/name fields
/// used by JSON mail APIs. The same validation rules as SMTP are applied.
pub fn parse_mailbox_parts(address: &str) -> Result<(String, Option<String>), MailError> {
    let mailbox = parse_mailbox(address)?;
    Ok((mailbox.email.to_string(), mailbox.name))
}

pub fn validate_message(message: &MailMessage<'_>) -> Result<(), MailError> {
    parse_mailbox(message.to)?;
    if message.subject.is_empty()
        || message.subject.len() > 998
        || message.subject.contains(['\r', '\n', '\0'])
        || message.text_body.len() + message.html_body.unwrap_or_default().len()
            > MAX_MAIL_BODY_BYTES
        || message.message_id.is_some_and(|id| {
            id.is_empty()
                || id.len() > 128
                || !id
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"-._@".contains(&byte))
        })
    {
        return Err(MailError::Message);
    }
    let mut attachment_bytes = 0usize;
    for attachment in message.attachments {
        let valid_pdf = attachment.content_type == "application/pdf"
            && attachment.bytes.starts_with(b"%PDF-")
            && attachment.bytes.windows(5).any(|window| window == b"%%EOF");
        let valid_icalendar = attachment.filename.to_ascii_lowercase().ends_with(".ics")
            && std::str::from_utf8(attachment.bytes).is_ok_and(|calendar| {
                valid_icalendar_attachment(attachment.content_type, calendar)
            });
        if attachment.filename.is_empty()
            || attachment.filename.len() > 255
            || attachment.filename.contains(['/', '\\', '\r', '\n', '\0'])
            || attachment.filename == "."
            || attachment.filename == ".."
            || attachment.bytes.is_empty()
            || attachment.bytes.len() > MAX_MAIL_ATTACHMENT_BYTES
            || !(valid_pdf || valid_icalendar)
        {
            return Err(MailError::Message);
        }
        attachment_bytes = attachment_bytes
            .checked_add(attachment.bytes.len())
            .ok_or(MailError::Message)?;
    }
    if attachment_bytes > MAX_MAIL_ATTACHMENT_BYTES {
        return Err(MailError::Message);
    }
    Ok(())
}

fn valid_icalendar_attachment(content_type: &str, calendar: &str) -> bool {
    if !calendar.starts_with("BEGIN:VCALENDAR\r\nVERSION:2.0\r\n")
        || !calendar.ends_with("END:VCALENDAR\r\n")
        || calendar.contains('\0')
    {
        return false;
    }
    let content_type_method = match content_type {
        "text/calendar; charset=utf-8" => None,
        "text/calendar; method=PUBLISH; charset=utf-8" => Some("PUBLISH"),
        "text/calendar; method=REQUEST; charset=utf-8" => Some("REQUEST"),
        "text/calendar; method=CANCEL; charset=utf-8" => Some("CANCEL"),
        _ => return false,
    };
    let mut calendar_method = None;
    for line in calendar.lines() {
        let line = line.trim_end_matches('\r');
        if line
            .get(..7)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("METHOD:"))
        {
            if calendar_method.is_some() {
                return false;
            }
            calendar_method = Some(&line[7..]);
        }
    }
    match (content_type_method, calendar_method) {
        (None, None) => true,
        (Some(expected), Some(actual)) => expected.eq_ignore_ascii_case(actual),
        _ => false,
    }
}

pub fn validate_ca_certificate(pem: &[u8]) -> Result<(), MailError> {
    let certificate = parse_ca_certificate(pem)?;
    TlsParameters::builder("smtp-ca-validation.invalid".to_owned())
        .add_root_certificate(certificate)
        .build()
        .map(|_| ())
        .map_err(|_| MailError::Configuration)
}

fn parse_ca_certificate(pem: &[u8]) -> Result<Certificate, MailError> {
    const BEGIN: &[u8] = b"-----BEGIN CERTIFICATE-----";
    const END: &[u8] = b"-----END CERTIFICATE-----";
    if !pem.windows(BEGIN.len()).any(|window| window == BEGIN)
        || !pem.windows(END.len()).any(|window| window == END)
    {
        return Err(MailError::Configuration);
    }
    Certificate::from_pem(pem).map_err(|_| MailError::Configuration)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_unsafe_or_incomplete_smtp_configuration() {
        for config in [
            SmtpConfig {
                host: "smtp.example.test/path",
                port: 465,
                security: SmtpSecurity::ImplicitTls,
                username: None,
                password: None,
                ca_certificate_pem: None,
                from: "sender@example.test",
            },
            SmtpConfig {
                host: "smtp.example.test",
                port: 0,
                security: SmtpSecurity::ImplicitTls,
                username: None,
                password: None,
                ca_certificate_pem: None,
                from: "sender@example.test",
            },
            SmtpConfig {
                host: "smtp.example.test",
                port: 465,
                security: SmtpSecurity::ImplicitTls,
                username: Some("user"),
                password: None,
                ca_certificate_pem: None,
                from: "sender@example.test",
            },
            SmtpConfig {
                host: "mail.example.test",
                port: 25,
                security: SmtpSecurity::LocalPlaintext,
                username: None,
                password: None,
                ca_certificate_pem: None,
                from: "sender@example.test",
            },
            SmtpConfig {
                host: "localhost",
                port: 25,
                security: SmtpSecurity::LocalPlaintext,
                username: Some("user"),
                password: Some("secret"),
                ca_certificate_pem: None,
                from: "sender@example.test",
            },
            SmtpConfig {
                host: "localhost",
                port: 25,
                security: SmtpSecurity::ImplicitTls,
                username: None,
                password: None,
                ca_certificate_pem: None,
                from: "not-an-address",
            },
        ] {
            assert!(SmtpClient::new(config).is_err());
        }
    }

    #[test]
    fn rejects_invalid_custom_ca_and_plaintext_ca_configuration() {
        let invalid_pem = b"-----BEGIN CERTIFICATE-----\nnot-base64\n-----END CERTIFICATE-----";
        let invalid_der =
            b"-----BEGIN CERTIFICATE-----\nbm90LWEtY2VydA==\n-----END CERTIFICATE-----";
        assert_eq!(
            validate_ca_certificate(invalid_der),
            Err(MailError::Configuration)
        );
        assert!(SmtpClient::new(SmtpConfig {
            host: "smtp.example.test",
            port: 587,
            security: SmtpSecurity::StartTls,
            username: None,
            password: None,
            ca_certificate_pem: Some(invalid_pem),
            from: "sender@example.test",
        })
        .is_err());
        assert!(SmtpClient::new(SmtpConfig {
            host: "localhost",
            port: 25,
            security: SmtpSecurity::LocalPlaintext,
            username: None,
            password: None,
            ca_certificate_pem: Some(invalid_pem),
            from: "sender@example.test",
        })
        .is_err());
    }

    #[test]
    fn rejects_header_injection_and_oversized_body() {
        let bad_header = MailMessage {
            to: "user@example.test",
            subject: "hello\r\nBcc: victim@example.test",
            text_body: "body",
            html_body: None,
            message_id: None,
            attachments: &[],
        };
        assert_eq!(validate_message(&bad_header), Err(MailError::Message));
        let too_large = "x".repeat(MAX_MAIL_BODY_BYTES + 1);
        let bad_body = MailMessage {
            to: "user@example.test",
            subject: "hello",
            text_body: &too_large,
            html_body: None,
            message_id: None,
            attachments: &[],
        };
        assert_eq!(validate_message(&bad_body), Err(MailError::Message));
        let bad_id = MailMessage {
            to: "user@example.test",
            subject: "hello",
            text_body: "body",
            html_body: None,
            message_id: Some("bad\r\nid"),
            attachments: &[],
        };
        assert_eq!(validate_message(&bad_id), Err(MailError::Message));
    }

    #[test]
    fn accepts_local_sink_and_unicode_content() {
        let message = MailMessage {
            to: "Änne <aenne@example.test>",
            subject: "Grüße aus Zelyra",
            text_body: "Hallo, Grüße!",
            html_body: Some("<p>Hallo, Grüße!</p>"),
            message_id: Some("outbox-01@example.test"),
            attachments: &[],
        };
        assert_eq!(validate_message(&message), Ok(()));
        assert_eq!(
            SmtpSecurity::parse("local_plaintext"),
            Ok(SmtpSecurity::LocalPlaintext)
        );
        assert_eq!(
            SmtpSecurity::parse("tls_fallback"),
            Err(MailError::Configuration)
        );
    }

    #[test]
    fn builds_pdf_attachments_as_bounded_mime_parts() {
        let bytes = b"%PDF-1.4\nexample\n%%EOF";
        let attachments = [MailAttachment {
            filename: "invoice-501.pdf",
            content_type: "application/pdf",
            bytes,
        }];
        let message = MailMessage {
            to: "user@example.test",
            subject: "Invoice 501",
            text_body: "The invoice is attached.",
            html_body: Some("<p>The invoice is attached.</p>"),
            message_id: Some("invoice-501@example.test"),
            attachments: &attachments,
        };
        assert_eq!(validate_message(&message), Ok(()));
        let from = parse_mailbox("sender@example.test").unwrap();
        let formatted =
            String::from_utf8(build_message(&from, &message).unwrap().formatted()).unwrap();
        assert!(formatted.contains("multipart/mixed"));
        assert!(formatted.contains("multipart/alternative"));
        assert!(formatted.contains("filename=\"invoice-501.pdf\""));
        assert!(formatted.contains("application/pdf"));
    }

    #[test]
    fn builds_only_well_formed_icalendar_mime_attachments() {
        let calendar = b"BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Zelyra//Native Calendar//EN\r\nBEGIN:VEVENT\r\nUID:meeting@example.test\r\nDTSTAMP:19700101T000000Z\r\nDTSTART:19700101T000001Z\r\nDTEND:19700101T000002Z\r\nSUMMARY:Planning\\, review\r\nDESCRIPTION:Agenda\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
        let attachments = [MailAttachment {
            filename: "meeting.ics",
            content_type: "text/calendar; charset=utf-8",
            bytes: calendar,
        }];
        let message = MailMessage {
            to: "user@example.test",
            subject: "Meeting invitation",
            text_body: "Please see the attached calendar event.",
            html_body: None,
            message_id: Some("meeting@example.test"),
            attachments: &attachments,
        };
        assert_eq!(validate_message(&message), Ok(()));
        let from = parse_mailbox("sender@example.test").unwrap();
        let formatted =
            String::from_utf8(build_message(&from, &message).unwrap().formatted()).unwrap();
        assert!(formatted.contains("filename=\"meeting.ics\""));
        assert!(formatted.contains("text/calendar; charset=utf-8"));

        let invalid = [MailAttachment {
            filename: "meeting.ics",
            content_type: "text/calendar; charset=utf-8",
            bytes: b"not an iCalendar feed",
        }];
        let invalid_message = MailMessage {
            attachments: &invalid,
            ..message
        };
        assert_eq!(validate_message(&invalid_message), Err(MailError::Message));
    }

    #[test]
    fn itip_method_parameter_must_match_calendar_object() {
        for method in ["REQUEST", "CANCEL"] {
            let calendar =
                format!("BEGIN:VCALENDAR\r\nVERSION:2.0\r\nMETHOD:{method}\r\nEND:VCALENDAR\r\n");
            let attachment = [MailAttachment {
                filename: "meeting.ics",
                content_type: match method {
                    "REQUEST" => "text/calendar; method=REQUEST; charset=utf-8",
                    "CANCEL" => "text/calendar; method=CANCEL; charset=utf-8",
                    _ => unreachable!(),
                },
                bytes: calendar.as_bytes(),
            }];
            let message = MailMessage {
                to: "user@example.test",
                subject: "Calendar update",
                text_body: "Please update your calendar.",
                html_body: None,
                message_id: None,
                attachments: &attachment,
            };
            assert_eq!(validate_message(&message), Ok(()));
            let from = parse_mailbox("organizer@example.test").unwrap();
            let formatted =
                String::from_utf8(build_message(&from, &message).unwrap().formatted()).unwrap();
            assert!(formatted.contains(&format!("method={method}")));
        }

        let mismatched_calendar =
            b"BEGIN:VCALENDAR\r\nVERSION:2.0\r\nMETHOD:REQUEST\r\nEND:VCALENDAR\r\n";
        let mismatched = [MailAttachment {
            filename: "meeting.ics",
            content_type: "text/calendar; method=CANCEL; charset=utf-8",
            bytes: mismatched_calendar,
        }];
        let message = MailMessage {
            to: "user@example.test",
            subject: "Calendar update",
            text_body: "Please update your calendar.",
            html_body: None,
            message_id: None,
            attachments: &mismatched,
        };
        assert_eq!(validate_message(&message), Err(MailError::Message));
    }

    #[test]
    fn rejects_unsafe_or_oversized_pdf_attachments() {
        let traversal = [MailAttachment {
            filename: "../invoice.pdf",
            content_type: "application/pdf",
            bytes: b"%PDF",
        }];
        let mut message = MailMessage {
            to: "user@example.test",
            subject: "Invoice",
            text_body: "Attached",
            html_body: None,
            message_id: None,
            attachments: &traversal,
        };
        assert_eq!(validate_message(&message), Err(MailError::Message));

        let non_pdf = [MailAttachment {
            filename: "invoice.pdf",
            content_type: "application/pdf",
            bytes: b"not a PDF",
        }];
        message.attachments = &non_pdf;
        assert_eq!(validate_message(&message), Err(MailError::Message));

        let oversized = vec![0; MAX_MAIL_ATTACHMENT_BYTES + 1];
        let attachment = [MailAttachment {
            filename: "invoice.pdf",
            content_type: "application/pdf",
            bytes: &oversized,
        }];
        message.attachments = &attachment;
        assert_eq!(validate_message(&message), Err(MailError::Message));
    }
}
