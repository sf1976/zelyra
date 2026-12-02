use super::*;
use crate::{
    account_sessions_test_auth, execute_tenant_auth_admin_mutation, parse_request,
    TenantAuthAdminMutation,
};

struct TestDatabase {
    url: String,
    postgres: bool,
    auth: AuthRoute,
}

#[test]
fn global_admin_candidate_query_filters_to_global_grants_and_active_accounts() {
    let source = r#"
        table users { id: Id primary auto active: Bool required enabled: Bool required }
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
    auth.login_enabled_column = Some("enabled".into());

    for (postgres, permissions_table, enabled_filter) in [
        (false, "`user_permissions`", "u.`enabled` = true"),
        (true, "\"user_permissions\"", "u.\"enabled\" = true"),
    ] {
        let query = global_admin_candidate_query(&auth, "auth.manage", postgres);
        assert!(query.sql.contains("u.active = true"));
        assert!(query.sql.contains(enabled_filter));
        assert!(query.sql.contains("direct_grant.tenant_id IS NULL"));
        assert!(query.sql.contains("user_role.tenant_id IS NULL"));
        assert!(query.sql.contains("role_permission.tenant_id IS NULL"));
        assert!(query.sql.contains("ORDER BY u.id FOR UPDATE"));
        assert!(query.sql.contains(&format!(
            "EXISTS (SELECT 1 FROM {permissions_table} AS direct_grant"
        )));
        assert_eq!(query.params.len(), 2);
        assert_eq!(query.params[0].0, "global_direct_permission");
        assert!(matches!(
            &query.params[0].1,
            QueryValue::String(value) if value == "auth.manage"
        ));
        assert_eq!(query.params[1].0, "global_role_permission");
        assert!(matches!(
            &query.params[1].1,
            QueryValue::String(value) if value == "auth.manage"
        ));
    }
}

impl TestDatabase {
    fn open() -> Self {
        let url = std::env::var("ZELYRA_TEST_DATABASE_URL")
            .expect("set ZELYRA_TEST_DATABASE_URL to the disposable administration database");
        let parsed = url::Url::parse(&url).unwrap();
        assert_eq!(
            parsed.path(),
            "/zelyra_admin197_test",
            "refuse a non-test database"
        );
        assert!(matches!(
            parsed.scheme(),
            "mysql" | "mariadb" | "postgres" | "postgresql"
        ));
        let postgres = zelyra_database::is_postgres_url(&url);
        let source = format!("{}\n table admin_effects {{ id: Id primary auto tenant_id: Id required value: Int required }}",
            include_str!("../../../examples/tenant_administration/main.zyl"));
        let mut program = zelyra_parser::parse(&zelyra_lexer::lex(&source).unwrap()).unwrap();
        program.databases.push(zelyra_ast::DatabaseDef {
            name: "test".into(),
            engine: if postgres { "postgres" } else { "mariadb" }.into(),
            database: None,
            span: program.tables[0].span,
        });
        let mut auth = account_sessions_test_auth();
        auth.schema = zelyra_database::build_schema(&program).unwrap();
        auth.session_table = Some("auth_sessions".into());
        auth.membership_table = Some("tenant_memberships".into());
        auth.permissions_table = Some("user_permissions".into());
        auth.roles_table = Some("user_roles".into());
        auth.role_permissions_table = Some("role_permissions".into());
        auth.audit_table = Some("auth_audit_log".into());
        auth.admin_path = Some("/admin/access".into());
        auth.admin_permission = Some("auth.manage".into());
        auth.admin_role = Some("admin".into());
        auth.login_enabled_column = Some("enabled".into());
        let db = Self {
            url,
            postgres,
            auth,
        };
        db.cleanup();
        db.apply(&db.auth.schema.create_sql());
        db.apply("INSERT INTO users (id, email, password_hash) VALUES (1, 'local@example.test', 'unused'), (2, 'global@example.test', 'unused'), (3, 'ordinary@example.test', 'unused'), (4, 'backup@example.test', 'unused');
            INSERT INTO tenants (id, name) VALUES (11, 'A'), (22, 'B');
            INSERT INTO tenant_memberships (user_id, tenant_id) VALUES (1, 11), (3, 11), (4, 11);
            INSERT INTO user_roles (user_id, tenant_id, role) VALUES (1, 11, 'admin'), (4, 11, 'admin');
            INSERT INTO role_permissions (tenant_id, role, permission) VALUES (11, 'admin', 'auth.tenant.manage'), (22, 'admin', 'auth.tenant.manage');
            INSERT INTO user_permissions (user_id, tenant_id, permission) VALUES (2, NULL, 'auth.manage');");
        if postgres {
            // Explicit fixture IDs do not advance PostgreSQL sequences.
            db.apply("SELECT setval(pg_get_serial_sequence('users', 'id'), (SELECT MAX(id) FROM users));");
        }
        for (id, token) in [
            (1, "local-token"),
            (2, "global-token"),
            (3, "ordinary-token"),
        ] {
            db.query("INSERT INTO auth_sessions (user_id, token_hash, expires_at) VALUES (:user_id, :hash, '2099-01-01 00:00:00')", vec![
                ("user_id".into(), QueryValue::Int(id)),
                ("hash".into(), QueryValue::String(session_token_hash(token))),
            ]);
        }
        db
    }

    fn apply(&self, sql: &str) {
        if self.postgres {
            zelyra_database::apply_postgres(&self.url, sql).unwrap();
        } else {
            zelyra_database::apply_mariadb(&self.url, sql).unwrap();
        }
    }

    fn query(&self, sql: &str, params: Vec<(String, QueryValue)>) -> zelyra_database::QueryResult {
        zelyra_database::execute_query(&self.url, sql, params).unwrap()
    }

    fn count(&self, table: &str) -> i64 {
        self.query(&format!("SELECT COUNT(*) FROM {table}"), vec![])
            .rows[0][0]
            .parse()
            .unwrap()
    }

    fn attempt(
        &self,
        actor: &AdminActor,
        tenant_id: i64,
        global_only: bool,
    ) -> Result<zelyra_database::QueryResult, DatabaseError> {
        execute_tenant_auth_admin_mutation(
            &self.auth,
            &self.url,
            vec![Query {
                sql: "INSERT INTO admin_effects (tenant_id, value) VALUES (:tenant_id, 42)".into(),
                params: vec![("tenant_id".into(), QueryValue::Int(tenant_id))],
            }],
            TenantAuthAdminMutation {
                actor,
                global_only,
                tenant_id,
                action: "test.admin_mutation",
                target_user_id: None,
                target_role: None,
                details: "test",
                removal_guard: None,
            },
        )
    }

    fn deny_without_writes(&self, actor: &AdminActor, tenant_id: i64, global_only: bool) {
        let before = (self.count("admin_effects"), self.count("auth_audit_log"));
        let error = self.attempt(actor, tenant_id, global_only).unwrap_err();
        assert!(is_authorization_denial(&error), "{error}");
        assert_eq!(
            before,
            (self.count("admin_effects"), self.count("auth_audit_log"))
        );
    }

    fn cleanup(&self) {
        self.apply("DROP TABLE IF EXISTS admin_effects; DROP TABLE IF EXISTS auth_audit_log; DROP TABLE IF EXISTS user_permissions; DROP TABLE IF EXISTS user_roles; DROP TABLE IF EXISTS role_permissions; DROP TABLE IF EXISTS auth_sessions; DROP TABLE IF EXISTS tenant_memberships; DROP TABLE IF EXISTS tenants; DROP TABLE IF EXISTS users;");
    }
}

impl Drop for TestDatabase {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            self.cleanup();
        }
    }
}

