use std::collections::HashSet;

use chrono::Utc;
use serde::Deserialize;
use serde_json::json;
use zelyra_ast::Program;
use zelyra_database::privacy_retention::{
    export_subject_manifest, preview_subject_erasure, record_erasure_tombstone,
    revoke_encryption_key, rotate_encryption_key,
};
use zelyra_web::{file_storage::UploadStorageConfig, ApiRoute, AuthRoute, Response};

use super::file_retention_admin::{no_store, record_audit, unavailable};

const MAX_ERASE_REQUEST_BYTES: usize = 8 * 1024;
const MAX_KEY_REQUEST_BYTES: usize = 4 * 1024;

pub(super) const SUBJECT_EXPORT_PATH: &str = "/__zelyra/privacy/subjects/{subject_id}/export";
pub(super) const SUBJECT_ERASE_PATH: &str = "/__zelyra/privacy/subjects/{subject_id}/erase";
pub(super) const RESERVED_SUBJECT_EXPORT_PATH: &str = "/__zelyra/privacy/subjects/00000000/export";
pub(super) const RESERVED_SUBJECT_ERASE_PATH: &str = "/__zelyra/privacy/subjects/00000000/erase";
pub(super) const KEYS_ROTATE_PATH: &str = "/__zelyra/privacy/keys/rotate";
pub(super) const KEYS_REVOKE_PATH: &str = "/__zelyra/privacy/keys/revoke";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EraseConfirmRequest {
    preview_fingerprint: String,
    reason: String,
    as_of: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct KeyRotateRequest {
    old_key_id: String,
    new_key_id: String,
    algorithm: String,
    reason: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct KeyRevokeRequest {
    key_id: String,
    reason: String,
}

pub(super) fn api_routes(
    program: &Program,
    auth_route: Option<&AuthRoute>,
    database_url: Option<String>,
    capability_grants: Option<&HashSet<String>>,
    storage: Option<&UploadStorageConfig>,
) -> Vec<ApiRoute> {
    let Some(auth) = auth_route else {
        return Vec::new();
    };
    let Some(audit_table) = auth.audit_table.clone() else {
        return Vec::new();
    };
    if capability_grants
        .is_some_and(|grants| !grants.contains("Database") && !grants.contains("Database(write)"))
    {
        return Vec::new();
    }
    let Some(tenant_column) = program.tables.iter().find_map(|table| {
        table
            .tenant_scope
            .as_ref()
            .map(|scope| scope.column.clone())
    }) else {
        return Vec::new();
    };
    let Some(database_url) = database_url else {
        return Vec::new();
    };
    let Some(storage) = storage.cloned() else {
        return Vec::new();
    };
    let audit_chain = auth.audit_chain;

    let export_route = ApiRoute::new_with_verified_context(
        "GET",
        SUBJECT_EXPORT_PATH,
        Some(tenant_column.clone()),
        {
            let database_url = database_url.clone();
            let audit_table = audit_table.clone();
            move |_request, path_params, tenant_id, actor_user_id| {
                let Some((tenant_id, actor_user_id)) = verified_context(tenant_id, actor_user_id)
                else {
                    return no_store(Response::json(
                        401,
                        r#"{"error":"verified tenant session required"}"#,
                    ));
                };
                let Some(subject_id) = path_params
                    .get("subject_id")
                    .filter(|value| valid_token(value, 128))
                else {
                    return no_store(Response::json(400, r#"{"error":"invalid subject_id"}"#));
                };
                let Ok(manifest) = export_subject_manifest(&database_url, tenant_id, subject_id)
                else {
                    return unavailable();
                };
                let details = format!(
                    "tenant_id={tenant_id};subject_id={subject_id};files={};tombstones={};keys={}",
                    manifest.files.len(),
                    manifest.tombstones.len(),
                    manifest.keys.len()
                );
                if !record_audit(
                    &database_url,
                    &audit_table,
                    audit_chain,
                    actor_user_id,
                    "privacy.subject.exported",
                    &details,
                ) {
                    return unavailable();
                }
                no_store(Response::json(200, export_manifest_json(&manifest)))
            }
        },
    )
    .with_auth(true, vec!["privacy.subjects.export".into()])
    .with_session_user_id(true)
    .with_metadata(
        Some("v1".into()),
        false,
        Some(zelyra_ast::ApiRateLimit {
            requests: 20,
            window_seconds: 60,
        }),
    );

    let erase_preview_route = ApiRoute::new_with_verified_context(
        "GET",
        SUBJECT_ERASE_PATH,
        Some(tenant_column.clone()),
        {
            let database_url = database_url.clone();
            let audit_table = audit_table.clone();
            move |request, path_params, tenant_id, actor_user_id| {
                let Some((tenant_id, actor_user_id)) = verified_context(tenant_id, actor_user_id)
                else {
                    return no_store(Response::json(
                        401,
                        r#"{"error":"verified tenant session required"}"#,
                    ));
                };
                let Some(subject_id) = path_params
                    .get("subject_id")
                    .filter(|value| valid_token(value, 128))
                else {
                    return no_store(Response::json(400, r#"{"error":"invalid subject_id"}"#));
                };
                let as_of = match query_param(&request.target, "as_of") {
                    Some(ts) if valid_utc_token(&ts) => ts,
                    Some(_) => {
                        return no_store(Response::json(
                            400,
                            r#"{"error":"invalid as_of UTC timestamp"}"#,
                        ))
                    }
                    None => Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string(),
                };
                let Ok(preview) =
                    preview_subject_erasure(&database_url, tenant_id, subject_id, &as_of)
                else {
                    return unavailable();
                };
                let details = format!(
                    "tenant_id={tenant_id};subject_id={subject_id};erasable={};blocked={};fingerprint={}",
                    preview.erasable_files.len(),
                    preview.blocked_files.len(),
                    preview.preview_fingerprint
                );
                if !record_audit(
                    &database_url,
                    &audit_table,
                    audit_chain,
                    actor_user_id,
                    "privacy.subject.erasure_previewed",
                    &details,
                ) {
                    return unavailable();
                }
                no_store(Response::json(200, erasure_preview_json(&preview)))
            }
        },
    )
    .with_auth(true, vec!["privacy.subjects.erase".into()])
    .with_session_user_id(true)
    .with_metadata(
        Some("v1".into()),
        false,
        Some(zelyra_ast::ApiRateLimit {
            requests: 20,
            window_seconds: 60,
        }),
    );

    let erase_confirm_route = ApiRoute::new_with_verified_context(
        "POST",
        SUBJECT_ERASE_PATH,
        Some(tenant_column.clone()),
        {
            let database_url = database_url.clone();
            let audit_table = audit_table.clone();
            move |request, path_params, tenant_id, actor_user_id| {
                let Some((tenant_id, actor_user_id)) = verified_context(tenant_id, actor_user_id)
                else {
                    return no_store(Response::json(
                        401,
                        r#"{"error":"verified tenant session required"}"#,
                    ));
                };
                let Some(subject_id) = path_params
                    .get("subject_id")
                    .filter(|value| valid_token(value, 128))
                else {
                    return no_store(Response::json(400, r#"{"error":"invalid subject_id"}"#));
                };
                if request.body.len() > MAX_ERASE_REQUEST_BYTES {
                    return no_store(Response::json(413, r#"{"error":"request too large"}"#));
                }
                let payload: EraseConfirmRequest = match serde_json::from_str(&request.body) {
                    Ok(payload) => payload,
                    Err(_) => {
                        return no_store(Response::json(
                            400,
                            r#"{"error":"invalid erasure confirmation request"}"#,
                        ))
                    }
                };
                if payload.preview_fingerprint.len() != 64
                    || !payload
                        .preview_fingerprint
                        .bytes()
                        .all(|byte| byte.is_ascii_hexdigit())
                {
                    return no_store(Response::json(
                        400,
                        r#"{"error":"invalid preview_fingerprint"}"#,
                    ));
                }
                let reason = payload.reason.trim();
                if reason.len() < 3 || reason.len() > 256 || reason.chars().any(char::is_control) {
                    return no_store(Response::json(
                        400,
                        r#"{"error":"reason must be 3..=256 printable characters"}"#,
                    ));
                }
                let as_of = match payload.as_of {
                    Some(ts) if valid_utc_token(&ts) => ts,
                    Some(_) => {
                        return no_store(Response::json(
                            400,
                            r#"{"error":"invalid as_of UTC timestamp"}"#,
                        ))
                    }
                    None => Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string(),
                };
                let Ok(preview) =
                    preview_subject_erasure(&database_url, tenant_id, subject_id, &as_of)
                else {
                    return unavailable();
                };
                if preview.preview_fingerprint != payload.preview_fingerprint {
                    return no_store(Response::json(
                        409,
                        r#"{"error":"subject retention state changed; preview again"}"#,
                    ));
                }
                if preview.erasable_files.is_empty() && !preview.blocked_files.is_empty() {
                    return no_store(Response::json(
                        409,
                        json!({
                            "error": "subject files are blocked by legal hold or active retention",
                            "blockedFiles": preview.blocked_files.iter().map(|b| json!({
                                "fileRef": b.file_ref,
                                "reason": b.reason,
                                "legalHold": b.legal_hold,
                                "retainUntil": b.retain_until,
                            })).collect::<Vec<_>>(),
                        })
                        .to_string(),
                    ));
                }

                let details = format!(
                    "tenant_id={tenant_id};subject_id={subject_id};erasable={};blocked={};fingerprint={};reason={}",
                    preview.erasable_files.len(),
                    preview.blocked_files.len(),
                    preview.preview_fingerprint,
                    reason.replace(';', ",")
                );
                if !record_audit(
                    &database_url,
                    &audit_table,
                    audit_chain,
                    actor_user_id,
                    "privacy.subject.erased",
                    &details,
                ) {
                    return unavailable();
                }

                let backend = match storage.open_for_tenant(tenant_id) {
                    Ok(backend) => backend,
                    Err(_) => return unavailable(),
                };
                let mut erased_files = Vec::new();
                let mut failed_files = Vec::new();
                let mut tombstones = Vec::new();
                for file_ref in &preview.erasable_files {
                    match backend.remove_upload(tenant_id, file_ref) {
                        Ok(()) => {
                            match record_erasure_tombstone(
                                &database_url,
                                tenant_id,
                                subject_id,
                                file_ref,
                                actor_user_id,
                                reason,
                            ) {
                                Ok(tomb) => {
                                    erased_files.push(file_ref.clone());
                                    tombstones.push(json!({
                                        "tombstoneId": tomb.tombstone_id,
                                        "fileRef": tomb.file_ref,
                                        "erasedAt": tomb.erased_at,
                                    }));
                                }
                                Err(_) => failed_files.push(file_ref.clone()),
                            }
                        }
                        Err(_) => failed_files.push(file_ref.clone()),
                    }
                }

                let status = if erased_files.is_empty() && !failed_files.is_empty() {
                    409
                } else {
                    200
                };
                no_store(Response::json(
                    status,
                    json!({
                        "tenantId": tenant_id,
                        "subjectId": subject_id,
                        "erasedFiles": erased_files,
                        "alreadyErasedFiles": preview.already_erased_files,
                        "failedFiles": failed_files,
                        "blockedFiles": preview.blocked_files.iter().map(|b| json!({
                            "fileRef": b.file_ref,
                            "reason": b.reason,
                            "legalHold": b.legal_hold,
                            "retainUntil": b.retain_until,
                        })).collect::<Vec<_>>(),
                        "tombstones": tombstones,
                    })
                    .to_string(),
                ))
            }
        },
    )
    .with_auth(true, vec!["privacy.subjects.erase".into()])
    .with_session_user_id(true)
    .with_metadata(
        Some("v1".into()),
        false,
        Some(zelyra_ast::ApiRateLimit {
            requests: 10,
            window_seconds: 60,
        }),
    );

    let key_rotate_route = ApiRoute::new_with_verified_context(
        "POST",
        KEYS_ROTATE_PATH,
        Some(tenant_column.clone()),
        {
            let database_url = database_url.clone();
            let audit_table = audit_table.clone();
            move |request, _path_params, tenant_id, actor_user_id| {
                let Some((tenant_id, actor_user_id)) = verified_context(tenant_id, actor_user_id)
                else {
                    return no_store(Response::json(
                        401,
                        r#"{"error":"verified tenant session required"}"#,
                    ));
                };
                if request.body.len() > MAX_KEY_REQUEST_BYTES {
                    return no_store(Response::json(413, r#"{"error":"request too large"}"#));
                }
                let payload: KeyRotateRequest = match serde_json::from_str(&request.body) {
                    Ok(payload) => payload,
                    Err(_) => {
                        return no_store(Response::json(
                            400,
                            r#"{"error":"invalid key rotation request"}"#,
                        ))
                    }
                };
                if !valid_token(&payload.old_key_id, 64)
                    || !valid_token(&payload.new_key_id, 64)
                    || !valid_token(&payload.algorithm, 32)
                    || payload.old_key_id == payload.new_key_id
                {
                    return no_store(Response::json(
                        400,
                        r#"{"error":"invalid key rotation identifier"}"#,
                    ));
                }
                let reason = payload.reason.trim();
                if reason.len() < 3 || reason.len() > 256 || reason.chars().any(char::is_control) {
                    return no_store(Response::json(
                        400,
                        r#"{"error":"reason must be 3..=256 printable characters"}"#,
                    ));
                }
                let details = format!(
                    "tenant_id={tenant_id};old_key={};new_key={};reason={}",
                    payload.old_key_id,
                    payload.new_key_id,
                    reason.replace(';', ",")
                );
                if !record_audit(
                    &database_url,
                    &audit_table,
                    audit_chain,
                    actor_user_id,
                    "privacy.key.rotated",
                    &details,
                ) {
                    return unavailable();
                }
                match rotate_encryption_key(
                    &database_url,
                    tenant_id,
                    &payload.old_key_id,
                    &payload.new_key_id,
                    &payload.algorithm,
                    reason,
                ) {
                    Ok(result) => no_store(Response::json(
                        200,
                        json!({
                            "previousKey": key_json(&result.previous_key),
                            "newKey": key_json(&result.new_key),
                        })
                        .to_string(),
                    )),
                    Err(_) => no_store(Response::json(
                        409,
                        r#"{"error":"encryption key rotation rejected"}"#,
                    )),
                }
            }
        },
    )
    .with_auth(true, vec!["privacy.keys.manage".into()])
    .with_session_user_id(true)
    .with_metadata(
        Some("v1".into()),
        false,
        Some(zelyra_ast::ApiRateLimit {
            requests: 10,
            window_seconds: 60,
        }),
    );

    let key_revoke_route = ApiRoute::new_with_verified_context(
        "POST",
        KEYS_REVOKE_PATH,
        Some(tenant_column),
        move |request, _path_params, tenant_id, actor_user_id| {
            let Some((tenant_id, actor_user_id)) = verified_context(tenant_id, actor_user_id)
            else {
                return no_store(Response::json(
                    401,
                    r#"{"error":"verified tenant session required"}"#,
                ));
            };
            if request.body.len() > MAX_KEY_REQUEST_BYTES {
                return no_store(Response::json(413, r#"{"error":"request too large"}"#));
            }
            let payload: KeyRevokeRequest = match serde_json::from_str(&request.body) {
                Ok(payload) => payload,
                Err(_) => {
                    return no_store(Response::json(
                        400,
                        r#"{"error":"invalid key revocation request"}"#,
                    ))
                }
            };
            if !valid_token(&payload.key_id, 64) {
                return no_store(Response::json(400, r#"{"error":"invalid key_id"}"#));
            }
            let reason = payload.reason.trim();
            if reason.len() < 3 || reason.len() > 256 || reason.chars().any(char::is_control) {
                return no_store(Response::json(
                    400,
                    r#"{"error":"reason must be 3..=256 printable characters"}"#,
                ));
            }
            let details = format!(
                "tenant_id={tenant_id};key_id={};reason={}",
                payload.key_id,
                reason.replace(';', ",")
            );
            if !record_audit(
                &database_url,
                &audit_table,
                audit_chain,
                actor_user_id,
                "privacy.key.revoked",
                &details,
            ) {
                return unavailable();
            }
            match revoke_encryption_key(&database_url, tenant_id, &payload.key_id, reason) {
                Ok(key) => no_store(Response::json(
                    200,
                    json!({ "key": key_json(&key) }).to_string(),
                )),
                Err(_) => no_store(Response::json(
                    404,
                    r#"{"error":"encryption key not found"}"#,
                )),
            }
        },
    )
    .with_auth(true, vec!["privacy.keys.manage".into()])
    .with_session_user_id(true)
    .with_metadata(
        Some("v1".into()),
        false,
        Some(zelyra_ast::ApiRateLimit {
            requests: 10,
            window_seconds: 60,
        }),
    );

    vec![
        export_route,
        erase_preview_route,
        erase_confirm_route,
        key_rotate_route,
        key_revoke_route,
    ]
}

fn verified_context(tenant_id: Option<i64>, actor_user_id: Option<i64>) -> Option<(i64, i64)> {
    Some((
        tenant_id.filter(|value| *value > 0)?,
        actor_user_id.filter(|value| *value > 0)?,
    ))
}

fn valid_token(value: &str, max_len: usize) -> bool {
    !value.is_empty()
        && value.len() <= max_len
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_.:/".contains(&byte))
}

fn valid_utc_token(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-:T+.Z".contains(&byte))
}

fn query_param(target: &str, key: &str) -> Option<String> {
    let (_, query) = target.split_once('?')?;
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=') {
            if k == key {
                return Some(v.replace("%3A", ":"));
            }
        }
    }
    None
}

fn key_json(key: &zelyra_database::privacy_retention::PrivacyKeyRecord) -> serde_json::Value {
    json!({
        "tenantId": key.tenant_id,
        "keyId": key.key_id,
        "version": key.version,
        "status": key.status,
        "algorithm": key.algorithm,
        "rotatedFrom": key.rotated_from,
        "reason": key.reason,
        "createdAt": key.created_at,
        "updatedAt": key.updated_at,
    })
}

fn erasure_preview_json(
    preview: &zelyra_database::privacy_retention::SubjectErasurePreview,
) -> String {
    json!({
        "tenantId": preview.tenant_id,
        "subjectId": preview.subject_id,
        "previewFingerprint": preview.preview_fingerprint,
        "erasableFiles": preview.erasable_files,
        "alreadyErasedFiles": preview.already_erased_files,
        "blockedFiles": preview.blocked_files.iter().map(|b| json!({
            "fileRef": b.file_ref,
            "reason": b.reason,
            "legalHold": b.legal_hold,
            "retainUntil": b.retain_until,
        })).collect::<Vec<_>>(),
    })
    .to_string()
}

fn export_manifest_json(
    manifest: &zelyra_database::privacy_retention::SubjectExportManifest,
) -> String {
    json!({
        "tenantId": manifest.tenant_id,
        "subjectId": manifest.subject_id,
        "files": manifest.files.iter().map(|f| json!({
            "fileRef": f.file_ref,
            "purpose": f.purpose,
            "classification": f.classification,
            "legalHold": f.legal_hold,
            "retainUntil": f.retain_until,
            "keyId": f.key_id,
            "createdAt": f.created_at,
            "updatedAt": f.updated_at,
        })).collect::<Vec<_>>(),
        "tombstones": manifest.tombstones.iter().map(|t| json!({
            "tombstoneId": t.tombstone_id,
            "fileRef": t.file_ref,
            "actorUserId": t.actor_user_id,
            "reason": t.reason,
            "erasedAt": t.erased_at,
        })).collect::<Vec<_>>(),
        "keys": manifest.keys.iter().map(key_json).collect::<Vec<_>>(),
    })
    .to_string()
}
