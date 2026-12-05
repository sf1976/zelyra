//! Explicit outbound calendar writes for embedding applications. This module
//! does not schedule retries, persist credentials, or change local bookings.

use crate::{HostServices, NetworkPolicy};
use chrono::{SecondsFormat, Utc};
use sha2::{Digest, Sha256};
use zeroize::Zeroize;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CalendarProvider {
    Google,
    Microsoft,
}

/// A checked caller supplies the tenant-owned calendar and its local event ID.
/// Event content is deliberately not printable via Debug.
pub struct CalendarEvent<'a> {
    /// Tenant identity must come from the embedding application's trusted context.
    pub tenant_id: i64,
    pub calendar_id: &'a str,
    pub local_id: &'a str,
    pub summary: &'a str,
    pub description: &'a str,
    pub starts_at_ms: i64,
    pub ends_at_ms: i64,
}

pub enum CalendarWrite<'a> {
    Create,
    Update { remote_id: &'a str, etag: &'a str },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CalendarWriteOutcome {
    Applied {
        remote_id: String,
        etag: Option<String>,
    },
    /// The caller must reconcile provider state before attempting another write.
    Reconcile,
    /// The provider explicitly refused the current version or identifier.
    Conflict,
    /// Authentication, permissions, or input were rejected by the provider.
    Rejected,
}

fn safe_segment(value: &str, max: usize) -> bool {
    !value.is_empty()
        && value.len() <= max
        && value != "."
        && value != ".."
        && !value.chars().any(char::is_control)
}

fn safe_header(value: &str, max: usize) -> bool {
    !value.is_empty() && value.len() <= max && value.bytes().all(|b| (0x21..=0x7e).contains(&b))
}

fn safe_etag(value: &str) -> bool {
    let value = value.strip_prefix("W/").unwrap_or(value);
    value.len() >= 2
        && value.len() <= 1024
        && value.starts_with('"')
        && value.ends_with('"')
        && value[1..value.len() - 1]
            .bytes()
            .all(|byte| (0x21..=0x7e).contains(&byte) && byte != b'"')
}

