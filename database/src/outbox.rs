//! Transactional MariaDB event outbox primitives.
//!
//! The schema setup is an explicit operator action. Event insertion accepts a
//! [`MariaDbTransaction`] so callers can commit it atomically with business
//! data. An explicitly invoked one-event dispatcher can deliver to application
//! handlers. It does not start background workers or guarantee exactly-once
//! delivery; handlers must be idempotent.

use crate::{execute_mariadb_query, DatabaseError, MariaDbTransaction, Query, QueryValue};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};

mod postgres;

/// Maximum encoded JSON payload accepted by the current outbox slice.
/// The larger bound accommodates base64 encoded PDF attachments while keeping
/// transactional mail events explicitly bounded.
pub const MAX_EVENT_PAYLOAD_BYTES: usize = 3 * 1024 * 1024;
/// Hard stop for delivery attempts in the current local outbox slice.
pub const MAX_DELIVERY_ATTEMPTS: u8 = 8;
/// Maximum number of metadata rows returned by one inspection query.
pub const MAX_OUTBOX_INSPECTION_LIMIT: usize = 200;
/// Offset cap prevents a local inspection request from scanning unbounded pages.
pub const MAX_OUTBOX_INSPECTION_OFFSET: usize = 1_000_000;
/// Stable event type used for native declared schedule occurrences.
pub const SCHEDULE_JOB_EVENT_TYPE: &str = "zelyra.schedule.command";
const MIN_LEASE_SECONDS: u64 = 5;
const MAX_LEASE_SECONDS: u64 = 3_600;
const RETRY_BASE_SECONDS: u64 = 5;
const RETRY_MAX_SECONDS: u64 = 3_600;

/// A validated, stable event envelope ready for transactional insertion.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutboxEvent {
    pub id: String,
    pub event_type: String,
    pub payload_json: String,
}

/// Event data claimed by one worker until its lease expires.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClaimedOutboxEvent {
    pub event: OutboxEvent,
    pub attempts: u8,
    pub lease_token: String,
}

/// Safe operator-visible metadata for one event. Payloads are intentionally
/// omitted because they may contain application data or secrets.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutboxEventSummary {
    pub id: String,
    pub event_type: String,
    pub attempts: u8,
    pub status: String,
    pub created_at: String,
    pub available_at: String,
    pub lease_until: Option<String>,
    pub last_error: Option<String>,
    pub delivered_at: Option<String>,
    pub exhausted_at: Option<String>,
    pub cancelled_at: Option<String>,
    /// Safe schedule metadata; absent for non-schedule events.
    pub schedule_name: Option<String>,
    /// UTC due-minute timestamp; absent for non-schedule events.
    pub scheduled_at: Option<String>,
    pub recipient: Option<String>,
    pub attachment_name: Option<String>,
    /// Latest signature-verified provider result, absent before a callback.
    pub provider_status: Option<String>,
    /// Provider event time in UTC, absent before a callback.
    pub provider_status_at: Option<String>,
}

/// A signature-verified Mandrill delivery result correlated to its queued
/// tenant account and recipient. The fingerprint is a SHA-256 digest of the
/// normalized provider event identity and contains no recipient data.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MandrillDeliveryEvent {
    pub event_id: String,
    pub tenant_id: i64,
    pub account_id: String,
    pub recipient: String,
    pub status: String,
    pub occurred_at_unix_seconds: i64,
    pub fingerprint: String,
}

/// One bounded page of metadata; payload bodies and attachment bytes are excluded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OutboxInspectionPage {
    pub total: u64,
    pub offset: usize,
    pub events: Vec<OutboxEventSummary>,
}

/// An application handler error with no caller-provided text. The outbox
/// stores only a fixed redacted failure code.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OutboxHandlerFailure;

/// Context supplied to a handler so it can renew its current live lease.
pub struct OutboxHandlerContext<'a> {
    database_url: &'a str,
    event_id: &'a str,
    lease_token: &'a str,
    lease_seconds: u64,
    cancelled: &'a AtomicBool,
}

impl OutboxHandlerContext<'_> {
    /// Extend this handler's live lease by the worker's configured duration.
    /// A false result means the lease expired or ownership was lost.
    pub fn renew_lease(&self) -> Result<bool, DatabaseError> {
        renew_mariadb_event_lease(
            self.database_url,
            self.event_id,
            self.lease_token,
            self.lease_seconds,
        )
    }

    /// Mark the claimed event as intentionally cancelled after the handler
    /// determines that its work is stale.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
    }
}

type OutboxHandler = dyn for<'a> Fn(&OutboxEvent, &OutboxHandlerContext<'a>) -> Result<(), OutboxHandlerFailure>
    + Send
    + Sync;

/// Application handlers keyed by stable event type.
#[derive(Default)]
pub struct OutboxHandlerRegistry {
    handlers: HashMap<String, Box<OutboxHandler>>,
}

impl OutboxHandlerRegistry {
    /// Register one handler for a lowercase dot-separated event type.
    /// Duplicate registrations are rejected instead of silently replacing a
    /// handler.
    pub fn register<F>(
        &mut self,
        event_type: impl Into<String>,
        handler: F,
    ) -> Result<(), DatabaseError>
    where
        F: for<'a> Fn(&OutboxEvent, &OutboxHandlerContext<'a>) -> Result<(), OutboxHandlerFailure>
            + Send
            + Sync
            + 'static,
    {
        let event_type = event_type.into();
        validate_event_type(&event_type)?;
        if self.handlers.contains_key(&event_type) {
            return Err(DatabaseError {
                message: "an outbox handler is already registered for this event type".into(),
            });
        }
        self.handlers.insert(event_type, Box::new(handler));
        Ok(())
    }
}

/// Result of explicitly processing at most one event from the MariaDB outbox.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OutboxWorkerResult {
    Idle,
    Delivered { event_id: String, attempts: u8 },
    RetryScheduled { event_id: String, attempts: u8 },
    Exhausted { event_id: String, attempts: u8 },
    Cancelled { event_id: String, attempts: u8 },
    LeaseLost { event_id: String, attempts: u8 },
}

/// Backend-neutral explicit outbox setup. The database URL selects MariaDB or
/// PostgreSQL; no table is created until this function is called.
pub fn ensure_outbox(database_url: &str) -> Result<(), DatabaseError> {
    ensure_mariadb_outbox(database_url)
}

/// Idempotently enqueue a validated event using the backend selected by the
/// database URL.
pub fn enqueue_event_once(database_url: &str, event: &OutboxEvent) -> Result<(), DatabaseError> {
    enqueue_mariadb_event_once(database_url, event)
}

/// Claim and dispatch at most one due event using the configured backend.
pub fn run_outbox_once(
    database_url: &str,
    handlers: &OutboxHandlerRegistry,
    lease_token: &str,
    lease_seconds: u64,
) -> Result<OutboxWorkerResult, DatabaseError> {
    run_mariadb_outbox_once(database_url, handlers, lease_token, lease_seconds)
}

/// Claim one event of the registered types for one project with the configured
/// backend.
pub fn run_outbox_once_for_project(
    database_url: &str,
    handlers: &OutboxHandlerRegistry,
    lease_token: &str,
    lease_seconds: u64,
    project_id: &str,
) -> Result<OutboxWorkerResult, DatabaseError> {
    run_mariadb_outbox_once_for_project(
        database_url,
        handlers,
        lease_token,
        lease_seconds,
        project_id,
    )
}

/// Read bounded metadata for the configured backend without returning payloads.
pub fn inspect_outbox(
    database_url: &str,
    limit: usize,
) -> Result<Vec<OutboxEventSummary>, DatabaseError> {
    inspect_mariadb_outbox(database_url, limit)
}

/// Read a bounded metadata page for the configured backend.
pub fn inspect_outbox_page(
    database_url: &str,
    limit: usize,
    offset: usize,
) -> Result<OutboxInspectionPage, DatabaseError> {
    inspect_mariadb_outbox_page(database_url, limit, offset)
}

/// Read a bounded page of mail-delivery metadata for one verified tenant.
/// Event payloads are never returned; callers must pass the tenant ID from
/// authenticated server context rather than request data.
pub fn inspect_mail_tenant_page(
    database_url: &str,
    tenant_id: i64,
    limit: usize,
    offset: usize,
) -> Result<OutboxInspectionPage, DatabaseError> {
    if tenant_id <= 0 {
        return Err(DatabaseError {
            message: "mail outbox tenant ID must be a positive integer".into(),
        });
    }
    inspect_mariadb_outbox_page_filtered(
        database_url,
        limit,
        offset,
        Some("zelyra.mail.send"),
        None,
        Some(tenant_id),
    )
}

/// Store a bounded batch of authenticated Mandrill delivery results. Unknown,
/// expired, cross-tenant, cross-account, or recipient-mismatched event IDs are
/// ignored. Fingerprints make provider retries idempotent.
pub fn record_mandrill_delivery_events(
    database_url: &str,
    events: &[MandrillDeliveryEvent],
) -> Result<usize, DatabaseError> {
    if events.len() > 1_000 {
        return Err(DatabaseError {
            message: "Mandrill webhook event batch exceeds 1000 events".into(),
        });
    }
    for event in events {
        validate_event_id(&event.event_id)?;
        if event.tenant_id <= 0
            || event.account_id.is_empty()
            || event.account_id.len() > 64
            || !event.account_id.as_bytes()[0].is_ascii_alphanumeric()
            || !event
                .account_id
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
            || event.recipient.is_empty()
            || event.recipient.len() > 254
            || !matches!(
                event.status.as_str(),
                "delivered" | "bounced" | "rejected" | "spam"
            )
            || event.occurred_at_unix_seconds < 0
            || event.occurred_at_unix_seconds > 253_402_300_799
            || event.fingerprint.len() != 64
            || !event
                .fingerprint
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        {
            return Err(DatabaseError {
                message: "Mandrill webhook event is invalid".into(),
            });
        }
    }
    if crate::is_postgres_url(database_url) {
        return postgres::record_mandrill_delivery_events(database_url, events);
    }
    crate::with_mariadb_transaction(database_url, |transaction| {
        let mut matched = 0;
        for event in events {
            let result = transaction.execute(&Query {
                sql: "SELECT `event_type`, \
                    COALESCE(JSON_UNQUOTE(JSON_EXTRACT(`payload`, '$.tenant_id')), ''), \
                    COALESCE(JSON_UNQUOTE(JSON_EXTRACT(`payload`, '$.account_id')), 'default'), \
                    COALESCE(JSON_UNQUOTE(JSON_EXTRACT(`payload`, '$.to')), '') \
                    FROM `_zelyra_outbox` WHERE `event_id` = :event_id FOR UPDATE"
                    .into(),
                params: vec![(
                    "event_id".into(),
                    QueryValue::String(event.event_id.clone()),
                )],
            })?;
            let Some(row) = result.rows.first() else {
                continue;
            };
            if row.len() != 4
                || row[0] != "zelyra.mail.send"
                || row[1] != event.tenant_id.to_string()
                || row[2] != event.account_id
                || !row[3].eq_ignore_ascii_case(&event.recipient)
            {
                continue;
            }
            transaction.execute(&Query {
                sql: "INSERT IGNORE INTO `_zelyra_mail_delivery_events` \
                    (`fingerprint`, `outbox_event_id`, `event_status`, `event_at`) \
                    VALUES (:fingerprint, :event_id, :status, :event_at)"
                    .into(),
                params: mandrill_delivery_event_params(event),
            })?;
            matched += 1;
        }
        Ok(matched)
    })
}

/// Count signature-verified provider event rows received before a UTC cutoff.
pub fn count_mandrill_delivery_events_before(
    database_url: &str,
    before_unix_millis: i64,
) -> Result<u64, DatabaseError> {
    validate_delivery_event_cutoff(before_unix_millis)?;
    let postgres = crate::is_postgres_url(database_url);
    crate::with_decision_transaction(database_url, |transaction| {
        let result = transaction.execute(&Query {
            sql: if postgres {
                "SELECT COUNT(*)::text FROM _zelyra_mail_delivery_events WHERE received_at < :before".into()
            } else {
                "SELECT COUNT(*) FROM `_zelyra_mail_delivery_events` WHERE `received_at` < :before".into()
            },
            params: vec![("before".into(), QueryValue::Timestamp(before_unix_millis))],
        })?;
        result
            .rows
            .first()
            .and_then(|row| row.first())
            .and_then(|value| value.parse::<u64>().ok())
            .ok_or_else(|| DatabaseError {
                message: "database returned an invalid provider event count".into(),
            })
    })
}

/// Delete signature-verified provider event rows received before a UTC cutoff.
/// The caller must obtain an explicit operator confirmation before invoking it.
pub fn prune_mandrill_delivery_events_before(
    database_url: &str,
    before_unix_millis: i64,
    audit_table: &str,
) -> Result<u64, DatabaseError> {
    validate_delivery_event_cutoff(before_unix_millis)?;
    let postgres = crate::is_postgres_url(database_url);
    let quoted_audit_table = quote_retention_audit_table(audit_table, postgres)?;
    crate::with_decision_transaction(database_url, |transaction| {
        let deleted = transaction.execute_write_affected_rows(&Query {
            sql: if postgres {
                "DELETE FROM _zelyra_mail_delivery_events WHERE received_at < :before".into()
            } else {
                "DELETE FROM `_zelyra_mail_delivery_events` WHERE `received_at` < :before".into()
            },
            params: vec![("before".into(), QueryValue::Timestamp(before_unix_millis))],
        })?;
        let details =
            format!("source=cli;before_unix_ms={before_unix_millis};deleted_count={deleted}");
        transaction.execute(&Query {
            sql: format!(
                "INSERT INTO {quoted_audit_table} \
                 (actor_user_id, event, target_user_id, details) \
                 VALUES (NULL, :event, NULL, :details)"
            ),
            params: vec![
                (
                    "event".into(),
                    QueryValue::String("mail.delivery.provider_events.pruned".into()),
                ),
                ("details".into(), QueryValue::String(details)),
            ],
        })?;
        Ok(deleted)
    })
}

/// Selective retention cutoffs (Unix epoch milliseconds in UTC) for terminal
/// mail outbox rows and verified provider delivery callback records.
/// Pending, leased, or scheduled non-mail rows are never deleted.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MailRetentionPolicy {
    pub delivered_before_ms: Option<i64>,
    pub failed_before_ms: Option<i64>,
    pub provider_events_before_ms: Option<i64>,
}

/// Counts of terminal mail records eligible for or removed by retention pruning.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MailRetentionCounts {
    pub delivered_mail: u64,
    pub failed_mail: u64,
    pub provider_events: u64,
}

