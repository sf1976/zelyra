//! Exercise the real CLI against a strictly named, disposable database.
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    thread,
    time::{SystemTime, UNIX_EPOCH},
};
use zelyra_database::Schema;

struct Fixture {
    url: String,
    postgres: bool,
    directory: PathBuf,
    source: PathBuf,
    schema: Schema,
}

impl Fixture {
    fn open(legacy: bool) -> Self {
        let url =
            std::env::var("ZELYRA_TEST_DATABASE_URL").expect("set disposable test database URL");
        let parsed = url::Url::parse(&url).unwrap();
        assert_eq!(
            parsed.path(),
            "/zelyra_auth_cli197_test",
            "refuse a non-test database"
        );
        assert!(matches!(
            parsed.scheme(),
            "mariadb" | "mysql" | "postgres" | "postgresql"
        ));
        let postgres = zelyra_database::is_postgres_url(&url);
        let engine = if postgres { "postgres" } else { "mariadb" };
        let reference = include_str!("../../examples/tenant_administration/main.zyl");
        let model = if legacy {
            reference
                .replace("tenant: Tenant?", "")
                .replace(
                    "unique { user tenant permission }",
                    "unique { user permission }",
                )
                .replace("unique { user tenant role }", "unique { user role }")
                .replace(
                    "unique { tenant role permission }",
                    "unique { role permission }",
                )
        } else {
            // Explicit NULL must win even over a non-NULL schema default.
            reference
                .replace("tenant: Tenant?", "tenant_id: Id? default 11")
                .replace(
                    "unique { user tenant permission }",
                    "unique { user tenant_id permission }",
                )
                .replace(
                    "unique { user tenant role }",
                    "unique { user tenant_id role }",
                )
                .replace(
                    "unique { tenant role permission }",
                    "unique { tenant_id role permission }",
                )
        };
        let text = format!(
            "database Main {{ engine: {engine} }}\n{model}\ntable contracts {{ id: Id primary auto tenant: Tenant required title: String(200) required signed_pdf: FileRef? }}\n"
        );
        let program = zelyra_parser::parse(&zelyra_lexer::lex(&text).unwrap()).unwrap();
        let schema = zelyra_database::build_schema(&program).unwrap();
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let directory =
            std::env::temp_dir().join(format!("zelyra-auth-cli197-{}-{stamp}", std::process::id()));
        fs::create_dir(&directory).unwrap();
        fs::write(
            directory.join("zelyra.toml"),
            "[capabilities]\ndatabase = true\n",
        )
        .unwrap();
        let source = directory.join("main.zyl");
        fs::write(&source, &text).unwrap();
        let fixture = Self {
            url,
            postgres,
            directory,
            source,
            schema,
        };
        fixture.cleanup_tables();
        fixture.apply(&fixture.schema.create_sql());
        fixture.apply("INSERT INTO users (id, email, password_hash) VALUES (1, 'one@example.test', 'unused'), (2, 'two@example.test', 'unused'); INSERT INTO tenants (id, name) VALUES (11, 'A'), (22, 'B');");
        fixture
    }

    fn apply(&self, sql: &str) {
        if self.postgres {
            zelyra_database::apply_postgres(&self.url, sql).unwrap();
        } else {
            zelyra_database::apply_mariadb(&self.url, sql).unwrap();
        }
    }

    fn command(&self, kind: &str, operation: &str, left: &str, right: &str) -> Command {
        self.command_at(&self.source, kind, operation, left, right)
    }

