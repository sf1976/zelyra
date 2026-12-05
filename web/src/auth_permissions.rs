//! One permission-query builder for request and transactional authorization.
use super::{auth_table_has_column, quote_ident, AuthRoute};

pub(super) fn user_permission_queries(
    auth: &AuthRoute,
    user_id: i64,
    tenant_id: Option<i64>,
    is_postgres: bool,
) -> Vec<zelyra_database::Query> {
    let mut queries = Vec::new();
    if let Some(permissions_table) = &auth.permissions_table {
        let tenant_scoped = auth_table_has_column(auth, permissions_table, "tenant_id");
        let tenant_filter = if tenant_scoped {
            if tenant_id.is_some() {
                " AND (tenant_id IS NULL OR tenant_id = :tenant_id)"
            } else {
                " AND tenant_id IS NULL"
            }
        } else {
            ""
        };
        let query = format!(
            "SELECT permission FROM {} WHERE user_id = :user_id{tenant_filter}",
            quote_ident(permissions_table, is_postgres),
        );
        let mut params = vec![("user_id".into(), zelyra_database::QueryValue::Int(user_id))];
        if let Some(tenant_id) = tenant_id.filter(|_| tenant_scoped) {
            params.push((
                "tenant_id".into(),
                zelyra_database::QueryValue::Int(tenant_id),
            ));
        }
        queries.push(zelyra_database::Query { sql: query, params });
    }
    if let (Some(roles_table), Some(role_permissions_table)) =
        (&auth.roles_table, &auth.role_permissions_table)
    {
        let user_roles_scoped = auth_table_has_column(auth, roles_table, "tenant_id");
        let role_permissions_scoped =
            auth_table_has_column(auth, role_permissions_table, "tenant_id");
        let role_scope_join = match (user_roles_scoped, role_permissions_scoped) {
            (true, true) => " AND ((rp.tenant_id IS NULL AND ur.tenant_id IS NULL) OR rp.tenant_id = ur.tenant_id)",
            (false, true) => " AND rp.tenant_id IS NULL",
            _ => "",
        };
        let user_role_scope = if user_roles_scoped {
            if tenant_id.is_some() {
                " AND (ur.tenant_id IS NULL OR ur.tenant_id = :tenant_id)"
            } else {
                " AND ur.tenant_id IS NULL"
            }
        } else {
            ""
        };
        let role_permission_scope = if role_permissions_scoped {
            if tenant_id.is_some() {
                " AND (rp.tenant_id IS NULL OR rp.tenant_id = :tenant_id)"
            } else {
                " AND rp.tenant_id IS NULL"
            }
        } else {
            ""
        };
        let query = format!(
            "SELECT rp.permission FROM {} AS ur INNER JOIN {} AS rp ON rp.role = ur.role{role_scope_join} WHERE ur.user_id = :user_id{user_role_scope}{role_permission_scope}",
            quote_ident(roles_table, is_postgres),
            quote_ident(role_permissions_table, is_postgres),
        );
        let mut params = vec![("user_id".into(), zelyra_database::QueryValue::Int(user_id))];
        if let Some(tenant_id) = tenant_id.filter(|_| user_roles_scoped || role_permissions_scoped)
        {
            params.push((
                "tenant_id".into(),
                zelyra_database::QueryValue::Int(tenant_id),
            ));
        }
        queries.push(zelyra_database::Query { sql: query, params });
    }
    if let Some(query) = delegated_access_permissions_query(auth, user_id, tenant_id, is_postgres) {
        queries.push(query);
    }
    queries
}

