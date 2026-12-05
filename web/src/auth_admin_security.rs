//! Revalidate an administration actor on the same connection as the mutation.
use super::{
    audit_insert_queries_for, auth_admin_membership_tables, auth_table_has_column, cookie_value,
    quote_ident, session_token_hash, tenant_access_queries, user_permission_queries, AuthRoute,
    Request, TenantContext, TENANT_ADMIN_PERMISSION,
};
use zelyra_database::{DatabaseError, DecisionTransaction, Query, QueryValue};

const AUTHORIZATION_DENIED: &str = "ZELYRA_ADMIN_AUTHORIZATION_REVOKED";
const LAST_GLOBAL_ADMIN_DENIED: &str = "ZELYRA_LAST_GLOBAL_ADMIN";
const LAST_TENANT_ADMIN_DENIED: &str = "ZELYRA_LAST_TENANT_ADMIN";

struct TenantAdminState {
    tenant_id: i64,
    has_admin: bool,
}

struct TenantAdminSnapshot {
    membership_table: String,
    tenants: Vec<TenantAdminState>,
}

/// Shared database lock scope for a trusted global mutation's physical table.
/// Other auth mappings must not split the lock for a shared target table.
pub fn global_auth_lock_scope(table: &str) -> String {
    // Case-insensitive database identifiers must not split one physical lock.
    // On case-sensitive backends, this can only serialize extra distinct tables.
    let table = table.to_lowercase();
    format!("auth:global-table:{}:{table}", table.len())
}

pub(super) fn global_role_table_scope(
    auth: &AuthRoute,
    table: &str,
) -> Result<bool, DatabaseError> {
    let column = auth
        .schema
        .tables
        .iter()
        .find(|candidate| candidate.name == table)
        .and_then(|candidate| {
            candidate
                .columns
                .iter()
                .find(|column| column.name == "tenant_id")
        });
    match column.map(|column| column.nullable) {
        None => Ok(false),
        Some(true) => Ok(true),
        Some(false) => Err(DatabaseError {
            message: format!("global administration requires nullable `{table}.tenant_id`"),
        }),
    }
}

fn verify_global_role_storage(
    transaction: &mut DecisionTransaction<'_>,
    table: &str,
    expected: bool,
    postgres: bool,
) -> Result<(), DatabaseError> {
    transaction.execute(&Query {
        sql: format!("SELECT 1 FROM {} WHERE 1 = 0", quote_ident(table, postgres)),
        params: vec![],
    })?;
    let query = if postgres {
        Query {
            sql: "SELECT CASE WHEN a.attnotnull THEN 'NO' ELSE 'YES' END FROM pg_attribute AS a WHERE a.attrelid = to_regclass(:relation) AND lower(a.attname) = 'tenant_id' AND a.attnum > 0 AND NOT a.attisdropped".into(),
            params: vec![("relation".into(), QueryValue::String(quote_ident(table, true)))],
        }
    } else {
        Query {
            sql: "SELECT IS_NULLABLE FROM information_schema.COLUMNS WHERE TABLE_SCHEMA = DATABASE() AND TABLE_NAME = :table_name AND COLUMN_NAME = 'tenant_id'".into(),
            params: vec![("table_name".into(), QueryValue::String(table.to_owned()))],
        }
    };
    let result = transaction.execute(&query)?;
    let actual = match result.rows.as_slice() {
        [] => Some(false),
        [row] if row.first().map(String::as_str) == Some("YES") => Some(true),
        [row] if row.first().map(String::as_str) == Some("NO") => None,
        _ => None,
    };
    if actual != Some(expected) {
        return Err(DatabaseError {
            message: format!(
                "authentication table `{table}` tenant scope differs from the checked source"
            ),
        });
    }
    Ok(())
}

pub(super) struct GlobalRoleMutation<'a> {
    pub actor: &'a AdminActor,
    pub table: &'a str,
    pub action: &'a str,
    pub target_user_id: Option<i64>,
    pub details: &'a str,
}

pub(super) struct GlobalAccountMutation<'a> {
    pub actor: &'a AdminActor,
    pub action: &'a str,
    pub target_user_id: Option<i64>,
    pub details: &'a str,
    pub protect_last_admin: bool,
}