    fn command_at(
        &self,
        source: &Path,
        kind: &str,
        operation: &str,
        left: &str,
        right: &str,
    ) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_zelyra"));
        command
            .args(["auth", kind, operation])
            .arg(source)
            .args([left, right])
            .current_dir(&self.directory)
            .env("DATABASE_URL", &self.url)
            .env("ZELYRA_DATABASE_MAIN_URL", &self.url)
            .env("ZELYRA_DB_POOL_MAX_SIZE", "1");
        command
    }

    fn database_command(&self, operation: &str, arguments: &[&str]) -> Output {
        let mut command = Command::new(env!("CARGO_BIN_EXE_zelyra"));
        command
            .args(["db", operation])
            .arg(&self.source)
            .args(arguments)
            .current_dir(&self.directory)
            .env("DATABASE_URL", &self.url)
            .env("ZELYRA_DATABASE_MAIN_URL", &self.url)
            .env("ZELYRA_DB_POOL_MAX_SIZE", "1");
        command.output().unwrap()
    }

    fn run(&self, kind: &str, operation: &str, left: &str, right: &str) -> Output {
        self.command(kind, operation, left, right).output().unwrap()
    }

    fn success(&self, kind: &str, operation: &str, left: &str, right: &str) {
        let result = self.run(kind, operation, left, right);
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
    }

    fn count(&self, sql: &str) -> i64 {
        zelyra_database::execute_query(&self.url, sql, vec![])
            .unwrap()
            .rows[0][0]
            .parse()
            .unwrap()
    }

    fn parallel(&self, kind: &str, left: &str, right: &str) {
        let children = (0..8)
            .map(|_| {
                self.command(kind, "grant", left, right)
                    .stdin(Stdio::null())
                    .stdout(Stdio::piped())
                    .stderr(Stdio::piped())
                    .spawn()
                    .unwrap()
            })
            .collect::<Vec<_>>();
        let handles = children
            .into_iter()
            .map(|child| thread::spawn(move || child.wait_with_output().unwrap()))
            .collect::<Vec<_>>();
        for handle in handles {
            let output = handle.join().unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
    }

    fn cleanup_tables(&self) {
        self.apply("DROP TABLE IF EXISTS legacy_file_refs; DROP TABLE IF EXISTS contracts; DROP TABLE IF EXISTS other_user_roles; DROP TABLE IF EXISTS auth_audit_log; DROP TABLE IF EXISTS user_permissions; DROP TABLE IF EXISTS user_roles; DROP TABLE IF EXISTS role_permissions; DROP TABLE IF EXISTS auth_sessions; DROP TABLE IF EXISTS tenant_memberships; DROP TABLE IF EXISTS tenants; DROP TABLE IF EXISTS users;");
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        if !thread::panicking() {
            self.cleanup_tables();
        }
        let _ = fs::remove_dir_all(&self.directory);
    }
}