#[test]
#[ignore = "requires a disposable MariaDB/PostgreSQL database named zelyra_admin197_test"]
fn live_admin_mutations_revalidate_session_membership_and_permissions() {
    let mut db = TestDatabase::open();
    let local = AdminActor {
        user_id: 1,
        session_hash: session_token_hash("local-token"),
    };
    let global = AdminActor {
        user_id: 2,
        session_hash: session_token_hash("global-token"),
    };
    let ordinary = AdminActor {
        user_id: 3,
        session_hash: session_token_hash("ordinary-token"),
    };
    db.attempt(&local, 11, false).unwrap();
    assert_eq!(
        (db.count("admin_effects"), db.count("auth_audit_log")),
        (1, 1)
    );
    db.deny_without_writes(&local, 22, false);
    db.deny_without_writes(&local, 999, false);
    db.deny_without_writes(&ordinary, 11, false);
    db.deny_without_writes(&local, 11, true);
    db.attempt(&global, 22, true).unwrap(); // Global administration does not require membership.
    prove_global_role_mutations_recheck_actor_and_preserve_local_rows(&db);
    prove_global_last_admin_poststate(&db);
    prove_global_account_mutations(&db);
    prove_tenant_admin_poststate(&db, &global);

    // Reproduce a successful request preflight followed by permission revocation.
    let old_permissions =
        crate::load_user_permissions(&db.auth, &db.url, 1, Some(11), &[]).unwrap();
    assert!(old_permissions.contains(&TENANT_ADMIN_PERMISSION.to_owned()));
    db.apply("DELETE FROM role_permissions WHERE tenant_id = 11 AND role = 'admin';");
    db.deny_without_writes(&local, 11, false);
    db.apply("INSERT INTO role_permissions (tenant_id, role, permission) VALUES (11, 'admin', 'auth.tenant.manage');");

    db.apply("UPDATE tenant_memberships SET active = false WHERE user_id = 1;");
    db.deny_without_writes(&local, 11, false);
    db.apply("UPDATE tenant_memberships SET active = true WHERE user_id = 1;");
    db.apply("UPDATE users SET active = false WHERE id = 1;");
    db.deny_without_writes(&local, 11, false);
    db.apply("UPDATE users SET active = true, enabled = false WHERE id = 1;");
    db.deny_without_writes(&local, 11, false);
    db.apply("UPDATE users SET enabled = true WHERE id = 1;");

    db.apply("UPDATE auth_sessions SET expires_at = '2000-01-01 00:00:00' WHERE user_id = 1;");
    db.deny_without_writes(&local, 11, false);
    db.apply("UPDATE auth_sessions SET expires_at = '2099-01-01 00:00:00', mfa_verified = false WHERE user_id = 1;");
    db.auth.mfa_table = Some("mfa_factors".into());
    db.deny_without_writes(&local, 11, false);
    db.auth.mfa_table = None;
    db.apply("UPDATE auth_sessions SET mfa_verified = true WHERE user_id = 1;");
    let wrong_session = AdminActor {
        user_id: 1,
        session_hash: session_token_hash("global-token"),
    };
    db.deny_without_writes(&wrong_session, 11, false);
    db.apply("DELETE FROM auth_sessions WHERE user_id = 1;");
    db.deny_without_writes(&local, 11, false);
    db.query("INSERT INTO auth_sessions (user_id, token_hash, expires_at) VALUES (1, :hash, '2099-01-01 00:00:00')", vec![("hash".into(), QueryValue::String(local.session_hash.clone()))]);

    // A tenant-local global-admin label must not become a global grant.
    db.apply("INSERT INTO user_permissions (user_id, tenant_id, permission) VALUES (1, 11, 'auth.manage');");
    db.deny_without_writes(&local, 11, true);
    db.apply("DELETE FROM user_permissions WHERE user_id = 2;");
    db.deny_without_writes(&global, 22, true);
    db.apply("INSERT INTO user_permissions (user_id, tenant_id, permission) VALUES (2, NULL, 'auth.manage');");

    // A database error after the first write rolls back the mutation and audit.
    let before = (db.count("admin_effects"), db.count("auth_audit_log"));
    let error = execute_tenant_auth_admin_mutation(
        &db.auth,
        &db.url,
        vec![
            Query {
                sql: "INSERT INTO admin_effects (tenant_id, value) VALUES (11, 99)".into(),
                params: vec![],
            },
            Query {
                sql: "INSERT INTO admin_effects (column_that_does_not_exist) VALUES (1)".into(),
                params: vec![],
            },
        ],
        TenantAuthAdminMutation {
            actor: &local,
            global_only: false,
            tenant_id: 11,
            action: "test.rollback",
            target_user_id: None,
            target_role: None,
            details: "test",
            removal_guard: None,
        },
    )
    .unwrap_err();
    assert!(!is_authorization_denial(&error));
    assert_eq!(
        before,
        (db.count("admin_effects"), db.count("auth_audit_log"))
    );

    // Run the parsed HTTP POST handler after its earlier admission became stale.
    db.apply("DELETE FROM role_permissions WHERE tenant_id = 11;");
    let body = "_zelyra_csrf=sessions-csrf&tenant_id=11&operation=grant_permission&role=worker&permission=reports.view";
    let request = parse_request(&format!("POST /admin/access?tenant_id=11 HTTP/1.1\r\nHost: localhost\r\nOrigin: http://localhost\r\nCookie: zelyra_session=local-token\r\nContent-Length: {}\r\n\r\n{body}", body.len())).unwrap();
    let app = crate::WebApp::new(vec![], vec![]);
    let response =
        crate::dispatch_tenant_auth_admin_post(&app, &db.auth, &request, &db.url, 11, 1, false);
    assert_eq!(response.status, 403);
    assert_eq!(
        before,
        (db.count("admin_effects"), db.count("auth_audit_log"))
    );
    assert!(db
        .query(
            "SELECT id FROM role_permissions WHERE role = 'worker'",
            vec![]
        )
        .rows
        .is_empty());
    db.apply("INSERT INTO role_permissions (tenant_id, role, permission) VALUES (11, 'admin', 'auth.tenant.manage');");
    let response =
        crate::dispatch_tenant_auth_admin_post(&app, &db.auth, &request, &db.url, 11, 1, false);
    assert_eq!(response.status, 303);
    assert_eq!(
        db.query(
            "SELECT tenant_id FROM role_permissions WHERE role = 'worker'",
            vec![]
        )
        .rows,
        [vec!["11".to_owned()]]
    );
    assert_eq!(db.count("auth_audit_log"), before.1 + 1);
    prove_role_assignment_rechecks_target(&db, &global);
    // Direct local grants have the same revocation behavior as role grants.
    db.apply("INSERT INTO user_permissions (user_id, tenant_id, permission) VALUES (3, 11, 'auth.tenant.manage');");
    db.attempt(&ordinary, 11, false).unwrap();
    db.apply("DELETE FROM user_permissions WHERE user_id = 3;");
    db.deny_without_writes(&ordinary, 11, false);
    // Explicit global roles are accepted, but their removal takes effect too.
    db.apply("DELETE FROM user_permissions WHERE user_id = 2; INSERT INTO user_roles (user_id, tenant_id, role) VALUES (2, NULL, 'super'); INSERT INTO role_permissions (tenant_id, role, permission) VALUES (NULL, 'super', 'auth.manage');");
    db.attempt(&global, 22, true).unwrap();
    db.apply("DELETE FROM role_permissions WHERE tenant_id IS NULL;");
    db.deny_without_writes(&global, 22, true);
    db.apply("INSERT INTO user_permissions (user_id, tenant_id, permission) VALUES (2, NULL, 'auth.manage');");
    // Disabling audit must not select an unprotected mutation path.
    let audit_table = db.auth.audit_table.take();
    let before_audit = db.count("auth_audit_log");
    db.deny_without_writes(&ordinary, 11, false);
    db.attempt(&local, 11, false).unwrap();
    assert_eq!(db.count("auth_audit_log"), before_audit);
    db.auth.audit_table = audit_table;
    prove_global_membership_revocation_rechecks_actor(&db);
    if !db.postgres {
        db.apply("ALTER TABLE auth_audit_log ADD previous_hash VARCHAR(64) NOT NULL DEFAULT '', ADD entry_hash VARCHAR(64) NOT NULL DEFAULT '';");
        db.auth.audit_chain = true;
        let before = db.count("auth_audit_log");
        db.attempt(&global, 22, true).unwrap();
        assert_eq!(db.count("auth_audit_log"), before + 1);
        assert_eq!(
            db.query(
                "SELECT LENGTH(entry_hash) FROM auth_audit_log ORDER BY id DESC LIMIT 1",
                vec![]
            )
            .rows[0][0],
            "64"
        );
    }
    prove_session_lock_serializes_revocation(&db);
    prove_global_audit_failure_rolls_back(&db);
    measure_global_admin_candidate_query(&db);
}