pub(super) fn execute_global_account_admin_mutation(
    auth: &AuthRoute,
    database_url: &str,
    mut queries: Vec<Query>,
    mutation: GlobalAccountMutation<'_>,
) -> Result<zelyra_database::QueryResult, DatabaseError> {
    let postgres = zelyra_database::is_postgres_url(database_url);
    if let Some(audit_table) = auth.audit_table.as_deref() {
        queries.extend(
            audit_insert_queries_for(
                audit_table,
                auth.audit_chain,
                Some(mutation.actor.user_id),
                mutation.action,
                mutation.target_user_id,
                mutation.details,
                postgres,
            )
            .map_err(|message| DatabaseError { message })?,
        );
    }
    zelyra_database::with_decision_transaction(database_url, |transaction| {
        let tenant_admins_before = if mutation.action == "user.deactivate" {
            lock_tenant_admin_poststates(auth, transaction, postgres)?
        } else {
            None
        };
        authorize_admin_transaction(auth, transaction, mutation.actor, None, postgres)?;
        let admin_before = if mutation.protect_last_admin {
            global_has_active_admin(auth, transaction, postgres)?
        } else {
            false
        };
        if matches!(
            mutation.action,
            "user.password_reset" | "user.activate" | "user.deactivate"
        ) {
            let target = mutation.target_user_id.ok_or_else(|| DatabaseError {
                message: "account mutation requires a target user".into(),
            })?;
            let user = transaction.execute(&Query {
                sql: format!(
                    "SELECT id FROM {} WHERE id = :target_user_id FOR UPDATE",
                    quote_ident(&auth.table, postgres)
                ),
                params: vec![("target_user_id".into(), QueryValue::Int(target))],
            })?;
            if user.rows.is_empty() {
                return Err(DatabaseError {
                    message: "account mutation requires an existing user".into(),
                });
            }
        }
        for query in &queries {
            transaction.execute(query)?;
        }
        if admin_before && !global_has_active_admin(auth, transaction, postgres)? {
            return Err(DatabaseError {
                message: LAST_GLOBAL_ADMIN_DENIED.into(),
            });
        }
        ensure_tenant_admin_poststates(auth, transaction, postgres, tenant_admins_before.as_ref())?;
        Ok(zelyra_database::QueryResult::default())
    })
}

pub(super) fn execute_global_role_admin_mutation(
    auth: &AuthRoute,
    database_url: &str,
    mut queries: Vec<Query>,
    mutation: GlobalRoleMutation<'_>,
) -> Result<zelyra_database::QueryResult, DatabaseError> {
    let expected = global_role_table_scope(auth, mutation.table)?;
    let postgres = zelyra_database::is_postgres_url(database_url);
    if let Some(audit_table) = auth.audit_table.as_deref() {
        queries.extend(
            audit_insert_queries_for(
                audit_table,
                auth.audit_chain,
                Some(mutation.actor.user_id),
                mutation.action,
                mutation.target_user_id,
                mutation.details,
                postgres,
            )
            .map_err(|message| DatabaseError { message })?,
        );
    }
    zelyra_database::with_advisory_decision_transaction(
        database_url,
        &global_auth_lock_scope(mutation.table),
        |transaction| {
            let tenant_admins_before =
                if matches!(mutation.action, "role.revoke" | "role_permission.revoke") {
                    lock_tenant_admin_poststates(auth, transaction, postgres)?
                } else {
                    None
                };
            verify_global_role_storage(transaction, mutation.table, expected, postgres)?;
            authorize_admin_transaction(auth, transaction, mutation.actor, None, postgres)?;
            let admin_before =
                if matches!(mutation.action, "role.revoke" | "role_permission.revoke") {
                    global_has_active_admin(auth, transaction, postgres)?
                } else {
                    false
                };
            if mutation.action == "role.grant" {
                let target = mutation.target_user_id.ok_or_else(|| DatabaseError {
                    message: "role grant requires a target user".into(),
                })?;
                let user = transaction.execute(&Query {
                    sql: format!(
                        "SELECT id FROM {} WHERE id = :target_user_id FOR UPDATE",
                        quote_ident(&auth.table, postgres)
                    ),
                    params: vec![("target_user_id".into(), QueryValue::Int(target))],
                })?;
                if user.rows.is_empty() {
                    return Err(DatabaseError {
                        message: "role grant requires an existing user".into(),
                    });
                }
            }
            for query in &queries {
                transaction.execute(query)?;
            }
            if admin_before && !global_has_active_admin(auth, transaction, postgres)? {
                return Err(DatabaseError {
                    message: LAST_GLOBAL_ADMIN_DENIED.into(),
                });
            }
            ensure_tenant_admin_poststates(
                auth,
                transaction,
                postgres,
                tenant_admins_before.as_ref(),
            )?;
            Ok(zelyra_database::QueryResult::default())
        },
    )
}

