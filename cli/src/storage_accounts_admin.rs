use std::collections::HashSet;

use serde::Deserialize;
use serde_json::json;
use zelyra_ast::Program;
use zelyra_web::{
    file_storage::{S3FileObjectKind, TenantStorageAccountInfo, UploadStorageConfig},
    ApiRoute, AuthRoute, Response,
};

use super::file_retention_admin::{
    all_versions, no_store, record_audit, unavailable, valid_file_ref, version_fingerprint,
};

const MAX_STATUS_REQUEST_BYTES: usize = 4 * 1024;
const MAX_RESTORE_REQUEST_BYTES: usize = 8 * 1024;
pub(super) const STORAGE_ACCOUNT_PATH: &str = "/__zelyra/storage/account";
pub(super) const STORAGE_ACCOUNT_STATUS_PATH: &str = "/__zelyra/storage/account/status";
pub(super) const VERSION_RESTORE_PATH: &str = "/__zelyra/storage/files/{file_ref}/versions/restore";
pub(super) const RESERVED_VERSION_RESTORE_PATH: &str =
    "/__zelyra/storage/files/00000000-0000-0000-0000-000000000000/versions/restore";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AccountStatusRequest {
    active: bool,
    reason: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct VersionRestoreRequest {
    preview_fingerprint: String,
    content_version_id: String,
    manifest_version_id: String,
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

    let account_view_route = ApiRoute::new_with_verified_context(
        "GET",
        STORAGE_ACCOUNT_PATH,
        Some(tenant_column.clone()),
        {
            let database_url = database_url.clone();
            let audit_table = audit_table.clone();
            let storage = storage.clone();
            move |_request, _path_params, tenant_id, actor_user_id| {
                let Some((tenant_id, actor_user_id)) = verified_context(tenant_id, actor_user_id)
                else {
                    return no_store(Response::json(
                        401,
                        r#"{"error":"verified tenant session required"}"#,
                    ));
                };
                let Ok(info) = storage.account_info_for_tenant(tenant_id) else {
                    return unavailable();
                };
                let details = format!(
                    "tenant_id={tenant_id};backend={};active={}",
                    info.backend_kind, info.active
                );
                if !record_audit(
                    &database_url,
                    &audit_table,
                    audit_chain,
                    actor_user_id,
                    "storage.account.viewed",
                    &details,
                ) {
                    return unavailable();
                }
                no_store(Response::json(200, account_info_json(&info)))
            }
        },
    )
    .with_auth(true, vec!["storage.accounts.view".into()])
    .with_session_user_id(true)
    .with_metadata(
        Some("v1".into()),
        false,
        Some(zelyra_ast::ApiRateLimit {
            requests: 30,
            window_seconds: 60,
        }),
    );

    let account_status_route = ApiRoute::new_with_verified_context(
        "POST",
        STORAGE_ACCOUNT_STATUS_PATH,
        Some(tenant_column.clone()),
        {
            let database_url = database_url.clone();
            let audit_table = audit_table.clone();
            let storage = storage.clone();
            move |request, _path_params, tenant_id, actor_user_id| {
                let Some((tenant_id, actor_user_id)) = verified_context(tenant_id, actor_user_id)
                else {
                    return no_store(Response::json(
                        401,
                        r#"{"error":"verified tenant session required"}"#,
                    ));
                };
                if request.body.len() > MAX_STATUS_REQUEST_BYTES {
                    return no_store(Response::json(413, r#"{"error":"request too large"}"#));
                }
                let payload: AccountStatusRequest = match serde_json::from_str(&request.body) {
                    Ok(payload) => payload,
                    Err(_) => {
                        return no_store(Response::json(
                            400,
                            r#"{"error":"invalid account status request"}"#,
                        ))
                    }
                };
                let reason = payload.reason.trim();
                if reason.len() < 3 || reason.len() > 256 || reason.chars().any(char::is_control) {
                    return no_store(Response::json(
                        400,
                        r#"{"error":"reason must be 3..=256 printable characters"}"#,
                    ));
                }
                if storage.account_info_for_tenant(tenant_id).is_err() {
                    return unavailable();
                }
                let event = if payload.active {
                    "storage.account.activated"
                } else {
                    "storage.account.deactivated"
                };
                let sanitized_reason = reason.replace(';', ",");
                let details = format!("tenant_id={tenant_id};reason={sanitized_reason}");
                if !record_audit(
                    &database_url,
                    &audit_table,
                    audit_chain,
                    actor_user_id,
                    event,
                    &details,
                ) {
                    return unavailable();
                }
                let Ok(updated) = storage.set_tenant_active(tenant_id, payload.active) else {
                    return no_store(Response::json(
                        409,
                        r#"{"error":"account activation toggle requires tenant_accounts storage"}"#,
                    ));
                };
                no_store(Response::json(200, account_info_json(&updated)))
            }
        },
    )
    .with_auth(true, vec!["storage.accounts.manage".into()])
    .with_session_user_id(true)
    .with_metadata(
        Some("v1".into()),
        false,
        Some(zelyra_ast::ApiRateLimit {
            requests: 10,
            window_seconds: 60,
        }),
    );

    let restore_version_route = ApiRoute::new_with_verified_context(
        "POST",
        VERSION_RESTORE_PATH,
        Some(tenant_column),
        move |request, path_params, tenant_id, actor_user_id| {
            let Some((tenant_id, actor_user_id)) = verified_context(tenant_id, actor_user_id)
            else {
                return no_store(Response::json(
                    401,
                    r#"{"error":"verified tenant session required"}"#,
                ));
            };
            if request.body.len() > MAX_RESTORE_REQUEST_BYTES {
                return no_store(Response::json(413, r#"{"error":"request too large"}"#));
            }
            let payload: VersionRestoreRequest = match serde_json::from_str(&request.body) {
                Ok(payload) => payload,
                Err(_) => {
                    return no_store(Response::json(
                        400,
                        r#"{"error":"invalid version restore request"}"#,
                    ))
                }
            };
            if payload.preview_fingerprint.len() != 64
                || !payload
                    .preview_fingerprint
                    .bytes()
                    .all(|byte| byte.is_ascii_hexdigit())
                || !valid_version_token(&payload.content_version_id)
                || !valid_version_token(&payload.manifest_version_id)
            {
                return no_store(Response::json(
                    400,
                    r#"{"error":"invalid fingerprint or version identifier"}"#,
                ));
            }
            let Some(file_ref) = path_params.get("file_ref") else {
                return no_store(Response::json(400, r#"{"error":"invalid FileRef"}"#));
            };
            if !valid_file_ref(file_ref) {
                return no_store(Response::json(400, r#"{"error":"invalid FileRef"}"#));
            }
            let Ok(backend) = storage.open_for_tenant(tenant_id) else {
                return unavailable();
            };
            let versions = match all_versions(backend.as_ref(), tenant_id, file_ref) {
                Ok(versions) if !versions.is_empty() => versions,
                Ok(_) => return no_store(Response::json(404, r#"{"error":"FileRef unavailable"}"#)),
                Err(_) => return unavailable(),
            };
            let mut lock_states = Vec::new();
            for version in versions.iter().filter(|version| !version.is_delete_marker) {
                let Ok(status) = backend.file_object_lock_status(
                    tenant_id,
                    file_ref,
                    version.object,
                    &version.version_id,
                ) else {
                    return unavailable();
                };
                if status.version_id != version.version_id {
                    return unavailable();
                }
                lock_states.push((version.object, version.version_id.as_str(), status));
            }
            if version_fingerprint(&versions, &lock_states) != payload.preview_fingerprint {
                return no_store(Response::json(
                    409,
                    r#"{"error":"FileRef versions changed; preview again"}"#,
                ));
            }
            let has_content = versions.iter().any(|version| {
                !version.is_delete_marker
                    && version.object == S3FileObjectKind::Content
                    && version.version_id == payload.content_version_id
            });
            let has_manifest = versions.iter().any(|version| {
                !version.is_delete_marker
                    && version.object == S3FileObjectKind::Manifest
                    && version.version_id == payload.manifest_version_id
            });
            if !has_content || !has_manifest {
                return no_store(Response::json(
                    404,
                    r#"{"error":"requested content or manifest version was not found"}"#,
                ));
            }

            let details = format!(
                "tenant_id={tenant_id};file_ref={file_ref};content_version={};manifest_version={};fingerprint={}",
                payload.content_version_id,
                payload.manifest_version_id,
                payload.preview_fingerprint
            );
            if !record_audit(
                &database_url,
                &audit_table,
                audit_chain,
                actor_user_id,
                "storage.versions.restored",
                &details,
            ) {
                return unavailable();
            }

            let max_bytes = 100 * 1024 * 1024;
            match backend.restore_file_version(
                tenant_id,
                file_ref,
                &payload.content_version_id,
                &payload.manifest_version_id,
                max_bytes,
            ) {
                Ok(restored) => no_store(Response::json(
                    200,
                    json!({
                        "fileRef": restored.file_ref,
                        "mediaType": restored.media_type,
                        "sizeBytes": restored.size_bytes,
                        "sha256": restored.sha256,
                        "restoredFrom": {
                            "contentVersionId": payload.content_version_id,
                            "manifestVersionId": payload.manifest_version_id,
                        }
                    })
                    .to_string(),
                )),
                Err(_) => no_store(Response::json(
                    502,
                    r#"{"error":"storage provider version restore failed"}"#,
                )),
            }
        },
    )
    .with_auth(true, vec!["storage.versions.restore".into()])
    .with_session_user_id(true)
    .with_metadata(
        Some("v1".into()),
        false,
        Some(zelyra_ast::ApiRateLimit {
            requests: 5,
            window_seconds: 60,
        }),
    );

    vec![
        account_view_route,
        account_status_route,
        restore_version_route,
    ]
}

fn verified_context(tenant_id: Option<i64>, actor_user_id: Option<i64>) -> Option<(i64, i64)> {
    Some((
        tenant_id.filter(|value| *value > 0)?,
        actor_user_id.filter(|value| *value > 0)?,
    ))
}

fn valid_version_token(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 1024
        && value != "null"
        && !value.chars().any(char::is_control)
        && !value.contains(';')
}

fn account_info_json(info: &TenantStorageAccountInfo) -> String {
    json!({
        "tenantId": info.tenant_id,
        "backendKind": info.backend_kind,
        "providerLabel": info.provider_label,
        "location": info.location,
        "operator": info.operator,
        "quotaBytes": info.quota_bytes,
        "active": info.active,
        "capabilities": {
            "metadata": info.capabilities.metadata,
            "streamingReads": info.capabilities.streaming_reads,
            "streamingWrites": info.capabilities.streaming_writes,
            "listing": info.capabilities.listing,
            "deletion": info.capabilities.deletion,
            "versioning": info.capabilities.versioning,
            "immutableRetention": info.capabilities.immutable_retention,
            "atomicPublish": info.capabilities.atomic_publish,
        }
    })
    .to_string()
}