fn measure_global_admin_candidate_query(db: &TestDatabase) {
    const NON_ADMIN_ACCOUNTS: usize = 10_000;
    let rows = (0..NON_ADMIN_ACCOUNTS)
        .map(|index| format!("('load-{index}@example.test', 'unused')"))
        .collect::<Vec<_>>()
        .join(",");
    db.apply(&format!(
        "INSERT INTO users (email, password_hash) VALUES {rows}"
    ));
    db.apply(if db.postgres {
        "ANALYZE users;"
    } else {
        "ANALYZE TABLE users;"
    });

    let query = global_admin_candidate_query(&db.auth, "auth.manage", db.postgres);
    let candidate_count = db.query(&query.sql, query.params.clone()).rows.len();
    assert!(candidate_count > 0);
    let mut measurements = Vec::with_capacity(5);
    for _ in 0..5 {
        let started = std::time::Instant::now();
        let candidates = db.query(&query.sql, query.params.clone());
        measurements.push(started.elapsed());
        assert_eq!(candidates.rows.len(), candidate_count);
    }
    measurements.sort_unstable();
    eprintln!(
        "global administrator candidate query: backend={}, accounts={}, candidates={}, median_ms={}",
        if db.postgres { "postgresql" } else { "mariadb" },
        db.count("users"),
        candidate_count,
        measurements[measurements.len() / 2].as_millis(),
    );
}

