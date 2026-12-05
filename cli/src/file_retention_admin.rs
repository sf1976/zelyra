use std::collections::HashSet;

use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use zelyra_ast::Program;
use zelyra_database::{execute_queries, is_postgres_url};
use zelyra_web::{
    file_storage::{
        S3FileObjectKind, S3FileVersion, S3ObjectRetention, S3ObjectVersionLockStatus,
        S3RetentionMode, UploadStorageConfig,
    },
    ApiRoute, AuthRoute, Response,
};

const MAX_FILE_VERSIONS: usize = 2048;
const VERSION_PAGE_SIZE: usize = 128;
const MAX_REQUEST_BYTES: usize = 8 * 1024;
pub(super) const FILE_RETENTION_PATH: &str = "/__zelyra/storage/files/{file_ref}/retention";
pub(super) const RESERVED_PATH: &str =
    "/__zelyra/storage/files/00000000-0000-0000-0000-000000000000/retention";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ApplyRequest {
    preview_fingerprint: String,
    mode: Option<String>,
    retain_until: Option<String>,
    legal_hold: Option<bool>,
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
    let tenant_column = program.tables.iter().find_map(|table| {
        table
            .tenant_scope
            .as_ref()
            .map(|scope| scope.column.clone())
    });
    let Some(tenant_column) = tenant_column else {
        return Vec::new();
    };
    let Some(database_url) = database_url else {
        return Vec::new();
    };
    let Some(storage) = storage.cloned() else {
        return Vec::new();
    };
    let audit_chain = auth.audit_chain;

    let preview_route = ApiRoute::new_with_verified_context(
            "GET",
            FILE_RETENTION_PATH,
            Some(tenant_column.clone()),
            {
                let database_url = database_url.clone();
                let audit_table = audit_table.clone();
                let storage = storage.clone();
                move |_request, path_params, tenant_id, actor_user_id| {
                    let Some(tenant_id) = tenant_id.filter(|value| *value > 0) else {
                        return no_store(Response::json(401, r#"{"error":"verified tenant required"}"#));
                    };
                    let Some(actor_user_id) = actor_user_id.filter(|value| *value > 0) else {
                        return no_store(Response::json(401, r#"{"error":"verified session user required"}"#));
                    };
                    let Some(file_ref) = path_params.get("file_ref") else {
                        return no_store(Response::json(400, r#"{"error":"invalid FileRef"}"#));
                    };
                    if !valid_file_ref(file_ref) {
                        return no_store(Response::json(400, r#"{"error":"invalid FileRef"}"#));
                    }
                    let backend = match storage.open_for_tenant(tenant_id) {
                        Ok(backend) => backend,
                        Err(_) => return unavailable(),
                    };
                    let versions = match all_versions(backend.as_ref(), tenant_id, file_ref) {
                        Ok(versions) if !versions.is_empty() => versions,
                        Ok(_) => return no_store(Response::json(404, r#"{"error":"FileRef unavailable"}"#)),
                        Err(_) => return unavailable(),
                    };
                    let mut lock_states = Vec::new();
                    let mut objects = Vec::with_capacity(versions.len());
                    for version in &versions {
                        if version.is_delete_marker {
                            objects.push(json!({
                                "object": object_name(version.object),
                                "versionId": version.version_id,
                                "lastModified": version.last_modified,
                                "latest": version.is_latest,
                                "deleteMarker": true,
                            }));
                            continue;
                        }
                        let status = match backend.file_object_lock_status(
                            tenant_id,
                            file_ref,
                            version.object,
                            &version.version_id,
                        ) {
                            Ok(status) => status,
                            Err(_) => return unavailable(),
                        };
                        if status.version_id != version.version_id {
                            return unavailable();
                        }
                        lock_states.push((
                            version.object,
                            version.version_id.as_str(),
                            status.clone(),
                        ));
                        objects.push(json!({
                            "object": object_name(version.object),
                            "versionId": version.version_id,
                            "lastModified": version.last_modified,
                            "sizeBytes": version.size_bytes,
                            "latest": version.is_latest,
                            "retention": status.retention.map(|retention| json!({
                                "mode": retention_mode_name(retention.mode),
                                "retainUntil": retention.retain_until,
                            })),
                            "legalHold": status.legal_hold,
                        }));
                    }
                    let fingerprint = version_fingerprint(&versions, &lock_states);
                    let details = format!(
                        "tenant_id={tenant_id};file_ref={file_ref};versions={};fingerprint={fingerprint}",
                        versions.len()
                    );
                    if !record_audit(
                        &database_url,
                        &audit_table,
                        audit_chain,
                        actor_user_id,
                        "storage.retention.preview",
                        &details,
                    ) {
                        return unavailable();
                    }
                    no_store(Response::json(
                        200,
                        json!({
                            "fileRef": file_ref,
                            "fingerprint": fingerprint,
                            "versionCount": versions.len(),
                            "objects": objects,
                            "confirmationRequired": true,
                            "note": "Applying retention or changing a legal hold is an explicit provider operation. Confirm only after reviewing every listed content and manifest version.",
                        })
                        .to_string(),
                    ))
                }
            },
        )
        .with_auth(true, vec!["storage.retention.view".into()])
        .with_session_user_id(true)
        .with_metadata(
            Some("v1".into()),
            false,
            Some(zelyra_ast::ApiRateLimit {
                requests: 20,
                window_seconds: 60,
            }),
        );
    let apply_route = ApiRoute::new_with_verified_context(
        "POST",
        FILE_RETENTION_PATH,
        Some(tenant_column),
        move |request, path_params, tenant_id, actor_user_id| {
            let Some(tenant_id) = tenant_id.filter(|value| *value > 0) else {
                return no_store(Response::json(401, r#"{"error":"verified tenant required"}"#));
            };
            let Some(actor_user_id) = actor_user_id.filter(|value| *value > 0) else {
                return no_store(Response::json(401, r#"{"error":"verified session user required"}"#));
            };
            if request.body.len() > MAX_REQUEST_BYTES {
                return no_store(Response::json(413, r#"{"error":"request too large"}"#));
            }
            let apply: ApplyRequest = match serde_json::from_str(&request.body) {
                Ok(apply) => apply,
                Err(_) => return no_store(Response::json(400, r#"{"error":"invalid confirmation request"}"#)),
            };
            if apply.preview_fingerprint.len() != 64
                || !apply.preview_fingerprint.bytes().all(|byte| byte.is_ascii_hexdigit())
            {
                return no_store(Response::json(400, r#"{"error":"invalid preview fingerprint"}"#));
            }
            let action = match requested_action(&apply) {
                Ok(action) => action,
                Err(()) => return no_store(Response::json(400, r#"{"error":"specify either retention mode and retain_until, or legal_hold"}"#)),
            };
            let Some(file_ref) = path_params.get("file_ref") else {
                return no_store(Response::json(400, r#"{"error":"invalid FileRef"}"#));
            };
            if !valid_file_ref(file_ref) {
                return no_store(Response::json(400, r#"{"error":"invalid FileRef"}"#));
            }
            let backend = match storage.open_for_tenant(tenant_id) {
                Ok(backend) => backend,
                Err(_) => return unavailable(),
            };
            let versions = match all_versions(backend.as_ref(), tenant_id, file_ref) {
                Ok(versions) if !versions.is_empty() => versions,
                Ok(_) => return no_store(Response::json(404, r#"{"error":"FileRef unavailable"}"#)),
                Err(_) => return unavailable(),
            };
            let mut lock_states = Vec::new();
            for version in versions.iter().filter(|version| !version.is_delete_marker) {
                let status = match backend.file_object_lock_status(
                    tenant_id,
                    file_ref,
                    version.object,
                    &version.version_id,
                ) {
                    Ok(status) => status,
                    Err(_) => return unavailable(),
                };
                if status.version_id != version.version_id {
                    return unavailable();
                }
                lock_states.push((version.object, version.version_id.as_str(), status));
            }
            if version_fingerprint(&versions, &lock_states) != apply.preview_fingerprint {
                return no_store(Response::json(409, r#"{"error":"FileRef versions changed; preview again"}"#));
            }
            let eligible = versions.iter().filter(|version| !version.is_delete_marker).collect::<Vec<_>>();
            if eligible.is_empty() {
                return no_store(Response::json(409, r#"{"error":"FileRef has no lockable object versions"}"#));
            }
            if let RequestedAction::Retention(ref retention) = action {
                if lock_states.iter().any(|(_, _, status)| {
                    retention
                        .validate_extension_of(status.retention.as_ref())
                        .is_err()
                }) {
                    return no_store(Response::json(
                        409,
                        r#"{"error":"requested retention would shorten or weaken an existing lock"}"#,
                    ));
                }
            }
            let details = format!(
                "tenant_id={tenant_id};file_ref={file_ref};versions={};fingerprint={};action={}",
                eligible.len(),
                apply.preview_fingerprint,
                action.audit_name(),
            );
            if !record_audit(
                &database_url,
                &audit_table,
                audit_chain,
                actor_user_id,
                "storage.retention.apply.requested",
                &details,
            ) {
                return unavailable();
            }
            for version in &eligible {
                let result = match action {
                    RequestedAction::Retention(ref retention) => backend
                        .set_file_object_retention(
                            tenant_id,
                            file_ref,
                            version.object,
                            &version.version_id,
                            retention.clone(),
                        )
                        .map(|_| ()),
                    RequestedAction::LegalHold(enabled) => backend
                        .set_file_object_legal_hold(
                            tenant_id,
                            file_ref,
                            version.object,
                            &version.version_id,
                            enabled,
                        )
                        .map(|_| ()),
                };
                if result.is_err() {
                    eprintln!("zelyra file retention: provider operation failed after audited request");
                    return no_store(Response::json(
                        502,
                        r#"{"error":"provider operation failed; inspect a fresh preview because earlier versions may already have changed"}"#,
                    ));
                }
            }
            no_store(Response::json(
                200,
                json!({ "status": "applied", "versionCount": eligible.len(), "fingerprint": apply.preview_fingerprint }).to_string(),
            ))
        },
    )
    .with_auth(true, vec!["storage.retention.apply".into()])
    .with_session_user_id(true)
    .with_metadata(
        Some("v1".into()),
        false,
        Some(zelyra_ast::ApiRateLimit {
            requests: 5,
            window_seconds: 60,
        }),
    );
    vec![preview_route, apply_route]
}

enum RequestedAction {
    Retention(S3ObjectRetention),
    LegalHold(bool),
}

impl RequestedAction {
    fn audit_name(&self) -> &'static str {
        match self {
            Self::Retention(retention) => match retention.mode {
                S3RetentionMode::Governance => "retention-governance",
                S3RetentionMode::Compliance => "retention-compliance",
            },
            Self::LegalHold(true) => "legal-hold-on",
            Self::LegalHold(false) => "legal-hold-off",
        }
    }
}

fn requested_action(request: &ApplyRequest) -> Result<RequestedAction, ()> {
    match (
        request.mode.as_deref(),
        request.retain_until.as_deref(),
        request.legal_hold,
    ) {
        (Some(mode), Some(retain_until), None) => {
            let mode = match mode {
                "GOVERNANCE" => S3RetentionMode::Governance,
                "COMPLIANCE" => S3RetentionMode::Compliance,
                _ => return Err(()),
            };
            let retain_until = DateTime::parse_from_rfc3339(retain_until)
                .map_err(|_| ())?
                .with_timezone(&Utc);
            if retain_until <= Utc::now() || retain_until.timestamp_subsec_nanos() != 0 {
                return Err(());
            }
            Ok(RequestedAction::Retention(S3ObjectRetention {
                mode,
                retain_until,
            }))
        }
        (None, None, Some(enabled)) => Ok(RequestedAction::LegalHold(enabled)),
        _ => Err(()),
    }
}

pub(super) fn all_versions(
    backend: &dyn zelyra_web::file_storage::FileStorageBackend,
    tenant_id: i64,
    file_ref: &str,
) -> Result<Vec<S3FileVersion>, ()> {
    let mut versions = Vec::new();
    let mut cursor: Option<String> = None;
    loop {
        let page = backend
            .list_file_versions(tenant_id, file_ref, cursor.as_deref(), VERSION_PAGE_SIZE)
            .map_err(|_| ())?;
        if versions.len() + page.versions.len() > MAX_FILE_VERSIONS {
            return Err(());
        }
        versions.extend(page.versions);
        match page.next_cursor {
            Some(next) => cursor = Some(next),
            None => break,
        }
    }
    versions.sort_by(|left, right| {
        object_name(left.object)
            .cmp(object_name(right.object))
            .then_with(|| left.version_id.cmp(&right.version_id))
    });
    Ok(versions)
}

pub(super) fn version_fingerprint(
    versions: &[S3FileVersion],
    lock_states: &[(S3FileObjectKind, &str, S3ObjectVersionLockStatus)],
) -> String {
    let mut digest = Sha256::new();
    for version in versions {
        digest.update(object_name(version.object).as_bytes());
        digest.update([0]);
        digest.update(version.version_id.as_bytes());
        digest.update([
            0,
            u8::from(version.is_delete_marker),
            u8::from(version.is_latest),
        ]);
        digest.update(version.last_modified.to_rfc3339().as_bytes());
        digest.update([0]);
        if let Some(size) = version.size_bytes {
            digest.update(size.to_be_bytes());
        } else {
            digest.update(b"unknown-size");
        }
        digest.update([0xff]);
    }
    for (object, version_id, status) in lock_states {
        digest.update(object_name(*object).as_bytes());
        digest.update([0]);
        digest.update(version_id.as_bytes());
        digest.update([0, u8::from(status.legal_hold)]);
        if let Some(retention) = &status.retention {
            digest.update(retention_mode_name(retention.mode).as_bytes());
            digest.update([0]);
            digest.update(retention.retain_until.to_rfc3339().as_bytes());
        } else {
            digest.update(b"no-retention");
        }
        digest.update([0xff]);
    }
    format!("{:x}", digest.finalize())
}

pub(super) fn valid_file_ref(file_ref: &str) -> bool {
    file_ref.len() == 36
        && file_ref
            .bytes()
            .enumerate()
            .all(|(index, byte)| match index {
                8 | 13 | 18 | 23 => byte == b'-',
                _ => byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase(),
            })
}

fn object_name(object: S3FileObjectKind) -> &'static str {
    match object {
        S3FileObjectKind::Content => "content",
        S3FileObjectKind::Manifest => "manifest",
    }
}

fn retention_mode_name(mode: S3RetentionMode) -> &'static str {
    match mode {
        S3RetentionMode::Governance => "GOVERNANCE",
        S3RetentionMode::Compliance => "COMPLIANCE",
    }
}

pub(super) fn record_audit(
    database_url: &str,
    audit_table: &str,
    audit_chain: bool,
    actor_user_id: i64,
    event: &str,
    details: &str,
) -> bool {
    let Ok(queries) = zelyra_web::audit_insert_queries_for(
        audit_table,
        audit_chain,
        Some(actor_user_id),
        event,
        None,
        details,
        is_postgres_url(database_url),
    ) else {
        eprintln!("zelyra file retention: audit query could not be prepared");
        return false;
    };
    if execute_queries(database_url, &queries, true).is_err() {
        eprintln!("zelyra file retention: audit recording failed");
        return false;
    }
    true
}

pub(super) fn unavailable() -> Response {
    no_store(Response::json(
        503,
        r#"{"error":"storage retention is temporarily unavailable"}"#,
    ))
}

pub(super) fn no_store(mut response: Response) -> Response {
    response
        .headers
        .push(("Cache-Control".into(), "no-store".into()));
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn apply_request_requires_exactly_one_action_and_rejects_unknown_fields() {
        let hold: ApplyRequest = serde_json::from_str(
            r#"{"preview_fingerprint":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","legal_hold":true}"#,
        )
        .unwrap();
        assert!(matches!(
            requested_action(&hold),
            Ok(RequestedAction::LegalHold(true))
        ));

        let mixed: ApplyRequest = serde_json::from_str(
            r#"{"preview_fingerprint":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","legal_hold":true,"mode":"COMPLIANCE","retain_until":"2030-01-01T00:00:00Z"}"#,
        )
        .unwrap();
        assert!(requested_action(&mixed).is_err());

        assert!(serde_json::from_str::<ApplyRequest>(
            r#"{"preview_fingerprint":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","legal_hold":false,"bypass":true}"#,
        )
        .is_err());
    }

    #[test]
    fn confirmation_fingerprint_covers_versions_retention_and_legal_hold() {
        let version = S3FileVersion {
            object: S3FileObjectKind::Content,
            version_id: "version-1".into(),
            last_modified: Utc.with_ymd_and_hms(2026, 12, 1, 0, 0, 0).unwrap(),
            size_bytes: Some(12),
            is_latest: true,
            is_delete_marker: false,
        };
        let retained = S3ObjectVersionLockStatus {
            version_id: "version-1".into(),
            retention: Some(S3ObjectRetention {
                mode: S3RetentionMode::Governance,
                retain_until: Utc.with_ymd_and_hms(2027, 1, 1, 0, 0, 0).unwrap(),
            }),
            legal_hold: false,
        };
        let fingerprint = version_fingerprint(
            std::slice::from_ref(&version),
            &[(version.object, "version-1", retained.clone())],
        );
        assert_eq!(
            fingerprint,
            version_fingerprint(
                std::slice::from_ref(&version),
                &[(version.object, "version-1", retained.clone())]
            )
        );

        let mut changed_state = retained.clone();
        changed_state.legal_hold = true;
        assert_ne!(
            fingerprint,
            version_fingerprint(
                std::slice::from_ref(&version),
                &[(version.object, "version-1", changed_state)]
            )
        );

        let mut changed_version = version;
        changed_version.is_delete_marker = true;
        assert_ne!(
            fingerprint,
            version_fingerprint(
                &[changed_version],
                &[(S3FileObjectKind::Content, "version-1", retained)]
            )
        );
    }

    #[test]
    fn file_ref_validation_accepts_only_uuid_shaped_references() {
        assert!(valid_file_ref("550e8400-e29b-41d4-a716-446655440000"));
        assert!(!valid_file_ref("../550e8400-e29b-41d4-a716-446655440000"));
        assert!(!valid_file_ref("550e8400-e29b-41d4-a716-44665544000g"));
    }
}