/// A typed global role mutation used by the trusted operator CLI.
pub enum OperatorGlobalRoleMutation<'a> {
    GrantRole { user_id: i64, role: &'a str },
    RevokeRole { user_id: i64, role: &'a str },
    GrantRolePermission { role: &'a str, permission: &'a str },
    RevokeRolePermission { role: &'a str, permission: &'a str },
}

/// Execute a trusted operator CLI role mutation while preserving the same
/// administrator poststate guarantees as the authenticated web paths.
pub fn execute_operator_global_role_admin_mutation(
    auth: &AuthRoute,
    database_url: &str,
    mutation: OperatorGlobalRoleMutation<'_>,
) -> Result<(), DatabaseError> {
    let (action, target_user_id, role, permission) = match mutation {
        OperatorGlobalRoleMutation::GrantRole { user_id, role } => {
            ("role.grant", Some(user_id), role, None)
        }
        OperatorGlobalRoleMutation::RevokeRole { user_id, role } => {
            ("role.revoke", Some(user_id), role, None)
        }
        OperatorGlobalRoleMutation::GrantRolePermission { role, permission } => {
            ("role_permission.grant", None, role, Some(permission))
        }
        OperatorGlobalRoleMutation::RevokeRolePermission { role, permission } => {
            ("role_permission.revoke", None, role, Some(permission))
        }
    };
    if role.is_empty()
        || permission.is_some_and(str::is_empty)
        || target_user_id.is_some_and(|user_id| user_id <= 0)
    {
        return Err(DatabaseError {
            message: "operator role mutation has invalid input".into(),
        });
    }
    let postgres = zelyra_database::is_postgres_url(database_url);
    let (table, scoped) = if permission.is_some() {
        let table = auth
            .role_permissions_table
            .as_deref()
            .ok_or_else(|| DatabaseError {
                message: "role-permission table is not configured".into(),
            })?;
        (table, global_role_table_scope(auth, table)?)
    } else {
        let table = auth.roles_table.as_deref().ok_or_else(|| DatabaseError {
            message: "role table is not configured".into(),
        })?;
        (table, global_role_table_scope(auth, table)?)
    };
    let quoted_table = quote_ident(table, postgres);
    let (tenant_column, tenant_value, tenant_predicate) = if scoped {
        (", tenant_id", ", NULL", " AND tenant_id IS NULL")
    } else {
        ("", "", "")
    };
    let mut params = vec![("role".into(), QueryValue::String(role.to_owned()))];
    let sql = match (action, target_user_id, permission) {
        ("role.grant", Some(user_id), None) => {
            params.insert(0, ("user_id".into(), QueryValue::Int(user_id)));
            format!(
                "INSERT INTO {quoted_table} (user_id, role{tenant_column}) SELECT :user_id, :role{tenant_value} WHERE NOT EXISTS (SELECT 1 FROM {quoted_table} WHERE user_id = :user_id AND role = :role{tenant_predicate})"
            )
        }
        ("role.revoke", Some(user_id), None) => {
            params.insert(0, ("user_id".into(), QueryValue::Int(user_id)));
            format!(
                "DELETE FROM {quoted_table} WHERE user_id = :user_id AND role = :role{tenant_predicate}"
            )
        }
        ("role_permission.grant", None, Some(permission)) => {
            params.push((
                "permission".into(),
                QueryValue::String(permission.to_owned()),
            ));
            format!(
                "INSERT INTO {quoted_table} (role, permission{tenant_column}) SELECT :role, :permission{tenant_value} WHERE NOT EXISTS (SELECT 1 FROM {quoted_table} WHERE role = :role AND permission = :permission{tenant_predicate})"
            )
        }
        ("role_permission.revoke", None, Some(permission)) => {
            params.push((
                "permission".into(),
                QueryValue::String(permission.to_owned()),
            ));
            format!(
                "DELETE FROM {quoted_table} WHERE role = :role AND permission = :permission{tenant_predicate}"
            )
        }
        _ => {
            return Err(DatabaseError {
                message: "operator role mutation has invalid input".into(),
            });
        }
    };
    let details = match permission {
        Some(permission) => format!("source=cli;role={role};permission={permission}"),
        None => format!("source=cli;role={role}"),
    };
    let mut queries = vec![Query { sql, params }];
    if let Some(audit_table) = auth.audit_table.as_deref() {
        queries.extend(
            audit_insert_queries_for(
                audit_table,
                auth.audit_chain,
                None,
                action,
                target_user_id,
                &details,
                postgres,
            )
            .map_err(|message| DatabaseError { message })?,
        );
    }
    zelyra_database::with_advisory_decision_transaction(
        database_url,
        &global_auth_lock_scope(table),
        |transaction| {
            verify_global_role_storage(transaction, table, scoped, postgres)?;
            let tenant_admins_before = if action.ends_with(".revoke") {
                lock_tenant_admin_poststates(auth, transaction, postgres)?
            } else {
                None
            };
            let global_admin_before =
                if action.ends_with(".revoke") && auth.admin_permission.is_some() {
                    global_has_active_admin(auth, transaction, postgres)?
                } else {
                    false
                };
            if action == "role.grant" {
                let target = target_user_id.ok_or_else(|| DatabaseError {
                    message: "role grant requires a target user".into(),
                })?;
                let user = transaction.execute(&Query {
                    sql: format!(
                        "SELECT id FROM {} WHERE id = :target_user_id FOR UPDATE",
                        quote_ident(&auth.table, postgres)
                    ),
                    params: vec![("target_user_id".into(), QueryValue::Int(target))],
                })?;
                if user.rows.is_empty() {
                    return Err(DatabaseError {
                        message: "role grant requires an existing user".into(),
                    });
                }
            }
            for query in &queries {
                transaction.execute(query)?;
            }
            if global_admin_before && !global_has_active_admin(auth, transaction, postgres)? {
                return Err(DatabaseError {
                    message: LAST_GLOBAL_ADMIN_DENIED.into(),
                });
            }
            ensure_tenant_admin_poststates(
                auth,
                transaction,
                postgres,
                tenant_admins_before.as_ref(),
            )?;
            Ok(zelyra_database::QueryResult::default())
        },
    )
    .map(|_| ())
}

pub(super) struct AdminActor {
    pub user_id: i64,
    session_hash: String,
}

impl AdminActor {
    pub fn from_request(user_id: i64, request: &Request) -> Option<Self> {
        let token = cookie_value(request, "zelyra_session")?;
        (user_id > 0 && !token.is_empty()).then(|| Self {
            user_id,
            session_hash: session_token_hash(&token),
        })
    }
}

pub(super) fn authorization_denied() -> DatabaseError {
    DatabaseError {
        message: AUTHORIZATION_DENIED.into(),
    }
}

pub(super) fn is_authorization_denial(error: &DatabaseError) -> bool {
    error.message == AUTHORIZATION_DENIED
}

pub(super) fn is_last_global_admin_denial(error: &DatabaseError) -> bool {
    error.message == LAST_GLOBAL_ADMIN_DENIED
}

pub(super) fn is_missing_admin_target(error: &DatabaseError) -> bool {
    matches!(
        error.message.as_str(),
        "role grant requires an existing user"
            | "membership grant requires an existing user"
            | "account mutation requires an existing user"
    )
}

pub(super) fn is_last_tenant_admin_denial(error: &DatabaseError) -> bool {
    error.message == LAST_TENANT_ADMIN_DENIED
}

fn global_has_active_admin(
    auth: &AuthRoute,
    transaction: &mut DecisionTransaction<'_>,
    postgres: bool,
) -> Result<bool, DatabaseError> {
    let permission = auth
        .admin_permission
        .as_deref()
        .ok_or_else(authorization_denied)?;
    // Lock only users who currently hold the global permission. Large account
    // tables with few administrators should not turn a role revoke into a
    // full-table locking read.
    let candidates =
        transaction.execute(&global_admin_candidate_query(auth, permission, postgres))?;
    let mut has_admin = false;
    for row in candidates.rows {
        let id = row
            .first()
            .and_then(|id| id.parse::<i64>().ok())
            .ok_or_else(|| DatabaseError {
                message: "global administrator candidate ID is invalid".into(),
            })?;
        has_admin |= has_permission(auth, transaction, id, None, permission, postgres)?;
    }
    Ok(has_admin)
}

fn global_admin_candidate_query(auth: &AuthRoute, permission: &str, postgres: bool) -> Query {
    let mut permission_sources = Vec::new();
    let mut params = Vec::new();
    if let Some(table) = auth.permissions_table.as_deref() {
        let tenant_filter = if auth_table_has_column(auth, table, "tenant_id") {
            " AND direct_grant.tenant_id IS NULL"
        } else {
            ""
        };
        permission_sources.push(format!(
            "EXISTS (SELECT 1 FROM {} AS direct_grant WHERE direct_grant.user_id = u.id AND direct_grant.permission = :global_direct_permission{tenant_filter})",
            quote_ident(table, postgres),
        ));
        params.push((
            "global_direct_permission".into(),
            QueryValue::String(permission.to_owned()),
        ));
    }
    if let (Some(roles_table), Some(role_permissions_table)) = (
        auth.roles_table.as_deref(),
        auth.role_permissions_table.as_deref(),
    ) {
        let role_tenant_filter = if auth_table_has_column(auth, roles_table, "tenant_id") {
            " AND user_role.tenant_id IS NULL"
        } else {
            ""
        };
        let permission_tenant_filter =
            if auth_table_has_column(auth, role_permissions_table, "tenant_id") {
                " AND role_permission.tenant_id IS NULL"
            } else {
                ""
            };
        permission_sources.push(format!(
            "EXISTS (SELECT 1 FROM {} AS user_role INNER JOIN {} AS role_permission ON role_permission.role = user_role.role WHERE user_role.user_id = u.id AND role_permission.permission = :global_role_permission{role_tenant_filter}{permission_tenant_filter})",
            quote_ident(roles_table, postgres),
            quote_ident(role_permissions_table, postgres),
        ));
        params.push((
            "global_role_permission".into(),
            QueryValue::String(permission.to_owned()),
        ));
    }
    let active_filter =
        auth_table_has_column(auth, &auth.table, "active").then_some("u.active = true");
    let enabled_filter = auth
        .login_enabled_column
        .as_deref()
        .map(|column| format!("u.{} = true", quote_ident(column, postgres)));
    let account_filters = active_filter
        .into_iter()
        .map(str::to_owned)
        .chain(enabled_filter)
        .collect::<Vec<_>>();
    let mut filters = account_filters;
    filters.push(if permission_sources.is_empty() {
        "1 = 0".into()
    } else {
        format!("({})", permission_sources.join(" OR "))
    });
    Query {
        sql: format!(
            "SELECT u.id FROM {} AS u WHERE {} ORDER BY u.id FOR UPDATE",
            quote_ident(&auth.table, postgres),
            filters.join(" AND "),
        ),
        params,
    }
}

fn lock_tenant_admin_poststates(
    auth: &AuthRoute,
    transaction: &mut DecisionTransaction<'_>,
    postgres: bool,
) -> Result<Option<TenantAdminSnapshot>, DatabaseError> {
    if auth.membership_table.is_none() {
        return Ok(None);
    }
    let (membership, tenant) = auth_admin_membership_tables(auth)
        .map_err(|message| DatabaseError { message })?
        .ok_or_else(|| DatabaseError {
            message: "tenant administration is not configured".into(),
        })?;
    let rows = transaction.execute(&Query {
        sql: format!(
            "SELECT id FROM {} ORDER BY id FOR UPDATE",
            quote_ident(&tenant.name, postgres)
        ),
        params: vec![],
    })?;
    let mut states = Vec::with_capacity(rows.rows.len());
    for row in rows.rows {
        let tenant_id = row
            .first()
            .and_then(|id| id.parse::<i64>().ok())
            .ok_or_else(|| DatabaseError {
                message: "tenant ID is invalid".into(),
            })?;
        let has_admin =
            tenant_has_active_admin(auth, transaction, &membership.name, tenant_id, postgres)?;
        states.push(TenantAdminState {
            tenant_id,
            has_admin,
        });
    }
    Ok(Some(TenantAdminSnapshot {
        membership_table: membership.name.clone(),
        tenants: states,
    }))
}

fn ensure_tenant_admin_poststates(
    auth: &AuthRoute,
    transaction: &mut DecisionTransaction<'_>,
    postgres: bool,
    snapshot: Option<&TenantAdminSnapshot>,
) -> Result<(), DatabaseError> {
    if let Some(snapshot) = snapshot {
        for state in &snapshot.tenants {
            if state.has_admin
                && !tenant_has_active_admin(
                    auth,
                    transaction,
                    &snapshot.membership_table,
                    state.tenant_id,
                    postgres,
                )?
            {
                return Err(DatabaseError {
                    message: LAST_TENANT_ADMIN_DENIED.into(),
                });
            }
        }
    }
    Ok(())
}

/// The caller locks the affected tenant before entering. Every authorization
/// read is a locking/current read; a successful earlier request check is not
/// evidence for this transaction. A global grant never implies membership.
pub(super) fn authorize_admin_transaction(
    auth: &AuthRoute,
    transaction: &mut DecisionTransaction<'_>,
    actor: &AdminActor,
    tenant_id: Option<i64>,
    is_postgres: bool,
) -> Result<(), DatabaseError> {
    let Some(sessions) = auth.session_table.as_deref() else {
        return Err(authorization_denied());
    };
    let mut enabled = String::new();
    for column in auth
        .login_enabled_column
        .as_deref()
        .into_iter()
        .chain(auth_table_has_column(auth, &auth.table, "active").then_some("active"))
    {
        enabled.push_str(&format!(
            " AND u.{} = true",
            quote_ident(column, is_postgres)
        ));
    }
    let mfa = if auth.mfa_table.is_some() {
        " AND s.mfa_verified = true"
    } else {
        ""
    };
    let now = if is_postgres {
        "clock_timestamp()"
    } else {
        "CURRENT_TIMESTAMP"
    };
    let session = transaction.execute(&Query {
        sql: format!(
            "SELECT s.user_id FROM {} AS s INNER JOIN {} AS u ON u.id = s.user_id WHERE s.user_id = :actor_user_id AND s.token_hash = :actor_session_hash AND s.expires_at > {now}{enabled}{mfa} FOR UPDATE",
            quote_ident(sessions, is_postgres),
            quote_ident(&auth.table, is_postgres),
        ),
        params: vec![
            ("actor_user_id".into(), QueryValue::Int(actor.user_id)),
            ("actor_session_hash".into(), QueryValue::String(actor.session_hash.clone())),
        ],
    })?;
    if session.rows.is_empty() {
        return Err(authorization_denied());
    }
    let Some(global_permission) = auth.admin_permission.as_deref() else {
        return Err(authorization_denied());
    };
    if has_permission(
        auth,
        transaction,
        actor.user_id,
        None,
        global_permission,
        is_postgres,
    )? {
        return Ok(());
    }
    let Some(tenant_id) = tenant_id else {
        return Err(authorization_denied());
    };
    let context = TenantContext {
        user_id: actor.user_id,
        tenant_id,
        membership_table: auth.membership_table.clone(),
        membership_has_active: auth
            .membership_table
            .as_deref()
            .is_some_and(|table| auth_table_has_column(auth, table, "active")),
        delegated_access_table: auth.delegated_access_table.clone(),
        tenant_owner_table: auth.tenant_owner_table.clone(),
        tenant_owner_column: auth.tenant_owner_column.clone(),
    };
    let mut has_access = false;
    for mut query in tenant_access_queries(&context, is_postgres, Some(tenant_id), true) {
        // PostgreSQL forbids FOR UPDATE with DISTINCT. The caller only tests
        // existence, so duplicate tenant rows do not change its semantics.
        if is_postgres {
            query.sql = query
                .sql
                .replacen("SELECT DISTINCT ", "SELECT ", 1)
                .replace("CURRENT_TIMESTAMP", "clock_timestamp()");
        }
        has_access |= transaction
            .execute(&query)?
            .rows
            .iter()
            .any(|row| row.first().and_then(|id| id.parse::<i64>().ok()) == Some(tenant_id));
    }
    if !has_access
        || !has_permission(
            auth,
            transaction,
            actor.user_id,
            Some(tenant_id),
            TENANT_ADMIN_PERMISSION,
            is_postgres,
        )?
    {
        return Err(authorization_denied());
    }
    Ok(())
}

fn has_permission(
    auth: &AuthRoute,
    transaction: &mut DecisionTransaction<'_>,
    user_id: i64,
    tenant_id: Option<i64>,
    permission: &str,
    is_postgres: bool,
) -> Result<bool, DatabaseError> {
    let mut granted = false;
    for mut query in user_permission_queries(auth, user_id, tenant_id, is_postgres) {
        if is_postgres {
            query.sql = query.sql.replace("CURRENT_TIMESTAMP", "clock_timestamp()");
        }
        query.sql.push_str(" FOR UPDATE");
        granted |= transaction
            .execute(&query)?
            .rows
            .iter()
            .any(|row| row.first().is_some_and(|value| value == permission));
    }
    Ok(granted)
}

#[derive(Clone, Debug)]
pub(super) enum TenantAdminRemovalGuard {
    RolePermission,
    UserRole,
    Membership,
}

fn tenant_has_active_admin(
    auth: &AuthRoute,
    transaction: &mut DecisionTransaction<'_>,
    membership: &str,
    tenant_id: i64,
    postgres: bool,
) -> Result<bool, DatabaseError> {
    let active_member = if auth_table_has_column(auth, membership, "active") {
        " AND m.active = true"
    } else {
        ""
    };
    let active_user = if auth_table_has_column(auth, &auth.table, "active") {
        " AND u.active = true"
    } else {
        ""
    };
    let enabled = auth
        .login_enabled_column
        .as_deref()
        .map_or(String::new(), |column| {
            format!(" AND u.{} = true", quote_ident(column, postgres))
        });
    // Lock eligible memberships and accounts before checking rights. Account
    // status mutations lock and validate these same tenant poststates.
    let candidates = transaction.execute(&Query {
        sql: format!(
            "SELECT m.user_id FROM {} AS m INNER JOIN {} AS u ON u.id = m.user_id WHERE m.tenant_id = :tenant_id{active_member}{active_user}{enabled} ORDER BY m.user_id FOR UPDATE",
            quote_ident(membership, postgres),
            quote_ident(&auth.table, postgres),
        ),
        params: vec![("tenant_id".into(), QueryValue::Int(tenant_id))],
    })?;
    let mut has_admin = false;
    for row in candidates.rows {
        let id = row
            .first()
            .and_then(|id| id.parse::<i64>().ok())
            .ok_or_else(|| DatabaseError {
                message: "tenant administrator candidate ID is invalid".into(),
            })?;
        has_admin |= has_permission(
            auth,
            transaction,
            id,
            Some(tenant_id),
            TENANT_ADMIN_PERMISSION,
            postgres,
        )?;
    }
    Ok(has_admin)
}

pub(super) struct TenantAuthAdminMutation<'a> {
    pub(super) actor: &'a AdminActor,
    pub(super) global_only: bool,
    pub(super) action: &'a str,
    pub(super) target_user_id: Option<i64>,
    pub(super) target_role: Option<&'a str>,
    pub(super) details: &'a str,
    pub(super) tenant_id: i64,
    pub(super) removal_guard: Option<TenantAdminRemovalGuard>,
}