fn prove_global_audit_failure_rolls_back(db: &TestDatabase) {
    let body = "_zelyra_csrf=sessions-csrf&operation=grant_role&user_id=3&role=rollback_worker";
    let request = parse_request(&format!("POST /admin/access HTTP/1.1\r\nHost: localhost\r\nOrigin: http://localhost\r\nCookie: zelyra_session=global-token\r\nContent-Length: {}\r\n\r\n{body}", body.len())).unwrap();
    db.apply("DROP TABLE auth_audit_log;");
    let response = crate::dispatch_auth_admin_post(&db.auth, &request, &db.url, Some(2));
    assert_eq!(response.status, 500);
    assert!(db
        .query(
            "SELECT user_id FROM user_roles WHERE role = 'rollback_worker'",
            vec![]
        )
        .rows
        .is_empty());
    let body = "_zelyra_csrf=sessions-csrf&operation=deactivate_user&user_id=4";
    let request = parse_request(&format!("POST /admin/access HTTP/1.1\r\nHost: localhost\r\nOrigin: http://localhost\r\nCookie: zelyra_session=global-token\r\nContent-Length: {}\r\n\r\n{body}", body.len())).unwrap();
    assert_eq!(
        crate::dispatch_auth_admin_post(&db.auth, &request, &db.url, Some(2)).status,
        500
    );
    assert_eq!(
        db.query(
            "SELECT COUNT(*) FROM users WHERE id = 4 AND active = true",
            vec![]
        )
        .rows[0][0],
        "1"
    );
}

fn prove_tenant_admin_poststate(db: &TestDatabase, actor: &AdminActor) {
    let attempt = |sql: &str, guard: TenantAdminRemovalGuard| {
        execute_tenant_auth_admin_mutation(
            &db.auth,
            &db.url,
            vec![Query {
                sql: sql.into(),
                params: vec![],
            }],
            TenantAuthAdminMutation {
                actor,
                global_only: false,
                action: "tenant.test_revoke",
                target_user_id: Some(1),
                target_role: None,
                details: "poststate test",
                tenant_id: 11,
                removal_guard: Some(guard),
            },
        )
    };
    let role_revoke =
        "DELETE FROM user_roles WHERE user_id = 1 AND tenant_id = 11 AND role = 'admin'";
    db.apply("UPDATE tenant_memberships SET active = false WHERE user_id = 4;");
    let before_audit = db.count("auth_audit_log");
    assert!(attempt(role_revoke, TenantAdminRemovalGuard::UserRole)
        .unwrap_err()
        .message
        .contains("last tenant administrator"));
    assert_eq!(db.count("auth_audit_log"), before_audit);
    assert_eq!(db.query("SELECT COUNT(*) FROM user_roles WHERE user_id = 1 AND tenant_id = 11 AND role = 'admin'", vec![]).rows[0][0], "1");

    // A direct grant keeps the tenant administered after the role is removed.
    db.apply("INSERT INTO user_permissions (user_id, tenant_id, permission) VALUES (1, 11, 'auth.tenant.manage');");
    attempt(role_revoke, TenantAdminRemovalGuard::UserRole).unwrap();
    db.apply("INSERT INTO user_roles (user_id, tenant_id, role) VALUES (1, 11, 'admin');");
    attempt("DELETE FROM role_permissions WHERE tenant_id = 11 AND role = 'admin' AND permission = 'auth.tenant.manage'", TenantAdminRemovalGuard::RolePermission).unwrap();
    db.apply("INSERT INTO role_permissions (tenant_id, role, permission) VALUES (11, 'admin', 'auth.tenant.manage'); DELETE FROM user_permissions WHERE user_id = 1 AND tenant_id = 11 AND permission = 'auth.tenant.manage';");

    // A second role on the same account also preserves administration.
    db.apply("INSERT INTO user_roles (user_id, tenant_id, role) VALUES (1, 11, 'alternate_admin'); INSERT INTO role_permissions (tenant_id, role, permission) VALUES (11, 'alternate_admin', 'auth.tenant.manage');");
    attempt(role_revoke, TenantAdminRemovalGuard::UserRole).unwrap();
    db.apply("INSERT INTO user_roles (user_id, tenant_id, role) VALUES (1, 11, 'admin'); DELETE FROM user_roles WHERE user_id = 1 AND tenant_id = 11 AND role = 'alternate_admin'; DELETE FROM role_permissions WHERE tenant_id = 11 AND role = 'alternate_admin'; UPDATE tenant_memberships SET active = true WHERE user_id = 4;");

    // An inactive backup account cannot satisfy the poststate invariant.
    db.apply("UPDATE users SET active = false WHERE id = 4;");
    assert!(attempt(role_revoke, TenantAdminRemovalGuard::UserRole)
        .unwrap_err()
        .message
        .contains("last tenant administrator"));
    assert!(attempt(
        "UPDATE tenant_memberships SET active = false WHERE user_id = 1 AND tenant_id = 11",
        TenantAdminRemovalGuard::Membership
    )
    .unwrap_err()
    .message
    .contains("last tenant administrator"));
    db.apply("UPDATE users SET active = true WHERE id = 4;");
}

