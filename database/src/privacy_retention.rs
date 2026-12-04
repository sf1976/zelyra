//! Durable database-backed privacy retention, subject links, erasure
//! tombstones, subject export manifests, and per-tenant encryption key
//! lifecycle across MariaDB and PostgreSQL.

use std::collections::{BTreeSet, HashSet};

use crate::{execute_queries, execute_query, is_postgres_url, DatabaseError, Query, QueryValue};
use sha2::{Digest, Sha256};

const SUBJECTS_TABLE: &str = "_zelyra_privacy_file_subjects";
const TOMBSTONES_TABLE: &str = "_zelyra_privacy_erasure_tombstones";
const KEYS_TABLE: &str = "_zelyra_privacy_keys";
const MAX_REASON_CHARS: usize = 256;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileSubjectRecord {
    pub tenant_id: i64,
    pub file_ref: String,
    pub subject_id: String,
    pub purpose: String,
    pub classification: String,
    pub legal_hold: bool,
    pub retain_until: Option<String>,
    pub key_id: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewFileSubject {
    pub tenant_id: i64,
    pub file_ref: String,
    pub subject_id: String,
    pub purpose: String,
    pub classification: String,
    pub legal_hold: bool,
    pub retain_until: Option<String>,
    pub key_id: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ErasureTombstone {
    pub tombstone_id: String,
    pub tenant_id: i64,
    pub subject_id: String,
    pub file_ref: String,
    pub actor_user_id: i64,
    pub reason: String,
    pub erased_at: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockedErasureItem {
    pub file_ref: String,
    pub reason: String,
    pub legal_hold: bool,
    pub retain_until: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubjectErasurePreview {
    pub tenant_id: i64,
    pub subject_id: String,
    pub preview_fingerprint: String,
    pub erasable_files: Vec<String>,
    pub already_erased_files: Vec<String>,
    pub blocked_files: Vec<BlockedErasureItem>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrivacyKeyRecord {
    pub tenant_id: i64,
    pub key_id: String,
    pub version: i64,
    pub status: String,
    pub algorithm: String,
    pub rotated_from: Option<String>,
    pub reason: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyRotationResult {
    pub previous_key: PrivacyKeyRecord,
    pub new_key: PrivacyKeyRecord,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubjectExportManifest {
    pub tenant_id: i64,
    pub subject_id: String,
    pub files: Vec<FileSubjectRecord>,
    pub tombstones: Vec<ErasureTombstone>,
    pub keys: Vec<PrivacyKeyRecord>,
}

fn db_err(message: impl Into<String>) -> DatabaseError {
    DatabaseError {
        message: message.into(),
    }
}

fn valid_token(value: &str, max_len: usize) -> bool {
    !value.is_empty()
        && value.len() <= max_len
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_.:/".contains(&byte))
}

fn valid_rfc3339_utc_like(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-:T+.Z".contains(&byte))
}

fn sanitize_reason(raw: &str) -> Result<String, DatabaseError> {
    let cleaned: String = raw
        .chars()
        .filter(|ch| !ch.is_control())
        .take(MAX_REASON_CHARS)
        .collect::<String>()
        .trim()
        .to_owned();
    if cleaned.len() < 3 {
        return Err(db_err("reason must be at least 3 printable characters"));
    }
    Ok(cleaned)
}

fn opt_string_param(value: Option<&str>) -> QueryValue {
    match value {
        Some(v) => QueryValue::String(v.to_owned()),
        None => QueryValue::Null,
    }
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

fn deterministic_tombstone_id(tenant_id: i64, file_ref: &str) -> String {
    let mut digest = Sha256::new();
    digest.update(tenant_id.to_be_bytes());
    digest.update([0]);
    digest.update(file_ref.as_bytes());
    let hex = format!("{:x}", digest.finalize());
    format!("tomb-{}", &hex[..48])
}

fn subject_columns(postgres: bool) -> String {
    format!(
        "tenant_id, file_ref, subject_id, purpose, classification, legal_hold, retain_until, key_id, \
         {} AS created_at, {} AS updated_at",
        timestamp_expr("created_at", postgres),
        timestamp_expr("updated_at", postgres)
    )
}

fn parse_subject_row(row: &[String], nulls: &[bool]) -> Result<FileSubjectRecord, DatabaseError> {
    if row.len() < 10 || nulls.len() < 10 {
        return Err(db_err(
            "privacy file subject row has unexpected column count",
        ));
    }
    let legal_hold = row[5]
        .parse::<i64>()
        .map_err(|_| db_err("invalid privacy legal_hold flag"))?
        != 0;
    Ok(FileSubjectRecord {
        tenant_id: row[0]
            .parse::<i64>()
            .map_err(|_| db_err("invalid privacy tenant_id"))?,
        file_ref: row[1].clone(),
        subject_id: row[2].clone(),
        purpose: row[3].clone(),
        classification: row[4].clone(),
        legal_hold,
        retain_until: if nulls[6] { None } else { Some(row[6].clone()) },
        key_id: if nulls[7] { None } else { Some(row[7].clone()) },
        created_at: row[8].clone(),
        updated_at: row[9].clone(),
    })
}

fn tombstone_columns(postgres: bool) -> String {
    format!(
        "tombstone_id, tenant_id, subject_id, file_ref, actor_user_id, reason, {} AS erased_at",
        timestamp_expr("erased_at", postgres)
    )
}

fn parse_tombstone_row(row: &[String], nulls: &[bool]) -> Result<ErasureTombstone, DatabaseError> {
    if row.len() < 7 || nulls.len() < 7 {
        return Err(db_err("privacy tombstone row has unexpected column count"));
    }
    Ok(ErasureTombstone {
        tombstone_id: row[0].clone(),
        tenant_id: row[1]
            .parse::<i64>()
            .map_err(|_| db_err("invalid tombstone tenant_id"))?,
        subject_id: row[2].clone(),
        file_ref: row[3].clone(),
        actor_user_id: row[4]
            .parse::<i64>()
            .map_err(|_| db_err("invalid tombstone actor_user_id"))?,
        reason: row[5].clone(),
        erased_at: row[6].clone(),
    })
}

fn key_columns(postgres: bool) -> String {
    format!(
        "tenant_id, key_id, version, status, algorithm, rotated_from, reason, \
         {} AS created_at, {} AS updated_at",
        timestamp_expr("created_at", postgres),
        timestamp_expr("updated_at", postgres)
    )
}

fn parse_key_row(row: &[String], nulls: &[bool]) -> Result<PrivacyKeyRecord, DatabaseError> {
    if row.len() < 9 || nulls.len() < 9 {
        return Err(db_err("privacy key row has unexpected column count"));
    }
    Ok(PrivacyKeyRecord {
        tenant_id: row[0]
            .parse::<i64>()
            .map_err(|_| db_err("invalid key tenant_id"))?,
        key_id: row[1].clone(),
        version: row[2]
            .parse::<i64>()
            .map_err(|_| db_err("invalid key version"))?,
        status: row[3].clone(),
        algorithm: row[4].clone(),
        rotated_from: if nulls[5] { None } else { Some(row[5].clone()) },
        reason: if nulls[6] { None } else { Some(row[6].clone()) },
        created_at: row[7].clone(),
        updated_at: row[8].clone(),
    })
}

/// Create the durable privacy file-subject, erasure-tombstone, and key tables.
pub fn setup_privacy_retention(database_url: &str) -> Result<(), DatabaseError> {
    let postgres = is_postgres_url(database_url);
    let queries = if postgres {
        vec![
            Query {
                sql: format!(
                    "CREATE TABLE IF NOT EXISTS {SUBJECTS_TABLE} (
                        tenant_id BIGINT NOT NULL,
                        file_ref VARCHAR(64) NOT NULL,
                        subject_id VARCHAR(128) NOT NULL,
                        purpose VARCHAR(64) NOT NULL,
                        classification VARCHAR(32) NOT NULL,
                        legal_hold BIGINT NOT NULL DEFAULT 0,
                        retain_until VARCHAR(64),
                        key_id VARCHAR(64),
                        created_at TIMESTAMPTZ(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
                        updated_at TIMESTAMPTZ(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
                        PRIMARY KEY (tenant_id, file_ref)
                    )"
                ),
                params: Vec::new(),
            },
            Query {
                sql: format!(
                    "CREATE INDEX IF NOT EXISTS idx_zelyra_privacy_subjects_lookup \
                     ON {SUBJECTS_TABLE} (tenant_id, subject_id)"
                ),
                params: Vec::new(),
            },
            Query {
                sql: format!(
                    "CREATE TABLE IF NOT EXISTS {TOMBSTONES_TABLE} (
                        tombstone_id VARCHAR(64) NOT NULL PRIMARY KEY,
                        tenant_id BIGINT NOT NULL,
                        subject_id VARCHAR(128) NOT NULL,
                        file_ref VARCHAR(64) NOT NULL,
                        actor_user_id BIGINT NOT NULL,
                        reason VARCHAR(256) NOT NULL,
                        erased_at TIMESTAMPTZ(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
                        UNIQUE (tenant_id, file_ref)
                    )"
                ),
                params: Vec::new(),
            },
            Query {
                sql: format!(
                    "CREATE INDEX IF NOT EXISTS idx_zelyra_privacy_tombstones_subject \
                     ON {TOMBSTONES_TABLE} (tenant_id, subject_id)"
                ),
                params: Vec::new(),
            },
            Query {
                sql: format!(
                    "CREATE TABLE IF NOT EXISTS {KEYS_TABLE} (
                        tenant_id BIGINT NOT NULL,
                        key_id VARCHAR(64) NOT NULL,
                        version BIGINT NOT NULL DEFAULT 1,
                        status VARCHAR(16) NOT NULL,
                        algorithm VARCHAR(32) NOT NULL,
                        rotated_from VARCHAR(64),
                        reason VARCHAR(256),
                        created_at TIMESTAMPTZ(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
                        updated_at TIMESTAMPTZ(6) NOT NULL DEFAULT CURRENT_TIMESTAMP,
                        PRIMARY KEY (tenant_id, key_id)
                    )"
                ),
                params: Vec::new(),
            },
        ]
    } else {
        vec![
            Query {
                sql: format!(
                    "CREATE TABLE IF NOT EXISTS `{SUBJECTS_TABLE}` (
                        `tenant_id` BIGINT NOT NULL,
                        `file_ref` VARCHAR(64) NOT NULL,
                        `subject_id` VARCHAR(128) NOT NULL,
                        `purpose` VARCHAR(64) NOT NULL,
                        `classification` VARCHAR(32) NOT NULL,
                        `legal_hold` BIGINT NOT NULL DEFAULT 0,
                        `retain_until` VARCHAR(64) NULL,
                        `key_id` VARCHAR(64) NULL,
                        `created_at` DATETIME(6) NOT NULL DEFAULT CURRENT_TIMESTAMP(6),
                        `updated_at` DATETIME(6) NOT NULL DEFAULT CURRENT_TIMESTAMP(6),
                        PRIMARY KEY (`tenant_id`, `file_ref`),
                        KEY `idx_zelyra_privacy_subjects_lookup` (`tenant_id`, `subject_id`)
                    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4"
                ),
                params: Vec::new(),
            },
            Query {
                sql: format!(
                    "CREATE TABLE IF NOT EXISTS `{TOMBSTONES_TABLE}` (
                        `tombstone_id` VARCHAR(64) NOT NULL PRIMARY KEY,
                        `tenant_id` BIGINT NOT NULL,
                        `subject_id` VARCHAR(128) NOT NULL,
                        `file_ref` VARCHAR(64) NOT NULL,
                        `actor_user_id` BIGINT NOT NULL,
                        `reason` VARCHAR(256) NOT NULL,
                        `erased_at` DATETIME(6) NOT NULL DEFAULT CURRENT_TIMESTAMP(6),
                        UNIQUE KEY `uq_zelyra_privacy_tombstones_file` (`tenant_id`, `file_ref`),
                        KEY `idx_zelyra_privacy_tombstones_subject` (`tenant_id`, `subject_id`)
                    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4"
                ),
                params: Vec::new(),
            },
            Query {
                sql: format!(
                    "CREATE TABLE IF NOT EXISTS `{KEYS_TABLE}` (
                        `tenant_id` BIGINT NOT NULL,
                        `key_id` VARCHAR(64) NOT NULL,
                        `version` BIGINT NOT NULL DEFAULT 1,
                        `status` VARCHAR(16) NOT NULL,
                        `algorithm` VARCHAR(32) NOT NULL,
                        `rotated_from` VARCHAR(64) NULL,
                        `reason` VARCHAR(256) NULL,
                        `created_at` DATETIME(6) NOT NULL DEFAULT CURRENT_TIMESTAMP(6),
                        `updated_at` DATETIME(6) NOT NULL DEFAULT CURRENT_TIMESTAMP(6),
                        PRIMARY KEY (`tenant_id`, `key_id`)
                    ) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4"
                ),
                params: Vec::new(),
            },
        ]
    };
    execute_queries(database_url, &queries, true)?;
    Ok(())
}

/// Register or update a tenant-scoped FileRef-to-subject retention binding.
pub fn register_file_subject(
    database_url: &str,
    record: &NewFileSubject,
) -> Result<FileSubjectRecord, DatabaseError> {
    if record.tenant_id <= 0 {
        return Err(db_err(
            "privacy subject binding requires a positive tenant_id",
        ));
    }
    if !valid_token(&record.file_ref, 64)
        || !valid_token(&record.subject_id, 128)
        || !valid_token(&record.purpose, 64)
        || !valid_token(&record.classification, 32)
    {
        return Err(db_err("invalid privacy subject binding identifier"));
    }
    if let Some(retain_until) = &record.retain_until {
        if !valid_rfc3339_utc_like(retain_until) {
            return Err(db_err("invalid retain_until timestamp format"));
        }
    }
    if let Some(key_id) = &record.key_id {
        if !valid_token(key_id, 64) {
            return Err(db_err("invalid encryption key_id"));
        }
        if !is_key_usable(database_url, record.tenant_id, key_id)? {
            return Err(db_err("encryption key is missing, retired, or revoked"));
        }
    }

    let postgres = is_postgres_url(database_url);
    let cols = subject_columns(postgres);
    let existing = execute_query(
        database_url,
        &format!(
            "SELECT {cols} FROM {SUBJECTS_TABLE} \
             WHERE tenant_id = :tenant_id AND file_ref = :file_ref LIMIT 1"
        ),
        vec![
            ("tenant_id".into(), QueryValue::Int(record.tenant_id)),
            (
                "file_ref".into(),
                QueryValue::String(record.file_ref.clone()),
            ),
        ],
    )?;

    let now = current_timestamp_expr(postgres);
    let legal_hold_int = if record.legal_hold { 1 } else { 0 };
    if existing.rows.is_empty() {
        execute_query(
            database_url,
            &format!(
                "INSERT INTO {SUBJECTS_TABLE} (
                    tenant_id, file_ref, subject_id, purpose, classification,
                    legal_hold, retain_until, key_id, created_at, updated_at
                ) VALUES (
                    :tenant_id, :file_ref, :subject_id, :purpose, :classification,
                    :legal_hold, :retain_until, :key_id, {now}, {now}
                )"
            ),
            vec![
                ("tenant_id".into(), QueryValue::Int(record.tenant_id)),
                (
                    "file_ref".into(),
                    QueryValue::String(record.file_ref.clone()),
                ),
                (
                    "subject_id".into(),
                    QueryValue::String(record.subject_id.clone()),
                ),
                ("purpose".into(), QueryValue::String(record.purpose.clone())),
                (
                    "classification".into(),
                    QueryValue::String(record.classification.clone()),
                ),
                ("legal_hold".into(), QueryValue::Int(legal_hold_int)),
                (
                    "retain_until".into(),
                    opt_string_param(record.retain_until.as_deref()),
                ),
                ("key_id".into(), opt_string_param(record.key_id.as_deref())),
            ],
        )?;
    } else {
        execute_query(
            database_url,
            &format!(
                "UPDATE {SUBJECTS_TABLE} \
                 SET subject_id = :subject_id, purpose = :purpose, classification = :classification, \
                     legal_hold = :legal_hold, retain_until = :retain_until, key_id = :key_id, \
                     updated_at = {now} \
                 WHERE tenant_id = :tenant_id AND file_ref = :file_ref"
            ),
            vec![
                (
                    "subject_id".into(),
                    QueryValue::String(record.subject_id.clone()),
                ),
                ("purpose".into(), QueryValue::String(record.purpose.clone())),
                (
                    "classification".into(),
                    QueryValue::String(record.classification.clone()),
                ),
                ("legal_hold".into(), QueryValue::Int(legal_hold_int)),
                (
                    "retain_until".into(),
                    opt_string_param(record.retain_until.as_deref()),
                ),
                ("key_id".into(), opt_string_param(record.key_id.as_deref())),
                ("tenant_id".into(), QueryValue::Int(record.tenant_id)),
                ("file_ref".into(), QueryValue::String(record.file_ref.clone())),
            ],
        )?;
    }

    get_file_subject(database_url, record.tenant_id, &record.file_ref)?
        .ok_or_else(|| db_err("privacy file subject missing after write"))
}

pub fn get_file_subject(
    database_url: &str,
    tenant_id: i64,
    file_ref: &str,
) -> Result<Option<FileSubjectRecord>, DatabaseError> {
    if tenant_id <= 0 || !valid_token(file_ref, 64) {
        return Err(db_err("invalid tenant_id or file_ref"));
    }
    let postgres = is_postgres_url(database_url);
    let cols = subject_columns(postgres);
    let res = execute_query(
        database_url,
        &format!(
            "SELECT {cols} FROM {SUBJECTS_TABLE} \
             WHERE tenant_id = :tenant_id AND file_ref = :file_ref LIMIT 1"
        ),
        vec![
            ("tenant_id".into(), QueryValue::Int(tenant_id)),
            ("file_ref".into(), QueryValue::String(file_ref.to_owned())),
        ],
    )?;
    match (res.rows.first(), res.nulls.first()) {
        (Some(row), Some(nulls)) => Ok(Some(parse_subject_row(row, nulls)?)),
        _ => Ok(None),
    }
}

/// Update Legal Hold status on a registered FileRef.
pub fn set_file_legal_hold(
    database_url: &str,
    tenant_id: i64,
    file_ref: &str,
    legal_hold: bool,
) -> Result<bool, DatabaseError> {
    if tenant_id <= 0 || !valid_token(file_ref, 64) {
        return Err(db_err("invalid tenant_id or file_ref"));
    }
    if get_file_subject(database_url, tenant_id, file_ref)?.is_none() {
        return Ok(false);
    }
    let postgres = is_postgres_url(database_url);
    let now = current_timestamp_expr(postgres);
    execute_query(
        database_url,
        &format!(
            "UPDATE {SUBJECTS_TABLE} \
             SET legal_hold = :legal_hold, updated_at = {now} \
             WHERE tenant_id = :tenant_id AND file_ref = :file_ref"
        ),
        vec![
            (
                "legal_hold".into(),
                QueryValue::Int(if legal_hold { 1 } else { 0 }),
            ),
            ("tenant_id".into(), QueryValue::Int(tenant_id)),
            ("file_ref".into(), QueryValue::String(file_ref.to_owned())),
        ],
    )?;
    Ok(true)
}

/// Update `retain_until` timestamp on a registered FileRef.
pub fn set_file_retain_until(
    database_url: &str,
    tenant_id: i64,
    file_ref: &str,
    retain_until: Option<&str>,
) -> Result<bool, DatabaseError> {
    if tenant_id <= 0 || !valid_token(file_ref, 64) {
        return Err(db_err("invalid tenant_id or file_ref"));
    }
    if let Some(ts) = retain_until {
        if !valid_rfc3339_utc_like(ts) {
            return Err(db_err("invalid retain_until timestamp format"));
        }
    }
    if get_file_subject(database_url, tenant_id, file_ref)?.is_none() {
        return Ok(false);
    }
    let postgres = is_postgres_url(database_url);
    let now = current_timestamp_expr(postgres);
    execute_query(
        database_url,
        &format!(
            "UPDATE {SUBJECTS_TABLE} \
             SET retain_until = :retain_until, updated_at = {now} \
             WHERE tenant_id = :tenant_id AND file_ref = :file_ref"
        ),
        vec![
            ("retain_until".into(), opt_string_param(retain_until)),
            ("tenant_id".into(), QueryValue::Int(tenant_id)),
            ("file_ref".into(), QueryValue::String(file_ref.to_owned())),
        ],
    )?;
    Ok(true)
}

fn list_subject_files(
    database_url: &str,
    tenant_id: i64,
    subject_id: &str,
) -> Result<Vec<FileSubjectRecord>, DatabaseError> {
    let postgres = is_postgres_url(database_url);
    let cols = subject_columns(postgres);
    let res = execute_query(
        database_url,
        &format!(
            "SELECT {cols} FROM {SUBJECTS_TABLE} \
             WHERE tenant_id = :tenant_id AND subject_id = :subject_id \
             ORDER BY file_ref ASC"
        ),
        vec![
            ("tenant_id".into(), QueryValue::Int(tenant_id)),
            (
                "subject_id".into(),
                QueryValue::String(subject_id.to_owned()),
            ),
        ],
    )?;
    let mut records = Vec::with_capacity(res.rows.len());
    for (row, nulls) in res.rows.iter().zip(res.nulls.iter()) {
        records.push(parse_subject_row(row, nulls)?);
    }
    Ok(records)
}

/// Preview which FileRefs for a subject can be erased vs blocked by hold/retention.
pub fn preview_subject_erasure(
    database_url: &str,
    tenant_id: i64,
    subject_id: &str,
    now_utc_iso: &str,
) -> Result<SubjectErasurePreview, DatabaseError> {
    if tenant_id <= 0 || !valid_token(subject_id, 128) || !valid_rfc3339_utc_like(now_utc_iso) {
        return Err(db_err("invalid erasure preview arguments"));
    }
    let files = list_subject_files(database_url, tenant_id, subject_id)?;
    let tombstones = list_subject_tombstones(database_url, tenant_id, subject_id)?;
    let erased_set: HashSet<String> = tombstones.into_iter().map(|t| t.file_ref).collect();

    let mut erasable_files = Vec::new();
    let mut already_erased_files = Vec::new();
    let mut blocked_files = Vec::new();
    let mut digest = Sha256::new();
    digest.update(tenant_id.to_be_bytes());
    digest.update(subject_id.as_bytes());

    for file in files {
        let state_tag = if erased_set.contains(&file.file_ref) {
            already_erased_files.push(file.file_ref.clone());
            "already_erased"
        } else if file.legal_hold {
            blocked_files.push(BlockedErasureItem {
                file_ref: file.file_ref.clone(),
                reason: "legal_hold".into(),
                legal_hold: true,
                retain_until: file.retain_until.clone(),
            });
            "blocked:legal_hold"
        } else if file
            .retain_until
            .as_deref()
            .is_some_and(|until| until > now_utc_iso)
        {
            blocked_files.push(BlockedErasureItem {
                file_ref: file.file_ref.clone(),
                reason: "active_retention".into(),
                legal_hold: false,
                retain_until: file.retain_until.clone(),
            });
            "blocked:active_retention"
        } else {
            erasable_files.push(file.file_ref.clone());
            "erasable"
        };
        digest.update(b"|");
        digest.update(file.file_ref.as_bytes());
        digest.update(b":");
        digest.update(state_tag.as_bytes());
        if let Some(until) = &file.retain_until {
            digest.update(b":");
            digest.update(until.as_bytes());
        }
    }

    Ok(SubjectErasurePreview {
        tenant_id,
        subject_id: subject_id.to_owned(),
        preview_fingerprint: format!("{:x}", digest.finalize()),
        erasable_files,
        already_erased_files,
        blocked_files,
    })
}

/// Record a durable erasure tombstone so restore workflows never resurrect erased FileRefs.
pub fn record_erasure_tombstone(
    database_url: &str,
    tenant_id: i64,
    subject_id: &str,
    file_ref: &str,
    actor_user_id: i64,
    reason: &str,
) -> Result<ErasureTombstone, DatabaseError> {
    if tenant_id <= 0
        || actor_user_id <= 0
        || !valid_token(subject_id, 128)
        || !valid_token(file_ref, 64)
    {
        return Err(db_err("invalid erasure tombstone parameters"));
    }
    let clean_reason = sanitize_reason(reason)?;
    let postgres = is_postgres_url(database_url);
    let cols = tombstone_columns(postgres);
    let existing = execute_query(
        database_url,
        &format!(
            "SELECT {cols} FROM {TOMBSTONES_TABLE} \
             WHERE tenant_id = :tenant_id AND file_ref = :file_ref LIMIT 1"
        ),
        vec![
            ("tenant_id".into(), QueryValue::Int(tenant_id)),
            ("file_ref".into(), QueryValue::String(file_ref.to_owned())),
        ],
    )?;
    if let (Some(row), Some(nulls)) = (existing.rows.first(), existing.nulls.first()) {
        let tombstone = parse_tombstone_row(row, nulls)?;
        if tombstone.subject_id != subject_id {
            return Err(db_err(
                "erasure tombstone already exists for a different subject",
            ));
        }
        return Ok(tombstone);
    }

    let tombstone_id = deterministic_tombstone_id(tenant_id, file_ref);
    let now = current_timestamp_expr(postgres);
    execute_query(
        database_url,
        &format!(
            "INSERT INTO {TOMBSTONES_TABLE} (
                tombstone_id, tenant_id, subject_id, file_ref, actor_user_id, reason, erased_at
            ) VALUES (
                :tombstone_id, :tenant_id, :subject_id, :file_ref, :actor_user_id, :reason, {now}
            )"
        ),
        vec![
            (
                "tombstone_id".into(),
                QueryValue::String(tombstone_id.clone()),
            ),
            ("tenant_id".into(), QueryValue::Int(tenant_id)),
            (
                "subject_id".into(),
                QueryValue::String(subject_id.to_owned()),
            ),
            ("file_ref".into(), QueryValue::String(file_ref.to_owned())),
            ("actor_user_id".into(), QueryValue::Int(actor_user_id)),
            ("reason".into(), QueryValue::String(clean_reason)),
        ],
    )?;

    let inserted = execute_query(
        database_url,
        &format!(
            "SELECT {cols} FROM {TOMBSTONES_TABLE} WHERE tombstone_id = :tombstone_id LIMIT 1"
        ),
        vec![("tombstone_id".into(), QueryValue::String(tombstone_id))],
    )?;
    match (inserted.rows.first(), inserted.nulls.first()) {
        (Some(row), Some(nulls)) => parse_tombstone_row(row, nulls),
        _ => Err(db_err("erasure tombstone missing after insert")),
    }
}

pub fn list_subject_tombstones(
    database_url: &str,
    tenant_id: i64,
    subject_id: &str,
) -> Result<Vec<ErasureTombstone>, DatabaseError> {
    if tenant_id <= 0 || !valid_token(subject_id, 128) {
        return Err(db_err("invalid tenant_id or subject_id"));
    }
    let postgres = is_postgres_url(database_url);
    let cols = tombstone_columns(postgres);
    let res = execute_query(
        database_url,
        &format!(
            "SELECT {cols} FROM {TOMBSTONES_TABLE} \
             WHERE tenant_id = :tenant_id AND subject_id = :subject_id \
             ORDER BY file_ref ASC"
        ),
        vec![
            ("tenant_id".into(), QueryValue::Int(tenant_id)),
            (
                "subject_id".into(),
                QueryValue::String(subject_id.to_owned()),
            ),
        ],
    )?;
    let mut out = Vec::with_capacity(res.rows.len());
    for (row, nulls) in res.rows.iter().zip(res.nulls.iter()) {
        out.push(parse_tombstone_row(row, nulls)?);
    }
    Ok(out)
}

pub fn list_erased_tombstones(
    database_url: &str,
    tenant_id: Option<i64>,
) -> Result<Vec<ErasureTombstone>, DatabaseError> {
    let postgres = is_postgres_url(database_url);
    let cols = tombstone_columns(postgres);
    let (sql, params) = match tenant_id {
        Some(tid) if tid > 0 => (
            format!(
                "SELECT {cols} FROM {TOMBSTONES_TABLE} WHERE tenant_id = :tenant_id \
                 ORDER BY tenant_id ASC, file_ref ASC"
            ),
            vec![("tenant_id".into(), QueryValue::Int(tid))],
        ),
        Some(_) => return Err(db_err("tenant_id filter must be positive")),
        None => (
            format!("SELECT {cols} FROM {TOMBSTONES_TABLE} ORDER BY tenant_id ASC, file_ref ASC"),
            Vec::new(),
        ),
    };
    let res = execute_query(database_url, &sql, params)?;
    let mut out = Vec::with_capacity(res.rows.len());
    for (row, nulls) in res.rows.iter().zip(res.nulls.iter()) {
        out.push(parse_tombstone_row(row, nulls)?);
    }
    Ok(out)
}

/// Register a new active tenant encryption key.
pub fn register_encryption_key(
    database_url: &str,
    tenant_id: i64,
    key_id: &str,
    algorithm: &str,
) -> Result<PrivacyKeyRecord, DatabaseError> {
    if tenant_id <= 0 || !valid_token(key_id, 64) || !valid_token(algorithm, 32) {
        return Err(db_err("invalid encryption key registration parameters"));
    }
    if get_key(database_url, tenant_id, key_id)?.is_some() {
        return Err(db_err("encryption key already exists for tenant"));
    }
    let postgres = is_postgres_url(database_url);
    let now = current_timestamp_expr(postgres);
    execute_query(
        database_url,
        &format!(
            "INSERT INTO {KEYS_TABLE} (
                tenant_id, key_id, version, status, algorithm, rotated_from, reason,
                created_at, updated_at
            ) VALUES (
                :tenant_id, :key_id, 1, 'active', :algorithm, NULL, NULL, {now}, {now}
            )"
        ),
        vec![
            ("tenant_id".into(), QueryValue::Int(tenant_id)),
            ("key_id".into(), QueryValue::String(key_id.to_owned())),
            ("algorithm".into(), QueryValue::String(algorithm.to_owned())),
        ],
    )?;
    get_key(database_url, tenant_id, key_id)?
        .ok_or_else(|| db_err("encryption key missing after insert"))
}

pub fn get_key(
    database_url: &str,
    tenant_id: i64,
    key_id: &str,
) -> Result<Option<PrivacyKeyRecord>, DatabaseError> {
    if tenant_id <= 0 || !valid_token(key_id, 64) {
        return Err(db_err("invalid tenant_id or key_id"));
    }
    let postgres = is_postgres_url(database_url);
    let cols = key_columns(postgres);
    let res = execute_query(
        database_url,
        &format!(
            "SELECT {cols} FROM {KEYS_TABLE} \
             WHERE tenant_id = :tenant_id AND key_id = :key_id LIMIT 1"
        ),
        vec![
            ("tenant_id".into(), QueryValue::Int(tenant_id)),
            ("key_id".into(), QueryValue::String(key_id.to_owned())),
        ],
    )?;
    match (res.rows.first(), res.nulls.first()) {
        (Some(row), Some(nulls)) => Ok(Some(parse_key_row(row, nulls)?)),
        _ => Ok(None),
    }
}

pub fn is_key_usable(
    database_url: &str,
    tenant_id: i64,
    key_id: &str,
) -> Result<bool, DatabaseError> {
    Ok(get_key(database_url, tenant_id, key_id)?.is_some_and(|key| key.status == "active"))
}

pub fn list_privacy_keys(
    database_url: &str,
    tenant_id: i64,
) -> Result<Vec<PrivacyKeyRecord>, DatabaseError> {
    if tenant_id <= 0 {
        return Err(db_err("invalid tenant_id"));
    }
    let postgres = is_postgres_url(database_url);
    let cols = key_columns(postgres);
    let res = execute_query(
        database_url,
        &format!(
            "SELECT {cols} FROM {KEYS_TABLE} WHERE tenant_id = :tenant_id ORDER BY version ASC, key_id ASC"
        ),
        vec![("tenant_id".into(), QueryValue::Int(tenant_id))],
    )?;
    let mut out = Vec::with_capacity(res.rows.len());
    for (row, nulls) in res.rows.iter().zip(res.nulls.iter()) {
        out.push(parse_key_row(row, nulls)?);
    }
    Ok(out)
}

/// Transactionally retire an active key, register its successor, and rebind subject files.
pub fn rotate_encryption_key(
    database_url: &str,
    tenant_id: i64,
    old_key_id: &str,
    new_key_id: &str,
    algorithm: &str,
    reason: &str,
) -> Result<KeyRotationResult, DatabaseError> {
    if tenant_id <= 0
        || !valid_token(old_key_id, 64)
        || !valid_token(new_key_id, 64)
        || !valid_token(algorithm, 32)
        || old_key_id == new_key_id
    {
        return Err(db_err("invalid key rotation parameters"));
    }
    let clean_reason = sanitize_reason(reason)?;
    let existing_old = get_key(database_url, tenant_id, old_key_id)?
        .ok_or_else(|| db_err("source encryption key not found"))?;
    if existing_old.status != "active" {
        return Err(db_err("only active encryption keys can be rotated"));
    }
    if get_key(database_url, tenant_id, new_key_id)?.is_some() {
        return Err(db_err("target encryption key already exists"));
    }

    let next_version = existing_old
        .version
        .checked_add(1)
        .ok_or_else(|| db_err("key version overflow"))?;
    let postgres = is_postgres_url(database_url);
    let now = current_timestamp_expr(postgres);
    let queries = vec![
        Query {
            sql: format!(
                "UPDATE {KEYS_TABLE} \
                 SET status = 'retired', reason = :reason, updated_at = {now} \
                 WHERE tenant_id = :tenant_id AND key_id = :old_key_id"
            ),
            params: vec![
                ("reason".into(), QueryValue::String(clean_reason.clone())),
                ("tenant_id".into(), QueryValue::Int(tenant_id)),
                (
                    "old_key_id".into(),
                    QueryValue::String(old_key_id.to_owned()),
                ),
            ],
        },
        Query {
            sql: format!(
                "INSERT INTO {KEYS_TABLE} (
                    tenant_id, key_id, version, status, algorithm, rotated_from, reason,
                    created_at, updated_at
                ) VALUES (
                    :tenant_id, :new_key_id, :version, 'active', :algorithm, :rotated_from, :reason,
                    {now}, {now}
                )"
            ),
            params: vec![
                ("tenant_id".into(), QueryValue::Int(tenant_id)),
                (
                    "new_key_id".into(),
                    QueryValue::String(new_key_id.to_owned()),
                ),
                ("version".into(), QueryValue::Int(next_version)),
                ("algorithm".into(), QueryValue::String(algorithm.to_owned())),
                (
                    "rotated_from".into(),
                    QueryValue::String(old_key_id.to_owned()),
                ),
                ("reason".into(), QueryValue::String(clean_reason)),
            ],
        },
        Query {
            sql: format!(
                "UPDATE {SUBJECTS_TABLE} \
                 SET key_id = :new_key_id, updated_at = {now} \
                 WHERE tenant_id = :tenant_id AND key_id = :old_key_id"
            ),
            params: vec![
                (
                    "new_key_id".into(),
                    QueryValue::String(new_key_id.to_owned()),
                ),
                ("tenant_id".into(), QueryValue::Int(tenant_id)),
                (
                    "old_key_id".into(),
                    QueryValue::String(old_key_id.to_owned()),
                ),
            ],
        },
    ];
    execute_queries(database_url, &queries, true)?;

    let previous_key = get_key(database_url, tenant_id, old_key_id)?
        .ok_or_else(|| db_err("rotated source key missing after commit"))?;
    let new_key = get_key(database_url, tenant_id, new_key_id)?
        .ok_or_else(|| db_err("rotated target key missing after commit"))?;
    Ok(KeyRotationResult {
        previous_key,
        new_key,
    })
}

/// Permanently revoke a tenant encryption key so it can no longer be used.
pub fn revoke_encryption_key(
    database_url: &str,
    tenant_id: i64,
    key_id: &str,
    reason: &str,
) -> Result<PrivacyKeyRecord, DatabaseError> {
    if tenant_id <= 0 || !valid_token(key_id, 64) {
        return Err(db_err("invalid tenant_id or key_id"));
    }
    let clean_reason = sanitize_reason(reason)?;
    let existing = get_key(database_url, tenant_id, key_id)?
        .ok_or_else(|| db_err("encryption key not found"))?;
    if existing.status == "revoked" {
        return Ok(existing);
    }
    let postgres = is_postgres_url(database_url);
    let now = current_timestamp_expr(postgres);
    execute_query(
        database_url,
        &format!(
            "UPDATE {KEYS_TABLE} \
             SET status = 'revoked', reason = :reason, updated_at = {now} \
             WHERE tenant_id = :tenant_id AND key_id = :key_id"
        ),
        vec![
            ("reason".into(), QueryValue::String(clean_reason)),
            ("tenant_id".into(), QueryValue::Int(tenant_id)),
            ("key_id".into(), QueryValue::String(key_id.to_owned())),
        ],
    )?;
    get_key(database_url, tenant_id, key_id)?
        .ok_or_else(|| db_err("revoked key missing after update"))
}

/// Export a deterministic tenant-scoped metadata & key manifest for one data subject.
pub fn export_subject_manifest(
    database_url: &str,
    tenant_id: i64,
    subject_id: &str,
) -> Result<SubjectExportManifest, DatabaseError> {
    if tenant_id <= 0 || !valid_token(subject_id, 128) {
        return Err(db_err("invalid subject export arguments"));
    }
    let files = list_subject_files(database_url, tenant_id, subject_id)?;
    let tombstones = list_subject_tombstones(database_url, tenant_id, subject_id)?;
    let key_ids: BTreeSet<String> = files
        .iter()
        .filter_map(|file| file.key_id.clone())
        .collect();
    let mut keys = Vec::new();
    for key_id in key_ids {
        if let Some(record) = get_key(database_url, tenant_id, &key_id)? {
            keys.push(record);
        }
    }
    Ok(SubjectExportManifest {
        tenant_id,
        subject_id: subject_id.to_owned(),
        files,
        tombstones,
        keys,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitize_reason_strips_control_chars_and_enforces_min_len() {
        assert_eq!(sanitize_reason("ok!\u{001b}\n").unwrap(), "ok!");
    }

    #[test]
    fn sanitize_reason_rejects_short_text() {
        assert!(sanitize_reason("  a ").is_err());
        assert_eq!(
            sanitize_reason("gdpr\u{001b}-request").unwrap(),
            "gdpr-request"
        );
    }

    #[test]
    #[ignore = "requires disposable MariaDB/PostgreSQL database zelyra_auth_cli197_test"]
    fn live_privacy_retention_covers_holds_erasure_tombstones_export_and_key_revocation() {
        let database_url = std::env::var("ZELYRA_TEST_DATABASE_URL")
            .expect("set disposable MariaDB/PostgreSQL URL");
        let parsed = url::Url::parse(&database_url).unwrap();
        assert_eq!(parsed.path(), "/zelyra_auth_cli197_test");
        assert!(matches!(
            parsed.scheme(),
            "mariadb" | "mysql" | "postgres" | "postgresql"
        ));

        for table in [SUBJECTS_TABLE, TOMBSTONES_TABLE, KEYS_TABLE] {
            execute_query(
                &database_url,
                &format!("DROP TABLE IF EXISTS {table}"),
                Vec::new(),
            )
            .unwrap();
        }
        setup_privacy_retention(&database_url).unwrap();

        let key1 =
            register_encryption_key(&database_url, 11, "kek-2026-01", "AES-256-GCM").unwrap();
        assert_eq!(key1.version, 1);
        assert!(is_key_usable(&database_url, 11, "kek-2026-01").unwrap());

        let file_a = "550e8400-e29b-41d4-a716-446655440011";
        let file_b = "550e8400-e29b-41d4-a716-446655440012";
        register_file_subject(
            &database_url,
            &NewFileSubject {
                tenant_id: 11,
                file_ref: file_a.into(),
                subject_id: "cust-42".into(),
                purpose: "invoice".into(),
                classification: "confidential".into(),
                legal_hold: true,
                retain_until: Some("2027-01-01T00:00:00Z".into()),
                key_id: Some("kek-2026-01".into()),
            },
        )
        .unwrap();
        register_file_subject(
            &database_url,
            &NewFileSubject {
                tenant_id: 11,
                file_ref: file_b.into(),
                subject_id: "cust-42".into(),
                purpose: "support".into(),
                classification: "internal".into(),
                legal_hold: false,
                retain_until: Some("2025-01-01T00:00:00Z".into()),
                key_id: Some("kek-2026-01".into()),
            },
        )
        .unwrap();

        let preview =
            preview_subject_erasure(&database_url, 11, "cust-42", "2026-12-04T12:00:00Z").unwrap();
        assert_eq!(preview.erasable_files, vec![file_b.to_string()]);
        assert_eq!(preview.blocked_files.len(), 1);
        assert_eq!(preview.blocked_files[0].file_ref, file_a);
        assert_eq!(preview.blocked_files[0].reason, "legal_hold");

        let tomb = record_erasure_tombstone(
            &database_url,
            11,
            "cust-42",
            file_b,
            99,
            "subject requested erasure",
        )
        .unwrap();
        assert_eq!(tomb.file_ref, file_b);
        assert_eq!(
            list_erased_tombstones(&database_url, Some(11))
                .unwrap()
                .len(),
            1
        );

        // Rotate key and confirm subject file rebinding, then revoke old key.
        let rotated = rotate_encryption_key(
            &database_url,
            11,
            "kek-2026-01",
            "kek-2026-02",
            "AES-256-GCM",
            "scheduled quarterly rotation",
        )
        .unwrap();
        assert_eq!(rotated.previous_key.status, "retired");
        assert_eq!(rotated.new_key.version, 2);
        assert!(!is_key_usable(&database_url, 11, "kek-2026-01").unwrap());
        assert!(is_key_usable(&database_url, 11, "kek-2026-02").unwrap());

        let revoked =
            revoke_encryption_key(&database_url, 11, "kek-2026-02", "incident drill").unwrap();
        assert_eq!(revoked.status, "revoked");
        assert!(!is_key_usable(&database_url, 11, "kek-2026-02").unwrap());

        // Cross-tenant isolation on export and hold release.
        let tenant12_export = export_subject_manifest(&database_url, 12, "cust-42").unwrap();
        assert!(tenant12_export.files.is_empty());
        assert!(tenant12_export.tombstones.is_empty());

        let export = export_subject_manifest(&database_url, 11, "cust-42").unwrap();
        assert_eq!(export.files.len(), 2);
        assert_eq!(export.tombstones.len(), 1);
        assert_eq!(export.keys.len(), 1);
        assert_eq!(export.keys[0].key_id, "kek-2026-02");

        // Release hold & lower retain_until -> file_a becomes erasable.
        assert!(set_file_legal_hold(&database_url, 11, file_a, false).unwrap());
        assert!(set_file_retain_until(&database_url, 11, file_a, None).unwrap());
        let preview_after =
            preview_subject_erasure(&database_url, 11, "cust-42", "2026-12-04T12:00:00Z").unwrap();
        assert_eq!(preview_after.erasable_files, vec![file_a.to_string()]);
        assert_eq!(preview_after.already_erased_files, vec![file_b.to_string()]);

        for table in [SUBJECTS_TABLE, TOMBSTONES_TABLE, KEYS_TABLE] {
            execute_query(
                &database_url,
                &format!("DROP TABLE IF EXISTS {table}"),
                Vec::new(),
            )
            .unwrap();
        }
    }
}