/// Perform one explicitly authorized write. A returned `Reconcile` includes
/// ambiguous transport failures: it is not proof the provider did nothing.
/// The caller owns tenant authorization, token storage, audit, scheduling, and
/// reconciliation. The local calendar is never mutated by this function.
pub fn write_event(
    provider: CalendarProvider,
    event: &CalendarEvent<'_>,
    operation: CalendarWrite<'_>,
    access_token: &str,
    network_authorized: bool,
    network: &NetworkPolicy,
    host: &dyn HostServices,
) -> Result<CalendarWriteOutcome, &'static str> {
    let (base, required_host) = match provider {
        CalendarProvider::Google => ("https://www.googleapis.com/", "www.googleapis.com"),
        CalendarProvider::Microsoft => ("https://graph.microsoft.com/", "graph.microsoft.com"),
    };
    if !network_authorized
        || !network
            .allowed_hosts
            .iter()
            .any(|entry| entry == required_host)
    {
        return Err("calendar provider is not allowed by network policy");
    }
    if network.timeout_ms == 0
        || network.max_response_bytes == 0
        || network.max_response_bytes > 1_048_576
    {
        return Err("calendar provider network limits are invalid");
    }
    if event.tenant_id <= 0
        || !safe_segment(event.calendar_id, 1024)
        || !safe_segment(event.local_id, 1024)
        || event.summary.is_empty()
        || event.summary.len() > 4096
        || event.description.len() > 16_384
        || !safe_header(access_token, 8192)
        || event.ends_at_ms <= event.starts_at_ms
    {
        return Err("calendar provider input is invalid");
    }
    let start = chrono::DateTime::<Utc>::from_timestamp_millis(event.starts_at_ms)
        .ok_or("calendar provider timestamp is invalid")?;
    let end = chrono::DateTime::<Utc>::from_timestamp_millis(event.ends_at_ms)
        .ok_or("calendar provider timestamp is invalid")?;
    let (minimum, maximum) = zelyra_ast::temporal::timestamp_bounds_millis()
        .ok_or("calendar provider timestamp bounds are unavailable")?;
    if !(minimum..=maximum).contains(&event.starts_at_ms)
        || !(minimum..=maximum).contains(&event.ends_at_ms)
    {
        return Err("calendar provider timestamp is invalid");
    }
    let start = start.to_rfc3339_opts(SecondsFormat::Millis, true);
    let end = end.to_rfc3339_opts(SecondsFormat::Millis, true);
    let mut url = url::Url::parse(base).map_err(|_| "calendar provider URL is invalid")?;
    {
        let mut path = url
            .path_segments_mut()
            .map_err(|_| "calendar provider URL is invalid")?;
        path.clear();
        match provider {
            CalendarProvider::Google => {
                path.extend(["calendar", "v3", "calendars", event.calendar_id, "events"]);
            }
            CalendarProvider::Microsoft => {
                path.extend(["v1.0", "me", "calendars", event.calendar_id, "events"]);
            }
        }
        if let CalendarWrite::Update { remote_id, etag } = &operation {
            if !safe_segment(remote_id, 2048) || !safe_etag(etag) {
                return Err("calendar provider update identity is invalid");
            }
            path.push(remote_id);
        }
    }
    let mut hasher = Sha256::new();
    hasher.update(event.tenant_id.to_be_bytes());
    hasher.update((event.calendar_id.len() as u64).to_be_bytes());
    hasher.update(event.calendar_id.as_bytes());
    hasher.update(event.local_id.as_bytes());
    let digest = format!("{:x}", hasher.finalize());
    let mut body = match provider {
        CalendarProvider::Google => serde_json::json!({
            "summary": event.summary, "description": event.description,
            "start": {"dateTime": start}, "end": {"dateTime": end}
        }),
        CalendarProvider::Microsoft => serde_json::json!({
            "subject": event.summary, "body": {"contentType": "text", "content": event.description},
            "start": {"dateTime": start.trim_end_matches('Z'), "timeZone": "UTC"},
            "end": {"dateTime": end.trim_end_matches('Z'), "timeZone": "UTC"}
        }),
    };
    let expected_id = match &operation {
        CalendarWrite::Create if provider == CalendarProvider::Google => Some(digest.as_str()),
        CalendarWrite::Update { remote_id, .. } => Some(*remote_id),
        _ => None,
    };
    let method = match operation {
        CalendarWrite::Create => {
            match provider {
                CalendarProvider::Google => body["id"] = digest.clone().into(),
                CalendarProvider::Microsoft => {
                    body["transactionId"] = format!(
                        "{}-{}-{}-{}-{}",
                        &digest[0..8],
                        &digest[8..12],
                        &digest[12..16],
                        &digest[16..20],
                        &digest[20..32]
                    )
                    .into()
                }
            }
            "POST"
        }
        CalendarWrite::Update { .. } => "PATCH",
    };
    let mut headers = vec![
        ("authorization".to_owned(), format!("Bearer {access_token}")),
        ("content-type".to_owned(), "application/json".to_owned()),
    ];
    if provider == CalendarProvider::Microsoft {
        headers.push(("prefer".into(), "IdType=\"ImmutableId\"".into()));
    }
    if let CalendarWrite::Update { etag, .. } = operation {
        headers.push(("if-match".into(), etag.to_owned()));
    }
    let mut encoded =
        serde_json::to_vec(&body).map_err(|_| "calendar provider request could not be encoded")?;
    let response = host.http_request_public(
        method,
        url.as_str(),
        &headers,
        Some(&encoded),
        network.timeout_ms,
        network.max_response_bytes,
    );
    for (_, value) in &mut headers {
        value.zeroize();
    }
    encoded.zeroize();
    let Ok(response) = response else {
        return Ok(CalendarWriteOutcome::Reconcile);
    };
    if response.body.len() > network.max_response_bytes {
        return Ok(CalendarWriteOutcome::Reconcile);
    }
    if matches!(response.status, 409 | 412) {
        return Ok(CalendarWriteOutcome::Conflict);
    }
    if response.status < 200
        || (300..400).contains(&response.status)
        || matches!(response.status, 408 | 429)
        || response.status >= 500
    {
        return Ok(CalendarWriteOutcome::Reconcile);
    }
    if !(200..300).contains(&response.status) {
        return Ok(CalendarWriteOutcome::Rejected);
    }
    let Ok(value) = serde_json::from_slice::<serde_json::Value>(&response.body) else {
        return Ok(CalendarWriteOutcome::Reconcile);
    };
    let Some(remote_id) = value
        .get("id")
        .and_then(|id| id.as_str())
        .filter(|id| safe_segment(id, 2048))
    else {
        return Ok(CalendarWriteOutcome::Reconcile);
    };
    if expected_id.is_some_and(|expected| expected != remote_id) {
        return Ok(CalendarWriteOutcome::Reconcile);
    }
    let etag = value
        .get(match provider {
            CalendarProvider::Google => "etag",
            CalendarProvider::Microsoft => "@odata.etag",
        })
        .and_then(|value| value.as_str())
        .filter(|value| safe_etag(value))
        .map(str::to_owned);
    Ok(CalendarWriteOutcome::Applied {
        remote_id: remote_id.to_owned(),
        etag,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::HostHttpResponse;
    use std::sync::Mutex;

    type CapturedRequest = (String, String, Vec<(String, String)>, Vec<u8>);

    #[derive(Default)]
    struct MockHost {
        requests: Mutex<Vec<CapturedRequest>>,
        response: Mutex<Option<Result<HostHttpResponse, String>>>,
    }

    impl HostServices for MockHost {
        fn unix_time_millis(&self) -> Result<i64, String> {
            Ok(0)
        }
        fn environment_variable(&self, _: &str) -> Result<Option<String>, String> {
            Ok(None)
        }
        fn fill_random(&self, _: &mut [u8]) -> Result<(), String> {
            Err("unavailable".into())
        }
        fn http_request_public(
            &self,
            method: &str,
            url: &str,
            headers: &[(String, String)],
            body: Option<&[u8]>,
            _: u64,
            _: usize,
        ) -> Result<HostHttpResponse, String> {
            self.requests.lock().unwrap().push((
                method.into(),
                url.into(),
                headers.to_vec(),
                body.unwrap_or_default().to_vec(),
            ));
            self.response
                .lock()
                .unwrap()
                .take()
                .unwrap_or_else(|| Err("offline".into()))
        }
    }

    fn event() -> CalendarEvent<'static> {
        CalendarEvent {
            tenant_id: 7,
            calendar_id: "team/a@example.test",
            local_id: "tenant-7-event-22",
            summary: "Meeting",
            description: "Details",
            starts_at_ms: 1_704_067_200_000,
            ends_at_ms: 1_704_070_800_000,
        }
    }
    fn network(host: &str) -> NetworkPolicy {
        NetworkPolicy {
            allowed_hosts: vec![host.into()],
            timeout_ms: 10_000,
            max_response_bytes: 4096,
        }
    }
    fn response(status: u16, body: &str) -> Option<Result<HostHttpResponse, String>> {
        Some(Ok(HostHttpResponse {
            status,
            headers: vec![],
            body: body.as_bytes().to_vec(),
        }))
    }

    #[test]
    fn google_create_uses_fixed_host_encoded_calendar_and_stable_identifier() {
        let host = MockHost::default();
        let mut digest = Sha256::new();
        digest.update(7_i64.to_be_bytes());
        digest.update((event().calendar_id.len() as u64).to_be_bytes());
        digest.update(event().calendar_id.as_bytes());
        digest.update(event().local_id.as_bytes());
        let expected = format!("{:x}", digest.finalize());
        *host.response.lock().unwrap() = response(
            200,
            &serde_json::json!({"id":expected,"etag":"\"version\""}).to_string(),
        );
        let result = write_event(
            CalendarProvider::Google,
            &event(),
            CalendarWrite::Create,
            "secret",
            true,
            &network("www.googleapis.com"),
            &host,
        )
        .unwrap();
        assert_eq!(
            result,
            CalendarWriteOutcome::Applied {
                remote_id: expected.clone(),
                etag: Some("\"version\"".into())
            }
        );
        let captured = host.requests.lock().unwrap();
        let (method, url, headers, body) = &captured[0];
        assert_eq!(method, "POST");
        assert_eq!(
            url,
            "https://www.googleapis.com/calendar/v3/calendars/team%2Fa@example.test/events"
        );
        assert!(headers
            .iter()
            .any(|(k, v)| k == "authorization" && v == "Bearer secret"));
        let body: serde_json::Value = serde_json::from_slice(body).unwrap();
        assert_eq!(body["id"], expected);
        assert_eq!(body["start"]["dateTime"], "2024-01-01T00:00:00.000Z");
    }

    #[test]
    fn microsoft_create_and_conditional_update_use_stable_versioned_requests() {
        let host = MockHost::default();
        *host.response.lock().unwrap() =
            response(201, r#"{"id":"graph-event","@odata.etag":"W/\"v1\""}"#);
        let policy = network("graph.microsoft.com");
        assert_eq!(
            write_event(
                CalendarProvider::Microsoft,
                &event(),
                CalendarWrite::Create,
                "secret",
                true,
                &policy,
                &host
            )
            .unwrap(),
            CalendarWriteOutcome::Applied {
                remote_id: "graph-event".into(),
                etag: Some("W/\"v1\"".into()),
            }
        );
        *host.response.lock().unwrap() =
            response(200, r#"{"id":"graph-event","@odata.etag":"W/\"v2\""}"#);
        assert_eq!(
            write_event(
                CalendarProvider::Microsoft,
                &event(),
                CalendarWrite::Update {
                    remote_id: "graph-event",
                    etag: "W/\"v1\""
                },
                "secret",
                true,
                &policy,
                &host
            )
            .unwrap(),
            CalendarWriteOutcome::Applied {
                remote_id: "graph-event".into(),
                etag: Some("W/\"v2\"".into()),
            }
        );
        *host.response.lock().unwrap() = response(412, "ignored");
        assert_eq!(
            write_event(
                CalendarProvider::Microsoft,
                &event(),
                CalendarWrite::Update {
                    remote_id: "graph-event",
                    etag: "W/\"v2\""
                },
                "secret",
                true,
                &policy,
                &host
            )
            .unwrap(),
            CalendarWriteOutcome::Conflict
        );
        let requests = host.requests.lock().unwrap();
        let body: serde_json::Value = serde_json::from_slice(&requests[0].3).unwrap();
        assert_eq!(body["transactionId"].as_str().unwrap().len(), 36);
        assert_eq!(body["start"]["timeZone"], "UTC");
        assert_eq!(requests[1].0, "PATCH");
        assert!(requests[1].1.ends_with("/events/graph-event"));
        assert!(requests[1]
            .2
            .iter()
            .any(|(key, value)| key == "if-match" && value == "W/\"v1\""));
        assert!(requests[1]
            .2
            .iter()
            .any(|(key, value)| key == "prefer" && value == "IdType=\"ImmutableId\""));
        assert_eq!(requests[2].0, "PATCH");
        assert_eq!(requests.len(), 3);
    }

    #[test]
    fn create_identifiers_are_scoped_by_tenant_and_calendar() {
        let host = MockHost::default();
        let policy = network("graph.microsoft.com");
        for (tenant, calendar) in [(7, "one"), (7, "one"), (8, "one"), (7, "two")] {
            let mut item = event();
            item.tenant_id = tenant;
            item.calendar_id = calendar;
            *host.response.lock().unwrap() = response(201, r#"{"id":"graph-event"}"#);
            assert!(matches!(
                write_event(
                    CalendarProvider::Microsoft,
                    &item,
                    CalendarWrite::Create,
                    "secret",
                    true,
                    &policy,
                    &host
                ),
                Ok(CalendarWriteOutcome::Applied { .. })
            ));
        }
        let requests = host.requests.lock().unwrap();
        let ids = requests
            .iter()
            .map(|request| {
                let body: serde_json::Value = serde_json::from_slice(&request.3).unwrap();
                body["transactionId"].as_str().unwrap().to_owned()
            })
            .collect::<Vec<_>>();
        assert_eq!(ids[0], ids[1]);
        assert_ne!(ids[0], ids[2]);
        assert_ne!(ids[0], ids[3]);
    }

    #[test]
    fn google_update_requires_version_and_reports_conflict() {
        let host = MockHost::default();
        *host.response.lock().unwrap() = response(412, "ignored");
        assert_eq!(
            write_event(
                CalendarProvider::Google,
                &event(),
                CalendarWrite::Update {
                    remote_id: "a/b",
                    etag: "\"v1\""
                },
                "secret",
                true,
                &network("www.googleapis.com"),
                &host
            )
            .unwrap(),
            CalendarWriteOutcome::Conflict
        );
        let requests = host.requests.lock().unwrap();
        assert_eq!(requests[0].0, "PATCH");
        assert!(requests[0].1.ends_with("/events/a%2Fb"));
        assert!(requests[0]
            .2
            .iter()
            .any(|(k, v)| k == "if-match" && v == "\"v1\""));
    }

    #[test]
    fn rejects_missing_permission_unsafe_inputs_and_treats_uncertainty_as_reconciliation() {
        let host = MockHost::default();
        let policy = network("www.googleapis.com");
        assert!(write_event(
            CalendarProvider::Google,
            &event(),
            CalendarWrite::Create,
            "secret",
            false,
            &policy,
            &host
        )
        .is_err());
        assert!(write_event(
            CalendarProvider::Google,
            &event(),
            CalendarWrite::Create,
            "secret",
            true,
            &network("graph.microsoft.com"),
            &host
        )
        .is_err());
        assert!(write_event(
            CalendarProvider::Google,
            &event(),
            CalendarWrite::Create,
            "bad\r\nheader",
            true,
            &policy,
            &host
        )
        .is_err());
        assert!(write_event(
            CalendarProvider::Google,
            &event(),
            CalendarWrite::Update {
                remote_id: "..",
                etag: "x"
            },
            "secret",
            true,
            &policy,
            &host
        )
        .is_err());
        assert!(write_event(
            CalendarProvider::Google,
            &event(),
            CalendarWrite::Update {
                remote_id: "ok",
                etag: "*"
            },
            "secret",
            true,
            &policy,
            &host
        )
        .is_err());
        let mut wrong_tenant = event();
        wrong_tenant.tenant_id = 0;
        assert!(write_event(
            CalendarProvider::Google,
            &wrong_tenant,
            CalendarWrite::Create,
            "secret",
            true,
            &policy,
            &host
        )
        .is_err());
        assert!(host.requests.lock().unwrap().is_empty());
        *host.response.lock().unwrap() = Some(Err("sensitive transport error".into()));
        assert_eq!(
            write_event(
                CalendarProvider::Google,
                &event(),
                CalendarWrite::Create,
                "secret",
                true,
                &policy,
                &host
            )
            .unwrap(),
            CalendarWriteOutcome::Reconcile
        );
        *host.response.lock().unwrap() = response(200, r#"{"id":"unexpected","etag":"\"v1\""}"#);
        assert_eq!(
            write_event(
                CalendarProvider::Google,
                &event(),
                CalendarWrite::Create,
                "secret",
                true,
                &policy,
                &host
            )
            .unwrap(),
            CalendarWriteOutcome::Reconcile
        );
        *host.response.lock().unwrap() = response(503, "private provider details");
        assert_eq!(
            write_event(
                CalendarProvider::Google,
                &event(),
                CalendarWrite::Create,
                "secret",
                true,
                &policy,
                &host
            )
            .unwrap(),
            CalendarWriteOutcome::Reconcile
        );
        *host.response.lock().unwrap() = response(200, "not-json");
        assert_eq!(
            write_event(
                CalendarProvider::Google,
                &event(),
                CalendarWrite::Create,
                "secret",
                true,
                &policy,
                &host
            )
            .unwrap(),
            CalendarWriteOutcome::Reconcile
        );
    }
}