fn prove_global_role_mutations_recheck_actor_and_preserve_local_rows(db: &TestDatabase) {
    db.apply("INSERT INTO user_roles (user_id, tenant_id, role) VALUES (3, 11, 'global_worker'); INSERT INTO role_permissions (tenant_id, role, permission) VALUES (11, 'global_worker', 'exports.view');");
    let post = |operation: &str, cookie: &str| {
        let body = format!("_zelyra_csrf=sessions-csrf&operation={operation}&user_id=3&role=global_worker&permission=exports.view");
        let request = parse_request(&format!("POST /admin/access HTTP/1.1\r\nHost: localhost\r\nOrigin: http://localhost\r\nCookie: zelyra_session={cookie}\r\nContent-Length: {}\r\n\r\n{body}", body.len())).unwrap();
        crate::dispatch_auth_admin_post(&db.auth, &request, &db.url, Some(2))
    };
    let before_audit = db.count("auth_audit_log");
    assert_eq!(post("grant_role", "global-token").status, 303);
    assert_eq!(post("grant_permission", "global-token").status, 303);
    for (table, field, value) in [
        ("user_roles", "role", "global_worker"),
        ("role_permissions", "permission", "exports.view"),
    ] {
        for predicate in ["tenant_id IS NULL", "tenant_id = 11"] {
            let rows = db.query(
                &format!("SELECT COUNT(*) FROM {table} WHERE {field} = '{value}' AND {predicate}"),
                vec![],
            );
            assert_eq!(rows.rows, [vec!["1".to_owned()]]);
        }
    }
    let mut stale = db.auth.clone();
    stale
        .schema
        .tables
        .iter_mut()
        .find(|table| table.name == "user_roles")
        .unwrap()
        .columns
        .retain(|column| column.name != "tenant_id");
    let actor = AdminActor {
        user_id: 2,
        session_hash: session_token_hash("global-token"),
    };
    let audit_after_grants = db.count("auth_audit_log");
    let error = execute_global_role_admin_mutation(
        &stale,
        &db.url,
        vec![Query {
            sql: "DELETE FROM user_roles WHERE role = 'global_worker'".into(),
            params: vec![],
        }],
        GlobalRoleMutation {
            actor: &actor,
            table: "user_roles",
            action: "role.revoke",
            target_user_id: Some(3),
            details: "stale source",
        },
    )
    .unwrap_err();
    assert!(error.message.contains("tenant scope differs"));
    assert_eq!(db.count("auth_audit_log"), audit_after_grants);
    assert_eq!(post("revoke_role", "global-token").status, 303);
    assert_eq!(post("revoke_permission", "global-token").status, 303);
    assert_eq!(
        db.query(
            "SELECT tenant_id FROM user_roles WHERE role = 'global_worker'",
            vec![]
        )
        .rows,
        [vec!["11".to_owned()]]
    );
    assert_eq!(
        db.query(
            "SELECT tenant_id FROM role_permissions WHERE permission = 'exports.view'",
            vec![]
        )
        .rows,
        [vec!["11".to_owned()]]
    );
    assert_eq!(db.count("auth_audit_log"), before_audit + 4);
    db.apply("DELETE FROM user_permissions WHERE user_id = 2 AND tenant_id IS NULL;");
    let before_audit = db.count("auth_audit_log");
    assert_eq!(post("grant_role", "global-token").status, 403);
    assert_eq!(post("grant_permission", "global-token").status, 403);
    assert_eq!(post("grant_role", "local-token").status, 403);
    assert_eq!(db.count("auth_audit_log"), before_audit);
    assert!(db
        .query(
            "SELECT user_id FROM user_roles WHERE role = 'global_worker' AND tenant_id IS NULL",
            vec![]
        )
        .rows
        .is_empty());
    db.apply("INSERT INTO user_permissions (user_id, tenant_id, permission) VALUES (2, NULL, 'auth.manage'); DELETE FROM user_roles WHERE role = 'global_worker' AND tenant_id = 11; DELETE FROM role_permissions WHERE role = 'global_worker' AND tenant_id = 11;");
    db.apply("DELETE FROM user_roles WHERE tenant_id = 11 AND role = 'admin'; DELETE FROM role_permissions WHERE tenant_id = 11 AND role = 'admin'; INSERT INTO user_roles (user_id, tenant_id, role) VALUES (4, NULL, 'tenant_wide_admin'); INSERT INTO role_permissions (tenant_id, role, permission) VALUES (NULL, 'tenant_wide_admin', 'auth.tenant.manage');");
    let body = "_zelyra_csrf=sessions-csrf&operation=revoke_role&user_id=4&role=tenant_wide_admin";
    let request = parse_request(&format!("POST /admin/access HTTP/1.1\r\nHost: localhost\r\nOrigin: http://localhost\r\nCookie: zelyra_session=global-token\r\nContent-Length: {}\r\n\r\n{body}", body.len())).unwrap();
    let audit_before = db.count("auth_audit_log");
    assert_eq!(
        crate::dispatch_auth_admin_post(&db.auth, &request, &db.url, Some(2)).status,
        409
    );
    assert_eq!(db.count("auth_audit_log"), audit_before);
    db.apply("INSERT INTO user_permissions (user_id, tenant_id, permission) VALUES (1, 11, 'auth.tenant.manage');");
    assert_eq!(
        crate::dispatch_auth_admin_post(&db.auth, &request, &db.url, Some(2)).status,
        303
    );
    db.apply("DELETE FROM user_permissions WHERE user_id = 1 AND tenant_id = 11 AND permission = 'auth.tenant.manage'; INSERT INTO role_permissions (tenant_id, role, permission) VALUES (11, 'admin', 'auth.tenant.manage'); INSERT INTO user_roles (user_id, tenant_id, role) VALUES (1, 11, 'admin'), (4, 11, 'admin'); DELETE FROM role_permissions WHERE role = 'tenant_wide_admin';");
}