pub(super) fn delegated_access_permissions_query(
    auth: &AuthRoute,
    user_id: i64,
    tenant_id: Option<i64>,
    is_postgres: bool,
) -> Option<zelyra_database::Query> {
    let grants_table = auth.delegated_access_table.as_deref()?;
    let membership_table = auth.membership_table.as_deref()?;
    let tenant_id = tenant_id?;
    let active = if auth_table_has_column(auth, membership_table, "active") {
        " AND zelyra_grantee_membership.active = true"
    } else {
        ""
    };
    Some(zelyra_database::Query {
        sql: format!(
            "SELECT zelyra_access_grant.permission FROM {} AS zelyra_access_grant INNER JOIN {} AS zelyra_grantee_membership ON zelyra_grantee_membership.tenant_id = zelyra_access_grant.grantee_tenant_id WHERE zelyra_access_grant.tenant_id = :tenant_id AND zelyra_grantee_membership.user_id = :user_id AND zelyra_access_grant.active = true AND zelyra_access_grant.expires_at > CURRENT_TIMESTAMP{active}",
            quote_ident(grants_table, is_postgres),
            quote_ident(membership_table, is_postgres),
        ),
        params: vec![
            ("tenant_id".into(), zelyra_database::QueryValue::Int(tenant_id)),
            ("user_id".into(), zelyra_database::QueryValue::Int(user_id)),
        ],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires a disposable MariaDB database named zelyra_auth197_test"]
    fn live_permission_queries_isolate_same_named_tenant_roles_and_revocations() {
        let database_url = std::env::var("ZELYRA_TEST_DATABASE_URL")
            .expect("set ZELYRA_TEST_DATABASE_URL to the disposable authorization database");
        let parsed = url::Url::parse(&database_url).unwrap();
        assert_eq!(
            parsed.path(),
            "/zelyra_auth197_test",
            "refuse a non-test database"
        );
        assert!(matches!(parsed.scheme(), "mysql" | "mariadb"));
        let source = r#"
            table user_permissions { id: Id primary auto user_id: Id required tenant_id: Id? permission: String(100) required }
            table user_roles { id: Id primary auto user_id: Id required tenant_id: Id? role: String(100) required }
            table role_permissions { id: Id primary auto tenant_id: Id? role: String(100) required permission: String(100) required }
        "#;
        let program = zelyra_parser::parse(&zelyra_lexer::lex(source).unwrap()).unwrap();
        let mut auth = crate::account_sessions_test_auth();
        auth.schema = zelyra_database::build_schema(&program).unwrap();
        auth.permissions_table = Some("user_permissions".into());
        auth.roles_table = Some("user_roles".into());
        auth.role_permissions_table = Some("role_permissions".into());
        zelyra_database::apply_mariadb(&database_url,
            "DROP TABLE IF EXISTS user_permissions; DROP TABLE IF EXISTS user_roles; DROP TABLE IF EXISTS role_permissions;").unwrap();
        zelyra_database::apply_mariadb(&database_url, &auth.schema.create_sql()).unwrap();
        zelyra_database::apply_mariadb(
            &database_url,
            r#"
            INSERT INTO user_permissions (user_id, tenant_id, permission) VALUES
                (1, NULL, 'global.direct'), (1, 11, 'tenant.a.direct'),
                (1, 22, 'tenant.b.direct'), (2, 11, 'foreign.direct');
            INSERT INTO user_roles (user_id, tenant_id, role) VALUES
                (1, NULL, 'staff'), (1, 11, 'staff'), (1, 22, 'staff');
            INSERT INTO role_permissions (tenant_id, role, permission) VALUES
                (NULL, 'staff', 'global.role'), (11, 'staff', 'tenant.a.role'),
                (22, 'staff', 'tenant.b.role');
        "#,
        )
        .unwrap();
        let check = |tenant_id, expected: &[&str]| {
            let mut actual =
                crate::load_user_permissions(&auth, &database_url, 1, tenant_id, &[]).unwrap();
            actual.sort();
            let mut expected = expected
                .iter()
                .map(|value| value.to_string())
                .collect::<Vec<_>>();
            expected.sort();
            assert_eq!(actual, expected);
        };
        check(None, &["global.direct", "global.role"]);
        check(
            Some(11),
            &[
                "global.direct",
                "global.role",
                "tenant.a.direct",
                "tenant.a.role",
            ],
        );
        check(
            Some(22),
            &[
                "global.direct",
                "global.role",
                "tenant.b.direct",
                "tenant.b.role",
            ],
        );
        check(Some(99), &["global.direct", "global.role"]);
        assert_eq!(
            crate::load_user_permissions(&auth, &database_url, 2, Some(11), &[]).unwrap(),
            ["foreign.direct"]
        );
        zelyra_database::apply_mariadb(
            &database_url,
            "DELETE FROM role_permissions WHERE tenant_id = 11;",
        )
        .unwrap();
        check(
            Some(11),
            &["global.direct", "global.role", "tenant.a.direct"],
        );
        // The same builder must also be usable with a pinned write transaction.
        zelyra_database::with_mariadb_transaction(&database_url, |transaction| {
            let mut grants = Vec::new();
            for mut query in user_permission_queries(&auth, 1, Some(22), false) {
                query.sql.push_str(" FOR UPDATE");
                grants.extend(
                    transaction
                        .execute(&query)?
                        .rows
                        .into_iter()
                        .map(|row| row[0].clone()),
                );
            }
            grants.sort();
            assert_eq!(
                grants,
                [
                    "global.direct",
                    "global.role",
                    "tenant.b.direct",
                    "tenant.b.role"
                ]
            );
            Ok(())
        })
        .unwrap();
        zelyra_database::apply_mariadb(
            &database_url,
            "DROP TABLE user_permissions; DROP TABLE user_roles; DROP TABLE role_permissions;",
        )
        .unwrap();
    }
}