fn validate_mail_retention_policy(policy: &MailRetentionPolicy) -> Result<(), DatabaseError> {
    if policy.delivered_before_ms.is_none()
        && policy.failed_before_ms.is_none()
        && policy.provider_events_before_ms.is_none()
    {
        return Err(DatabaseError {
            message: "mail retention requires at least one UTC cutoff".into(),
        });
    }
    if let Some(cutoff) = policy.delivered_before_ms {
        validate_delivery_event_cutoff(cutoff)?;
    }
    if let Some(cutoff) = policy.failed_before_ms {
        validate_delivery_event_cutoff(cutoff)?;
    }
    if let Some(cutoff) = policy.provider_events_before_ms {
        validate_delivery_event_cutoff(cutoff)?;
    }
    Ok(())
}

fn count_query_u64(
    transaction: &mut crate::DecisionTransaction,
    sql: String,
    params: Vec<(String, QueryValue)>,
) -> Result<u64, DatabaseError> {
    let result = transaction.execute(&Query { sql, params })?;
    result
        .rows
        .first()
        .and_then(|row| row.first())
        .and_then(|value| value.parse::<u64>().ok())
        .ok_or_else(|| DatabaseError {
            message: "database returned an invalid mail retention count".into(),
        })
}

/// Preview counts of terminal mail outbox rows and provider callback rows
/// matching `policy` cutoffs without modifying any table.
pub fn count_mail_retention(
    database_url: &str,
    policy: &MailRetentionPolicy,
) -> Result<MailRetentionCounts, DatabaseError> {
    validate_mail_retention_policy(policy)?;
    let postgres = crate::is_postgres_url(database_url);
    crate::with_decision_transaction(database_url, |transaction| {
        let mut counts = MailRetentionCounts::default();
        if let Some(cutoff) = policy.delivered_before_ms {
            let sql = if postgres {
                "SELECT COUNT(*)::text FROM _zelyra_outbox \
                 WHERE event_type = 'zelyra.mail.send' \
                   AND delivered_at IS NOT NULL AND delivered_at < :cutoff"
                    .into()
            } else {
                "SELECT COUNT(*) FROM `_zelyra_outbox` \
                 WHERE `event_type` = 'zelyra.mail.send' \
                   AND `delivered_at` IS NOT NULL AND `delivered_at` < :cutoff"
                    .into()
            };
            counts.delivered_mail = count_query_u64(
                transaction,
                sql,
                vec![("cutoff".into(), QueryValue::Timestamp(cutoff))],
            )?;
        }
        if let Some(cutoff) = policy.failed_before_ms {
            let sql = if postgres {
                "SELECT COUNT(*)::text FROM _zelyra_outbox \
                 WHERE event_type = 'zelyra.mail.send' \
                   AND delivered_at IS NULL AND lease_token IS NULL \
                   AND ((exhausted_at IS NOT NULL AND exhausted_at < :cutoff_exh) \
                        OR (cancelled_at IS NOT NULL AND cancelled_at < :cutoff_can))"
                    .into()
            } else {
                "SELECT COUNT(*) FROM `_zelyra_outbox` \
                 WHERE `event_type` = 'zelyra.mail.send' \
                   AND `delivered_at` IS NULL AND `lease_token` IS NULL \
                   AND ((`exhausted_at` IS NOT NULL AND `exhausted_at` < :cutoff_exh) \
                        OR (`cancelled_at` IS NOT NULL AND `cancelled_at` < :cutoff_can))"
                    .into()
            };
            counts.failed_mail = count_query_u64(
                transaction,
                sql,
                vec![
                    ("cutoff_exh".into(), QueryValue::Timestamp(cutoff)),
                    ("cutoff_can".into(), QueryValue::Timestamp(cutoff)),
                ],
            )?;
        }
        if let Some(cutoff) = policy.provider_events_before_ms {
            let sql = if postgres {
                "SELECT COUNT(*)::text FROM _zelyra_mail_delivery_events WHERE received_at < :cutoff"
                    .into()
            } else {
                "SELECT COUNT(*) FROM `_zelyra_mail_delivery_events` WHERE `received_at` < :cutoff"
                    .into()
            };
            counts.provider_events = count_query_u64(
                transaction,
                sql,
                vec![("cutoff".into(), QueryValue::Timestamp(cutoff))],
            )?;
        }
        Ok(counts)
    })
}

/// Atomically delete eligible terminal mail outbox rows (`delivered`, `exhausted`,
/// or `cancelled`) and provider callback rows matching `policy` cutoffs, and record
/// a single audit row in `audit_table`.
pub fn prune_mail_retention(
    database_url: &str,
    policy: &MailRetentionPolicy,
    audit_table: &str,
) -> Result<MailRetentionCounts, DatabaseError> {
    validate_mail_retention_policy(policy)?;
    let postgres = crate::is_postgres_url(database_url);
    let quoted_audit_table = quote_retention_audit_table(audit_table, postgres)?;
    crate::with_decision_transaction(database_url, |transaction| {
        let mut counts = MailRetentionCounts::default();
        if let Some(cutoff) = policy.delivered_before_ms {
            let sql = if postgres {
                "DELETE FROM _zelyra_outbox \
                 WHERE event_type = 'zelyra.mail.send' \
                   AND delivered_at IS NOT NULL AND delivered_at < :cutoff"
                    .into()
            } else {
                "DELETE FROM `_zelyra_outbox` \
                 WHERE `event_type` = 'zelyra.mail.send' \
                   AND `delivered_at` IS NOT NULL AND `delivered_at` < :cutoff"
                    .into()
            };
            counts.delivered_mail = transaction.execute_write_affected_rows(&Query {
                sql,
                params: vec![("cutoff".into(), QueryValue::Timestamp(cutoff))],
            })?;
        }
        if let Some(cutoff) = policy.failed_before_ms {
            let sql = if postgres {
                "DELETE FROM _zelyra_outbox \
                 WHERE event_type = 'zelyra.mail.send' \
                   AND delivered_at IS NULL AND lease_token IS NULL \
                   AND ((exhausted_at IS NOT NULL AND exhausted_at < :cutoff_exh) \
                        OR (cancelled_at IS NOT NULL AND cancelled_at < :cutoff_can))"
                    .into()
            } else {
                "DELETE FROM `_zelyra_outbox` \
                 WHERE `event_type` = 'zelyra.mail.send' \
                   AND `delivered_at` IS NULL AND `lease_token` IS NULL \
                   AND ((`exhausted_at` IS NOT NULL AND `exhausted_at` < :cutoff_exh) \
                        OR (`cancelled_at` IS NOT NULL AND `cancelled_at` < :cutoff_can))"
                    .into()
            };
            counts.failed_mail = transaction.execute_write_affected_rows(&Query {
                sql,
                params: vec![
                    ("cutoff_exh".into(), QueryValue::Timestamp(cutoff)),
                    ("cutoff_can".into(), QueryValue::Timestamp(cutoff)),
                ],
            })?;
        }
        if let Some(cutoff) = policy.provider_events_before_ms {
            let sql = if postgres {
                "DELETE FROM _zelyra_mail_delivery_events WHERE received_at < :cutoff".into()
            } else {
                "DELETE FROM `_zelyra_mail_delivery_events` WHERE `received_at` < :cutoff".into()
            };
            counts.provider_events = transaction.execute_write_affected_rows(&Query {
                sql,
                params: vec![("cutoff".into(), QueryValue::Timestamp(cutoff))],
            })?;
        }
        let details = format!(
            "source=cli;delivered_before_ms={};failed_before_ms={};provider_before_ms={};deleted_delivered={};deleted_failed={};deleted_provider_events={}",
            policy.delivered_before_ms.map(|v| v.to_string()).unwrap_or_else(|| "none".into()),
            policy.failed_before_ms.map(|v| v.to_string()).unwrap_or_else(|| "none".into()),
            policy.provider_events_before_ms.map(|v| v.to_string()).unwrap_or_else(|| "none".into()),
            counts.delivered_mail,
            counts.failed_mail,
            counts.provider_events,
        );
        transaction.execute(&Query {
            sql: format!(
                "INSERT INTO {quoted_audit_table} \
                 (actor_user_id, event, target_user_id, details) \
                 VALUES (NULL, :event, NULL, :details)"
            ),
            params: vec![
                (
                    "event".into(),
                    QueryValue::String("mail.delivery.retention.pruned".into()),
                ),
                ("details".into(), QueryValue::String(details)),
            ],
        })?;
        Ok(counts)
    })
}

fn validate_delivery_event_cutoff(before_unix_millis: i64) -> Result<(), DatabaseError> {
    if !(0..=253_402_300_799_000).contains(&before_unix_millis) {
        return Err(DatabaseError {
            message: "provider event retention cutoff is outside the supported UTC range".into(),
        });
    }
    Ok(())
}

fn quote_retention_audit_table(table: &str, postgres: bool) -> Result<String, DatabaseError> {
    if table.is_empty()
        || table.len() > 64
        || !table.as_bytes()[0].is_ascii_alphabetic() && table.as_bytes()[0] != b'_'
        || !table
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
    {
        return Err(DatabaseError {
            message: "provider event retention requires a simple configured audit table name"
                .into(),
        });
    }
    Ok(if postgres {
        format!("\"{table}\"")
    } else {
        format!("`{table}`")
    })
}

#[cfg(test)]
mod delivery_retention_tests {
    use super::{
        count_mail_retention, count_mandrill_delivery_events_before, ensure_outbox,
        prune_mail_retention, prune_mandrill_delivery_events_before, MailRetentionPolicy,
    };

    #[test]
    fn provider_event_retention_rejects_out_of_range_cutoffs_before_connecting() {
        assert!(count_mandrill_delivery_events_before("", -1).is_err());
        assert!(
            prune_mandrill_delivery_events_before("", 253_402_300_800_000, "auth_audit_log")
                .is_err()
        );
        assert!(prune_mandrill_delivery_events_before(
            "",
            1_800_000_000_000,
            "auth_audit_log; DROP TABLE users"
        )
        .is_err());
        assert!(count_mail_retention("", &MailRetentionPolicy::default()).is_err());
        assert!(prune_mail_retention(
            "",
            &MailRetentionPolicy {
                delivered_before_ms: Some(1_800_000_000_000),
                ..Default::default()
            },
            "auth_audit_log; DROP TABLE users",
        )
        .is_err());
    }

    #[test]
    #[ignore = "requires disposable MariaDB/PostgreSQL database zelyra_auth_cli197_test"]
    fn live_mail_retention_prunes_only_terminal_rows_and_audits_atomically() {
        let database_url = std::env::var("ZELYRA_TEST_DATABASE_URL")
            .expect("set disposable MariaDB/PostgreSQL URL");
        let parsed = url::Url::parse(&database_url).unwrap();
        assert_eq!(parsed.path(), "/zelyra_auth_cli197_test");
        let postgres = crate::is_postgres_url(&database_url);
        for stmt in [
            "DROP TABLE IF EXISTS mail_retention_audit",
            "DROP TABLE IF EXISTS _zelyra_mail_delivery_events",
            "DROP TABLE IF EXISTS _zelyra_outbox",
        ] {
            crate::execute_query(&database_url, stmt, Vec::new()).unwrap();
        }
        ensure_outbox(&database_url).unwrap();
        let audit_ddl = if postgres {
            "CREATE TABLE mail_retention_audit (id BIGSERIAL PRIMARY KEY, actor_user_id BIGINT, event VARCHAR(100) NOT NULL, target_user_id BIGINT, details VARCHAR(1000) NOT NULL)"
        } else {
            "CREATE TABLE mail_retention_audit (id BIGINT AUTO_INCREMENT PRIMARY KEY, actor_user_id BIGINT NULL, event VARCHAR(100) NOT NULL, target_user_id BIGINT NULL, details VARCHAR(1000) NOT NULL)"
        };
        crate::execute_query(&database_url, audit_ddl, Vec::new()).unwrap();

        let seed = [
            // 1. Expired delivered mail row -> should be pruned
            (
                "mail-delivered-old",
                "zelyra.mail.send",
                Some(1_700_000_000_000_i64),
                None::<i64>,
                None::<i64>,
            ),
            // 2. Fresh delivered mail row -> preserved
            (
                "mail-delivered-new",
                "zelyra.mail.send",
                Some(1_800_000_000_000_i64),
                None,
                None,
            ),
            // 3. Expired exhausted mail row -> pruned
            (
                "mail-failed-old",
                "zelyra.mail.send",
                None,
                Some(1_700_000_000_000_i64),
                None,
            ),
            // 4. Pending mail row -> NEVER pruned
            ("mail-pending", "zelyra.mail.send", None, None, None),
            // 5. Non-mail delivered schedule event -> NEVER pruned
            (
                "sched-delivered-old",
                super::SCHEDULE_JOB_EVENT_TYPE,
                Some(1_700_000_000_000_i64),
                None,
                None,
            ),
        ];
        for (id, etype, delivered_ms, exhausted_ms, cancelled_ms) in seed {
            crate::execute_query(
                &database_url,
                "INSERT INTO _zelyra_outbox (event_id, event_type, payload, delivered_at, exhausted_at, cancelled_at) \
                 VALUES (:id, :etype, '{\"tenant_id\":11}', :del, :exh, :can)",
                vec![
                    ("id".into(), crate::QueryValue::String(id.into())),
                    ("etype".into(), crate::QueryValue::String(etype.into())),
                    ("del".into(), delivered_ms.map(crate::QueryValue::Timestamp).unwrap_or(crate::QueryValue::Null)),
                    ("exh".into(), exhausted_ms.map(crate::QueryValue::Timestamp).unwrap_or(crate::QueryValue::Null)),
                    ("can".into(), cancelled_ms.map(crate::QueryValue::Timestamp).unwrap_or(crate::QueryValue::Null)),
                ],
            )
            .unwrap();
        }
        crate::execute_query(
            &database_url,
            "INSERT INTO _zelyra_mail_delivery_events (fingerprint, outbox_event_id, event_status, event_at, received_at) \
             VALUES (:fp, 'mail-delivered-old', 'delivered', :ev, :rc)",
            vec![
                ("fp".into(), crate::QueryValue::String("a".repeat(64))),
                ("ev".into(), crate::QueryValue::Timestamp(1_700_000_000_000)),
                ("rc".into(), crate::QueryValue::Timestamp(1_700_000_000_000)),
            ],
        )
        .unwrap();

        let policy = MailRetentionPolicy {
            delivered_before_ms: Some(1_750_000_000_000),
            failed_before_ms: Some(1_750_000_000_000),
            provider_events_before_ms: Some(1_750_000_000_000),
        };
        let preview = count_mail_retention(&database_url, &policy).unwrap();
        assert_eq!(preview.delivered_mail, 1);
        assert_eq!(preview.failed_mail, 1);
        assert_eq!(preview.provider_events, 1);

        let pruned = prune_mail_retention(&database_url, &policy, "mail_retention_audit").unwrap();
        assert_eq!(pruned, preview);

        let remaining = crate::execute_query(
            &database_url,
            "SELECT event_id FROM _zelyra_outbox ORDER BY event_id ASC",
            Vec::new(),
        )
        .unwrap();
        let remaining_ids: Vec<&str> = remaining.rows.iter().map(|r| r[0].as_str()).collect();
        assert_eq!(
            remaining_ids,
            vec!["mail-delivered-new", "mail-pending", "sched-delivered-old"]
        );

        let audit_res = crate::execute_query(
            &database_url,
            "SELECT event, details FROM mail_retention_audit",
            Vec::new(),
        )
        .unwrap();
        assert_eq!(audit_res.rows.len(), 1);
        assert_eq!(audit_res.rows[0][0], "mail.delivery.retention.pruned");
        assert!(audit_res.rows[0][1]
            .contains("deleted_delivered=1;deleted_failed=1;deleted_provider_events=1"));

        for stmt in [
            "DROP TABLE IF EXISTS mail_retention_audit",
            "DROP TABLE IF EXISTS _zelyra_mail_delivery_events",
            "DROP TABLE IF EXISTS _zelyra_outbox",
        ] {
            crate::execute_query(&database_url, stmt, Vec::new()).unwrap();
        }
    }
}