fn prove_global_last_admin_poststate(db: &TestDatabase) {
    db.apply("INSERT INTO user_roles (user_id, tenant_id, role) VALUES (3, NULL, 'sole_global_admin'); INSERT INTO role_permissions (tenant_id, role, permission) VALUES (NULL, 'sole_global_admin', 'auth.manage'); DELETE FROM user_permissions WHERE user_id = 2 AND tenant_id IS NULL;");
    let post = |operation: &str| {
        let body = format!("_zelyra_csrf=sessions-csrf&operation={operation}&user_id=3&role=sole_global_admin&permission=auth.manage");
        let request = parse_request(&format!("POST /admin/access HTTP/1.1\r\nHost: localhost\r\nOrigin: http://localhost\r\nCookie: zelyra_session=ordinary-token\r\nContent-Length: {}\r\n\r\n{body}", body.len())).unwrap();
        crate::dispatch_auth_admin_post(&db.auth, &request, &db.url, Some(3))
    };
    let audit_before = db.count("auth_audit_log");
    assert_eq!(post("revoke_role").status, 409);
    assert_eq!(post("revoke_permission").status, 409);
    assert_eq!(db.count("auth_audit_log"), audit_before);
    assert_eq!(db.query("SELECT COUNT(*) FROM user_roles WHERE user_id = 3 AND tenant_id IS NULL AND role = 'sole_global_admin'", vec![]).rows[0][0], "1");
    assert_eq!(db.query("SELECT COUNT(*) FROM role_permissions WHERE tenant_id IS NULL AND role = 'sole_global_admin' AND permission = 'auth.manage'", vec![]).rows[0][0], "1");
    db.apply("INSERT INTO user_permissions (user_id, tenant_id, permission) VALUES (2, NULL, 'auth.manage'); UPDATE users SET active = false WHERE id = 2;");
    assert_eq!(post("revoke_role").status, 409);
    db.apply("UPDATE users SET active = true WHERE id = 2;");
    assert_eq!(post("revoke_permission").status, 303);
    db.apply("DELETE FROM user_roles WHERE role = 'sole_global_admin'; DELETE FROM role_permissions WHERE role = 'sole_global_admin';");
}

