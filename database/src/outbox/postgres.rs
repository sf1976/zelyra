//! PostgreSQL backend for the durable outbox.
use super::*;
use crate::{execute_query, with_decision_transaction, DecisionTransaction};

const TABLE: &str = "\"_zelyra_outbox\"";

pub(super) fn ensure(database_url: &str) -> Result<(), DatabaseError> {
    execute_query(
        database_url,
        &format!(
            "CREATE TABLE IF NOT EXISTS {TABLE} (\
                event_id VARCHAR(128) PRIMARY KEY, \
                event_type VARCHAR(128) NOT NULL, \
                payload TEXT NOT NULL CHECK (jsonb_typeof(payload::jsonb) IS NOT NULL), \
                created_at TIMESTAMPTZ(6) NOT NULL DEFAULT CURRENT_TIMESTAMP, \
                attempts SMALLINT NOT NULL DEFAULT 0 CHECK (attempts BETWEEN 0 AND {MAX_DELIVERY_ATTEMPTS}), \
                available_at TIMESTAMPTZ(6) NOT NULL DEFAULT CURRENT_TIMESTAMP, \
                lease_token VARCHAR(128), \
                lease_until TIMESTAMPTZ(6), \
                last_error VARCHAR(512), \
                delivered_at TIMESTAMPTZ(6), \
                exhausted_at TIMESTAMPTZ(6), \
                cancelled_at TIMESTAMPTZ(6)\
            )"
        ),
        Vec::new(),
    )?;
    execute_query(
        database_url,
        &format!("ALTER TABLE {TABLE} ADD COLUMN IF NOT EXISTS exhausted_at TIMESTAMPTZ(6)"),
        Vec::new(),
    )?;
    execute_query(
        database_url,
        &format!("ALTER TABLE {TABLE} ADD COLUMN IF NOT EXISTS cancelled_at TIMESTAMPTZ(6)"),
        Vec::new(),
    )?;
    execute_query(
        database_url,
        "CREATE INDEX IF NOT EXISTS idx_zelyra_outbox_pending ON _zelyra_outbox (delivered_at, available_at, created_at)",
        Vec::new(),
    )?;
    execute_query(
        database_url,
        "CREATE TABLE IF NOT EXISTS _zelyra_mail_delivery_events (\
            fingerprint CHAR(64) PRIMARY KEY, \
            outbox_event_id VARCHAR(128) NOT NULL, \
            event_status VARCHAR(16) NOT NULL, \
            event_at TIMESTAMPTZ(6) NOT NULL, \
            received_at TIMESTAMPTZ(6) NOT NULL DEFAULT CURRENT_TIMESTAMP\
        )",
        Vec::new(),
    )?;
    execute_query(
        database_url,
        "CREATE INDEX IF NOT EXISTS idx_zelyra_mail_delivery_event ON _zelyra_mail_delivery_events (outbox_event_id, event_at)",
        Vec::new(),
    )?;
    execute_query(
        database_url,
        "CREATE INDEX IF NOT EXISTS idx_zelyra_mail_delivery_received ON _zelyra_mail_delivery_events (received_at)",
        Vec::new(),
    )?;
    Ok(())
}

pub(super) fn enqueue(
    transaction: &mut DecisionTransaction<'_>,
    event: &OutboxEvent,
) -> Result<(), DatabaseError> {
    validate_event(event)?;
    transaction.execute(&Query {
        sql: "INSERT INTO \"_zelyra_outbox\" (event_id, event_type, payload, created_at, available_at) \
              VALUES (:event_id, :event_type, :payload, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP)"
            .into(),
        params: event_params(event),
    })?;
    Ok(())
}