pub(super) fn execute_tenant_auth_admin_mutation(
    auth: &AuthRoute,
    database_url: &str,
    mut queries: Vec<zelyra_database::Query>,
    mutation: TenantAuthAdminMutation<'_>,
) -> Result<zelyra_database::QueryResult, zelyra_database::DatabaseError> {
    if let Some(audit_table) = auth.audit_table.as_deref() {
        queries.extend(
            audit_insert_queries_for(
                audit_table,
                auth.audit_chain,
                Some(mutation.actor.user_id),
                mutation.action,
                mutation.target_user_id,
                mutation.details,
                zelyra_database::is_postgres_url(database_url),
            )
            .map_err(|message| zelyra_database::DatabaseError { message })?,
        );
    }
    execute_tenant_auth_admin_transaction(auth, database_url, queries, &mutation)
}

fn execute_tenant_auth_admin_transaction(
    auth: &AuthRoute,
    database_url: &str,
    queries: Vec<zelyra_database::Query>,
    mutation: &TenantAuthAdminMutation<'_>,
) -> Result<zelyra_database::QueryResult, zelyra_database::DatabaseError> {
    let tenant_id = mutation.tenant_id;
    let (Some(_roles_table), Some(role_permissions_table), Some((membership, tenant))) = (
        auth.roles_table.as_deref(),
        auth.role_permissions_table.as_deref(),
        auth_admin_membership_tables(auth)
            .map_err(|message| zelyra_database::DatabaseError { message })?,
    ) else {
        return Err(zelyra_database::DatabaseError {
            message: "tenant role administration is not configured".into(),
        });
    };
    let is_postgres = zelyra_database::is_postgres_url(database_url);
    zelyra_database::with_decision_transaction(database_url, |transaction| {
        let tenant_row = transaction.execute(&zelyra_database::Query {
            sql: format!(
                "SELECT id FROM {} WHERE id = :tenant_id FOR UPDATE",
                quote_ident(&tenant.name, is_postgres),
            ),
            params: vec![("tenant_id".into(), QueryValue::Int(tenant_id))],
        })?;
        if tenant_row.rows.is_empty() {
            return Err(authorization_denied());
        }
        authorize_admin_transaction(
            auth,
            transaction,
            mutation.actor,
            if mutation.global_only {
                None
            } else {
                Some(tenant_id)
            },
            is_postgres,
        )?;
        if mutation.action == "tenant.membership_grant" {
            let target = mutation.target_user_id.ok_or_else(|| DatabaseError {
                message: "membership grant requires a target user".into(),
            })?;
            let user = transaction.execute(&Query {
                sql: format!(
                    "SELECT id FROM {} WHERE id = :target_user_id FOR UPDATE",
                    quote_ident(&auth.table, is_postgres)
                ),
                params: vec![("target_user_id".into(), QueryValue::Int(target))],
            })?;
            if user.rows.is_empty() {
                return Err(DatabaseError {
                    message: "membership grant requires an existing user".into(),
                });
            }
        }
        if let Some(role) = mutation.target_role {
            let role_rows = transaction.execute(&zelyra_database::Query {
                sql: format!(
                    "SELECT role FROM {} WHERE tenant_id = :tenant_id AND role = :role FOR UPDATE",
                    quote_ident(role_permissions_table, is_postgres)
                ),
                params: vec![
                    ("tenant_id".into(), QueryValue::Int(tenant_id)),
                    ("role".into(), QueryValue::String(role.to_owned())),
                ],
            })?;
            if role_rows.rows.is_empty() {
                return Err(zelyra_database::DatabaseError {
                    message: "the tenant role changed before assignment".into(),
                });
            }
        }
        if mutation.action == "tenant.role_grant" {
            let target = mutation
                .target_user_id
                .ok_or_else(|| zelyra_database::DatabaseError {
                    message: "role assignment requires a target user".into(),
                })?;
            let active = if auth_table_has_column(auth, &membership.name, "active") {
                " AND active = true"
            } else {
                ""
            };
            let member_rows = transaction.execute(&zelyra_database::Query {
                sql: format!("SELECT user_id FROM {} WHERE user_id = :target_user_id AND tenant_id = :tenant_id{active} FOR UPDATE", quote_ident(&membership.name, is_postgres)),
                params: vec![("tenant_id".into(), QueryValue::Int(tenant_id)), ("target_user_id".into(), QueryValue::Int(target))],
            })?;
            if member_rows.rows.is_empty() {
                return Err(zelyra_database::DatabaseError {
                    message: "the target membership changed before role assignment".into(),
                });
            }
        }
        let admin_before = if mutation.removal_guard.is_some() {
            tenant_has_active_admin(auth, transaction, &membership.name, tenant_id, is_postgres)?
        } else {
            false
        };
        for query in &queries {
            transaction.execute(query)?;
        }
        if admin_before
            && !tenant_has_active_admin(
                auth,
                transaction,
                &membership.name,
                tenant_id,
                is_postgres,
            )?
        {
            return Err(DatabaseError {
                message: "the last tenant administrator cannot be removed".into(),
            });
        }
        Ok(zelyra_database::QueryResult::default())
    })
}

#[cfg(test)]
mod tests;