fn mandrill_delivery_event_params(event: &MandrillDeliveryEvent) -> Vec<(String, QueryValue)> {
    vec![
        (
            "fingerprint".into(),
            QueryValue::String(event.fingerprint.clone()),
        ),
        (
            "event_id".into(),
            QueryValue::String(event.event_id.clone()),
        ),
        ("status".into(), QueryValue::String(event.status.clone())),
        (
            "event_at".into(),
            QueryValue::Timestamp(event.occurred_at_unix_seconds * 1_000),
        ),
    ]
}

/// Requeue one exhausted mail event only when its stored tenant binding
/// matches the verified tenant supplied by the caller.
pub fn requeue_exhausted_tenant_mail_event(
    database_url: &str,
    tenant_id: i64,
    event_id: &str,
) -> Result<bool, DatabaseError> {
    if tenant_id <= 0 {
        return Err(DatabaseError {
            message: "mail outbox tenant ID must be a positive integer".into(),
        });
    }
    if crate::is_postgres_url(database_url) {
        return postgres::requeue_tenant_mail(database_url, tenant_id, event_id);
    }
    validate_event_id(event_id)?;
    crate::with_mariadb_transaction(database_url, |transaction| {
        let params = vec![
            ("event_id".into(), QueryValue::String(event_id.into())),
            (
                "tenant_id".into(),
                QueryValue::String(tenant_id.to_string()),
            ),
            (
                "event_type".into(),
                QueryValue::String("zelyra.mail.send".into()),
            ),
        ];
        let result = transaction.execute(&Query {
            sql: "SELECT `event_id` FROM `_zelyra_outbox` WHERE `event_id` = :event_id \
                 AND `event_type` = :event_type \
                 AND JSON_UNQUOTE(JSON_EXTRACT(`payload`, '$.tenant_id')) = :tenant_id \
                 AND `exhausted_at` IS NOT NULL AND `delivered_at` IS NULL \
                 AND `cancelled_at` IS NULL AND `lease_token` IS NULL FOR UPDATE"
                .into(),
            params: params.clone(),
        })?;
        if result.rows.is_empty() {
            return Ok(false);
        }
        transaction.execute(&Query {
            sql: "UPDATE `_zelyra_outbox` SET `exhausted_at` = NULL, `attempts` = 0, \
                  `available_at` = UTC_TIMESTAMP(6), `last_error` = NULL \
                  WHERE `event_id` = :event_id AND `event_type` = :event_type \
                    AND JSON_UNQUOTE(JSON_EXTRACT(`payload`, '$.tenant_id')) = :tenant_id \
                    AND `exhausted_at` IS NOT NULL AND `delivered_at` IS NULL \
                    AND `cancelled_at` IS NULL AND `lease_token` IS NULL"
                .into(),
            params,
        })?;
        Ok(true)
    })
}

/// Read one project's durable schedule metadata using the configured backend.
pub fn inspect_schedule_jobs_page(
    database_url: &str,
    project_id: &str,
    limit: usize,
    offset: usize,
) -> Result<OutboxInspectionPage, DatabaseError> {
    inspect_mariadb_schedule_jobs_page(database_url, project_id, limit, offset)
}

/// Explicitly release an exhausted event for operator-approved recovery.
pub fn requeue_exhausted_event(database_url: &str, event_id: &str) -> Result<bool, DatabaseError> {
    requeue_exhausted_mariadb_event(database_url, event_id)
}

/// Cancel pending unleased schedule occurrences for one project.
pub fn cancel_pending_schedule_jobs(
    database_url: &str,
    project_id: &str,
) -> Result<(), DatabaseError> {
    cancel_pending_mariadb_schedule_jobs(database_url, project_id)
}

/// Claim and dispatch at most one due event. This function never starts a
/// background thread or loop; callers explicitly decide when to invoke it.
/// `lease_token` must be unpredictable and unique for this claim attempt.
pub fn run_mariadb_outbox_once(
    database_url: &str,
    handlers: &OutboxHandlerRegistry,
    lease_token: &str,
    lease_seconds: u64,
) -> Result<OutboxWorkerResult, DatabaseError> {
    run_mariadb_outbox_once_scoped(database_url, handlers, lease_token, lease_seconds, None)
}

/// Claim and handle one event of the registered types and only for the given
/// project identity. Schedule services must use this to isolate shared DBs.
pub fn run_mariadb_outbox_once_for_project(
    database_url: &str,
    handlers: &OutboxHandlerRegistry,
    lease_token: &str,
    lease_seconds: u64,
    project_id: &str,
) -> Result<OutboxWorkerResult, DatabaseError> {
    validate_project_identity(project_id)?;
    run_mariadb_outbox_once_scoped(
        database_url,
        handlers,
        lease_token,
        lease_seconds,
        Some(project_id),
    )
}

fn run_mariadb_outbox_once_scoped(
    database_url: &str,
    handlers: &OutboxHandlerRegistry,
    lease_token: &str,
    lease_seconds: u64,
    project_id: Option<&str>,
) -> Result<OutboxWorkerResult, DatabaseError> {
    let mut event_types = handlers.handlers.keys().cloned().collect::<Vec<_>>();
    event_types.sort();
    let Some(claim) = claim_mariadb_event_for_types(
        database_url,
        lease_token,
        lease_seconds,
        Some(&event_types),
        project_id,
    )?
    else {
        return Ok(OutboxWorkerResult::Idle);
    };
    let event_id = claim.event.id.clone();
    let attempts = claim.attempts;
    let cancelled = AtomicBool::new(false);
    let context = OutboxHandlerContext {
        database_url,
        event_id: &event_id,
        lease_token: &claim.lease_token,
        lease_seconds,
        cancelled: &cancelled,
    };
    let handled = handlers
        .handlers
        .get(&claim.event.event_type)
        .is_some_and(|handler| handler(&claim.event, &context).is_ok());
    if handled {
        if cancelled.load(Ordering::Acquire) {
            if cancel_mariadb_event(database_url, &event_id, &claim.lease_token)? {
                return Ok(OutboxWorkerResult::Cancelled { event_id, attempts });
            }
            return Ok(OutboxWorkerResult::LeaseLost { event_id, attempts });
        }
        if acknowledge_mariadb_event(database_url, &event_id, &claim.lease_token)? {
            return Ok(OutboxWorkerResult::Delivered { event_id, attempts });
        }
        return Ok(OutboxWorkerResult::LeaseLost { event_id, attempts });
    }
    if !fail_mariadb_event(database_url, &event_id, &claim.lease_token)? {
        return Ok(OutboxWorkerResult::LeaseLost { event_id, attempts });
    }
    if attempts >= MAX_DELIVERY_ATTEMPTS {
        Ok(OutboxWorkerResult::Exhausted { event_id, attempts })
    } else {
        Ok(OutboxWorkerResult::RetryScheduled { event_id, attempts })
    }
}

impl OutboxEvent {
    /// Construct an event from a JSON value, enforcing stable identifier,
    /// event type, and encoded payload limits before any database work.
    pub fn new(
        id: impl Into<String>,
        event_type: impl Into<String>,
        payload: &serde_json::Value,
    ) -> Result<Self, DatabaseError> {
        let id = id.into();
        let event_type = event_type.into();
        validate_event_id(&id)?;
        validate_event_type(&event_type)?;
        let payload_json = serde_json::to_string(payload).map_err(|_| DatabaseError {
            message: "outbox event payload could not be encoded as JSON".into(),
        })?;
        if payload_json.len() > MAX_EVENT_PAYLOAD_BYTES {
            return Err(DatabaseError {
                message: format!(
                    "outbox event payload exceeds the {} byte limit",
                    MAX_EVENT_PAYLOAD_BYTES
                ),
            });
        }
        Ok(Self {
            id,
            event_type,
            payload_json,
        })
    }
}

/// Explicitly create the local outbox table if it does not exist.
/// This DDL must be run during setup or migration, not implicitly per request.
pub fn ensure_mariadb_outbox(database_url: &str) -> Result<(), DatabaseError> {
    if crate::is_postgres_url(database_url) {
        return postgres::ensure(database_url);
    }
    execute_mariadb_query(
        database_url,
        "CREATE TABLE IF NOT EXISTS `_zelyra_outbox` (\
            `event_id` VARCHAR(128) CHARACTER SET ascii COLLATE ascii_bin NOT NULL,\
            `event_type` VARCHAR(128) CHARACTER SET ascii COLLATE ascii_bin NOT NULL,\
            `payload` LONGTEXT CHARACTER SET utf8mb4 NOT NULL,\
            `created_at` DATETIME(6) NOT NULL DEFAULT CURRENT_TIMESTAMP(6),\
            `attempts` SMALLINT UNSIGNED NOT NULL DEFAULT 0,\
            `available_at` DATETIME(6) NOT NULL DEFAULT CURRENT_TIMESTAMP(6),\
            `lease_token` VARCHAR(128) CHARACTER SET ascii COLLATE ascii_bin NULL,\
            `lease_until` DATETIME(6) NULL,\
            `last_error` VARCHAR(512) NULL,\
            `delivered_at` DATETIME(6) NULL,\
            `exhausted_at` DATETIME(6) NULL,\
            `cancelled_at` DATETIME(6) NULL,\
            PRIMARY KEY (`event_id`),\
            KEY `idx_zelyra_outbox_pending` (`delivered_at`, `available_at`, `created_at`),\
            CONSTRAINT `chk_zelyra_outbox_payload_json` CHECK (JSON_VALID(`payload`))\
        ) ENGINE=InnoDB",
        Vec::new(),
    )?;
    let column = execute_mariadb_query(
        database_url,
        "SELECT COUNT(*) AS `count` FROM information_schema.COLUMNS \
         WHERE TABLE_SCHEMA = DATABASE() AND TABLE_NAME = '_zelyra_outbox' \
           AND COLUMN_NAME = 'exhausted_at'",
        Vec::new(),
    )?;
    if column
        .rows
        .first()
        .and_then(|row| row.first())
        .map(String::as_str)
        == Some("0")
    {
        execute_mariadb_query(
            database_url,
            "ALTER TABLE `_zelyra_outbox` ADD COLUMN `exhausted_at` DATETIME(6) NULL AFTER `delivered_at`",
            Vec::new(),
        )?;
    }
    let column = execute_mariadb_query(
        database_url,
        "SELECT COUNT(*) AS `count` FROM information_schema.COLUMNS \
         WHERE TABLE_SCHEMA = DATABASE() AND TABLE_NAME = '_zelyra_outbox' \
           AND COLUMN_NAME = 'cancelled_at'",
        Vec::new(),
    )?;
    if column
        .rows
        .first()
        .and_then(|row| row.first())
        .map(String::as_str)
        == Some("0")
    {
        execute_mariadb_query(
            database_url,
            "ALTER TABLE `_zelyra_outbox` ADD COLUMN `cancelled_at` DATETIME(6) NULL AFTER `exhausted_at`",
            Vec::new(),
        )?;
    }
    execute_mariadb_query(
        database_url,
        "CREATE TABLE IF NOT EXISTS `_zelyra_mail_delivery_events` (\
            `fingerprint` CHAR(64) CHARACTER SET ascii COLLATE ascii_bin NOT NULL,\
            `outbox_event_id` VARCHAR(128) CHARACTER SET ascii COLLATE ascii_bin NOT NULL,\
            `event_status` VARCHAR(16) CHARACTER SET ascii COLLATE ascii_bin NOT NULL,\
            `event_at` DATETIME(6) NOT NULL,\
            `received_at` DATETIME(6) NOT NULL DEFAULT CURRENT_TIMESTAMP(6),\
            PRIMARY KEY (`fingerprint`),\
            KEY `idx_zelyra_mail_delivery_event` (`outbox_event_id`, `event_at`),\
            KEY `idx_zelyra_mail_delivery_received` (`received_at`)\
        ) ENGINE=InnoDB",
        Vec::new(),
    )?;
    let received_index = execute_mariadb_query(
        database_url,
        "SELECT COUNT(*) AS `count` FROM information_schema.STATISTICS \
         WHERE TABLE_SCHEMA = DATABASE() AND TABLE_NAME = '_zelyra_mail_delivery_events' \
           AND INDEX_NAME = 'idx_zelyra_mail_delivery_received'",
        Vec::new(),
    )?;
    if received_index
        .rows
        .first()
        .and_then(|row| row.first())
        .map(String::as_str)
        == Some("0")
    {
        execute_mariadb_query(
            database_url,
            "ALTER TABLE `_zelyra_mail_delivery_events` ADD KEY `idx_zelyra_mail_delivery_received` (`received_at`)",
            Vec::new(),
        )?;
    }
    Ok(())
}

/// Insert an event on the caller's existing MariaDB transaction. If the
/// business transaction rolls back, the event row rolls back with it.
pub fn enqueue_mariadb_event(
    transaction: &mut MariaDbTransaction<'_>,
    event: &OutboxEvent,
) -> Result<(), DatabaseError> {
    validate_event_id(&event.id)?;
    validate_event_type(&event.event_type)?;
    if event.payload_json.len() > MAX_EVENT_PAYLOAD_BYTES
        || zelyra_ast::json::parse(&event.payload_json).is_err()
    {
        return Err(DatabaseError {
            message: format!(
                "outbox event payload must be valid JSON within the {} byte limit",
                MAX_EVENT_PAYLOAD_BYTES
            ),
        });
    }
    transaction.execute(&Query {
        sql: "INSERT INTO `_zelyra_outbox` (`event_id`, `event_type`, `payload`, `created_at`, `available_at`) VALUES (:event_id, :event_type, :payload, UTC_TIMESTAMP(6), UTC_TIMESTAMP(6))".into(),
        params: vec![
            ("event_id".into(), QueryValue::String(event.id.clone())),
            ("event_type".into(), QueryValue::String(event.event_type.clone())),
            ("payload".into(), QueryValue::String(event.payload_json.clone())),
        ],
    })?;
    Ok(())
}

/// Insert an event on a PostgreSQL [`DecisionTransaction`]. The call must be
/// made inside the same transaction as the business mutation that caused the
/// event; an error rolls back both operations.
pub fn enqueue_postgres_event(
    transaction: &mut crate::DecisionTransaction<'_>,
    event: &OutboxEvent,
) -> Result<(), DatabaseError> {
    postgres::enqueue(transaction, event)
}