fn prove_global_account_mutations(db: &TestDatabase) {
    let post = |actor_id: i64, cookie: &str, body: &str| {
        let body = format!("_zelyra_csrf=sessions-csrf&{body}");
        let request = parse_request(&format!("POST /admin/access HTTP/1.1\r\nHost: localhost\r\nOrigin: http://localhost\r\nCookie: zelyra_session={cookie}\r\nContent-Length: {}\r\n\r\n{body}", body.len())).unwrap();
        crate::dispatch_auth_admin_post(&db.auth, &request, &db.url, Some(actor_id))
    };
    assert_eq!(
        post(
            2,
            "global-token",
            "operation=grant_membership&user_id=3&tenant_id=22"
        )
        .status,
        303
    );
    assert_eq!(db.query("SELECT COUNT(*) FROM tenant_memberships WHERE user_id = 3 AND tenant_id = 22 AND active = true", vec![]).rows[0][0], "1");
    let before_audit = db.count("auth_audit_log");
    assert_eq!(
        post(
            2,
            "global-token",
            "operation=grant_membership&user_id=999&tenant_id=22"
        )
        .status,
        409
    );
    assert_eq!(db.count("auth_audit_log"), before_audit);
    assert_eq!(
        post(
            2,
            "global-token",
            "operation=create_user&email=new%40example.test&password=abcdefgh"
        )
        .status,
        303
    );
    assert_eq!(
        db.query(
            "SELECT COUNT(*) FROM users WHERE email = 'new@example.test'",
            vec![]
        )
        .rows[0][0],
        "1"
    );
    assert_eq!(db.query("SELECT COUNT(*) FROM tenant_memberships WHERE user_id = (SELECT id FROM users WHERE email = 'new@example.test')", vec![]).rows[0][0], "0");
    let before_audit = db.count("auth_audit_log");
    assert_eq!(
        post(2, "global-token", "operation=activate_user&user_id=999").status,
        409
    );
    assert_eq!(db.count("auth_audit_log"), before_audit);
    assert_eq!(
        post(
            2,
            "global-token",
            "operation=reset_password&user_id=3&password=changed-password"
        )
        .status,
        303
    );
    assert_eq!(
        db.query(
            "SELECT COUNT(*) FROM auth_sessions WHERE user_id = 3",
            vec![]
        )
        .rows[0][0],
        "0"
    );
    db.query("INSERT INTO auth_sessions (user_id, token_hash, expires_at) VALUES (3, :hash, '2099-01-01 00:00:00')", vec![("hash".into(), QueryValue::String(session_token_hash("ordinary-token")))]);
    let session_id: i64 = db
        .query("SELECT id FROM auth_sessions WHERE user_id = 3", vec![])
        .rows[0][0]
        .parse()
        .unwrap();
    assert_eq!(
        post(
            2,
            "global-token",
            &format!("operation=revoke_session&user_id=3&session_id={session_id}")
        )
        .status,
        303
    );
    assert_eq!(
        db.query(
            "SELECT COUNT(*) FROM auth_sessions WHERE user_id = 3",
            vec![]
        )
        .rows[0][0],
        "0"
    );
    db.query("INSERT INTO auth_sessions (user_id, token_hash, expires_at) VALUES (3, :hash, '2099-01-01 00:00:00')", vec![("hash".into(), QueryValue::String(session_token_hash("ordinary-token")))]);

    db.apply("INSERT INTO user_roles (user_id, tenant_id, role) VALUES (3, NULL, 'account_admin'); INSERT INTO role_permissions (tenant_id, role, permission) VALUES (NULL, 'account_admin', 'auth.manage'); DELETE FROM user_permissions WHERE user_id = 2 AND tenant_id IS NULL;");
    let before_audit = db.count("auth_audit_log");
    assert_eq!(
        post(2, "global-token", "operation=deactivate_user&user_id=4").status,
        403
    );
    assert_eq!(db.count("auth_audit_log"), before_audit);
    assert_eq!(
        post(3, "ordinary-token", "operation=deactivate_user&user_id=3").status,
        409
    );
    assert_eq!(db.count("auth_audit_log"), before_audit);
    assert_eq!(
        db.query(
            "SELECT COUNT(*) FROM users WHERE id = 3 AND active = true",
            vec![]
        )
        .rows[0][0],
        "1"
    );
    db.apply("INSERT INTO user_permissions (user_id, tenant_id, permission) VALUES (2, NULL, 'auth.manage');");
    db.apply("DELETE FROM user_roles WHERE user_id = 1 AND tenant_id = 11 AND role = 'admin';");
    let before_audit = db.count("auth_audit_log");
    assert_eq!(
        post(2, "global-token", "operation=deactivate_user&user_id=4").status,
        409
    );
    assert_eq!(db.count("auth_audit_log"), before_audit);
    assert_eq!(
        db.query(
            "SELECT COUNT(*) FROM users WHERE id = 4 AND active = true",
            vec![]
        )
        .rows[0][0],
        "1"
    );
    db.apply("INSERT INTO user_roles (user_id, tenant_id, role) VALUES (1, 11, 'admin');");
    assert_eq!(
        post(2, "global-token", "operation=deactivate_user&user_id=4").status,
        303
    );
    db.apply("UPDATE users SET active = true WHERE id = 4;");
    assert_eq!(
        post(3, "ordinary-token", "operation=deactivate_user&user_id=3").status,
        303
    );
    assert_eq!(
        db.query(
            "SELECT COUNT(*) FROM users WHERE id = 3 AND active = true",
            vec![]
        )
        .rows[0][0],
        "0"
    );
    assert_eq!(
        post(2, "global-token", "operation=activate_user&user_id=3").status,
        303
    );
    db.query("INSERT INTO auth_sessions (user_id, token_hash, expires_at) VALUES (3, :hash, '2099-01-01 00:00:00')", vec![("hash".into(), QueryValue::String(session_token_hash("ordinary-token")))]);
    // Global account deactivation must preserve the target's tenant-admin
    // duties, and must allow deactivation when another tenant admin remains.
    db.apply("DELETE FROM user_roles WHERE user_id = 1 AND tenant_id = 11 AND role = 'admin';");
    let before_audit = db.count("auth_audit_log");
    assert_eq!(
        post(2, "global-token", "operation=deactivate_user&user_id=4").status,
        409
    );
    assert_eq!(db.count("auth_audit_log"), before_audit);
    db.apply("INSERT INTO user_roles (user_id, tenant_id, role) VALUES (1, 11, 'admin');");
    assert_eq!(
        post(2, "global-token", "operation=deactivate_user&user_id=4").status,
        303
    );
    db.apply("UPDATE users SET active = true WHERE id = 4;");
    db.apply("DELETE FROM user_roles WHERE role = 'account_admin'; DELETE FROM role_permissions WHERE role = 'account_admin'; DELETE FROM tenant_memberships WHERE user_id = 3 AND tenant_id = 22; DELETE FROM users WHERE email = 'new@example.test';");
}

