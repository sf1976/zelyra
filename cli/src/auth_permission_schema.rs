//! Validate permission storage before generating authorization queries.

use super::{diagnostic_with_span, tenant_sql_type_is_integer, Schema};
use zelyra_ast::AuthDef;

pub(super) fn validate(path: &str, auth: &AuthDef, schema: &Schema) -> bool {
    let errors = storage_errors(auth, schema);
    for error in &errors {
        diagnostic_with_span(path, "E-AUTH-043", error, auth.span);
    }
    errors.is_empty()
}

fn storage_errors(auth: &AuthDef, schema: &Schema) -> Vec<String> {
    let mut errors = Vec::new();
    let membership_tenant_target = auth
        .membership_table
        .as_deref()
        .and_then(|name| schema.tables.iter().find(|table| table.name == name))
        .and_then(|table| {
            table
                .foreign_keys
                .iter()
                .find(|key| key.column == "tenant_id")
        });
    for (name, required_strings, has_user) in [
        (auth.permissions_table.as_deref(), &["permission"][..], true),
        (auth.roles_table.as_deref(), &["role"][..], true),
        (
            auth.role_permissions_table.as_deref(),
            &["role", "permission"][..],
            false,
        ),
    ] {
        let Some(table) =
            name.and_then(|name| schema.tables.iter().find(|table| table.name == name))
        else {
            // Missing tables/columns have existing, more specific diagnostics.
            continue;
        };
        for column_name in required_strings {
            if let Some(column) = table
                .columns
                .iter()
                .find(|column| column.name == *column_name)
            {
                let sql_type = column.sql_type.to_ascii_uppercase();
                if column.nullable
                    || !(sql_type.starts_with("VARCHAR(")
                        || sql_type.starts_with("CHAR(")
                        || sql_type == "TEXT"
                        || sql_type == "CLOB")
                {
                    errors.push(format!("authentication column `{}.{column_name}` must be a non-null string; declare a required String field", table.name));
                }
            }
        }
        for column_name in if has_user {
            &["user_id", "tenant_id"][..]
        } else {
            &["tenant_id"][..]
        } {
            let Some(column) = table
                .columns
                .iter()
                .find(|column| column.name == *column_name)
            else {
                continue;
            };
            if !tenant_sql_type_is_integer(&column.sql_type)
                || (*column_name == "user_id" && column.nullable)
            {
                errors.push(format!("authentication column `{}.{column_name}` must be an integer{}; nullable tenant_id represents an explicit global grant", table.name, if *column_name == "user_id" { " and non-null" } else { "" }));
            }
            for key in table
                .foreign_keys
                .iter()
                .filter(|key| key.column == *column_name)
            {
                let expected = if *column_name == "user_id" {
                    Some((auth.table.as_str(), "id"))
                } else {
                    membership_tenant_target.map(|target| {
                        (
                            target.referenced_table.as_str(),
                            target.referenced_column.as_str(),
                        )
                    })
                };
                if let Some((target_table, target_column)) = expected {
                    if key.referenced_table != target_table
                        || key.referenced_column != target_column
                    {
                        errors.push(format!("authentication foreign key `{}.{column_name}` must reference `{target_table}.{target_column}`; use the same user and tenant identities as the configured authentication", table.name));
                    }
                }
            }
        }
    }
    errors
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = r#"
        table users { id: Id primary auto email: Email required password_hash: String(255) required }
        table tenants { id: Id primary auto }
        table foreign_tenants { id: Id primary auto }
        table auth_sessions { id: Id primary auto user: User required token_hash: String(64) required expires_at: Timestamp required }
        table memberships { id: Id primary auto user: User required tenant: Tenant required }
        table user_permissions { id: Id primary auto user: User required tenant: Tenant? permission: String(100) required }
        table user_roles { id: Id primary auto user: User required tenant: Tenant? role: String(100) required }
        table role_permissions { id: Id primary auto tenant: Tenant? role: String(100) required permission: String(100) required }
        auth users { table: users sessions: auth_sessions memberships: memberships permissions: user_permissions roles: user_roles role_permissions: role_permissions }
    "#;

    fn errors(source: &str) -> Vec<String> {
        let program = zelyra_parser::parse(&zelyra_lexer::lex(source).unwrap()).unwrap();
        let schema = zelyra_database::build_schema(&program).unwrap();
        storage_errors(&program.auth[0], &schema)
    }

    #[test]
    fn accepts_global_legacy_and_tenant_permission_models() {
        assert!(errors(SOURCE).is_empty());
        assert!(errors(&SOURCE.replace("tenant: Tenant?", "")).is_empty());
        assert!(errors(&SOURCE.replace("tenant: Tenant?", "tenant: Tenant required")).is_empty());
    }

    #[test]
    fn rejects_nullable_or_non_string_grant_names() {
        for invalid in [
            "permission: String(100)?",
            "permission: Bool required",
            "permission: Id required",
        ] {
            let errors = errors(&SOURCE.replace("permission: String(100) required", invalid));
            assert_eq!(errors.len(), 2, "{invalid}: {errors:?}");
            assert!(errors
                .iter()
                .all(|error| error.contains("must be a non-null string")));
        }
        assert_eq!(
            errors(&SOURCE.replace("role: String(100) required", "role: String(100)?")).len(),
            2
        );
    }

    #[test]
    fn rejects_non_integer_tenant_and_nullable_user() {
        let errors = errors(
            &SOURCE
                .replace("tenant: Tenant?", "tenant_id: String(100)?")
                .replace("user: User required tenant_id", "user: User? tenant_id"),
        );
        assert_eq!(errors.len(), 5, "{errors:?}");
    }

    #[test]
    fn rejects_foreign_tenant_and_user_identity_targets() {
        let program = zelyra_parser::parse(&zelyra_lexer::lex(SOURCE).unwrap()).unwrap();
        let mut schema = zelyra_database::build_schema(&program).unwrap();
        let grants = schema
            .tables
            .iter_mut()
            .find(|table| table.name == "user_permissions")
            .unwrap();
        for key in &mut grants.foreign_keys {
            key.referenced_table = "foreign_tenants".into();
        }
        let errors = storage_errors(&program.auth[0], &schema);
        assert_eq!(errors.len(), 2, "{errors:?}");
        assert!(errors.iter().any(|error| error.contains("users.id")));
        assert!(errors.iter().any(|error| error.contains("tenants.id")));
    }
}