/// Idempotently insert an event under a deterministic event ID. Reusing an ID
/// with a different type or payload is rejected so a collision or caller bug
/// cannot silently change the meaning of queued work.
pub fn enqueue_mariadb_event_once(
    database_url: &str,
    event: &OutboxEvent,
) -> Result<(), DatabaseError> {
    if crate::is_postgres_url(database_url) {
        return postgres::enqueue_once(database_url, event);
    }
    validate_event_id(&event.id)?;
    validate_event_type(&event.event_type)?;
    if event.payload_json.len() > MAX_EVENT_PAYLOAD_BYTES
        || zelyra_ast::json::parse(&event.payload_json).is_err()
    {
        return Err(DatabaseError {
            message: format!(
                "outbox event payload must be valid JSON within the {} byte limit",
                MAX_EVENT_PAYLOAD_BYTES
            ),
        });
    }
    crate::with_mariadb_transaction(database_url, |transaction| {
        transaction.execute(&Query {
            sql: "INSERT INTO `_zelyra_outbox` (`event_id`, `event_type`, `payload`, `created_at`, `available_at`) \
                 VALUES (:event_id, :event_type, :payload, UTC_TIMESTAMP(6), UTC_TIMESTAMP(6)) \
                 ON DUPLICATE KEY UPDATE `event_id` = `event_id`"
                .into(),
            params: vec![
                ("event_id".into(), QueryValue::String(event.id.clone())),
                ("event_type".into(), QueryValue::String(event.event_type.clone())),
                ("payload".into(), QueryValue::String(event.payload_json.clone())),
            ],
        })?;
        let existing = transaction.execute(&Query {
            sql: "SELECT `event_type`, `payload` FROM `_zelyra_outbox` WHERE `event_id` = :event_id FOR UPDATE".into(),
            params: vec![("event_id".into(), QueryValue::String(event.id.clone()))],
        })?;
        let Some(row) = existing.rows.first() else {
            return Err(DatabaseError {
                message: "database did not retain the deterministic outbox event".into(),
            });
        };
        if row.len() != 2 || row[0] != event.event_type || row[1] != event.payload_json {
            return Err(DatabaseError {
                message: "deterministic outbox event ID is already bound to different event data"
                    .into(),
            });
        }
        Ok(())
    })
}

/// Atomically claim the oldest due event whose lease is absent or expired.
/// `lease_token` must be unique per claim attempt and must not be reused while
/// any previous claim with that token could still be active. Callers should
/// use an unpredictable token so a stale or unrelated worker cannot settle a
/// claim it does not own.
pub fn claim_mariadb_event(
    database_url: &str,
    lease_token: &str,
    lease_seconds: u64,
) -> Result<Option<ClaimedOutboxEvent>, DatabaseError> {
    claim_mariadb_event_for_types(database_url, lease_token, lease_seconds, None, None)
}

fn claim_mariadb_event_for_types(
    database_url: &str,
    lease_token: &str,
    lease_seconds: u64,
    event_types: Option<&[String]>,
    project_id: Option<&str>,
) -> Result<Option<ClaimedOutboxEvent>, DatabaseError> {
    if crate::is_postgres_url(database_url) {
        return postgres::claim(
            database_url,
            lease_token,
            lease_seconds,
            event_types,
            project_id,
        );
    }
    validate_lease_token(lease_token)?;
    validate_lease_duration(lease_seconds)?;
    if event_types.is_some_and(|types| types.is_empty()) {
        return Ok(None);
    }
    if let Some(types) = event_types {
        for event_type in types {
            validate_event_type(event_type)?;
        }
    }
    if let Some(project_id) = project_id {
        validate_project_identity(project_id)?;
    }
    let event_type_filter = event_types.map_or_else(String::new, |types| {
        let placeholders = types
            .iter()
            .enumerate()
            .map(|(index, _)| format!(":event_type_{index}"))
            .collect::<Vec<_>>()
            .join(", ");
        format!(" AND `event_type` IN ({placeholders})")
    });
    let mut event_type_filter = event_type_filter;
    let mut event_type_params = event_types.map_or_else(Vec::new, |types| {
        types
            .iter()
            .enumerate()
            .map(|(index, event_type)| {
                (
                    format!("event_type_{index}"),
                    QueryValue::String(event_type.clone()),
                )
            })
            .collect::<Vec<_>>()
    });
    if let Some(project_id) = project_id {
        event_type_filter
            .push_str(" AND JSON_UNQUOTE(JSON_EXTRACT(`payload`, '$.project_id')) = :project_id");
        event_type_params.push(("project_id".into(), QueryValue::String(project_id.into())));
    }

    crate::with_mariadb_transaction(database_url, |transaction| {
        let terminal = transaction.execute(&Query {
            sql: format!(
                "SELECT `event_id` FROM `_zelyra_outbox` WHERE `delivered_at` IS NULL \
                   AND `exhausted_at` IS NULL AND `cancelled_at` IS NULL \
                   AND `attempts` >= {MAX_DELIVERY_ATTEMPTS} \
                   AND (`lease_until` IS NULL OR `lease_until` <= UTC_TIMESTAMP(6)) \
                 {event_type_filter} ORDER BY `available_at`, `created_at`, `event_id` LIMIT 1 FOR UPDATE SKIP LOCKED"
            ),
            params: event_type_params.clone(),
        })?;
        if let Some(row) = terminal.rows.first() {
            if let Some(event_id) = row.first() {
                transaction.execute(&Query {
                    sql: "UPDATE `_zelyra_outbox` SET `exhausted_at` = UTC_TIMESTAMP(6), \
                          `last_error` = 'attempt_limit' WHERE `event_id` = :event_id \
                          AND `delivered_at` IS NULL AND `exhausted_at` IS NULL AND `cancelled_at` IS NULL"
                        .into(),
                    params: vec![("event_id".into(), QueryValue::String(event_id.clone()))],
                })?;
            }
        }
        let result = transaction.execute(&Query {
            sql: format!(
                "SELECT `event_id`, `event_type`, `payload`, `attempts` FROM `_zelyra_outbox` \
                 WHERE `delivered_at` IS NULL AND `exhausted_at` IS NULL AND `cancelled_at` IS NULL \
                   AND `attempts` < {MAX_DELIVERY_ATTEMPTS} \
                   AND `available_at` <= UTC_TIMESTAMP(6) \
                   AND (`lease_until` IS NULL OR `lease_until` <= UTC_TIMESTAMP(6)) \
                 {event_type_filter} ORDER BY `available_at`, `created_at`, `event_id` LIMIT 1 FOR UPDATE SKIP LOCKED"
            ),
            params: event_type_params,
        })?;
        let Some(row) = result.rows.first() else {
            return Ok(None);
        };
        if row.len() != 4 {
            return Err(DatabaseError {
                message: "database returned an invalid outbox claim row".into(),
            });
        }
        let event = OutboxEvent {
            id: row[0].clone(),
            event_type: row[1].clone(),
            payload_json: row[2].clone(),
        };
        validate_event_id(&event.id)?;
        validate_event_type(&event.event_type)?;
        if event.payload_json.len() > MAX_EVENT_PAYLOAD_BYTES
            || zelyra_ast::json::parse(&event.payload_json).is_err()
        {
            return Err(DatabaseError {
                message: "stored outbox event payload is invalid".into(),
            });
        }
        let attempts = row[3]
            .parse::<u8>()
            .ok()
            .filter(|attempts| *attempts < MAX_DELIVERY_ATTEMPTS)
            .ok_or_else(|| DatabaseError {
                message: "database returned an invalid outbox attempt count".into(),
            })?
            + 1;
        transaction.execute(&Query {
            sql: "UPDATE `_zelyra_outbox` SET `lease_token` = :lease_token, \
                  `lease_until` = DATE_ADD(UTC_TIMESTAMP(6), INTERVAL :lease_seconds SECOND), \
                  `attempts` = :attempts, `last_error` = NULL \
                  WHERE `event_id` = :event_id AND `delivered_at` IS NULL AND `cancelled_at` IS NULL"
                .into(),
            params: vec![
                ("lease_token".into(), QueryValue::String(lease_token.into())),
                ("lease_seconds".into(), QueryValue::UInt(lease_seconds)),
                ("attempts".into(), QueryValue::UInt(u64::from(attempts))),
                ("event_id".into(), QueryValue::String(event.id.clone())),
            ],
        })?;
        Ok(Some(ClaimedOutboxEvent {
            event,
            attempts,
            lease_token: lease_token.into(),
        }))
    })
}

/// Acknowledge delivery only while the caller still owns a live lease.
/// Returns `false` for a missing event, expired lease, or stale token.
pub fn acknowledge_mariadb_event(
    database_url: &str,
    event_id: &str,
    lease_token: &str,
) -> Result<bool, DatabaseError> {
    if crate::is_postgres_url(database_url) {
        return postgres::acknowledge(database_url, event_id, lease_token);
    }
    validate_event_id(event_id)?;
    validate_lease_token(lease_token)?;
    crate::with_mariadb_transaction(database_url, |transaction| {
        if !owns_live_lease(transaction, event_id, lease_token)? {
            return Ok(false);
        }
        transaction.execute(&Query {
            sql: "UPDATE `_zelyra_outbox` SET `delivered_at` = UTC_TIMESTAMP(6), \
                  `lease_token` = NULL, `lease_until` = NULL, `last_error` = NULL \
                  WHERE `event_id` = :event_id AND `lease_token` = :lease_token \
                    AND `lease_until` > UTC_TIMESTAMP(6) AND `cancelled_at` IS NULL"
                .into(),
            params: vec![
                ("event_id".into(), QueryValue::String(event_id.into())),
                ("lease_token".into(), QueryValue::String(lease_token.into())),
            ],
        })?;
        let result = transaction.execute(&Query {
            sql: "SELECT COUNT(*) AS `count` FROM `_zelyra_outbox` WHERE `event_id` = :event_id \
                 AND `delivered_at` IS NOT NULL AND `lease_token` IS NULL"
                .into(),
            params: vec![("event_id".into(), QueryValue::String(event_id.into()))],
        })?;
        Ok(result
            .rows
            .first()
            .and_then(|row| row.first())
            .map(String::as_str)
            == Some("1"))
    })
}

/// Extend a live event lease owned by `lease_token`.
///
/// Lease renewal does not change the delivery attempt count. It returns
/// `false` when the event is missing, the lease has expired, or another
/// worker owns the event. Callers must still tolerate duplicate delivery if
/// the process fails after the handler runs and before acknowledgement.
pub fn renew_mariadb_event_lease(
    database_url: &str,
    event_id: &str,
    lease_token: &str,
    lease_seconds: u64,
) -> Result<bool, DatabaseError> {
    if crate::is_postgres_url(database_url) {
        return postgres::renew(database_url, event_id, lease_token, lease_seconds);
    }
    validate_event_id(event_id)?;
    validate_lease_token(lease_token)?;
    validate_lease_duration(lease_seconds)?;
    crate::with_mariadb_transaction(database_url, |transaction| {
        if !owns_live_lease(transaction, event_id, lease_token)? {
            return Ok(false);
        }
        transaction.execute(&Query {
            sql: "UPDATE `_zelyra_outbox` SET \
                  `lease_until` = GREATEST(`lease_until`, DATE_ADD(UTC_TIMESTAMP(6), INTERVAL :lease_seconds SECOND)) \
                  WHERE `event_id` = :event_id AND `lease_token` = :lease_token \
                    AND `lease_until` > UTC_TIMESTAMP(6) AND `delivered_at` IS NULL \
                    AND `exhausted_at` IS NULL AND `cancelled_at` IS NULL"
                .into(),
            params: vec![
                ("lease_seconds".into(), QueryValue::UInt(lease_seconds)),
                ("event_id".into(), QueryValue::String(event_id.into())),
                ("lease_token".into(), QueryValue::String(lease_token.into())),
            ],
        })?;
        let result = transaction.execute(&Query {
            sql: "SELECT COUNT(*) AS `count` FROM `_zelyra_outbox` WHERE `event_id` = :event_id \
                 AND `lease_token` = :lease_token AND `lease_until` > UTC_TIMESTAMP(6) \
                 AND `delivered_at` IS NULL AND `exhausted_at` IS NULL AND `cancelled_at` IS NULL"
                .into(),
            params: vec![
                ("event_id".into(), QueryValue::String(event_id.into())),
                ("lease_token".into(), QueryValue::String(lease_token.into())),
            ],
        })?;
        Ok(result
            .rows
            .first()
            .and_then(|row| row.first())
            .map(String::as_str)
            == Some("1"))
    })
}

/// Record a failed delivery using a fixed, redacted status code and bounded
/// exponential retry. After eight claims the event becomes exhausted and is
/// retained for operator inspection.
pub fn fail_mariadb_event(
    database_url: &str,
    event_id: &str,
    lease_token: &str,
) -> Result<bool, DatabaseError> {
    if crate::is_postgres_url(database_url) {
        return postgres::fail(database_url, event_id, lease_token);
    }
    validate_event_id(event_id)?;
    validate_lease_token(lease_token)?;
    crate::with_mariadb_transaction(database_url, |transaction| {
        let attempts = live_lease_attempts(transaction, event_id, lease_token)?;
        let Some(attempts) = attempts else {
            return Ok(false);
        };
        if attempts >= MAX_DELIVERY_ATTEMPTS {
            transaction.execute(&Query {
                sql: "UPDATE `_zelyra_outbox` SET `exhausted_at` = UTC_TIMESTAMP(6), \
                      `lease_token` = NULL, `lease_until` = NULL, `last_error` = 'attempt_limit' \
                      WHERE `event_id` = :event_id AND `lease_token` = :lease_token \
                        AND `lease_until` > UTC_TIMESTAMP(6) AND `cancelled_at` IS NULL"
                    .into(),
                params: vec![
                    ("event_id".into(), QueryValue::String(event_id.into())),
                    ("lease_token".into(), QueryValue::String(lease_token.into())),
                ],
            })?;
        } else {
            let exponent = u32::from(attempts.saturating_sub(1));
            let retry_seconds = RETRY_BASE_SECONDS
                .saturating_mul(1_u64.checked_shl(exponent).unwrap_or(u64::MAX))
                .min(RETRY_MAX_SECONDS);
            transaction.execute(&Query {
                sql: "UPDATE `_zelyra_outbox` SET \
                      `available_at` = DATE_ADD(UTC_TIMESTAMP(6), INTERVAL :retry_seconds SECOND), \
                      `lease_token` = NULL, `lease_until` = NULL, `last_error` = 'handler_failure' \
                      WHERE `event_id` = :event_id AND `lease_token` = :lease_token \
                        AND `lease_until` > UTC_TIMESTAMP(6) AND `cancelled_at` IS NULL"
                    .into(),
                params: vec![
                    ("retry_seconds".into(), QueryValue::UInt(retry_seconds)),
                    ("event_id".into(), QueryValue::String(event_id.into())),
                    ("lease_token".into(), QueryValue::String(lease_token.into())),
                ],
            })?;
        }
        let result = transaction.execute(&Query {
            sql: "SELECT COUNT(*) AS `count` FROM `_zelyra_outbox` WHERE `event_id` = :event_id \
                 AND `lease_token` IS NULL AND `delivered_at` IS NULL AND `cancelled_at` IS NULL"
                .into(),
            params: vec![("event_id".into(), QueryValue::String(event_id.into()))],
        })?;
        Ok(result
            .rows
            .first()
            .and_then(|row| row.first())
            .map(String::as_str)
            == Some("1"))
    })
}

