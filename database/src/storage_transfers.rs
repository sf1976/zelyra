//! Persistent database-backed transfer journal for tenant-scoped storage
//! operations (`upload`, `delete`, `restore_version`), idempotent retries, and
//! interrupted-transfer recovery across MariaDB and PostgreSQL.

use crate::{execute_queries, execute_query, is_postgres_url, DatabaseError, Query, QueryValue};
use sha2::{Digest, Sha256};

const TABLE: &str = "_zelyra_storage_transfers";
const MAX_TRANSFER_LIST_LIMIT: usize = 200;
const MAX_LAST_ERROR_CHARS: usize = 512;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StorageTransferRecord {
    pub transfer_id: String,
    pub tenant_id: i64,
    pub file_ref: String,
    pub idempotency_key: String,
    pub operation: String,
    pub backend_kind: String,
    pub state: String,
    pub expected_sha256: String,
    pub size_bytes: i64,
    pub attempts: i64,
    pub max_attempts: i64,
    pub last_error: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewStorageTransfer {
    pub tenant_id: i64,
    pub file_ref: String,
    pub idempotency_key: String,
    pub operation: String,
    pub backend_kind: String,
    pub expected_sha256: String,
    pub size_bytes: i64,
    pub max_attempts: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BeginTransferOutcome {
    Created(StorageTransferRecord),
    ExistingMatch(StorageTransferRecord),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TransferRecoverySummary {
    pub candidates: Vec<StorageTransferRecord>,
    pub applied: usize,
}

fn db_err(message: impl Into<String>) -> DatabaseError {
    DatabaseError {
        message: message.into(),
    }
}

fn valid_operation(operation: &str) -> bool {
    matches!(operation, "upload" | "delete" | "restore_version")
}

fn valid_state(state: &str) -> bool {
    matches!(
        state,
        "staged" | "uploading" | "committed" | "failed" | "aborted" | "cleaned_up"
    )
}

fn valid_identifier_token(value: &str, max_len: usize) -> bool {
    !value.is_empty()
        && value.len() <= max_len
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_.:/".contains(&byte))
}

fn valid_sha256_hex(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

fn sanitize_error_text(raw: &str) -> String {
    raw.chars()
        .filter(|ch| !ch.is_control())
        .take(MAX_LAST_ERROR_CHARS)
        .collect::<String>()
        .trim()
        .to_owned()
}

fn deterministic_transfer_id(tenant_id: i64, idempotency_key: &str) -> String {
    let mut digest = Sha256::new();
    digest.update(tenant_id.to_be_bytes());
    digest.update([0]);
    digest.update(idempotency_key.as_bytes());
    let hex = format!("{:x}", digest.finalize());
    format!("tr-{}", &hex[..48])
}

fn timestamp_expr(column: &str, postgres: bool) -> String {
    if postgres {
        format!("TO_CHAR({column} AT TIME ZONE 'UTC', 'YYYY-MM-DD HH24:MI:SS.US')")
    } else {
        format!("DATE_FORMAT(`{column}`, '%Y-%m-%d %H:%i:%s.%f')")
    }
}

fn current_timestamp_expr(postgres: bool) -> &'static str {
    if postgres {
        "CURRENT_TIMESTAMP"
    } else {
        "UTC_TIMESTAMP(6)"
    }
}

fn select_columns(postgres: bool) -> String {
    format!(
        "transfer_id, tenant_id, file_ref, idempotency_key, operation, backend_kind, state, \
         expected_sha256, size_bytes, attempts, max_attempts, last_error, \
         {} AS created_at, {} AS updated_at",
        timestamp_expr("created_at", postgres),
        timestamp_expr("updated_at", postgres)
    )
}

fn parse_record(row: &[String], nulls: &[bool]) -> Result<StorageTransferRecord, DatabaseError> {
    if row.len() < 14 || nulls.len() < 14 {
        return Err(db_err("storage transfer row has unexpected column count"));
    }
    Ok(StorageTransferRecord {
        transfer_id: row[0].clone(),
        tenant_id: row[1]
            .parse::<i64>()
            .map_err(|_| db_err("invalid transfer tenant_id"))?,
        file_ref: row[2].clone(),
        idempotency_key: row[3].clone(),
        operation: row[4].clone(),
        backend_kind: row[5].clone(),
        state: row[6].clone(),
        expected_sha256: row[7].clone(),
        size_bytes: row[8]
            .parse::<i64>()
            .map_err(|_| db_err("invalid transfer size_bytes"))?,
        attempts: row[9]
            .parse::<i64>()
            .map_err(|_| db_err("invalid transfer attempts"))?,
        max_attempts: row[10]
            .parse::<i64>()
            .map_err(|_| db_err("invalid transfer max_attempts"))?,
        last_error: if nulls[11] {
            None
        } else {
            Some(row[11].clone())
        },
        created_at: row[12].clone(),
        updated_at: row[13].clone(),
    })
}

/// Create the persistent `_zelyra_storage_transfers` journal table if absent.
pub fn setup_storage_transfers(database_url: &str) -> Result<(), DatabaseError> {
    let postgres = is_postgres_url(database_url);
    let queries = if postgres {
        vec![
            Query {
                sql: format!(
                    "CREATE TABLE IF NOT EXISTS {TABLE} (
                        transfer_id VARCHAR(64) PRIMARY KEY,
                        tenant_id BIGINT NOT NULL,
                        file_ref VARCHAR(64) NOT NULL,
                        idempotency_key VARCHAR(128) NOT NULL,
                        operation VARCHAR(32) NOT NULL,
                        backend_kind VARCHAR(32) NOT NULL,
                        state VARCHAR(32) NOT NULL,
                        expected_sha256 VARCHAR(64) NOT NULL,
                        size_bytes BIGINT NOT NULL,
                        attempts BIGINT NOT NULL DEFAULT 0,
                        max_attempts BIGINT NOT NULL DEFAULT 5,
                        last_error VARCHAR(512),
                        created_at TIMESTAMPTZ(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
                        updated_at TIMESTAMPTZ(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
                        UNIQUE (tenant_id, idempotency_key)
                    )"
                ),
                params: Vec::new(),
            },
            Query {
                sql: format!(
                    "CREATE INDEX IF NOT EXISTS idx_zelyra_storage_transfers_state \
                     ON {TABLE} (tenant_id, state, updated_at)"
                ),
                params: Vec::new(),
            },
        ]
    } else {
        vec![Query {
            sql: format!(
                "CREATE TABLE IF NOT EXISTS `{TABLE}` (
                    `transfer_id` VARCHAR(64) NOT NULL PRIMARY KEY,
                    `tenant_id` BIGINT NOT NULL,
                    `file_ref` VARCHAR(64) NOT NULL,
                    `idempotency_key` VARCHAR(128) NOT NULL,
                    `operation` VARCHAR(32) NOT NULL,
                    `backend_kind` VARCHAR(32) NOT NULL,
                    `state` VARCHAR(32) NOT NULL,
                    `expected_sha256` VARCHAR(64) NOT NULL,
                    `size_bytes` BIGINT NOT NULL,
                    `attempts` BIGINT NOT NULL DEFAULT 0,
                    `max_attempts` BIGINT NOT NULL DEFAULT 5,
                    `last_error` VARCHAR(512) NULL,
                    `created_at` DATETIME(6) NOT NULL DEFAULT CURRENT_TIMESTAMP(6),
                    `updated_at` DATETIME(6) NOT NULL DEFAULT CURRENT_TIMESTAMP(6),
                    UNIQUE KEY `uq_zelyra_storage_transfers_tenant_key` (`tenant_id`, `idempotency_key`),
                    KEY `idx_zelyra_storage_transfers_state` (`tenant_id`, `state`, `updated_at`)
                ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4"
            ),
            params: Vec::new(),
        }]
    };
    execute_queries(database_url, &queries, true)?;
    Ok(())
}

/// Start or idempotently resume a tenant-scoped storage transfer.
pub fn begin_storage_transfer(
    database_url: &str,
    request: &NewStorageTransfer,
) -> Result<BeginTransferOutcome, DatabaseError> {
    if request.tenant_id <= 0 {
        return Err(db_err("storage transfer requires a positive tenant_id"));
    }
    if !valid_identifier_token(&request.file_ref, 64) {
        return Err(db_err("storage transfer file_ref is invalid"));
    }
    if !valid_identifier_token(&request.idempotency_key, 128) {
        return Err(db_err("storage transfer idempotency_key is invalid"));
    }
    if !valid_operation(&request.operation) {
        return Err(db_err("storage transfer operation is invalid"));
    }
    if !valid_identifier_token(&request.backend_kind, 32) {
        return Err(db_err("storage transfer backend_kind is invalid"));
    }
    if request.size_bytes < 0 || request.max_attempts <= 0 || request.max_attempts > 100 {
        return Err(db_err("storage transfer bounds are invalid"));
    }
    if request.operation == "delete" {
        if !request.expected_sha256.is_empty() && !valid_sha256_hex(&request.expected_sha256) {
            return Err(db_err("storage transfer expected_sha256 is invalid"));
        }
    } else if !valid_sha256_hex(&request.expected_sha256) {
        return Err(db_err(
            "storage transfer requires a 64-char lowercase SHA-256 hex digest",
        ));
    }

    let postgres = is_postgres_url(database_url);
    let cols = select_columns(postgres);
    let existing = execute_query(
        database_url,
        &format!(
            "SELECT {cols} FROM {TABLE} WHERE tenant_id = :tenant_id AND idempotency_key = :idempotency_key LIMIT 1"
        ),
        vec![
            ("tenant_id".into(), QueryValue::Int(request.tenant_id)),
            (
                "idempotency_key".into(),
                QueryValue::String(request.idempotency_key.clone()),
            ),
        ],
    )?;
    if let (Some(row), Some(nulls)) = (existing.rows.first(), existing.nulls.first()) {
        let record = parse_record(row, nulls)?;
        if record.operation != request.operation
            || record.expected_sha256 != request.expected_sha256
            || record.size_bytes != request.size_bytes
            || record.file_ref != request.file_ref
        {
            return Err(db_err(
                "idempotency key was reused with different storage transfer parameters",
            ));
        }
        return Ok(BeginTransferOutcome::ExistingMatch(record));
    }

    let transfer_id = deterministic_transfer_id(request.tenant_id, &request.idempotency_key);
    let now = current_timestamp_expr(postgres);
    execute_query(
        database_url,
        &format!(
            "INSERT INTO {TABLE} (
                transfer_id, tenant_id, file_ref, idempotency_key, operation, backend_kind,
                state, expected_sha256, size_bytes, attempts, max_attempts, last_error,
                created_at, updated_at
            ) VALUES (
                :transfer_id, :tenant_id, :file_ref, :idempotency_key, :operation, :backend_kind,
                'staged', :expected_sha256, :size_bytes, 1, :max_attempts, NULL, {now}, {now}
            )"
        ),
        vec![
            (
                "transfer_id".into(),
                QueryValue::String(transfer_id.clone()),
            ),
            ("tenant_id".into(), QueryValue::Int(request.tenant_id)),
            (
                "file_ref".into(),
                QueryValue::String(request.file_ref.clone()),
            ),
            (
                "idempotency_key".into(),
                QueryValue::String(request.idempotency_key.clone()),
            ),
            (
                "operation".into(),
                QueryValue::String(request.operation.clone()),
            ),
            (
                "backend_kind".into(),
                QueryValue::String(request.backend_kind.clone()),
            ),
            (
                "expected_sha256".into(),
                QueryValue::String(request.expected_sha256.clone()),
            ),
            ("size_bytes".into(), QueryValue::Int(request.size_bytes)),
            ("max_attempts".into(), QueryValue::Int(request.max_attempts)),
        ],
    )?;

    let created = execute_query(
        database_url,
        &format!(
            "SELECT {cols} FROM {TABLE} WHERE transfer_id = :transfer_id AND tenant_id = :tenant_id LIMIT 1"
        ),
        vec![
            ("transfer_id".into(), QueryValue::String(transfer_id)),
            ("tenant_id".into(), QueryValue::Int(request.tenant_id)),
        ],
    )?;
    let (Some(row), Some(nulls)) = (created.rows.first(), created.nulls.first()) else {
        return Err(db_err("inserted storage transfer could not be read back"));
    };
    Ok(BeginTransferOutcome::Created(parse_record(row, nulls)?))
}

/// Transition an existing tenant-owned transfer to `next_state` and store a
/// control-char-free `last_error` if present.
pub fn mark_storage_transfer_state(
    database_url: &str,
    tenant_id: i64,
    transfer_id: &str,
    next_state: &str,
    last_error: Option<&str>,
) -> Result<bool, DatabaseError> {
    if tenant_id <= 0 || !valid_identifier_token(transfer_id, 64) || !valid_state(next_state) {
        return Err(db_err("invalid storage transfer state transition request"));
    }
    let existing = execute_query(
        database_url,
        &format!(
            "SELECT state FROM {TABLE} WHERE transfer_id = :transfer_id AND tenant_id = :tenant_id LIMIT 1"
        ),
        vec![
            ("transfer_id".into(), QueryValue::String(transfer_id.to_owned())),
            ("tenant_id".into(), QueryValue::Int(tenant_id)),
        ],
    )?;
    if existing.rows.is_empty() {
        return Ok(false);
    }

    let postgres = is_postgres_url(database_url);
    let now = current_timestamp_expr(postgres);
    let increment_attempts = i64::from(matches!(next_state, "uploading" | "failed"));
    let error_value = last_error
        .map(sanitize_error_text)
        .filter(|text| !text.is_empty())
        .map(QueryValue::String)
        .unwrap_or(QueryValue::Null);

    execute_query(
        database_url,
        &format!(
            "UPDATE {TABLE}
             SET state = :state,
                 attempts = attempts + :increment,
                 last_error = :last_error,
                 updated_at = {now}
             WHERE transfer_id = :transfer_id AND tenant_id = :tenant_id"
        ),
        vec![
            ("state".into(), QueryValue::String(next_state.to_owned())),
            ("increment".into(), QueryValue::Int(increment_attempts)),
            ("last_error".into(), error_value),
            (
                "transfer_id".into(),
                QueryValue::String(transfer_id.to_owned()),
            ),
            ("tenant_id".into(), QueryValue::Int(tenant_id)),
        ],
    )?;
    Ok(true)
}

/// List bounded storage transfer rows, optionally filtered by tenant and state.
pub fn list_storage_transfers(
    database_url: &str,
    tenant_id: Option<i64>,
    state: Option<&str>,
    limit: usize,
) -> Result<Vec<StorageTransferRecord>, DatabaseError> {
    if limit == 0 || limit > MAX_TRANSFER_LIST_LIMIT {
        return Err(db_err(format!(
            "transfer list limit must be between 1 and {MAX_TRANSFER_LIST_LIMIT}"
        )));
    }
    if let Some(tenant_id) = tenant_id {
        if tenant_id <= 0 {
            return Err(db_err("tenant_id must be positive"));
        }
    }
    if let Some(state) = state {
        if !valid_state(state) {
            return Err(db_err("unknown storage transfer state filter"));
        }
    }

    let postgres = is_postgres_url(database_url);
    let cols = select_columns(postgres);
    let mut clauses = Vec::new();
    let mut params = Vec::new();
    if let Some(tenant_id) = tenant_id {
        clauses.push("tenant_id = :tenant_id");
        params.push(("tenant_id".into(), QueryValue::Int(tenant_id)));
    }
    if let Some(state) = state {
        clauses.push("state = :state");
        params.push(("state".into(), QueryValue::String(state.to_owned())));
    }
    let where_sql = if clauses.is_empty() {
        String::new()
    } else {
        format!(" WHERE {}", clauses.join(" AND "))
    };
    params.push(("limit".into(), QueryValue::Int(limit as i64)));

    let result = execute_query(
        database_url,
        &format!(
            "SELECT {cols} FROM {TABLE}{where_sql} ORDER BY updated_at DESC, transfer_id ASC LIMIT :limit"
        ),
        params,
    )?;
    let mut records = Vec::with_capacity(result.rows.len());
    for (row, nulls) in result.rows.iter().zip(result.nulls.iter()) {
        records.push(parse_record(row, nulls)?);
    }
    Ok(records)
}

/// Preview (`apply == false`) or recover (`apply == true`) interrupted transfers
/// stuck in `staged` or `uploading`. Committed rows are never altered.
pub fn recover_interrupted_transfers(
    database_url: &str,
    tenant_id: Option<i64>,
    apply: bool,
) -> Result<TransferRecoverySummary, DatabaseError> {
    if let Some(tenant_id) = tenant_id {
        if tenant_id <= 0 {
            return Err(db_err("tenant_id must be positive"));
        }
    }
    let postgres = is_postgres_url(database_url);
    let cols = select_columns(postgres);
    let mut params = Vec::new();
    let tenant_clause = if let Some(tenant_id) = tenant_id {
        params.push(("tenant_id".into(), QueryValue::Int(tenant_id)));
        " AND tenant_id = :tenant_id"
    } else {
        ""
    };
    params.push((
        "limit".into(),
        QueryValue::Int(MAX_TRANSFER_LIST_LIMIT as i64),
    ));
    let result = execute_query(
        database_url,
        &format!(
            "SELECT {cols} FROM {TABLE}
             WHERE state IN ('staged', 'uploading'){tenant_clause}
             ORDER BY updated_at ASC, transfer_id ASC
             LIMIT :limit"
        ),
        params,
    )?;

    let mut candidates = Vec::with_capacity(result.rows.len());
    for (row, nulls) in result.rows.iter().zip(result.nulls.iter()) {
        candidates.push(parse_record(row, nulls)?);
    }
    if !apply || candidates.is_empty() {
        return Ok(TransferRecoverySummary {
            candidates,
            applied: 0,
        });
    }

    let now = current_timestamp_expr(postgres);
    let mut queries = Vec::with_capacity(candidates.len());
    for candidate in &candidates {
        let (next_state, message) = if candidate.attempts >= candidate.max_attempts {
            ("aborted", "interrupted transfer exceeded retry limit")
        } else {
            ("failed", "interrupted transfer marked for retry")
        };
        queries.push(Query {
            sql: format!(
                "UPDATE {TABLE}
                 SET state = :state, last_error = :last_error, updated_at = {now}
                 WHERE transfer_id = :transfer_id AND tenant_id = :tenant_id
                   AND state IN ('staged', 'uploading')"
            ),
            params: vec![
                ("state".into(), QueryValue::String(next_state.to_owned())),
                ("last_error".into(), QueryValue::String(message.to_owned())),
                (
                    "transfer_id".into(),
                    QueryValue::String(candidate.transfer_id.clone()),
                ),
                ("tenant_id".into(), QueryValue::Int(candidate.tenant_id)),
            ],
        });
    }
    execute_queries(database_url, &queries, true)?;
    let applied = candidates.len();
    Ok(TransferRecoverySummary {
        candidates,
        applied,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_error_text_strips_control_characters_and_bounds_length() {
        let input = format!("error\u{001b}[31m\n\t{}", "x".repeat(600));
        let cleaned = sanitize_error_text(&input);
        assert!(!cleaned.chars().any(char::is_control));
        assert!(cleaned.len() <= MAX_LAST_ERROR_CHARS);
    }

    #[test]
    #[ignore = "requires disposable MariaDB/PostgreSQL database zelyra_auth_cli197_test"]
    fn live_storage_transfers_cover_idempotency_recovery_and_failed_deletes() {
        let database_url = std::env::var("ZELYRA_TEST_DATABASE_URL")
            .expect("set disposable MariaDB/PostgreSQL URL");
        let parsed = url::Url::parse(&database_url).unwrap();
        assert_eq!(parsed.path(), "/zelyra_auth_cli197_test");
        assert!(matches!(
            parsed.scheme(),
            "mariadb" | "mysql" | "postgres" | "postgresql"
        ));

        execute_query(
            &database_url,
            &format!("DROP TABLE IF EXISTS {TABLE}"),
            Vec::new(),
        )
        .unwrap();
        setup_storage_transfers(&database_url).unwrap();

        let digest_a = "a".repeat(64);
        let digest_b = "b".repeat(64);
        let req = NewStorageTransfer {
            tenant_id: 11,
            file_ref: "550e8400-e29b-41d4-a716-446655440000".into(),
            idempotency_key: "upload-req-1".into(),
            operation: "upload".into(),
            backend_kind: "s3".into(),
            expected_sha256: digest_a.clone(),
            size_bytes: 4096,
            max_attempts: 3,
        };
        let created = match begin_storage_transfer(&database_url, &req).unwrap() {
            BeginTransferOutcome::Created(record) => record,
            other => panic!("expected Created, got {other:?}"),
        };
        assert_eq!(created.state, "staged");

        match begin_storage_transfer(&database_url, &req).unwrap() {
            BeginTransferOutcome::ExistingMatch(existing) => {
                assert_eq!(existing.transfer_id, created.transfer_id);
            }
            other => panic!("expected ExistingMatch, got {other:?}"),
        }

        let mut mismatch = req.clone();
        mismatch.expected_sha256 = digest_b.clone();
        assert!(begin_storage_transfer(&database_url, &mismatch).is_err());

        // Move one transfer to uploading (interrupted), commit a second, fail a delete.
        assert!(mark_storage_transfer_state(
            &database_url,
            11,
            &created.transfer_id,
            "uploading",
            None
        )
        .unwrap());

        let committed_req = NewStorageTransfer {
            tenant_id: 11,
            file_ref: "550e8400-e29b-41d4-a716-446655440001".into(),
            idempotency_key: "upload-req-2".into(),
            operation: "upload".into(),
            backend_kind: "s3".into(),
            expected_sha256: digest_b,
            size_bytes: 512,
            max_attempts: 3,
        };
        let committed = match begin_storage_transfer(&database_url, &committed_req).unwrap() {
            BeginTransferOutcome::Created(record) => record,
            _ => unreachable!(),
        };
        assert!(mark_storage_transfer_state(
            &database_url,
            11,
            &committed.transfer_id,
            "committed",
            None
        )
        .unwrap());

        let delete_req = NewStorageTransfer {
            tenant_id: 11,
            file_ref: "550e8400-e29b-41d4-a716-446655440002".into(),
            idempotency_key: "delete-req-1".into(),
            operation: "delete".into(),
            backend_kind: "s3".into(),
            expected_sha256: String::new(),
            size_bytes: 0,
            max_attempts: 3,
        };
        let delete_rec = match begin_storage_transfer(&database_url, &delete_req).unwrap() {
            BeginTransferOutcome::Created(record) => record,
            _ => unreachable!(),
        };
        assert!(mark_storage_transfer_state(
            &database_url,
            11,
            &delete_rec.transfer_id,
            "failed",
            Some("remote object lock\u{001b} rejected delete")
        )
        .unwrap());

        let preview = recover_interrupted_transfers(&database_url, Some(11), false).unwrap();
        assert_eq!(preview.applied, 0);
        assert_eq!(preview.candidates.len(), 1);
        assert_eq!(preview.candidates[0].transfer_id, created.transfer_id);

        let recovered = recover_interrupted_transfers(&database_url, Some(11), true).unwrap();
        assert_eq!(recovered.applied, 1);

        let rows = list_storage_transfers(&database_url, Some(11), None, 20).unwrap();
        assert_eq!(rows.len(), 3);
        let recovered_row = rows
            .iter()
            .find(|row| row.transfer_id == created.transfer_id)
            .unwrap();
        assert_eq!(recovered_row.state, "failed");
        let committed_row = rows
            .iter()
            .find(|row| row.transfer_id == committed.transfer_id)
            .unwrap();
        assert_eq!(committed_row.state, "committed");
        let delete_row = rows
            .iter()
            .find(|row| row.transfer_id == delete_rec.transfer_id)
            .unwrap();
        assert_eq!(delete_row.state, "failed");
        assert_eq!(
            delete_row.last_error.as_deref(),
            Some("remote object lock rejected delete")
        );

        execute_query(
            &database_url,
            &format!("DROP TABLE IF EXISTS {TABLE}"),
            Vec::new(),
        )
        .unwrap();
    }
}