#[test]
#[ignore = "requires disposable MariaDB/PostgreSQL database zelyra_auth_cli197_test"]
fn cli_global_role_operations_preserve_tenant_rows_and_serialize_grants() {
    {
        let db = Fixture::open(false);
        db.apply("INSERT INTO user_roles (user_id,tenant_id,role) VALUES (1,11,'shared'),(1,22,'shared'),(2,11,'shared'); INSERT INTO role_permissions (tenant_id,role,permission) VALUES (11,'shared','documents.view'),(22,'shared','documents.view');");
        // A legacy source must not mutate local rows in an already upgraded DB.
        let original = fs::read_to_string(&db.source).unwrap();
        let stale = original
            .replace("tenant_id: Id? default 11", "")
            .replace(
                "unique { user tenant_id permission }",
                "unique { user permission }",
            )
            .replace("unique { user tenant_id role }", "unique { user role }")
            .replace(
                "unique { tenant_id role permission }",
                "unique { role permission }",
            );
        fs::write(&db.source, stale).unwrap();
        for (kind, left, right) in [
            ("role", "1", "shared"),
            ("role-permission", "shared", "documents.view"),
        ] {
            for operation in ["grant", "revoke"] {
                let output = db.run(kind, operation, left, right);
                assert!(!output.status.success());
                assert!(String::from_utf8_lossy(&output.stderr).contains("tenant scope differs"));
            }
        }
        assert_eq!(db.count("SELECT COUNT(*) FROM user_roles"), 3);
        assert_eq!(db.count("SELECT COUNT(*) FROM role_permissions"), 2);
        assert_eq!(db.count("SELECT COUNT(*) FROM auth_audit_log"), 0);
        if db.postgres {
            // A quoted case variant must not hide a tenant column from the guard.
            db.apply("ALTER TABLE user_roles RENAME COLUMN tenant_id TO \"TENANT_ID\"; ALTER TABLE role_permissions RENAME COLUMN tenant_id TO \"TENANT_ID\";");
            for (kind, left, right) in [
                ("role", "1", "shared"),
                ("role-permission", "shared", "documents.view"),
            ] {
                let output = db.run(kind, "grant", left, right);
                assert!(!output.status.success());
                assert!(String::from_utf8_lossy(&output.stderr).contains("tenant scope differs"));
            }
            assert_eq!(db.count("SELECT COUNT(*) FROM user_roles"), 3);
            assert_eq!(db.count("SELECT COUNT(*) FROM role_permissions"), 2);
            assert_eq!(db.count("SELECT COUNT(*) FROM auth_audit_log"), 0);
            db.apply("ALTER TABLE user_roles RENAME COLUMN \"TENANT_ID\" TO tenant_id; ALTER TABLE role_permissions RENAME COLUMN \"TENANT_ID\" TO tenant_id;");
        }
        fs::write(&db.source, original).unwrap();
        for _ in 0..2 {
            db.success("role", "grant", "1", "shared");
            db.success("role-permission", "grant", "shared", "documents.view");
        }
        assert_eq!(
            db.count("SELECT COUNT(*) FROM user_roles WHERE tenant_id IS NULL"),
            1
        );
        assert_eq!(
            db.count("SELECT COUNT(*) FROM role_permissions WHERE tenant_id IS NULL"),
            1
        );
        db.success("role", "revoke", "1", "shared");
        db.success("role-permission", "revoke", "shared", "documents.view");
        assert_eq!(
            db.count("SELECT COUNT(*) FROM user_roles WHERE tenant_id IS NULL"),
            0
        );
        assert_eq!(
            db.count("SELECT COUNT(*) FROM user_roles WHERE tenant_id IS NOT NULL"),
            3
        );
        assert_eq!(
            db.count("SELECT COUNT(*) FROM role_permissions WHERE tenant_id IS NULL"),
            0
        );
        assert_eq!(
            db.count("SELECT COUNT(*) FROM role_permissions WHERE tenant_id IS NOT NULL"),
            2
        );

        let before = db.count("SELECT COUNT(*) FROM auth_audit_log");
        let missing = db.run("role", "grant", "99999", "must_not_exist");
        assert!(!missing.status.success());
        assert_eq!(
            db.count("SELECT COUNT(*) FROM user_roles WHERE role = 'must_not_exist'"),
            0
        );
        assert_eq!(db.count("SELECT COUNT(*) FROM auth_audit_log"), before);
        for id in ["0", "-1", "not-an-id"] {
            let invalid = db.run("role", "grant", id, "invalid");
            assert_eq!(invalid.status.code(), Some(2));
            assert!(String::from_utf8_lossy(&invalid.stderr).contains("E-AUTH-018"));
        }
        let injected = "editor' OR '1'='1";
        db.success("role", "grant", "2", injected);
        db.success("role", "revoke", "2", injected);
        assert_eq!(db.count("SELECT COUNT(*) FROM user_roles"), 3);

        let before = db.count("SELECT COUNT(*) FROM auth_audit_log");
        db.parallel("role", "1", "parallel");
        db.parallel("role-permission", "parallel", "parallel.read");
        assert_eq!(
            db.count(
                "SELECT COUNT(*) FROM user_roles WHERE tenant_id IS NULL AND role = 'parallel'"
            ),
            1
        );
        assert_eq!(db.count("SELECT COUNT(*) FROM role_permissions WHERE tenant_id IS NULL AND role = 'parallel'"),1);
        assert_eq!(db.count("SELECT COUNT(*) FROM auth_audit_log"), before + 16);
        assert_eq!(
            db.count("SELECT COUNT(*) FROM user_roles WHERE tenant_id IS NOT NULL"),
            3
        );
        assert_eq!(
            db.count("SELECT COUNT(*) FROM role_permissions WHERE tenant_id IS NOT NULL"),
            2
        );

        // A shared physical permission table must keep one lock even when
        // different projects map their role-assignment table differently.
        let alternate = db.directory.join("alternate.zyl");
        let text = fs::read_to_string(&db.source)
            .unwrap()
            .replace("user_roles", "other_user_roles");
        fs::write(&alternate, &text).unwrap();
        let program = zelyra_parser::parse(&zelyra_lexer::lex(&text).unwrap()).unwrap();
        let schema = zelyra_database::build_schema(&program).unwrap();
        let table = schema
            .tables
            .iter()
            .find(|table| table.name == "other_user_roles")
            .unwrap()
            .clone();
        db.apply(
            &Schema {
                database: schema.database,
                tables: vec![table],
            }
            .create_sql(),
        );
        let children = (0..8)
            .map(|index| {
                let source = if index % 2 == 0 {
                    &db.source
                } else {
                    &alternate
                };
                db.command_at(
                    source,
                    "role-permission",
                    "grant",
                    "cross_config",
                    "scope.read",
                )
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap()
            })
            .collect::<Vec<_>>();
        for child in children {
            let output = child.wait_with_output().unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
        assert_eq!(db.count("SELECT COUNT(*) FROM role_permissions WHERE tenant_id IS NULL AND role = 'cross_config'"), 1);
        assert_eq!(
            db.count("SELECT COUNT(*) FROM role_permissions WHERE tenant_id IS NOT NULL"),
            2
        );

        db.apply("DROP TABLE auth_audit_log;");
        let rolled_back = db.run("role", "grant", "1", "rollback");
        assert!(!rolled_back.status.success());
        assert_eq!(
            db.count("SELECT COUNT(*) FROM user_roles WHERE role = 'rollback'"),
            0
        );
        let table = db
            .schema
            .tables
            .iter()
            .find(|table| table.name == "auth_audit_log")
            .unwrap()
            .clone();
        db.apply(
            &Schema {
                database: db.schema.database.clone(),
                tables: vec![table],
            }
            .create_sql(),
        );
        db.success("role", "grant", "1", "rollback");
        assert_eq!(
            db.count(
                "SELECT COUNT(*) FROM user_roles WHERE tenant_id IS NULL AND role = 'rollback'"
            ),
            1
        );

        // Trusted operator revocations must retain both global and tenant
        // administrators using the same transactional poststate rules.
        db.apply("INSERT INTO tenant_memberships (user_id, tenant_id) VALUES (1, 11); INSERT INTO user_roles (user_id, tenant_id, role) VALUES (1, NULL, 'guard_admin'); INSERT INTO role_permissions (tenant_id, role, permission) VALUES (NULL, 'guard_admin', 'auth.manage'), (NULL, 'guard_admin', 'auth.tenant.manage');");
        let audit_before = db.count("SELECT COUNT(*) FROM auth_audit_log");
        let last_global = db.run("role", "revoke", "1", "guard_admin");
        assert!(!last_global.status.success());
        assert_eq!(db.count("SELECT COUNT(*) FROM user_roles WHERE user_id = 1 AND tenant_id IS NULL AND role = 'guard_admin'"), 1);
        assert_eq!(
            db.count("SELECT COUNT(*) FROM auth_audit_log"),
            audit_before
        );
        db.apply("INSERT INTO tenant_memberships (user_id, tenant_id) VALUES (2, 11); INSERT INTO user_permissions (user_id, tenant_id, permission) VALUES (2, NULL, 'auth.manage'), (2, 11, 'auth.tenant.manage');");
        db.success("role", "revoke", "1", "guard_admin");
        db.apply("INSERT INTO user_roles (user_id, tenant_id, role) VALUES (1, NULL, 'guard_admin'); DELETE FROM user_permissions WHERE user_id = 2 AND tenant_id = 11 AND permission = 'auth.tenant.manage';");
        let last_tenant = db.run(
            "role-permission",
            "revoke",
            "guard_admin",
            "auth.tenant.manage",
        );
        assert!(!last_tenant.status.success());
        assert_eq!(db.count("SELECT COUNT(*) FROM role_permissions WHERE tenant_id IS NULL AND role = 'guard_admin' AND permission = 'auth.tenant.manage'"), 1);
        db.apply("INSERT INTO user_permissions (user_id, tenant_id, permission) VALUES (2, 11, 'auth.tenant.manage');");
        db.success(
            "role-permission",
            "revoke",
            "guard_admin",
            "auth.tenant.manage",
        );
        db.apply("DELETE FROM user_roles WHERE role = 'guard_admin'; DELETE FROM role_permissions WHERE role = 'guard_admin'; DELETE FROM user_permissions WHERE user_id = 2; DELETE FROM tenant_memberships WHERE user_id IN (1, 2) AND tenant_id = 11;");

        // Tenant-only models must reject a global operation before connecting.
        let tenant_only = fs::read_to_string(&db.source)
            .unwrap()
            .replace("tenant_id: Id? default 11", "tenant_id: Id required");
        fs::write(&db.source, tenant_only).unwrap();
        for kind in ["role", "role-permission"] {
            let output = db
                .command(
                    kind,
                    "grant",
                    if kind == "role" { "1" } else { "admin" },
                    "test",
                )
                .env(
                    "DATABASE_URL",
                    "mariadb://unused:unused@127.0.0.1:1/zelyra_auth_cli197_test",
                )
                .env(
                    "ZELYRA_DATABASE_MAIN_URL",
                    "mariadb://unused:unused@127.0.0.1:1/zelyra_auth_cli197_test",
                )
                .output()
                .unwrap();
            assert!(!output.status.success());
            assert!(String::from_utf8_lossy(&output.stderr).contains("E-AUTH-044"));
        }
    }
    {
        let db = Fixture::open(true);
        for _ in 0..2 {
            db.success("role", "grant", "1", "legacy");
            db.success("role-permission", "grant", "legacy", "legacy.read");
        }
        assert_eq!(db.count("SELECT COUNT(*) FROM user_roles"), 1);
        assert_eq!(db.count("SELECT COUNT(*) FROM role_permissions"), 1);
        db.success("role", "revoke", "1", "legacy");
        db.success("role-permission", "revoke", "legacy", "legacy.read");
        assert_eq!(db.count("SELECT COUNT(*) FROM user_roles"), 0);
        assert_eq!(db.count("SELECT COUNT(*) FROM role_permissions"), 0);
    }
    {
        // Upgrade real legacy global-grant tables with live data. The additive
        // migration must preserve those rows as explicit global NULL grants,
        // retain an existing FileRef record, and leave the file bytes readable.
        let db = Fixture::open(true);
        db.apply("INSERT INTO user_permissions (user_id, permission) VALUES (1, 'legacy.read'); INSERT INTO user_roles (user_id, role) VALUES (1, 'legacy_operator'); INSERT INTO role_permissions (role, permission) VALUES ('legacy_operator', 'legacy.write');");

        let storage_root = db.directory.join("private-files");
        let storage = zelyra_web::file_storage::FileStorage::new(&storage_root).unwrap();
        let stored_file = storage
            .stage(
                11,
                b"%PDF-1.7\nFileRef contents from the pre-upgrade application",
                4096,
                &["application/pdf".into()],
            )
            .unwrap()
            .publish()
            .unwrap();
        db.apply(&format!(
            "INSERT INTO contracts (id, tenant_id, title, signed_pdf) VALUES (1, 11, 'Legacy contract', '{}');",
            stored_file.file_ref
        ));

        let engine = if db.postgres { "postgres" } else { "mariadb" };
        let target_source = format!(
            "database Main {{ engine: {engine} }}\n{}\ntable contracts {{ id: Id primary auto tenant: Tenant required title: String(200) required signed_pdf: FileRef? }}\n",
            include_str!("../../examples/tenant_administration/main.zyl")
        );
        fs::write(&db.source, target_source).unwrap();
        let plan_output = db.database_command("plan", &["--format=json"]);
        assert!(
            plan_output.status.success(),
            "{}",
            String::from_utf8_lossy(&plan_output.stderr)
        );
        let plan: serde_json::Value =
            serde_json::from_slice(&plan_output.stdout).expect("schema plan is JSON");
        assert_eq!(plan["has_unsupported_changes"], false);
        assert!(plan["changes"].as_array().is_some_and(|changes| {
            changes.iter().any(|change| {
                change["description"]
                    .as_str()
                    .is_some_and(|description| description.contains("user_permissions"))
            })
        }));
        let plan_id = plan["plan_id"].as_str().expect("reviewed plan has an id");
        let apply_output = db.database_command("apply", &["--allow-risky", "--plan-id", plan_id]);
        assert!(
            apply_output.status.success(),
            "{}",
            String::from_utf8_lossy(&apply_output.stderr)
        );

        assert_eq!(
            db.count("SELECT COUNT(*) FROM user_permissions WHERE user_id = 1 AND tenant_id IS NULL AND permission = 'legacy.read'"),
            1
        );
        assert_eq!(
            db.count("SELECT COUNT(*) FROM user_roles WHERE user_id = 1 AND tenant_id IS NULL AND role = 'legacy_operator'"),
            1
        );
        assert_eq!(
            db.count("SELECT COUNT(*) FROM role_permissions WHERE tenant_id IS NULL AND role = 'legacy_operator' AND permission = 'legacy.write'"),
            1
        );
        assert_eq!(
            db.count(&format!(
                "SELECT COUNT(*) FROM contracts WHERE id = 1 AND tenant_id = 11 AND signed_pdf = '{}'",
                stored_file.file_ref
            )),
            1
        );
        let (metadata, bytes) = storage
            .read_verified(11, &stored_file.file_ref, 4096)
            .unwrap();
        assert_eq!(metadata, stored_file);
        assert_eq!(
            bytes,
            b"%PDF-1.7\nFileRef contents from the pre-upgrade application"
        );
    }
}