/// Cancel a currently leased event only while the caller still owns its live
/// lease. Cancelled work is retained for audit and never becomes claimable.
pub fn cancel_mariadb_event(
    database_url: &str,
    event_id: &str,
    lease_token: &str,
) -> Result<bool, DatabaseError> {
    if crate::is_postgres_url(database_url) {
        return postgres::cancel(database_url, event_id, lease_token);
    }
    validate_event_id(event_id)?;
    validate_lease_token(lease_token)?;
    crate::with_mariadb_transaction(database_url, |transaction| {
        if !owns_live_lease(transaction, event_id, lease_token)? {
            return Ok(false);
        }
        transaction.execute(&Query {
            sql: "UPDATE `_zelyra_outbox` SET `cancelled_at` = UTC_TIMESTAMP(6), \
                  `lease_token` = NULL, `lease_until` = NULL, `last_error` = NULL \
                  WHERE `event_id` = :event_id AND `lease_token` = :lease_token \
                    AND `lease_until` > UTC_TIMESTAMP(6) AND `delivered_at` IS NULL \
                    AND `exhausted_at` IS NULL AND `cancelled_at` IS NULL"
                .into(),
            params: vec![
                ("event_id".into(), QueryValue::String(event_id.into())),
                ("lease_token".into(), QueryValue::String(lease_token.into())),
            ],
        })?;
        let result = transaction.execute(&Query {
            sql: "SELECT COUNT(*) AS `count` FROM `_zelyra_outbox` WHERE `event_id` = :event_id \
                 AND `cancelled_at` IS NOT NULL AND `lease_token` IS NULL"
                .into(),
            params: vec![("event_id".into(), QueryValue::String(event_id.into()))],
        })?;
        Ok(result
            .rows
            .first()
            .and_then(|row| row.first())
            .map(String::as_str)
            == Some("1"))
    })
}

/// Cancel pending, currently unleased schedule occurrences for one canonical
/// project identity. Leased work is left to the worker's source revalidation.
pub fn cancel_pending_mariadb_schedule_jobs(
    database_url: &str,
    project_id: &str,
) -> Result<(), DatabaseError> {
    if crate::is_postgres_url(database_url) {
        return postgres::cancel_pending_schedule_jobs(database_url, project_id);
    }
    validate_project_identity(project_id)?;
    let table = execute_mariadb_query(
        database_url,
        "SELECT COUNT(*) AS `count` FROM information_schema.TABLES \
         WHERE TABLE_SCHEMA = DATABASE() AND TABLE_NAME = '_zelyra_outbox'",
        Vec::new(),
    )?;
    if table
        .rows
        .first()
        .and_then(|row| row.first())
        .map(String::as_str)
        != Some("1")
    {
        // Removing schedule declarations from a project that never used the
        // outbox must not create an internal table outside its source schema.
        return Ok(());
    }
    // Upgrade an existing outbox before using the cancellation state. This is
    // deliberately after the existence check so setup for schedule-free
    // projects does not create a table the schema planner will later remove.
    ensure_mariadb_outbox(database_url)?;
    execute_mariadb_query(
        database_url,
        "UPDATE `_zelyra_outbox` SET `cancelled_at` = UTC_TIMESTAMP(6), `last_error` = NULL \
         WHERE `event_type` = :event_type AND `delivered_at` IS NULL \
           AND `exhausted_at` IS NULL AND `cancelled_at` IS NULL \
           AND `lease_token` IS NULL \
           AND JSON_UNQUOTE(JSON_EXTRACT(`payload`, '$.project_id')) = :project_id",
        vec![
            (
                "event_type".into(),
                QueryValue::String(SCHEDULE_JOB_EVENT_TYPE.into()),
            ),
            ("project_id".into(), QueryValue::String(project_id.into())),
        ],
    )?;
    Ok(())
}

/// Explicitly release an exhausted event for operator-approved recovery. Its
/// attempt counter is reset so the bounded retry policy applies again.
pub fn requeue_exhausted_mariadb_event(
    database_url: &str,
    event_id: &str,
) -> Result<bool, DatabaseError> {
    if crate::is_postgres_url(database_url) {
        return postgres::requeue(database_url, event_id);
    }
    validate_event_id(event_id)?;
    crate::with_mariadb_transaction(database_url, |transaction| {
        let result = transaction.execute(&Query {
            sql: "SELECT `event_id` FROM `_zelyra_outbox` WHERE `event_id` = :event_id \
                 AND `exhausted_at` IS NOT NULL AND `delivered_at` IS NULL FOR UPDATE"
                .into(),
            params: vec![("event_id".into(), QueryValue::String(event_id.into()))],
        })?;
        if result.rows.is_empty() {
            return Ok(false);
        }
        transaction.execute(&Query {
            sql: "UPDATE `_zelyra_outbox` SET `exhausted_at` = NULL, `attempts` = 0, \
                  `available_at` = UTC_TIMESTAMP(6), `last_error` = NULL \
                  WHERE `event_id` = :event_id AND `exhausted_at` IS NOT NULL"
                .into(),
            params: vec![("event_id".into(), QueryValue::String(event_id.into()))],
        })?;
        Ok(true)
    })
}

/// List bounded operator-visible event metadata without returning payloads.
pub fn inspect_mariadb_outbox(
    database_url: &str,
    limit: usize,
) -> Result<Vec<OutboxEventSummary>, DatabaseError> {
    inspect_mariadb_outbox_page(database_url, limit, 0).map(|page| page.events)
}

/// Read a bounded, ordered metadata page. Count and rows are separate queries,
/// so a concurrent worker may change the count between them.
pub fn inspect_mariadb_outbox_page(
    database_url: &str,
    limit: usize,
    offset: usize,
) -> Result<OutboxInspectionPage, DatabaseError> {
    inspect_mariadb_outbox_page_filtered(database_url, limit, offset, None, None, None)
}

/// Inspect only durable native schedule jobs without exposing stored payloads.
pub fn inspect_mariadb_schedule_jobs_page(
    database_url: &str,
    project_id: &str,
    limit: usize,
    offset: usize,
) -> Result<OutboxInspectionPage, DatabaseError> {
    validate_project_identity(project_id)?;
    inspect_mariadb_outbox_page_filtered(
        database_url,
        limit,
        offset,
        Some(SCHEDULE_JOB_EVENT_TYPE),
        Some(project_id),
        None,
    )
}