pub(super) fn enqueue_once(database_url: &str, event: &OutboxEvent) -> Result<(), DatabaseError> {
    validate_event(event)?;
    with_decision_transaction(database_url, |transaction| {
        transaction.execute(&Query {
            sql: "INSERT INTO \"_zelyra_outbox\" (event_id, event_type, payload, created_at, available_at) \
                  VALUES (:event_id, :event_type, :payload, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP) \
                  ON CONFLICT (event_id) DO NOTHING"
                .into(),
            params: event_params(event),
        })?;
        let result = transaction.execute(&Query {
            sql: "SELECT event_type, payload FROM \"_zelyra_outbox\" WHERE event_id = :event_id FOR UPDATE".into(),
            params: vec![("event_id".into(), QueryValue::String(event.id.clone()))],
        })?;
        let Some(row) = result.rows.first() else {
            return Err(error(
                "database did not retain the deterministic outbox event",
            ));
        };
        if row.len() != 2 || row[0] != event.event_type || row[1] != event.payload_json {
            return Err(error(
                "deterministic outbox event ID is already bound to different event data",
            ));
        }
        Ok(())
    })
}

pub(super) fn claim(
    database_url: &str,
    lease_token: &str,
    lease_seconds: u64,
    event_types: Option<&[String]>,
    project_id: Option<&str>,
) -> Result<Option<ClaimedOutboxEvent>, DatabaseError> {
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
    let mut params = Vec::new();
    let mut filters = String::new();
    if let Some(types) = event_types {
        let placeholders = types
            .iter()
            .enumerate()
            .map(|(index, event_type)| {
                params.push((
                    format!("event_type_{index}"),
                    QueryValue::String(event_type.clone()),
                ));
                format!(":event_type_{index}")
            })
            .collect::<Vec<_>>()
            .join(", ");
        filters.push_str(&format!(" AND event_type IN ({placeholders})"));
    }
    if let Some(project_id) = project_id {
        filters.push_str(" AND payload::jsonb ->> 'project_id' = :project_id");
        params.push(("project_id".into(), QueryValue::String(project_id.into())));
    }

    with_decision_transaction(database_url, |transaction| {
        let terminal = transaction.execute(&Query {
            sql: format!(
                "SELECT event_id FROM {TABLE} WHERE delivered_at IS NULL AND exhausted_at IS NULL \
                 AND cancelled_at IS NULL AND attempts >= {MAX_DELIVERY_ATTEMPTS} \
                 AND (lease_until IS NULL OR lease_until <= CURRENT_TIMESTAMP) {filters} \
                 ORDER BY available_at, created_at, event_id LIMIT 1 FOR UPDATE SKIP LOCKED"
            ),
            params: params.clone(),
        })?;
        if let Some(event_id) = terminal.rows.first().and_then(|row| row.first()) {
            transaction.execute(&Query {
                sql: format!(
                    "UPDATE {TABLE} SET exhausted_at = CURRENT_TIMESTAMP, last_error = 'attempt_limit' \
                     WHERE event_id = :event_id AND delivered_at IS NULL AND exhausted_at IS NULL \
                       AND cancelled_at IS NULL"
                ),
                params: vec![("event_id".into(), QueryValue::String(event_id.clone()))],
            })?;
        }
        let mut due_params = params;
        let result = transaction.execute(&Query {
            sql: format!(
                "SELECT event_id, event_type, payload, attempts FROM {TABLE} \
                 WHERE delivered_at IS NULL AND exhausted_at IS NULL AND cancelled_at IS NULL \
                   AND attempts < {MAX_DELIVERY_ATTEMPTS} AND available_at <= CURRENT_TIMESTAMP \
                   AND (lease_until IS NULL OR lease_until <= CURRENT_TIMESTAMP) {filters} \
                 ORDER BY available_at, created_at, event_id LIMIT 1 FOR UPDATE SKIP LOCKED"
            ),
            params: std::mem::take(&mut due_params),
        })?;
        let Some(row) = result.rows.first() else {
            return Ok(None);
        };
        if row.len() != 4 {
            return Err(error("database returned an invalid outbox claim row"));
        }
        let event = OutboxEvent {
            id: row[0].clone(),
            event_type: row[1].clone(),
            payload_json: row[2].clone(),
        };
        validate_event(&event)?;
        let attempts = row[3]
            .parse::<u8>()
            .ok()
            .filter(|attempts| *attempts < MAX_DELIVERY_ATTEMPTS)
            .ok_or_else(|| error("database returned an invalid outbox attempt count"))?
            + 1;
        transaction.execute(&Query {
            sql: format!(
                "UPDATE {TABLE} SET lease_token = :lease_token, \
                 lease_until = CURRENT_TIMESTAMP + (:lease_seconds * INTERVAL '1 second'), \
                 attempts = :attempts, last_error = NULL \
                 WHERE event_id = :event_id AND delivered_at IS NULL AND cancelled_at IS NULL"
            ),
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

pub(super) fn acknowledge(
    database_url: &str,
    event_id: &str,
    lease_token: &str,
) -> Result<bool, DatabaseError> {
    validate_event_id(event_id)?;
    validate_lease_token(lease_token)?;
    with_decision_transaction(database_url, |transaction| {
        if !owns_live_lease(transaction, event_id, lease_token)? {
            return Ok(false);
        }
        transaction.execute(&Query {
            sql: format!(
                "UPDATE {TABLE} SET delivered_at = CURRENT_TIMESTAMP, lease_token = NULL, \
                 lease_until = NULL, last_error = NULL WHERE event_id = :event_id \
                   AND lease_token = :lease_token AND lease_until > CURRENT_TIMESTAMP \
                   AND cancelled_at IS NULL"
            ),
            params: event_params_for_lease(event_id, lease_token),
        })?;
        count_one(
            transaction,
            &format!(
                "SELECT COUNT(*) AS count FROM {TABLE} WHERE event_id = :event_id \
             AND delivered_at IS NOT NULL AND lease_token IS NULL"
            ),
            vec![("event_id".into(), QueryValue::String(event_id.into()))],
        )
    })
}

pub(super) fn renew(
    database_url: &str,
    event_id: &str,
    lease_token: &str,
    lease_seconds: u64,
) -> Result<bool, DatabaseError> {
    validate_event_id(event_id)?;
    validate_lease_token(lease_token)?;
    validate_lease_duration(lease_seconds)?;
    with_decision_transaction(database_url, |transaction| {
        if !owns_live_lease(transaction, event_id, lease_token)? {
            return Ok(false);
        }
        transaction.execute(&Query {
            sql: format!(
                "UPDATE {TABLE} SET lease_until = GREATEST(lease_until, CURRENT_TIMESTAMP + \
                 (:lease_seconds * INTERVAL '1 second')) WHERE event_id = :event_id \
                   AND lease_token = :lease_token AND lease_until > CURRENT_TIMESTAMP \
                   AND delivered_at IS NULL AND exhausted_at IS NULL AND cancelled_at IS NULL"
            ),
            params: vec![
                ("lease_seconds".into(), QueryValue::UInt(lease_seconds)),
                ("event_id".into(), QueryValue::String(event_id.into())),
                ("lease_token".into(), QueryValue::String(lease_token.into())),
            ],
        })?;
        count_one(
            transaction,
            &format!(
                "SELECT COUNT(*) AS count FROM {TABLE} WHERE event_id = :event_id \
                 AND lease_token = :lease_token AND lease_until > CURRENT_TIMESTAMP \
                 AND delivered_at IS NULL AND exhausted_at IS NULL AND cancelled_at IS NULL"
            ),
            event_params_for_lease(event_id, lease_token),
        )
    })
}

pub(super) fn fail(
    database_url: &str,
    event_id: &str,
    lease_token: &str,
) -> Result<bool, DatabaseError> {
    validate_event_id(event_id)?;
    validate_lease_token(lease_token)?;
    with_decision_transaction(database_url, |transaction| {
        let Some(attempts) = live_lease_attempts(transaction, event_id, lease_token)? else {
            return Ok(false);
        };
        if attempts >= MAX_DELIVERY_ATTEMPTS {
            transaction.execute(&Query {
                sql: format!(
                    "UPDATE {TABLE} SET exhausted_at = CURRENT_TIMESTAMP, lease_token = NULL, \
                     lease_until = NULL, last_error = 'attempt_limit' WHERE event_id = :event_id \
                       AND lease_token = :lease_token AND lease_until > CURRENT_TIMESTAMP \
                       AND cancelled_at IS NULL"
                ),
                params: event_params_for_lease(event_id, lease_token),
            })?;
        } else {
            let exponent = u32::from(attempts.saturating_sub(1));
            let retry_seconds = RETRY_BASE_SECONDS
                .saturating_mul(1_u64.checked_shl(exponent).unwrap_or(u64::MAX))
                .min(RETRY_MAX_SECONDS);
            transaction.execute(&Query {
                sql: format!(
                    "UPDATE {TABLE} SET available_at = CURRENT_TIMESTAMP + \
                     (:retry_seconds * INTERVAL '1 second'), lease_token = NULL, lease_until = NULL, \
                     last_error = 'handler_failure' WHERE event_id = :event_id \
                       AND lease_token = :lease_token AND lease_until > CURRENT_TIMESTAMP \
                       AND cancelled_at IS NULL"
                ),
                params: vec![
                    ("retry_seconds".into(), QueryValue::UInt(retry_seconds)),
                    ("event_id".into(), QueryValue::String(event_id.into())),
                    ("lease_token".into(), QueryValue::String(lease_token.into())),
                ],
            })?;
        }
        count_one(
            transaction,
            &format!(
                "SELECT COUNT(*) AS count FROM {TABLE} WHERE event_id = :event_id \
                 AND lease_token IS NULL AND delivered_at IS NULL AND cancelled_at IS NULL"
            ),
            vec![("event_id".into(), QueryValue::String(event_id.into()))],
        )
    })
}

pub(super) fn cancel(
    database_url: &str,
    event_id: &str,
    lease_token: &str,
) -> Result<bool, DatabaseError> {
    validate_event_id(event_id)?;
    validate_lease_token(lease_token)?;
    with_decision_transaction(database_url, |transaction| {
        if !owns_live_lease(transaction, event_id, lease_token)? {
            return Ok(false);
        }
        transaction.execute(&Query {
            sql: format!(
                "UPDATE {TABLE} SET cancelled_at = CURRENT_TIMESTAMP, lease_token = NULL, \
                 lease_until = NULL, last_error = NULL WHERE event_id = :event_id \
                   AND lease_token = :lease_token AND lease_until > CURRENT_TIMESTAMP \
                   AND delivered_at IS NULL AND exhausted_at IS NULL AND cancelled_at IS NULL"
            ),
            params: event_params_for_lease(event_id, lease_token),
        })?;
        count_one(
            transaction,
            &format!(
                "SELECT COUNT(*) AS count FROM {TABLE} WHERE event_id = :event_id \
                 AND cancelled_at IS NOT NULL AND lease_token IS NULL"
            ),
            vec![("event_id".into(), QueryValue::String(event_id.into()))],
        )
    })
}

pub(super) fn cancel_pending_schedule_jobs(
    database_url: &str,
    project_id: &str,
) -> Result<(), DatabaseError> {
    validate_project_identity(project_id)?;
    let exists = execute_query(
        database_url,
        "SELECT to_regclass('public._zelyra_outbox') IS NOT NULL AS present",
        Vec::new(),
    )?;
    if exists
        .rows
        .first()
        .and_then(|row| row.first())
        .map(String::as_str)
        != Some("true")
    {
        return Ok(());
    }
    ensure(database_url)?;
    execute_query(
        database_url,
        &format!(
            "UPDATE {TABLE} SET cancelled_at = CURRENT_TIMESTAMP, last_error = NULL \
             WHERE event_type = :event_type AND delivered_at IS NULL AND exhausted_at IS NULL \
               AND cancelled_at IS NULL AND lease_token IS NULL \
               AND payload::jsonb ->> 'project_id' = :project_id"
        ),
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

pub(super) fn requeue(database_url: &str, event_id: &str) -> Result<bool, DatabaseError> {
    validate_event_id(event_id)?;
    with_decision_transaction(database_url, |transaction| {
        let result = transaction.execute(&Query {
            sql: format!(
                "SELECT event_id FROM {TABLE} WHERE event_id = :event_id \
                 AND exhausted_at IS NOT NULL AND delivered_at IS NULL FOR UPDATE"
            ),
            params: vec![("event_id".into(), QueryValue::String(event_id.into()))],
        })?;
        if result.rows.is_empty() {
            return Ok(false);
        }
        transaction.execute(&Query {
            sql: format!(
                "UPDATE {TABLE} SET exhausted_at = NULL, attempts = 0, \
                 available_at = CURRENT_TIMESTAMP, last_error = NULL \
                 WHERE event_id = :event_id AND exhausted_at IS NOT NULL"
            ),
            params: vec![("event_id".into(), QueryValue::String(event_id.into()))],
        })?;
        Ok(true)
    })
}

pub(super) fn requeue_tenant_mail(
    database_url: &str,
    tenant_id: i64,
    event_id: &str,
) -> Result<bool, DatabaseError> {
    validate_event_id(event_id)?;
    with_decision_transaction(database_url, |transaction| {
        let params = vec![
            ("event_id".into(), QueryValue::String(event_id.into())),
            (
                "tenant_id".into(),
                QueryValue::String(tenant_id.to_string()),
            ),
        ];
        let result = transaction.execute(&Query {
            sql: format!(
                "SELECT event_id FROM {TABLE} WHERE event_id = :event_id \
                 AND event_type = 'zelyra.mail.send' \
                 AND payload::jsonb ->> 'tenant_id' = :tenant_id \
                 AND exhausted_at IS NOT NULL AND delivered_at IS NULL \
                 AND cancelled_at IS NULL AND lease_token IS NULL FOR UPDATE"
            ),
            params: params.clone(),
        })?;
        if result.rows.is_empty() {
            return Ok(false);
        }
        transaction.execute(&Query {
            sql: format!(
                "UPDATE {TABLE} SET exhausted_at = NULL, attempts = 0, \
                 available_at = CURRENT_TIMESTAMP, last_error = NULL \
                 WHERE event_id = :event_id AND event_type = 'zelyra.mail.send' \
                   AND payload::jsonb ->> 'tenant_id' = :tenant_id \
                   AND exhausted_at IS NOT NULL AND delivered_at IS NULL \
                   AND cancelled_at IS NULL AND lease_token IS NULL"
            ),
            params,
        })?;
        Ok(true)
    })
}

pub(super) fn record_mandrill_delivery_events(
    database_url: &str,
    events: &[MandrillDeliveryEvent],
) -> Result<usize, DatabaseError> {
    with_decision_transaction(database_url, |transaction| {
        let mut matched = 0;
        for event in events {
            let result = transaction.execute(&Query {
                sql: format!(
                    "SELECT event_type, \
                     COALESCE(payload::jsonb ->> 'tenant_id', ''), \
                     COALESCE(payload::jsonb ->> 'account_id', 'default'), \
                     COALESCE(payload::jsonb ->> 'to', '') \
                     FROM {TABLE} WHERE event_id = :event_id FOR UPDATE"
                ),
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
                sql: "INSERT INTO _zelyra_mail_delivery_events \
                    (fingerprint, outbox_event_id, event_status, event_at) \
                    VALUES (:fingerprint, :event_id, :status, :event_at) \
                    ON CONFLICT (fingerprint) DO NOTHING"
                    .into(),
                params: mandrill_delivery_event_params(event),
            })?;
            matched += 1;
        }
        Ok(matched)
    })
}

pub(super) fn inspect(
    database_url: &str,
    limit: usize,
    offset: usize,
    event_type: Option<&str>,
    project_id: Option<&str>,
    tenant_id: Option<i64>,
) -> Result<OutboxInspectionPage, DatabaseError> {
    if !(1..=MAX_OUTBOX_INSPECTION_LIMIT).contains(&limit) {
        return Err(error(format!(
            "outbox inspection limit must be between 1 and {MAX_OUTBOX_INSPECTION_LIMIT}"
        )));
    }
    if offset > MAX_OUTBOX_INSPECTION_OFFSET {
        return Err(error(format!(
            "outbox inspection offset exceeds {MAX_OUTBOX_INSPECTION_OFFSET}"
        )));
    }
    if let Some(project_id) = project_id {
        validate_project_identity(project_id)?;
    }
    let mut filters = Vec::new();
    let mut params = Vec::new();
    if let Some(event_type) = event_type {
        filters.push("event_type = :event_type");
        params.push(("event_type".into(), QueryValue::String(event_type.into())));
    }
    if let Some(project_id) = project_id {
        filters.push("payload::jsonb ->> 'project_id' = :project_id");
        params.push(("project_id".into(), QueryValue::String(project_id.into())));
    }
    if let Some(tenant_id) = tenant_id {
        filters.push("payload::jsonb ->> 'tenant_id' = :tenant_id");
        params.push((
            "tenant_id".into(),
            QueryValue::String(tenant_id.to_string()),
        ));
    }
    let where_clause = if filters.is_empty() {
        String::new()
    } else {
        format!(" WHERE {}", filters.join(" AND "))
    };
    let count = execute_query(
        database_url,
        &format!("SELECT COUNT(*) AS count FROM {TABLE}{where_clause}"),
        params.clone(),
    )?;
    let total = count
        .rows
        .first()
        .and_then(|row| row.first())
        .and_then(|cell| cell.parse::<u64>().ok())
        .ok_or_else(|| error("database returned an invalid outbox count"))?;
    let query = format!(
        "SELECT event_id, event_type, attempts, \
         CASE WHEN cancelled_at IS NOT NULL THEN 'cancelled' \
              WHEN delivered_at IS NOT NULL THEN 'delivered' \
              WHEN exhausted_at IS NOT NULL THEN 'exhausted' \
              WHEN lease_until > CURRENT_TIMESTAMP THEN 'leased' \
              WHEN available_at > CURRENT_TIMESTAMP THEN 'retry_wait' ELSE 'pending' END AS status, \
         TO_CHAR(created_at AT TIME ZONE 'UTC', 'YYYY-MM-DD HH24:MI:SS.US') AS created_at, \
         TO_CHAR(available_at AT TIME ZONE 'UTC', 'YYYY-MM-DD HH24:MI:SS.US') AS available_at, \
         COALESCE(TO_CHAR(lease_until AT TIME ZONE 'UTC', 'YYYY-MM-DD HH24:MI:SS.US'), '') AS lease_until, \
         COALESCE(last_error, '') AS last_error, \
         COALESCE(TO_CHAR(delivered_at AT TIME ZONE 'UTC', 'YYYY-MM-DD HH24:MI:SS.US'), '') AS delivered_at, \
         COALESCE(TO_CHAR(exhausted_at AT TIME ZONE 'UTC', 'YYYY-MM-DD HH24:MI:SS.US'), '') AS exhausted_at, \
         COALESCE(TO_CHAR(cancelled_at AT TIME ZONE 'UTC', 'YYYY-MM-DD HH24:MI:SS.US'), '') AS cancelled_at, \
         CASE WHEN event_type = 'zelyra.schedule.command' THEN LEFT(COALESCE(payload::jsonb ->> 'schedule_name', ''), 128) ELSE '' END AS schedule_name, \
         CASE WHEN event_type = 'zelyra.schedule.command' THEN LEFT(COALESCE(payload::jsonb ->> 'scheduled_at', ''), 32) ELSE '' END AS scheduled_at, \
         CASE WHEN event_type = 'zelyra.mail.send' THEN LEFT(COALESCE(payload::jsonb ->> 'to', ''), 254) ELSE '' END AS recipient, \
         CASE WHEN event_type = 'zelyra.mail.send' THEN LEFT(COALESCE(payload::jsonb #>> '{{attachments,0,filename}}', ''), 255) ELSE '' END AS attachment_name, \
         COALESCE((SELECT event_status FROM _zelyra_mail_delivery_events \
           WHERE outbox_event_id = {TABLE}.event_id \
           ORDER BY event_at DESC, received_at DESC, fingerprint DESC LIMIT 1), '') AS provider_status, \
         COALESCE(TO_CHAR((SELECT event_at FROM _zelyra_mail_delivery_events \
           WHERE outbox_event_id = {TABLE}.event_id \
           ORDER BY event_at DESC, received_at DESC, fingerprint DESC LIMIT 1) AT TIME ZONE 'UTC', \
           'YYYY-MM-DD HH24:MI:SS.US'), '') AS provider_status_at \
         FROM {TABLE}{where_clause} ORDER BY created_at DESC, event_id DESC LIMIT :limit OFFSET :offset"
    );
    params.extend([
        ("limit".into(), QueryValue::UInt(limit as u64)),
        ("offset".into(), QueryValue::UInt(offset as u64)),
    ]);
    let result = execute_query(database_url, &query, params)?;
    let events = result
        .rows
        .into_iter()
        .map(|row| {
            if row.len() != 17 {
                return Err(error("database returned an invalid outbox inspection row"));
            }
            validate_event_id(&row[0])?;
            validate_event_type(&row[1])?;
            let attempts = row[2]
                .parse::<u8>()
                .ok()
                .filter(|attempts| *attempts <= MAX_DELIVERY_ATTEMPTS)
                .ok_or_else(|| error("database returned an invalid outbox attempt count"))?;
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

fn owns_live_lease(
    transaction: &mut DecisionTransaction<'_>,
    event_id: &str,
    lease_token: &str,
) -> Result<bool, DatabaseError> {
    Ok(live_lease_attempts(transaction, event_id, lease_token)?.is_some())
}

fn live_lease_attempts(
    transaction: &mut DecisionTransaction<'_>,
    event_id: &str,
    lease_token: &str,
) -> Result<Option<u8>, DatabaseError> {
    let result = transaction.execute(&Query {
        sql: format!(
            "SELECT attempts FROM {TABLE} WHERE event_id = :event_id AND lease_token = :lease_token \
             AND lease_until > CURRENT_TIMESTAMP AND delivered_at IS NULL AND exhausted_at IS NULL \
             AND cancelled_at IS NULL FOR UPDATE"
        ),
        params: event_params_for_lease(event_id, lease_token),
    })?;
    result
        .rows
        .first()
        .and_then(|row| row.first())
        .map(|attempts| {
            attempts
                .parse::<u8>()
                .map_err(|_| error("database returned an invalid outbox attempt count"))
        })
        .transpose()
}

fn count_one(
    transaction: &mut DecisionTransaction<'_>,
    sql: &str,
    params: Vec<(String, QueryValue)>,
) -> Result<bool, DatabaseError> {
    let result = transaction.execute(&Query {
        sql: sql.into(),
        params,
    })?;
    Ok(result
        .rows
        .first()
        .and_then(|row| row.first())
        .map(String::as_str)
        == Some("1"))
}

fn event_params(event: &OutboxEvent) -> Vec<(String, QueryValue)> {
    vec![
        ("event_id".into(), QueryValue::String(event.id.clone())),
        (
            "event_type".into(),
            QueryValue::String(event.event_type.clone()),
        ),
        (
            "payload".into(),
            QueryValue::String(event.payload_json.clone()),
        ),
    ]
}

fn event_params_for_lease(event_id: &str, lease_token: &str) -> Vec<(String, QueryValue)> {
    vec![
        ("event_id".into(), QueryValue::String(event_id.into())),
        ("lease_token".into(), QueryValue::String(lease_token.into())),
    ]
}

fn validate_event(event: &OutboxEvent) -> Result<(), DatabaseError> {
    validate_event_id(&event.id)?;
    validate_event_type(&event.event_type)?;
    if event.payload_json.len() > MAX_EVENT_PAYLOAD_BYTES
        || zelyra_ast::json::parse(&event.payload_json).is_err()
    {
        return Err(error(format!(
            "outbox event payload must be valid JSON within the {} byte limit",
            MAX_EVENT_PAYLOAD_BYTES
        )));
    }
    Ok(())
}

fn error(message: impl Into<String>) -> DatabaseError {
    DatabaseError {
        message: message.into(),
    }
}