/// Observe a real backend lock wait, rather than relying on thread timing.
fn prove_session_lock_serializes_revocation(db: &TestDatabase) {
    use std::{
        sync::mpsc,
        thread,
        time::{Duration, Instant},
    };
    let (held_tx, held_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let (revoker_id_tx, revoker_id_rx) = mpsc::channel();
    let url = db.url.clone();
    let auth = db.auth.clone();
    let postgres = db.postgres;
    let admitted = thread::spawn(move || {
        zelyra_database::with_decision_transaction(&url, |transaction| {
            transaction.execute(&Query {
                sql: "SELECT id FROM tenants WHERE id = 11 FOR UPDATE".into(),
                params: vec![],
            })?;
            let actor = AdminActor {
                user_id: 1,
                session_hash: session_token_hash("local-token"),
            };
            authorize_admin_transaction(&auth, transaction, &actor, Some(11), postgres)?;
            transaction.execute(&Query {
                sql: "INSERT INTO admin_effects (tenant_id, value) VALUES (11, 77)".into(),
                params: vec![],
            })?;
            held_tx.send(()).unwrap();
            release_rx
                .recv_timeout(Duration::from_secs(10))
                .map_err(|_| DatabaseError {
                    message: "test release signal timed out".into(),
                })?;
            Ok(())
        })
    });
    held_rx
        .recv_timeout(Duration::from_secs(5))
        .expect("authorization acquired its locks");
    let url = db.url.clone();
    let revoked = thread::spawn(move || {
        zelyra_database::with_decision_transaction(&url, |transaction| {
            let result = transaction.execute(&Query {
                sql: if postgres {
                    "SELECT pg_backend_pid()"
                } else {
                    "SELECT CONNECTION_ID()"
                }
                .into(),
                params: vec![],
            })?;
            let id: i64 = result.rows[0][0].parse().unwrap();
            revoker_id_tx.send(id).unwrap();
            transaction.execute(&Query {
                sql: "DELETE FROM auth_sessions WHERE user_id = 1".into(),
                params: vec![],
            })?;
            Ok(())
        })
    });
    let id = revoker_id_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    let waiting = loop {
        let sql = if db.postgres {
            "SELECT COUNT(*) FROM pg_stat_activity WHERE CAST(pid AS BIGINT) = :id AND wait_event_type = 'Lock'"
        } else {
            "SELECT COUNT(*) FROM information_schema.INNODB_LOCK_WAITS AS w INNER JOIN information_schema.INNODB_TRX AS r ON r.trx_id = w.requesting_trx_id WHERE r.trx_mysql_thread_id = :id"
        };
        let result = db.query(sql, vec![("id".into(), QueryValue::Int(id))]);
        if result.rows[0][0] != "0" {
            break true;
        }
        if Instant::now() >= deadline {
            break false;
        }
        thread::sleep(Duration::from_millis(10));
    };
    release_tx.send(()).unwrap();
    admitted.join().unwrap().unwrap();
    revoked.join().unwrap().unwrap();
    assert!(
        waiting,
        "the database must show session revocation waiting for the admitted transaction"
    );
    let actor = AdminActor {
        user_id: 1,
        session_hash: session_token_hash("local-token"),
    };
    db.deny_without_writes(&actor, 11, false);
}

fn prove_role_assignment_rechecks_target(db: &TestDatabase, actor: &AdminActor) {
    let attempt = || {
        execute_tenant_auth_admin_mutation(
            &db.auth,
            &db.url,
            vec![Query {
                sql: "INSERT INTO user_roles (user_id, tenant_id, role) VALUES (3, 11, 'worker')"
                    .into(),
                params: vec![],
            }],
            TenantAuthAdminMutation {
                actor,
                global_only: false,
                tenant_id: 11,
                action: "tenant.role_grant",
                target_user_id: Some(3),
                target_role: Some("worker"),
                details: "test",
                removal_guard: None,
            },
        )
    };
    let before = (db.count("user_roles"), db.count("auth_audit_log"));
    db.apply("UPDATE tenant_memberships SET active = false WHERE user_id = 3;");
    assert!(attempt()
        .unwrap_err()
        .message
        .contains("target membership changed"));
    assert_eq!(before, (db.count("user_roles"), db.count("auth_audit_log")));
    db.apply("UPDATE tenant_memberships SET active = true WHERE user_id = 3;");
    // The target role was valid during request preflight, then was removed.
    assert!(!db
        .query(
            "SELECT role FROM role_permissions WHERE tenant_id = 11 AND role = 'worker'",
            vec![]
        )
        .rows
        .is_empty());
    db.apply("DELETE FROM role_permissions WHERE tenant_id = 11 AND role = 'worker';");
    assert!(attempt()
        .unwrap_err()
        .message
        .contains("tenant role changed"));
    assert_eq!(before, (db.count("user_roles"), db.count("auth_audit_log")));
    db.apply("INSERT INTO role_permissions (tenant_id, role, permission) VALUES (11, 'worker', 'reports.view');");
    attempt().unwrap();
    assert_eq!(
        (db.count("user_roles"), db.count("auth_audit_log")),
        (before.0 + 1, before.1 + 1)
    );
}

fn prove_global_membership_revocation_rechecks_actor(db: &TestDatabase) {
    let body = "_zelyra_csrf=sessions-csrf&operation=revoke_membership&tenant_id=11&user_id=3";
    let request = parse_request(&format!("POST /admin/access HTTP/1.1\r\nHost: localhost\r\nOrigin: http://localhost\r\nCookie: zelyra_session=global-token\r\nContent-Length: {}\r\n\r\n{body}", body.len())).unwrap();
    let before_audit = db.count("auth_audit_log");
    db.apply("DELETE FROM user_permissions WHERE user_id = 2;");
    let response = crate::dispatch_auth_admin_post(&db.auth, &request, &db.url, Some(2));
    assert_eq!(response.status, 403);
    assert_eq!(db.count("auth_audit_log"), before_audit);
    assert!(!db
        .query(
            "SELECT user_id FROM tenant_memberships WHERE user_id = 3 AND active = true",
            vec![]
        )
        .rows
        .is_empty());
    db.apply("INSERT INTO user_permissions (user_id, tenant_id, permission) VALUES (2, NULL, 'auth.manage');");
    let response = crate::dispatch_auth_admin_post(&db.auth, &request, &db.url, Some(2));
    assert_eq!(response.status, 303);
    assert_eq!(db.count("auth_audit_log"), before_audit + 1);
    assert!(db
        .query(
            "SELECT user_id FROM tenant_memberships WHERE user_id = 3 AND active = true",
            vec![]
        )
        .rows
        .is_empty());
    db.apply("UPDATE tenant_memberships SET active = true WHERE user_id = 3;");
}