fn inspect_mariadb_outbox_page_filtered(
    database_url: &str,
    limit: usize,
    offset: usize,
    event_type: Option<&str>,
    project_id: Option<&str>,
    tenant_id: Option<i64>,
) -> Result<OutboxInspectionPage, DatabaseError> {
    if crate::is_postgres_url(database_url) {
        return postgres::inspect(
            database_url,
            limit,
            offset,
            event_type,
            project_id,
            tenant_id,
        );
    }
    if !(1..=MAX_OUTBOX_INSPECTION_LIMIT).contains(&limit) {
        return Err(DatabaseError {
            message: format!(
                "outbox inspection limit must be between 1 and {MAX_OUTBOX_INSPECTION_LIMIT}"
            ),
        });
    }
    if offset > MAX_OUTBOX_INSPECTION_OFFSET {
        return Err(DatabaseError {
            message: format!("outbox inspection offset exceeds {MAX_OUTBOX_INSPECTION_OFFSET}"),
        });
    }
    let mut filters = Vec::new();
    if event_type.is_some() {
        filters.push("`event_type` = :event_type");
    }
    if project_id.is_some() {
        filters.push("JSON_UNQUOTE(JSON_EXTRACT(`payload`, '$.project_id')) = :project_id");
    }
    if tenant_id.is_some() {
        filters.push("JSON_UNQUOTE(JSON_EXTRACT(`payload`, '$.tenant_id')) = :tenant_id");
    }
    let where_clause = if filters.is_empty() {
        String::new()
    } else {
        format!(" WHERE {}", filters.join(" AND "))
    };
    let mut filter_params = event_type
        .map(|event_type| vec![("event_type".into(), QueryValue::String(event_type.into()))])
        .unwrap_or_default();
    if let Some(project_id) = project_id {
        filter_params.push(("project_id".into(), QueryValue::String(project_id.into())));
    }
    if let Some(tenant_id) = tenant_id {
        filter_params.push((
            "tenant_id".into(),
            QueryValue::String(tenant_id.to_string()),
        ));
    }
    let count = execute_mariadb_query(
        database_url,
        &format!("SELECT COUNT(*) AS `count` FROM `_zelyra_outbox`{where_clause}"),
        filter_params.clone(),
    )?;
    let total = count
        .rows
        .first()
        .and_then(|row| row.first())
        .and_then(|cell| cell.parse::<u64>().ok())
        .ok_or_else(|| DatabaseError {
            message: "database returned an invalid outbox count".into(),
        })?;
    let rows_sql = format!(
        "SELECT `event_id`, `event_type`, `attempts`, \
            CASE WHEN `cancelled_at` IS NOT NULL THEN 'cancelled' \
                 WHEN `delivered_at` IS NOT NULL THEN 'delivered' \
                 WHEN `exhausted_at` IS NOT NULL THEN 'exhausted' \
                 WHEN `lease_until` > UTC_TIMESTAMP(6) THEN 'leased' \
                 WHEN `available_at` > UTC_TIMESTAMP(6) THEN 'retry_wait' \
                 ELSE 'pending' END AS `status`, \
            DATE_FORMAT(`created_at`, '%Y-%m-%d %H:%i:%s.%f') AS `created_at`, \
            DATE_FORMAT(`available_at`, '%Y-%m-%d %H:%i:%s.%f') AS `available_at`, \
            COALESCE(DATE_FORMAT(`lease_until`, '%Y-%m-%d %H:%i:%s.%f'), '') AS `lease_until`, \
            COALESCE(`last_error`, '') AS `last_error`, \
            COALESCE(DATE_FORMAT(`delivered_at`, '%Y-%m-%d %H:%i:%s.%f'), '') AS `delivered_at`, \
            COALESCE(DATE_FORMAT(`exhausted_at`, '%Y-%m-%d %H:%i:%s.%f'), '') AS `exhausted_at`, \
            COALESCE(DATE_FORMAT(`cancelled_at`, '%Y-%m-%d %H:%i:%s.%f'), '') AS `cancelled_at`, \
            CASE WHEN `event_type` = 'zelyra.schedule.command' THEN \
                LEFT(COALESCE(JSON_UNQUOTE(JSON_EXTRACT(`payload`, '$.schedule_name')), ''), 128) \
                ELSE '' END AS `schedule_name`, \
            CASE WHEN `event_type` = 'zelyra.schedule.command' THEN \
                LEFT(COALESCE(JSON_UNQUOTE(JSON_EXTRACT(`payload`, '$.scheduled_at')), ''), 32) \
                ELSE '' END AS `scheduled_at`, \
            CASE WHEN `event_type` = 'zelyra.mail.send' THEN \
                LEFT(COALESCE(JSON_UNQUOTE(JSON_EXTRACT(`payload`, '$.to')), ''), 254) \
                ELSE '' END AS `recipient`, \
            CASE WHEN `event_type` = 'zelyra.mail.send' THEN \
                LEFT(COALESCE(JSON_UNQUOTE(JSON_EXTRACT(`payload`, '$.attachments[0].filename')), ''), 255) \
                ELSE '' END AS `attachment_name`, \
            COALESCE((SELECT `event_status` FROM `_zelyra_mail_delivery_events` \
                WHERE `outbox_event_id` = `_zelyra_outbox`.`event_id` \
                ORDER BY `event_at` DESC, `received_at` DESC, `fingerprint` DESC LIMIT 1), '') \
                AS `provider_status`, \
            COALESCE(DATE_FORMAT((SELECT `event_at` FROM `_zelyra_mail_delivery_events` \
                WHERE `outbox_event_id` = `_zelyra_outbox`.`event_id` \
                ORDER BY `event_at` DESC, `received_at` DESC, `fingerprint` DESC LIMIT 1), \
                '%Y-%m-%d %H:%i:%s.%f'), '') AS `provider_status_at` \
         FROM `_zelyra_outbox`{where_clause} ORDER BY `created_at` DESC, `event_id` DESC \
         LIMIT :limit OFFSET :offset"
    );
    let result = execute_mariadb_query(database_url, &rows_sql, {
        let mut params = filter_params;
        params.extend([
            ("limit".into(), QueryValue::UInt(limit as u64)),
            ("offset".into(), QueryValue::UInt(offset as u64)),
        ]);
        params
    })?;
    let events = result
        .rows
        .into_iter()
        .map(|row| {
            if row.len() != 17 {
                return Err(DatabaseError {
                    message: "database returned an invalid outbox inspection row".into(),
                });
            }
            validate_event_id(&row[0])?;
            validate_event_type(&row[1])?;
            let attempts = row[2]
                .parse::<u8>()
                .ok()
                .filter(|attempts| *attempts <= MAX_DELIVERY_ATTEMPTS)
                .ok_or_else(|| DatabaseError {
                    message: "database returned an invalid outbox attempt count".into(),
                })?;
            Ok(OutboxEventSummary {
                id: row[0].clone(),
                event_type: row[1].clone(),
                attempts,
                status: row[3].clone(),
                created_at: row[4].clone(),
                available_at: row[5].clone(),
                lease_until: (!row[6].is_empty()).then(|| row[6].clone()),
                last_error: safe_last_error(&row[7]),
                delivered_at: (!row[8].is_empty()).then(|| row[8].clone()),
                exhausted_at: (!row[9].is_empty()).then(|| row[9].clone()),
                cancelled_at: (!row[10].is_empty()).then(|| row[10].clone()),
                schedule_name: safe_schedule_name(&row[11]),
                scheduled_at: safe_schedule_time(&row[12]),
                recipient: (!row[13].is_empty()).then(|| row[13].clone()),
                attachment_name: (!row[14].is_empty()).then(|| row[14].clone()),
                provider_status: (!row[15].is_empty()).then(|| row[15].clone()),
                provider_status_at: (!row[16].is_empty()).then(|| row[16].clone()),
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(OutboxInspectionPage {
        total,
        offset,
        events,
    })
}

fn validate_project_identity(project_id: &str) -> Result<(), DatabaseError> {
    if project_id.len() != 64
        || !project_id
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return Err(DatabaseError {
            message: "schedule project identity must be a lowercase SHA-256 digest".into(),
        });
    }
    Ok(())
}

fn safe_schedule_name(value: &str) -> Option<String> {
    if value.is_empty()
        || value.len() > 128
        || !value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'.'))
    {
        return None;
    }
    Some(value.to_owned())
}

fn safe_schedule_time(value: &str) -> Option<String> {
    let bytes = value.as_bytes();
    if bytes.len() != 20
        || bytes[4] != b'-'
        || bytes[7] != b'-'
        || bytes[10] != b'T'
        || bytes[13] != b':'
        || bytes[16..] != *b":00Z"
        || ![0..4, 5..7, 8..10, 11..13, 14..16]
            .into_iter()
            .all(|range| bytes[range].iter().all(u8::is_ascii_digit))
    {
        return None;
    }
    let number = |range: std::ops::Range<usize>| {
        std::str::from_utf8(&bytes[range]).ok()?.parse::<u32>().ok()
    };
    if !(1..=12).contains(&number(5..7)?)
        || !(1..=31).contains(&number(8..10)?)
        || number(11..13)? > 23
        || number(14..16)? > 59
    {
        return None;
    }
    Some(value.to_owned())
}

fn owns_live_lease(
    transaction: &mut crate::MariaDbTransaction<'_>,
    event_id: &str,
    lease_token: &str,
) -> Result<bool, DatabaseError> {
    Ok(live_lease_attempts(transaction, event_id, lease_token)?.is_some())
}

fn live_lease_attempts(
    transaction: &mut crate::MariaDbTransaction<'_>,
    event_id: &str,
    lease_token: &str,
) -> Result<Option<u8>, DatabaseError> {
    let result = transaction.execute(&Query {
        sql: "SELECT `attempts` FROM `_zelyra_outbox` WHERE `event_id` = :event_id \
             AND `lease_token` = :lease_token AND `lease_until` > UTC_TIMESTAMP(6) \
             AND `delivered_at` IS NULL AND `exhausted_at` IS NULL \
             AND `cancelled_at` IS NULL FOR UPDATE"
            .into(),
        params: vec![
            ("event_id".into(), QueryValue::String(event_id.into())),
            ("lease_token".into(), QueryValue::String(lease_token.into())),
        ],
    })?;
    result
        .rows
        .first()
        .and_then(|row| row.first())
        .map(|attempts| {
            attempts.parse::<u8>().map_err(|_| DatabaseError {
                message: "database returned an invalid outbox attempt count".into(),
            })
        })
        .transpose()
}

fn validate_event_id(id: &str) -> Result<(), DatabaseError> {
    if id.is_empty()
        || id.len() > 128
        || !id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
    {
        return Err(DatabaseError {
            message: "outbox event id must contain 1 to 128 ASCII letters, digits, `-`, or `_`"
                .into(),
        });
    }
    Ok(())
}

fn safe_last_error(value: &str) -> Option<String> {
    match value {
        "" => None,
        "handler_failure" => Some("handler_failure".into()),
        "attempt_limit" => Some("attempt_limit".into()),
        _ => Some("unknown".into()),
    }
}

fn validate_event_type(event_type: &str) -> Result<(), DatabaseError> {
    let mut parts = event_type.split('.');
    let valid_segment = |segment: &str| {
        !segment.is_empty()
            && segment.len() <= 64
            && segment.bytes().all(|byte| {
                byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_' || byte == b'-'
            })
    };
    if event_type.len() > 128 || !parts.all(valid_segment) {
        return Err(DatabaseError {
            message:
                "outbox event type must be lowercase dot-separated ASCII names (up to 128 bytes)"
                    .into(),
        });
    }
    Ok(())
}

fn validate_lease_token(token: &str) -> Result<(), DatabaseError> {
    validate_event_id(token).map_err(|_| DatabaseError {
        message: "outbox worker lease token must be a valid event id".into(),
    })
}

fn validate_lease_duration(seconds: u64) -> Result<(), DatabaseError> {
    if !(MIN_LEASE_SECONDS..=MAX_LEASE_SECONDS).contains(&seconds) {
        return Err(DatabaseError {
            message: format!(
                "outbox lease duration must be between {MIN_LEASE_SECONDS} and {MAX_LEASE_SECONDS} seconds"
            ),
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};
    use std::env;
    use std::process::{Command, Stdio};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::Mutex;
    use std::time::{SystemTime, UNIX_EPOCH};

    static NEXT_TEST_ID: AtomicU64 = AtomicU64::new(0);
    // These integration tests share the configured MariaDB outbox. Keeping
    // their write-and-page/claim sequences serialized prevents one test from
    // changing the result set while another is asserting offset pagination
    // or claiming its event.
    static MARIADB_OUTBOX_TEST_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn event_envelope_accepts_stable_ids_names_and_json() {
        let event = OutboxEvent::new(
            "evt_01hxyz-9",
            "orders.created",
            &serde_json::json!({"order_id": 42}),
        )
        .unwrap();
        assert_eq!(event.id, "evt_01hxyz-9");
        assert_eq!(event.event_type, "orders.created");
        assert_eq!(event.payload_json, r#"{"order_id":42}"#);
    }

    #[test]
    fn event_envelope_rejects_invalid_ids_and_types() {
        let payload = serde_json::json!({});
        for id in ["", "bad id", "non/ascii-é"] {
            assert!(OutboxEvent::new(id, "orders.created", &payload).is_err());
        }
        for event_type in ["Orders.created", ".created", "orders.", "orders;drop"] {
            assert!(OutboxEvent::new("evt-1", event_type, &payload).is_err());
        }
    }

    #[test]
    fn event_envelope_enforces_payload_limit() {
        let payload = serde_json::json!({"large": "x".repeat(MAX_EVENT_PAYLOAD_BYTES)});
        assert!(OutboxEvent::new("evt-1", "test.payload", &payload)
            .unwrap_err()
            .message
            .contains(&format!("{} byte limit", MAX_EVENT_PAYLOAD_BYTES)));
    }

    #[test]
    fn lease_configuration_is_bounded_and_tokens_are_validated() {
        assert!(validate_lease_duration(MIN_LEASE_SECONDS).is_ok());
        assert!(validate_lease_duration(MAX_LEASE_SECONDS).is_ok());
        assert!(validate_lease_duration(MIN_LEASE_SECONDS - 1).is_err());
        assert!(validate_lease_duration(MAX_LEASE_SECONDS + 1).is_err());
        assert!(validate_lease_token("worker-01").is_ok());
        assert!(validate_lease_token("worker 01").is_err());
    }

    #[test]
    fn handler_registry_validates_and_rejects_duplicate_event_types() {
        let mut handlers = OutboxHandlerRegistry::default();
        handlers.register("orders.created", |_, _| Ok(())).unwrap();
        assert!(handlers.register("Orders.created", |_, _| Ok(())).is_err());
        assert!(handlers.register("orders.created", |_, _| Ok(())).is_err());
    }

    #[test]
    fn worker_with_no_registered_handlers_stays_idle_without_connecting() {
        assert_eq!(
            run_mariadb_outbox_once("", &OutboxHandlerRegistry::default(), "worker-empty", 30),
            Ok(OutboxWorkerResult::Idle)
        );
    }

    #[test]
    fn outbox_inspection_limit_is_bounded_before_database_access() {
        assert!(inspect_mariadb_outbox("", 0).is_err());
        assert!(inspect_mariadb_outbox("", MAX_OUTBOX_INSPECTION_LIMIT + 1).is_err());
        assert!(inspect_mariadb_outbox_page("", 25, MAX_OUTBOX_INSPECTION_OFFSET + 1).is_err());
        assert!(inspect_mail_tenant_page("", 0, 25, 0).is_err());
        assert!(inspect_mail_tenant_page("", 7, 0, 0).is_err());
    }

    #[test]
    fn mariadb_inspection_pages_mail_metadata_and_requeues_without_delivery() {
        let Ok(database_url) = env::var("ZELYRA_DB_TIMEOUT_TEST_URL") else {
            eprintln!("skipping MariaDB outbox inspection test: test URL is not configured");
            return;
        };
        let _guard = MARIADB_OUTBOX_TEST_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let suffix = format!(
            "{}-{}",
            std::process::id(),
            NEXT_TEST_ID.fetch_add(1, Ordering::Relaxed)
        );
        let id = format!("outbox-studio-{suffix}");
        let other_id = format!("outbox-studio-other-{suffix}");
        ensure_mariadb_outbox(&database_url).unwrap();
        let event = OutboxEvent::new(
            &id,
            "zelyra.mail.send",
            &serde_json::json!({
                "tenant_id":7,
                "account_id":"billing",
                "to":"customer@example.test",
                "subject":"Test",
                "text":"Never send this fixture",
                "attachments":[{"filename":"invoice.pdf","content_type":"application/pdf","content":"JVBERi0xLjQ="}]
            }),
        )
        .unwrap();
        let other_event = OutboxEvent::new(
            &other_id,
            "zelyra.mail.send",
            &serde_json::json!({"tenant_id":8,"account_id":"billing","to":"other@example.test"}),
        )
        .unwrap();
        crate::with_mariadb_transaction(&database_url, |transaction| {
            enqueue_mariadb_event(transaction, &event)?;
            enqueue_mariadb_event(transaction, &other_event)
        })
        .unwrap();
        let page = inspect_mariadb_outbox_page(&database_url, 200, 0).unwrap();
        let inspected = page.events.iter().find(|item| item.id == id).unwrap();
        assert_eq!(
            inspected.recipient.as_deref(),
            Some("customer@example.test")
        );
        assert_eq!(inspected.attachment_name.as_deref(), Some("invoice.pdf"));
        assert_eq!(inspected.status, "pending");
        assert!(page.total >= 2);
        let tenant_mail = inspect_mail_tenant_page(&database_url, 7, 200, 0).unwrap();
        assert_eq!(tenant_mail.total, 1);
        assert_eq!(tenant_mail.events.len(), 1);
        assert_eq!(tenant_mail.events[0].id, id);
        assert!(inspect_mail_tenant_page(&database_url, 0, 200, 0).is_err());
        let first = inspect_mariadb_outbox_page(&database_url, 1, 0).unwrap();
        let second = inspect_mariadb_outbox_page(&database_url, 1, 1).unwrap();
        assert_eq!(first.events.len(), 1);
        assert_eq!(second.events.len(), 1);
        assert_ne!(first.events[0].id, second.events[0].id);
        execute_mariadb_query(
            &database_url,
            "UPDATE `_zelyra_outbox` SET `exhausted_at` = UTC_TIMESTAMP(6), `attempts` = 8 WHERE `event_id` = :event_id",
            vec![("event_id".into(), QueryValue::String(id.clone()))],
        )
        .unwrap();
        assert!(requeue_exhausted_mariadb_event(&database_url, &id).unwrap());
        let result = execute_mariadb_query(
            &database_url,
            "SELECT `delivered_at` IS NULL, `attempts`, `exhausted_at` IS NULL FROM `_zelyra_outbox` WHERE `event_id` = :event_id",
            vec![("event_id".into(), QueryValue::String(id.clone()))],
        )
        .unwrap();
        assert_eq!(result.rows[0][1], "0");
        assert_eq!(result.rows[0][0], "1");
        assert_eq!(result.rows[0][2], "1");
        execute_mariadb_query(
            &database_url,
            "DELETE FROM `_zelyra_outbox` WHERE `event_id` IN (:event_id, :other_id)",
            vec![
                ("event_id".into(), QueryValue::String(id)),
                ("other_id".into(), QueryValue::String(other_id)),
            ],
        )
        .unwrap();
    }

    #[test]
    fn mariadb_schedule_jobs_deduplicate_cancel_and_inspect_without_payloads() {
        let Ok(database_url) = env::var("ZELYRA_DB_TIMEOUT_TEST_URL") else {
            eprintln!("skipping MariaDB schedule-job test: test URL is not configured");
            return;
        };
        let _guard = MARIADB_OUTBOX_TEST_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let suffix = format!(
            "{}-{}",
            std::process::id(),
            NEXT_TEST_ID.fetch_add(1, Ordering::Relaxed)
        );
        let id = format!("schedule-test-{suffix}");
        let pending_id = format!("schedule-pending-{suffix}");
        let foreign_id = format!("schedule-foreign-{suffix}");
        let worker_id = format!("schedule-worker-test-{suffix}");
        let project_id = "b".repeat(64);
        ensure_mariadb_outbox(&database_url).unwrap();
        let schema = crate::inspect_mariadb(&database_url).unwrap();
        assert!(
            schema
                .tables
                .iter()
                .all(|table| table.name != "_zelyra_outbox"),
            "runtime-owned outbox tables must not be treated as application schema"
        );
        let event = OutboxEvent::new(
            &id,
            SCHEDULE_JOB_EVENT_TYPE,
            &serde_json::json!({
                "project_id": project_id,
                "schedule_name": "weekly_report",
                "scheduled_at": "2026-10-17T12:00:00Z",
                "fingerprint": "a".repeat(64),
                "secret": "must never appear in inspection",
            }),
        )
        .unwrap();
        enqueue_mariadb_event_once(&database_url, &event).unwrap();
        enqueue_mariadb_event_once(&database_url, &event).unwrap();
        let pending = OutboxEvent::new(
            &pending_id,
            SCHEDULE_JOB_EVENT_TYPE,
            &serde_json::json!({
                "project_id": project_id,
                "schedule_name": "removed_schedule",
                "scheduled_at": "2026-10-17T12:01:00Z",
            }),
        )
        .unwrap();
        enqueue_mariadb_event_once(&database_url, &pending).unwrap();
        let foreign = OutboxEvent::new(
            &foreign_id,
            SCHEDULE_JOB_EVENT_TYPE,
            &serde_json::json!({
                "project_id": "c".repeat(64),
                "schedule_name": "another_project",
                "scheduled_at": "2026-10-17T12:02:00Z",
            }),
        )
        .unwrap();
        enqueue_mariadb_event_once(&database_url, &foreign).unwrap();
        cancel_pending_mariadb_schedule_jobs(&database_url, &project_id).unwrap();
        let conflicting = OutboxEvent::new(
            &id,
            SCHEDULE_JOB_EVENT_TYPE,
            &serde_json::json!({"schedule_name": "other"}),
        )
        .unwrap();
        assert!(enqueue_mariadb_event_once(&database_url, &conflicting).is_err());

        let page = inspect_mariadb_schedule_jobs_page(&database_url, &project_id, 200, 0).unwrap();
        let summary = page.events.iter().find(|item| item.id == id).unwrap();
        assert!(page.events.iter().all(|item| item.id != foreign_id));
        assert_eq!(summary.schedule_name.as_deref(), Some("weekly_report"));
        assert_eq!(
            summary.scheduled_at.as_deref(),
            Some("2026-10-17T12:00:00Z")
        );
        assert_eq!(summary.status, "cancelled");
        assert!(!requeue_exhausted_mariadb_event(&database_url, &id).unwrap());
        assert_eq!(
            page.events
                .iter()
                .find(|item| item.id == pending_id)
                .unwrap()
                .status,
            "cancelled"
        );

        let worker_event = OutboxEvent::new(
            &worker_id,
            SCHEDULE_JOB_EVENT_TYPE,
            &serde_json::json!({
                "project_id": project_id,
                "schedule_name": "weekly_report",
                "scheduled_at": "2026-10-17T12:00:00Z",
            }),
        )
        .unwrap();
        enqueue_mariadb_event_once(&database_url, &worker_event).unwrap();
        let mut handlers = OutboxHandlerRegistry::default();
        handlers
            .register(SCHEDULE_JOB_EVENT_TYPE, |_, context| {
                context.cancel();
                Ok(())
            })
            .unwrap();
        assert_eq!(
            run_mariadb_outbox_once_for_project(
                &database_url,
                &handlers,
                &format!("worker-{suffix}"),
                30,
                &project_id,
            )
            .unwrap(),
            OutboxWorkerResult::Cancelled {
                event_id: worker_id.clone(),
                attempts: 1,
            }
        );
        let page = inspect_mariadb_schedule_jobs_page(&database_url, &project_id, 200, 0).unwrap();
        assert_eq!(
            page.events
                .iter()
                .find(|item| item.id == worker_id)
                .unwrap()
                .status,
            "cancelled"
        );
        assert_eq!(
            run_mariadb_outbox_once_for_project(
                &database_url,
                &handlers,
                &format!("worker-{suffix}-again"),
                30,
                &project_id
            )
            .unwrap(),
            OutboxWorkerResult::Idle
        );
        execute_mariadb_query(
            &database_url,
            "DELETE FROM `_zelyra_outbox` WHERE `event_id` IN (:event_id, :pending_id, :foreign_id, :worker_id)",
            vec![
                ("event_id".into(), QueryValue::String(id)),
                ("pending_id".into(), QueryValue::String(pending_id)),
                ("foreign_id".into(), QueryValue::String(foreign_id)),
                ("worker_id".into(), QueryValue::String(worker_id)),
            ],
        )
        .unwrap();
    }

    #[test]
    fn outbox_inspection_redacts_unrecognized_error_values() {
        assert_eq!(safe_last_error(""), None);
        assert_eq!(
            safe_last_error("handler_failure"),
            Some("handler_failure".into())
        );
        assert_eq!(
            safe_last_error("secret\n\u{1b}[31m"),
            Some("unknown".into())
        );
    }

    #[test]
    fn schedule_inspection_rejects_untrusted_payload_metadata() {
        assert_eq!(
            safe_schedule_name("weekly_report").as_deref(),
            Some("weekly_report")
        );
        assert_eq!(safe_schedule_name("bad\u{1b}name"), None);
        assert_eq!(
            safe_schedule_time("2026-10-17T12:00:00Z").as_deref(),
            Some("2026-10-17T12:00:00Z")
        );
        assert_eq!(
            safe_schedule_time("2026-10-17T12:01:00Z").as_deref(),
            Some("2026-10-17T12:01:00Z")
        );
        assert_eq!(safe_schedule_time("2026-10-17T12:01:30Z"), None);
        assert_eq!(safe_schedule_time("2026-99-99T99:99:00Z"), None);
    }

    #[test]
    fn mandrill_delivery_events_are_tenant_bound_idempotent_and_ordered() {
        let Ok(database_url) = env::var("ZELYRA_DB_TIMEOUT_TEST_URL") else {
            eprintln!("skipping Mandrill outbox test: test URL is not configured");
            return;
        };
        let _guard = MARIADB_OUTBOX_TEST_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let suffix = format!(
            "{}-{}",
            std::process::id(),
            NEXT_TEST_ID.fetch_add(1, Ordering::Relaxed)
        );
        let event_id = format!("mandrill-{suffix}");
        ensure_mariadb_outbox(&database_url).unwrap();
        enqueue_mariadb_event_once(
            &database_url,
            &OutboxEvent::new(
                &event_id,
                "zelyra.mail.send",
                &serde_json::json!({
                    "tenant_id": 7,
                    "account_id": "billing",
                    "to": "buyer@example.test"
                }),
            )
            .unwrap(),
        )
        .unwrap();
        let delivery = |status: &str, at: i64, fingerprint: char| MandrillDeliveryEvent {
            event_id: event_id.clone(),
            tenant_id: 7,
            account_id: "billing".into(),
            recipient: "buyer@example.test".into(),
            status: status.into(),
            occurred_at_unix_seconds: at,
            fingerprint: format!(
                "{:x}",
                Sha256::digest(format!("{suffix}:{status}:{at}:{fingerprint}").as_bytes())
            ),
        };
        let delivered = delivery("delivered", 1_800_000_000, 'a');
        assert_eq!(
            record_mandrill_delivery_events(&database_url, std::slice::from_ref(&delivered))
                .unwrap(),
            1
        );
        assert_eq!(
            record_mandrill_delivery_events(&database_url, &[delivered]).unwrap(),
            1
        );
        assert_eq!(
            record_mandrill_delivery_events(
                &database_url,
                &[delivery("bounced", 1_800_000_001, 'b')]
            )
            .unwrap(),
            1
        );
        assert_eq!(
            record_mandrill_delivery_events(
                &database_url,
                &[delivery("delivered", 1_799_999_999, 'c')]
            )
            .unwrap(),
            1
        );
        let mut foreign = delivery("spam", 1_800_000_002, 'd');
        foreign.tenant_id = 8;
        let mut wrong_recipient = delivery("spam", 1_800_000_002, 'e');
        wrong_recipient.recipient = "other@example.test".into();
        assert_eq!(
            record_mandrill_delivery_events(&database_url, &[foreign, wrong_recipient]).unwrap(),
            0
        );
        let page = inspect_mail_tenant_page(&database_url, 7, 10, 0).unwrap();
        let summary = page
            .events
            .iter()
            .find(|event| event.id == event_id)
            .unwrap();
        assert_eq!(summary.provider_status.as_deref(), Some("bounced"));
        assert_eq!(
            summary.provider_status_at.as_deref(),
            Some("2027-01-15 08:00:01.000000")
        );
        crate::execute_query(
            &database_url,
            "DELETE FROM _zelyra_mail_delivery_events WHERE outbox_event_id = :event_id",
            vec![("event_id".into(), QueryValue::String(event_id.clone()))],
        )
        .unwrap();
        crate::execute_query(
            &database_url,
            "DELETE FROM _zelyra_outbox WHERE event_id = :event_id",
            vec![("event_id".into(), QueryValue::String(event_id))],
        )
        .unwrap();
    }

    #[test]
    fn mariadb_outbox_insert_commits_and_rolls_back_with_business_data() {
        let Ok(database_url) = env::var("ZELYRA_DB_TIMEOUT_TEST_URL") else {
            eprintln!("skipping MariaDB outbox transaction test: test URL is not configured");
            return;
        };
        let _guard = MARIADB_OUTBOX_TEST_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let suffix = format!(
            "{}-{}",
            std::process::id(),
            NEXT_TEST_ID.fetch_add(1, Ordering::Relaxed)
        );
        let committed_id = format!("outbox-commit-{suffix}");
        let rolled_back_id = format!("outbox-rollback-{suffix}");
        ensure_mariadb_outbox(&database_url).unwrap();
        execute_mariadb_query(
            &database_url,
            "CREATE TABLE IF NOT EXISTS `_zelyra_outbox_atomicity_test` (\
                `event_id` VARCHAR(128) CHARACTER SET ascii COLLATE ascii_bin NOT NULL PRIMARY KEY,\
                `value` VARCHAR(32) NOT NULL\
            ) ENGINE=InnoDB",
            Vec::new(),
        )
        .unwrap();

        let event = OutboxEvent::new(
            &committed_id,
            "orders.created",
            &serde_json::json!({"order_id": 1}),
        )
        .unwrap();
        crate::with_mariadb_transaction(&database_url, |transaction| {
            transaction.execute(&Query {
                sql: "INSERT INTO `_zelyra_outbox_atomicity_test` (`event_id`, `value`) VALUES (:event_id, 'committed')".into(),
                params: vec![("event_id".into(), QueryValue::String(committed_id.clone()))],
            })?;
            enqueue_mariadb_event(transaction, &event)
        })
        .unwrap();

        let rollback_event = OutboxEvent::new(
            &rolled_back_id,
            "orders.created",
            &serde_json::json!({"order_id": 2}),
        )
        .unwrap();
        let rollback: Result<(), DatabaseError> = crate::with_mariadb_transaction(
            &database_url,
            |transaction| {
                transaction.execute(&Query {
                sql: "INSERT INTO `_zelyra_outbox_atomicity_test` (`event_id`, `value`) VALUES (:event_id, 'rolled-back')".into(),
                params: vec![("event_id".into(), QueryValue::String(rolled_back_id.clone()))],
            })?;
                enqueue_mariadb_event(transaction, &rollback_event)?;
                Err(DatabaseError {
                    message: "intentional rollback for outbox test".into(),
                })
            },
        );
        assert!(rollback.is_err());

        for (id, expected) in [(&committed_id, "1"), (&rolled_back_id, "0")] {
            for table in ["_zelyra_outbox_atomicity_test", "_zelyra_outbox"] {
                let result = execute_mariadb_query(
                    &database_url,
                    &format!(
                        "SELECT COUNT(*) AS `count` FROM `{table}` WHERE `event_id` = :event_id"
                    ),
                    vec![("event_id".into(), QueryValue::String(id.clone()))],
                )
                .unwrap();
                assert_eq!(
                    result.rows[0][0], expected,
                    "unexpected {table} count for {id}"
                );
            }
        }

        let mut claim = claim_mariadb_event(&database_url, "worker-first", 30)
            .unwrap()
            .expect("committed event should be claimable");
        assert_eq!(claim.event.id, committed_id);
        assert_eq!(claim.attempts, 1);
        assert!(!acknowledge_mariadb_event(&database_url, &committed_id, "worker-stale").unwrap());
        assert!(fail_mariadb_event(&database_url, &committed_id, &claim.lease_token).unwrap());

        for expected_attempt in 2..=MAX_DELIVERY_ATTEMPTS {
            execute_mariadb_query(
                &database_url,
                "UPDATE `_zelyra_outbox` SET `available_at` = UTC_TIMESTAMP(6) WHERE `event_id` = :event_id",
                vec![("event_id".into(), QueryValue::String(committed_id.clone()))],
            )
            .unwrap();
            claim = claim_mariadb_event(&database_url, &format!("worker-{expected_attempt}"), 30)
                .unwrap()
                .expect("failed event should become claimable after its retry time");
            assert_eq!(claim.attempts, expected_attempt);
            assert!(fail_mariadb_event(&database_url, &committed_id, &claim.lease_token).unwrap());
        }
        assert!(claim_mariadb_event(&database_url, "worker-exhausted", 30)
            .unwrap()
            .is_none());
        assert!(requeue_exhausted_mariadb_event(&database_url, &committed_id).unwrap());
        let recovered = claim_mariadb_event(&database_url, "worker-recovered", 30)
            .unwrap()
            .expect("operator-released event should be claimable");
        assert_eq!(recovered.attempts, 1);
        assert!(
            acknowledge_mariadb_event(&database_url, &committed_id, &recovered.lease_token)
                .unwrap()
        );
        assert!(
            !acknowledge_mariadb_event(&database_url, &committed_id, &recovered.lease_token)
                .unwrap()
        );

        let race_id = format!("outbox-race-{suffix}");
        let race_event = OutboxEvent::new(
            &race_id,
            "orders.created",
            &serde_json::json!({"order_id": 3}),
        )
        .unwrap();
        crate::with_mariadb_transaction(&database_url, |transaction| {
            enqueue_mariadb_event(transaction, &race_event)
        })
        .unwrap();
        let (first, second) = std::thread::scope(|scope| {
            let first_url = database_url.clone();
            let second_url = database_url.clone();
            let first = scope.spawn(move || claim_mariadb_event(&first_url, "worker-race-a", 30));
            let second = scope.spawn(move || claim_mariadb_event(&second_url, "worker-race-b", 30));
            (first.join().unwrap(), second.join().unwrap())
        });
        let claims = [first.unwrap(), second.unwrap()]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>();
        assert_eq!(claims.len(), 1, "one active claim must win the race");
        assert_eq!(claims[0].event.id, race_id);
        assert!(
            renew_mariadb_event_lease(&database_url, &race_id, &claims[0].lease_token, 60).unwrap()
        );
        let lease_before_short_renewal = execute_mariadb_query(
            &database_url,
            "SELECT `lease_until` FROM `_zelyra_outbox` WHERE `event_id` = :event_id",
            vec![("event_id".into(), QueryValue::String(race_id.clone()))],
        )
        .unwrap()
        .rows[0][0]
            .clone();
        assert!(
            renew_mariadb_event_lease(&database_url, &race_id, &claims[0].lease_token, 5).unwrap()
        );
        let lease_after_short_renewal = execute_mariadb_query(
            &database_url,
            "SELECT `lease_until` FROM `_zelyra_outbox` WHERE `event_id` = :event_id",
            vec![("event_id".into(), QueryValue::String(race_id.clone()))],
        )
        .unwrap()
        .rows[0][0]
            .clone();
        assert_eq!(lease_after_short_renewal, lease_before_short_renewal);
        execute_mariadb_query(
            &database_url,
            "UPDATE `_zelyra_outbox` SET `lease_until` = DATE_SUB(UTC_TIMESTAMP(6), INTERVAL 1 SECOND) WHERE `event_id` = :event_id",
            vec![("event_id".into(), QueryValue::String(race_id.clone()))],
        )
        .unwrap();
        assert!(
            !renew_mariadb_event_lease(&database_url, &race_id, &claims[0].lease_token, 60)
                .unwrap()
        );
        let reclaimed = claim_mariadb_event(&database_url, "worker-race-recovered", 30)
            .unwrap()
            .expect("expired lease should be claimable again");
        assert_eq!(reclaimed.event.id, race_id);
        assert_eq!(reclaimed.attempts, 2);
        assert!(
            !acknowledge_mariadb_event(&database_url, &race_id, &claims[0].lease_token).unwrap()
        );
        assert!(
            acknowledge_mariadb_event(&database_url, &race_id, &reclaimed.lease_token).unwrap()
        );

        let worker_id = format!("outbox-worker-{suffix}");
        let unhandled_id = format!("outbox-unhandled-{suffix}");
        let unhandled_event = OutboxEvent::new(
            &unhandled_id,
            "worker.unregistered",
            &serde_json::json!({"ready": false}),
        )
        .unwrap();
        let worker_event = OutboxEvent::new(
            &worker_id,
            "worker.test",
            &serde_json::json!({"ready": true}),
        )
        .unwrap();
        crate::with_mariadb_transaction(&database_url, |transaction| {
            enqueue_mariadb_event(transaction, &unhandled_event)?;
            enqueue_mariadb_event(transaction, &worker_event)
        })
        .unwrap();
        let mut handlers = OutboxHandlerRegistry::default();
        let expected_worker_id = worker_id.clone();
        handlers
            .register("worker.test", move |event, context| {
                assert_eq!(event.id, expected_worker_id);
                assert!(context.renew_lease().unwrap());
                Ok(())
            })
            .unwrap();
        assert_eq!(
            run_mariadb_outbox_once(&database_url, &handlers, "worker-once", 30).unwrap(),
            OutboxWorkerResult::Delivered {
                event_id: worker_id.clone(),
                attempts: 1
            }
        );
        let unhandled = inspect_mariadb_outbox(&database_url, MAX_OUTBOX_INSPECTION_LIMIT)
            .unwrap()
            .into_iter()
            .find(|summary| summary.id == unhandled_id)
            .expect("unregistered event should remain visible");
        assert_eq!(unhandled.attempts, 0);
        assert_eq!(unhandled.status, "pending");

        execute_mariadb_query(
            &database_url,
            "DELETE FROM `_zelyra_outbox_atomicity_test` WHERE `event_id` IN (:committed_id, :rolled_back_id)",
            vec![
                ("committed_id".into(), QueryValue::String(committed_id.clone())),
                ("rolled_back_id".into(), QueryValue::String(rolled_back_id.clone())),
            ],
        )
        .unwrap();
        execute_mariadb_query(
            &database_url,
            "DELETE FROM `_zelyra_outbox` WHERE `event_id` IN (:committed_id, :rolled_back_id, :race_id, :worker_id, :unhandled_id)",
            vec![
                ("committed_id".into(), QueryValue::String(committed_id)),
                ("rolled_back_id".into(), QueryValue::String(rolled_back_id)),
                ("race_id".into(), QueryValue::String(race_id)),
                ("worker_id".into(), QueryValue::String(worker_id)),
                ("unhandled_id".into(), QueryValue::String(unhandled_id)),
            ],
        )
        .unwrap();
    }

    #[test]
    #[ignore = "requires ZELYRA_TEST_DATABASE_URL pointing to a disposable PostgreSQL database"]
    fn postgres_outbox_transactions_retries_and_crash_recovery() {
        let database_url = env::var("ZELYRA_TEST_DATABASE_URL")
            .expect("disposable PostgreSQL database URL required");
        if let Ok(event_type) = env::var("ZELYRA_OUTBOX_CRASH_EVENT_TYPE") {
            let mut handlers = OutboxHandlerRegistry::default();
            handlers
                .register(event_type, |_, _| std::process::abort())
                .unwrap();
            let _ = run_mariadb_outbox_once(&database_url, &handlers, "outbox-crash-child", 30);
            panic!("crash-injection handler unexpectedly returned");
        }

        let suffix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock after epoch")
            .as_nanos();
        let effect_table = format!("zelyra_outbox_pg_effect_{suffix}");
        ensure_mariadb_outbox(&database_url).unwrap();
        let inspected_schema = crate::inspect_postgres(&database_url).unwrap();
        assert!(
            inspected_schema
                .tables
                .iter()
                .all(|table| table.name != "_zelyra_outbox"),
            "the runtime-owned outbox must not appear in application schema inspection"
        );
        crate::execute_query(
            &database_url,
            &format!(
                "CREATE TABLE {effect_table} (event_id VARCHAR(128) PRIMARY KEY NOT NULL, value TEXT NOT NULL)"
            ),
            Vec::new(),
        )
        .unwrap();
        struct Cleanup<'a> {
            database_url: &'a str,
            effect_table: String,
            event_ids: Vec<String>,
        }
        impl Drop for Cleanup<'_> {
            fn drop(&mut self) {
                for event_id in &self.event_ids {
                    let _ = crate::execute_query(
                        self.database_url,
                        "DELETE FROM \"_zelyra_outbox\" WHERE event_id = :event_id",
                        vec![("event_id".into(), QueryValue::String(event_id.clone()))],
                    );
                }
                let _ = crate::execute_query(
                    self.database_url,
                    &format!("DROP TABLE IF EXISTS {}", self.effect_table),
                    Vec::new(),
                );
            }
        }
        let mut cleanup = Cleanup {
            database_url: &database_url,
            effect_table: effect_table.clone(),
            event_ids: Vec::new(),
        };

        let committed = OutboxEvent::new(
            format!("outbox-pg-commit-{suffix}"),
            "test.postgres.commit",
            &serde_json::json!({"value": "committed"}),
        )
        .unwrap();
        cleanup.event_ids.push(committed.id.clone());
        crate::with_decision_transaction(&database_url, |transaction| {
            transaction.execute(&Query {
                sql: format!(
                    "INSERT INTO {effect_table} (event_id, value) VALUES (:event_id, 'committed')"
                ),
                params: vec![("event_id".into(), QueryValue::String(committed.id.clone()))],
            })?;
            enqueue_postgres_event(transaction, &committed)
        })
        .unwrap();
        let committed_counts = crate::execute_query(
            &database_url,
            &format!(
                "SELECT (SELECT COUNT(*) FROM {effect_table} WHERE event_id = :event_id), \
                 (SELECT COUNT(*) FROM \"_zelyra_outbox\" WHERE event_id = :event_id)"
            ),
            vec![("event_id".into(), QueryValue::String(committed.id.clone()))],
        )
        .unwrap();
        assert_eq!(committed_counts.rows[0], ["1".to_owned(), "1".to_owned()]);

        let rolled_back = OutboxEvent::new(
            format!("outbox-pg-rollback-{suffix}"),
            "test.postgres.rollback",
            &serde_json::json!({"value": "rolled-back"}),
        )
        .unwrap();
        cleanup.event_ids.push(rolled_back.id.clone());
        let rolled_back_result = crate::with_decision_transaction::<()>(
            &database_url,
            |transaction| {
                transaction.execute(&Query {
                    sql: format!("INSERT INTO {effect_table} (event_id, value) VALUES (:event_id, 'rolled-back')"),
                    params: vec![("event_id".into(), QueryValue::String(rolled_back.id.clone()))],
                })?;
                enqueue_postgres_event(transaction, &rolled_back)?;
                Err(DatabaseError {
                    message: "injected PostgreSQL outbox rollback".into(),
                })
            },
        );
        assert!(rolled_back_result.is_err());
        let rolled_back_counts = crate::execute_query(
            &database_url,
            &format!(
                "SELECT (SELECT COUNT(*) FROM {effect_table} WHERE event_id = :event_id), \
                 (SELECT COUNT(*) FROM \"_zelyra_outbox\" WHERE event_id = :event_id)"
            ),
            vec![(
                "event_id".into(),
                QueryValue::String(rolled_back.id.clone()),
            )],
        )
        .unwrap();
        assert_eq!(rolled_back_counts.rows[0], ["0".to_owned(), "0".to_owned()]);

        let stable = OutboxEvent::new(
            format!("outbox-pg-once-{suffix}"),
            "test.postgres.once",
            &serde_json::json!({"key": suffix.to_string()}),
        )
        .unwrap();
        cleanup.event_ids.push(stable.id.clone());
        enqueue_mariadb_event_once(&database_url, &stable).unwrap();
        enqueue_mariadb_event_once(&database_url, &stable).unwrap();
        let collision = OutboxEvent::new(
            &stable.id,
            &stable.event_type,
            &serde_json::json!({"key": "different"}),
        )
        .unwrap();
        assert!(enqueue_mariadb_event_once(&database_url, &collision).is_err());

        let worker_event = OutboxEvent::new(
            format!("outbox-pg-worker-{suffix}"),
            "test.postgres.worker",
            &serde_json::json!({"ready": true}),
        )
        .unwrap();
        cleanup.event_ids.push(worker_event.id.clone());
        enqueue_mariadb_event_once(&database_url, &worker_event).unwrap();
        let worker_event_id = worker_event.id.clone();
        let mut handlers = OutboxHandlerRegistry::default();
        handlers
            .register(worker_event.event_type.clone(), move |event, context| {
                assert_eq!(event.id, worker_event_id);
                assert!(context.renew_lease().unwrap());
                Ok(())
            })
            .unwrap();
        assert_eq!(
            run_mariadb_outbox_once(&database_url, &handlers, "outbox-pg-worker", 30).unwrap(),
            OutboxWorkerResult::Delivered {
                event_id: worker_event.id.clone(),
                attempts: 1,
            }
        );

        let race_event = OutboxEvent::new(
            format!("outbox-pg-race-{suffix}"),
            "test.postgres.race",
            &serde_json::json!({"race": true}),
        )
        .unwrap();
        cleanup.event_ids.push(race_event.id.clone());
        enqueue_event_once(&database_url, &race_event).unwrap();
        let race_types = vec![race_event.event_type.clone()];
        let (first, second) = std::thread::scope(|scope| {
            let first_url = database_url.clone();
            let second_url = database_url.clone();
            let first_types = race_types.clone();
            let second_types = race_types.clone();
            let first = scope.spawn(move || {
                claim_mariadb_event_for_types(
                    &first_url,
                    "outbox-pg-race-first",
                    30,
                    Some(&first_types),
                    None,
                )
            });
            let second = scope.spawn(move || {
                claim_mariadb_event_for_types(
                    &second_url,
                    "outbox-pg-race-second",
                    30,
                    Some(&second_types),
                    None,
                )
            });
            (first.join().unwrap(), second.join().unwrap())
        });
        let race_claims = [first.unwrap(), second.unwrap()]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>();
        assert_eq!(race_claims.len(), 1, "one PostgreSQL claim must win");
        assert_eq!(race_claims[0].event.id, race_event.id);
        assert!(acknowledge_mariadb_event(
            &database_url,
            &race_event.id,
            &race_claims[0].lease_token,
        )
        .unwrap());

        let retry = OutboxEvent::new(
            format!("outbox-pg-retry-{suffix}"),
            "test.postgres.retry",
            &serde_json::json!({"retry": true}),
        )
        .unwrap();
        cleanup.event_ids.push(retry.id.clone());
        enqueue_mariadb_event_once(&database_url, &retry).unwrap();
        let retry_types = vec![retry.event_type.clone()];
        let mut claim = claim_mariadb_event_for_types(
            &database_url,
            "outbox-pg-retry-first",
            30,
            Some(&retry_types),
            None,
        )
        .unwrap()
        .expect("PostgreSQL retry event should be claimable");
        assert!(fail_mariadb_event(&database_url, &retry.id, &claim.lease_token).unwrap());
        for expected_attempt in 2..=MAX_DELIVERY_ATTEMPTS {
            crate::execute_query(
                &database_url,
                "UPDATE \"_zelyra_outbox\" SET available_at = CURRENT_TIMESTAMP WHERE event_id = :event_id",
                vec![("event_id".into(), QueryValue::String(retry.id.clone()))],
            )
            .unwrap();
            claim = claim_mariadb_event_for_types(
                &database_url,
                &format!("outbox-pg-retry-{expected_attempt}"),
                30,
                Some(&retry_types),
                None,
            )
            .unwrap()
            .expect("PostgreSQL failed event should become claimable");
            assert_eq!(claim.attempts, expected_attempt);
            assert!(fail_mariadb_event(&database_url, &retry.id, &claim.lease_token).unwrap());
        }
        assert!(claim_mariadb_event_for_types(
            &database_url,
            "outbox-pg-retry-exhausted",
            30,
            Some(&retry_types),
            None,
        )
        .unwrap()
        .is_none());
        assert!(requeue_exhausted_mariadb_event(&database_url, &retry.id).unwrap());

        let crash = OutboxEvent::new(
            format!("outbox-pg-crash-{suffix}"),
            format!("test.postgres.crash{suffix}"),
            &serde_json::json!({"crash": true}),
        )
        .unwrap();
        cleanup.event_ids.push(crash.id.clone());
        enqueue_mariadb_event_once(&database_url, &crash).unwrap();
        let crash_status = Command::new(env::current_exe().expect("test executable path"))
            .args([
                "--exact",
                "outbox::tests::postgres_outbox_transactions_retries_and_crash_recovery",
                "--ignored",
            ])
            .env("ZELYRA_OUTBOX_CRASH_EVENT_TYPE", &crash.event_type)
            .env("ZELYRA_TEST_DATABASE_URL", &database_url)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .expect("PostgreSQL outbox crash child should start");
        assert!(
            !crash_status.success(),
            "crash handler must abort the child"
        );
        crate::execute_query(
            &database_url,
            "UPDATE \"_zelyra_outbox\" SET lease_until = CURRENT_TIMESTAMP - INTERVAL '1 second' WHERE event_id = :event_id",
            vec![("event_id".into(), QueryValue::String(crash.id.clone()))],
        )
        .unwrap();
        let crash_types = vec![crash.event_type.clone()];
        let recovered = claim_mariadb_event_for_types(
            &database_url,
            "outbox-pg-crash-recovered",
            30,
            Some(&crash_types),
            None,
        )
        .unwrap()
        .expect("expired PostgreSQL lease should be reclaimed after process crash");
        assert_eq!(recovered.event.id, crash.id);
        assert_eq!(recovered.attempts, 2);
        assert!(acknowledge_mariadb_event(
            &database_url,
            &recovered.event.id,
            &recovered.lease_token,
        )
        .unwrap());

        let project_id = "a".repeat(64);
        let schedule_event = OutboxEvent::new(
            format!("outbox-pg-schedule-{suffix}"),
            SCHEDULE_JOB_EVENT_TYPE,
            &serde_json::json!({
                "project_id": project_id,
                "schedule_name": "daily_report",
                "scheduled_at": "2026-11-28T14:30:00Z",
                "fingerprint": "b".repeat(64),
            }),
        )
        .unwrap();
        cleanup.event_ids.push(schedule_event.id.clone());
        enqueue_event_once(&database_url, &schedule_event).unwrap();
        let schedule_page = inspect_schedule_jobs_page(&database_url, &project_id, 25, 0).unwrap();
        let scheduled = schedule_page
            .events
            .iter()
            .find(|event| event.id == schedule_event.id)
            .expect("PostgreSQL schedule metadata should be inspectable");
        assert_eq!(scheduled.schedule_name.as_deref(), Some("daily_report"));
        assert_eq!(
            scheduled.scheduled_at.as_deref(),
            Some("2026-11-28T14:30:00Z")
        );
        cancel_pending_schedule_jobs(&database_url, &project_id).unwrap();
        let cancelled = inspect_outbox_page(&database_url, 200, 0)
            .unwrap()
            .events
            .into_iter()
            .find(|event| event.id == schedule_event.id)
            .expect("cancelled PostgreSQL schedule should remain inspectable");
        assert_eq!(cancelled.status, "cancelled");

        let inspected = inspect_mariadb_outbox_page(&database_url, 200, 0).unwrap();
        assert!(inspected
            .events
            .iter()
            .any(|event| { event.id == worker_event.id && event.status == "delivered" }));
        drop(cleanup);
    }
}
