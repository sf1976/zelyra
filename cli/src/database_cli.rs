use super::*;

fn safe_database_error(error: &zelyra_database::DatabaseError, connection_url: &str) -> String {
    let mut message = error
        .message
        .replace(connection_url, "[database URL redacted]");
    if let Ok(url) = url::Url::parse(connection_url) {
        let mut redacted_url = url.clone();
        let _ = redacted_url.set_username("redacted");
        let _ = redacted_url.set_password(Some("redacted"));
        message = message.replace(url.as_str(), redacted_url.as_str());
        let decoded = zelyra_database::ParsedDatabaseCredentials::parse(connection_url).ok();
        for credential in [
            Some(url.username()),
            url.password(),
            decoded
                .as_ref()
                .map(|credentials| credentials.user.as_str()),
            decoded
                .as_ref()
                .and_then(|credentials| credentials.password.as_deref()),
        ]
        .into_iter()
        .flatten()
        .filter(|credential| !credential.is_empty())
        {
            message = message.replace(credential, "[redacted]");
            let encoded =
                url::form_urlencoded::byte_serialize(credential.as_bytes()).collect::<String>();
            if encoded != credential {
                message = message.replace(&encoded, "[redacted]");
            }
        }
    }
    message
}

pub(super) fn load_schema(path: &str) -> Result<Schema, ()> {
    let project = load_project(path)?;
    match build_schema(&project.program) {
        Ok(schema) => Ok(schema),
        Err(errors) => {
            for error in errors {
                let source_path = PROJECT_SOURCES.with(|sources| {
                    sources
                        .borrow()
                        .get(error.span.source_id as usize)
                        .map_or_else(|| path.to_owned(), |source| source.path.clone())
                });
                diagnostic_with_span(&source_path, "E-DB-001", &error.message, error.span);
            }
            Err(())
        }
    }
}

fn print_plan(plan: &zelyra_database::SchemaPlan) {
    if plan.changes.is_empty() {
        println!("No schema changes.");
        return;
    }
    for check in &plan.nullability_preflights {
        println!(
            "[PREFLIGHT] verify `{}.{}` has no NULL values before applying any SQL",
            check.table, check.column
        );
    }
    for check in &plan.required_column_preflights {
        println!(
            "[PREFLIGHT] verify `{}` is empty before adding required column `{}` without a default",
            check.table, check.column
        );
    }
    for check in &plan.unique_index_preflights {
        println!(
            "[PREFLIGHT] verify `{}.{}` has no duplicate values before applying any SQL",
            check.table,
            check.columns.join(", ")
        );
    }
    for check in &plan.foreign_key_preflights {
        let columns = if check.columns.is_empty() {
            check.column.clone()
        } else {
            check.columns.join(", ")
        };
        let referenced_columns = if check.referenced_columns.is_empty() {
            check.referenced_column.clone()
        } else {
            check.referenced_columns.join(", ")
        };
        println!(
            "[PREFLIGHT] verify `{}.{}` references existing `{}.{}` values before applying any SQL",
            check.table, columns, check.referenced_table, referenced_columns
        );
    }
    for change in &plan.changes {
        let risk = match change.risk {
            Risk::Safe => "SAFE",
            Risk::RequiresApproval => "REVIEW",
            Risk::Destructive => "DESTRUCTIVE",
            Risk::Unsupported => "UNSUPPORTED",
        };
        println!("[{risk}] {}\n{}\n", change.description, change.sql);
    }
}

fn schema_backend_name(schema: &Schema) -> &'static str {
    match schema
        .database
        .as_ref()
        .map(|database| database.engine.to_ascii_lowercase())
        .as_deref()
    {
        Some("mysql") => "mysql",
        Some("mariadb") => "mariadb",
        Some("postgres" | "postgresql") => "postgres",
        Some("sqlite" | "sqlite3") => "sqlite",
        _ => schema.backend().name(),
    }
}

pub(super) fn schema_fingerprint(schema: &Schema) -> String {
    let mut tables = schema.tables.iter().collect::<Vec<_>>();
    tables.sort_by(|left, right| left.name.cmp(&right.name));
    let tables = tables
        .into_iter()
        .map(|table| {
            let mut columns = table.columns.iter().collect::<Vec<_>>();
            columns.sort_by(|left, right| left.name.cmp(&right.name));
            let columns = columns
                .into_iter()
                .map(|column| {
                    json!({
                        "name": column.name,
                        "sql_type": column.sql_type,
                        "nullable": column.nullable,
                        "primary_key": column.primary_key,
                        "auto_increment": column.auto,
                        "unique": column.unique,
                        "default": column.default,
                    })
                })
                .collect::<Vec<_>>();
            let mut foreign_keys = table.foreign_keys.iter().collect::<Vec<_>>();
            foreign_keys.sort_by_key(|key| {
                (
                    key.name.as_deref().unwrap_or_default(),
                    key.column.as_str(),
                    key.referenced_table.as_str(),
                    key.referenced_column.as_str(),
                )
            });
            let foreign_keys = foreign_keys
                .into_iter()
                .map(|key| {
                    json!({
                        "name": key.name,
                        "column": key.column,
                        "referenced_table": key.referenced_table,
                        "referenced_column": key.referenced_column,
                        "on_delete": key.on_delete.to_string(),
                    })
                })
                .collect::<Vec<_>>();
            let mut indexes = table
                .indexes
                .iter()
                .chain(table.uniques.iter())
                .collect::<Vec<_>>();
            indexes.sort_by_key(|index| {
                (
                    index.name.as_str(),
                    index.unique,
                    index.columns.join("\0"),
                    index.constraint_owned,
                )
            });
            let indexes = indexes
                .into_iter()
                .map(|index| {
                    json!({
                        "name": index.name,
                        "columns": index.columns,
                        "unique": index.unique,
                        "constraint_owned": index.constraint_owned,
                    })
                })
                .collect::<Vec<_>>();
            json!({
                "name": table.name,
                "columns": columns,
                "foreign_keys": foreign_keys,
                "indexes": indexes,
            })
        })
        .collect::<Vec<_>>();
    let canonical = json!({ "backend": schema_backend_name(schema), "tables": tables });
    let bytes = serde_json::to_vec(&canonical).expect("schema fingerprint JSON is serializable");
    format!("{:x}", Sha256::digest(bytes))
}

pub(super) fn schema_plan_json(
    desired: &Schema,
    current: &Schema,
    plan: &zelyra_database::SchemaPlan,
) -> Value {
    let mut current = current.clone();
    if current.database.is_none() {
        current.database = desired.database.clone();
    }
    let backend = schema_backend_name(desired);
    let current_backend = schema_backend_name(&current);
    let current_fingerprint = schema_fingerprint(&current);
    let desired_fingerprint = schema_fingerprint(desired);
    let changes = schema_plan_changes_json(plan);
    let preflights = schema_plan_preflights_json(plan);
    let plan_id = schema_plan_identifier(
        backend,
        &current_fingerprint,
        &desired_fingerprint,
        &changes,
        &preflights,
    );

    // A reverse plan is derived from the same schema diff engine as a forward
    // plan. It is bound to the expected post-migration schema fingerprint and
    // remains an explicit operator action because reverse DDL can discard data
    // written after the migration, even when the old schema can be restored.
    let rollback_plan = zelyra_database::diff(&current, desired);
    let rollback_changes = schema_plan_changes_json(&rollback_plan);
    let rollback_preflights = schema_plan_preflights_json(&rollback_plan);
    let rollback_id = schema_plan_identifier(
        current_backend,
        &desired_fingerprint,
        &current_fingerprint,
        &rollback_changes,
        &rollback_preflights,
    );
    let rollback_generated =
        !plan.changes.is_empty() && !plan.has_unsupported() && !rollback_plan.has_unsupported();
    let identity = json!({
        "format": "zelyra.schema-plan/v1",
        "backend": backend,
        "current_schema_sha256": current_fingerprint,
        "desired_schema_sha256": desired_fingerprint,
        "changes": changes,
        "preflights": preflights,
    });
    debug_assert_eq!(
        plan_id,
        format!(
            "sha256:{:x}",
            Sha256::digest(serde_json::to_vec(&identity).expect("plan identity serializes"))
        )
    );
    json!({
        "format": "zelyra.schema-plan/v1",
        "plan_id": plan_id,
        "backend": backend,
        "current_schema_sha256": current_fingerprint,
        "desired_schema_sha256": desired_fingerprint,
        "drift": if plan.changes.is_empty() { "none" } else { "present" },
        "changes": changes,
        "preflights": preflights,
        "requires_operator_approval": plan.requires_approval(),
        "has_unsupported_changes": plan.has_unsupported(),
        "rollback": {
            "generated": rollback_generated,
            "plan_id": if rollback_generated { json!(rollback_id) } else { Value::Null },
            "from_schema_sha256": desired_fingerprint,
            "to_schema_sha256": current_fingerprint,
            "changes": rollback_changes,
            "preflights": rollback_preflights,
            "requires_operator_approval": rollback_plan.requires_approval(),
            "requires_verified_backup": !plan.changes.is_empty(),
            "safe_to_apply_automatically": false,
            "hint": if plan.changes.is_empty() {
                "No schema changes; rollback is not applicable."
            } else if !rollback_generated {
                "A complete reverse plan is unavailable for unsupported changes. Restore from a verified operator-managed backup."
            } else {
                "Restore the pre-migration schema source, verify a backup, generate and review a fresh plan against the current schema, then apply it with its reviewed plan id and explicit approval when required. Reverse DDL can discard post-migration data."
            },
        },
        "automatic_retries": false,
    })
}

fn schema_plan_changes_json(plan: &zelyra_database::SchemaPlan) -> Vec<Value> {
    plan.changes
        .iter()
        .map(|change| {
            let risk = match change.risk {
                Risk::Safe => "safe",
                Risk::RequiresApproval => "requires_approval",
                Risk::Destructive => "destructive",
                Risk::Unsupported => "unsupported",
            };
            json!({
                "description": change.description,
                "sql": change.sql,
                "risk": risk,
            })
        })
        .collect()
}

fn unique_preflight_needs_existing_data_check(
    check: &zelyra_database::UniqueIndexPreflight,
    desired: &Schema,
    current: &Schema,
) -> bool {
    let current_table = current
        .tables
        .iter()
        .find(|table| table.name == check.table);
    let Some(desired_table) = desired
        .tables
        .iter()
        .find(|table| table.name == check.table)
    else {
        return true;
    };
    let Some(current_table) = current_table else {
        return false;
    };
    check.columns.iter().all(|column_name| {
        if current_table
            .columns
            .iter()
            .any(|column| column.name == *column_name)
        {
            return true;
        }
        !desired_table.columns.iter().any(|column| {
            column.name == *column_name && column.nullable && column.default.is_none()
        })
    })
}

fn foreign_key_preflight_needs_existing_data_check(
    check: &zelyra_database::ForeignKeyPreflight,
    desired: &Schema,
    current: &Schema,
) -> bool {
    let Some(current_table) = current
        .tables
        .iter()
        .find(|table| table.name == check.table)
    else {
        return false;
    };
    let Some(desired_table) = desired
        .tables
        .iter()
        .find(|table| table.name == check.table)
    else {
        return true;
    };
    let columns = if check.columns.is_empty() {
        std::slice::from_ref(&check.column)
    } else {
        &check.columns
    };
    !columns.iter().any(|column_name| {
        current_table
            .columns
            .iter()
            .all(|column| column.name != *column_name)
            && desired_table.columns.iter().any(|column| {
                column.name == *column_name && column.nullable && column.default.is_none()
            })
    })
}

fn schema_plan_preflights_json(plan: &zelyra_database::SchemaPlan) -> Vec<Value> {
    plan.nullability_preflights
        .iter()
        .map(|check| {
            json!({
                "kind": "no_null_values",
                "table": check.table,
                "column": check.column,
            })
        })
        .chain(plan.required_column_preflights.iter().map(|check| {
            json!({
                "kind": "table_must_be_empty",
                "table": check.table,
                "column": check.column,
            })
        }))
        .chain(plan.unique_index_preflights.iter().map(|check| {
            json!({
                "kind": "values_must_be_unique",
                "table": check.table,
                "columns": check.columns,
            })
        }))
        .chain(plan.foreign_key_preflights.iter().map(|check| {
            json!({
                "kind": "foreign_key_values_must_exist",
                "table": check.table,
                "column": check.column,
                "columns": if check.columns.is_empty() { vec![check.column.clone()] } else { check.columns.clone() },
                "referenced_table": check.referenced_table,
                "referenced_column": check.referenced_column,
                "referenced_columns": if check.referenced_columns.is_empty() { vec![check.referenced_column.clone()] } else { check.referenced_columns.clone() },
                "referenced_table_exists_before_apply": check.referenced_table_exists,
            })
        }))
        .collect()
}

const ZERO_DOWNTIME_BATCH_SIZE: usize = 500;

fn zero_downtime_plan_json(
    desired: &Schema,
    current: &Schema,
    plan: &zelyra_database::SchemaPlan,
) -> Value {
    let backend = desired.backend();
    let mut current = current.clone();
    if current.database.is_none() {
        current.database = desired.database.clone();
    }
    let mut expand = Vec::new();
    let mut backfill = Vec::new();
    let mut contract = Vec::new();
    let mut unsupported = Vec::new();
    let current_tables = current
        .tables
        .iter()
        .map(|table| (table.name.as_str(), table))
        .collect::<HashMap<_, _>>();
    let mut handled_changes = HashSet::new();

    if !matches!(backend, Backend::MariaDb | Backend::Postgres)
        || !matches!(schema_backend_name(desired), "mariadb" | "postgres")
    {
        unsupported.push(json!({
            "reason": "zero-downtime phases are supported only for MariaDB and PostgreSQL",
            "backend": schema_backend_name(desired),
        }));
    } else {
        for desired_table in &desired.tables {
            if !is_safe_migration_identifier(&desired_table.name) {
                unsupported.push(json!({
                    "reason": "table name is outside the supported identifier subset",
                    "table": desired_table.name,
                }));
                continue;
            }
            let Some(current_table) = current_tables.get(desired_table.name.as_str()) else {
                let description = format!("create table {}", desired_table.name);
                if let Some((index, change)) = plan
                    .changes
                    .iter()
                    .enumerate()
                    .find(|(_, change)| change.description == description)
                {
                    handled_changes.insert(index);
                    let retryable_sql =
                        change
                            .sql
                            .replacen("CREATE TABLE ", "CREATE TABLE IF NOT EXISTS ", 1);
                    expand.push(json!({
                        "kind": "create_table",
                        "table": desired_table.name,
                        "sql": retryable_sql,
                        "compatibility": "new table is not used until the compatible application is deployed",
                    }));
                }
                continue;
            };
            let current_columns = current_table
                .columns
                .iter()
                .map(|column| (column.name.as_str(), column))
                .collect::<HashMap<_, _>>();
            for desired_column in &desired_table.columns {
                if current_columns.contains_key(desired_column.name.as_str()) {
                    continue;
                }
                let description = if !desired_column.nullable && desired_column.default.is_none() {
                    format!(
                        "add required column {}.{} without a default; review existing rows",
                        desired_table.name, desired_column.name
                    )
                } else {
                    format!("add column {}.{}", desired_table.name, desired_column.name)
                };
                if let Some((index, _)) = plan
                    .changes
                    .iter()
                    .enumerate()
                    .find(|(_, change)| change.description == description)
                {
                    handled_changes.insert(index);
                }
                if !is_safe_migration_identifier(&desired_column.name) {
                    unsupported.push(json!({
                        "reason": "column name is outside the supported identifier subset",
                        "table": desired_table.name,
                        "column": desired_column.name,
                    }));
                    continue;
                }
                if desired_column.primary_key || desired_column.auto || desired_column.unique {
                    unsupported.push(json!({
                        "reason": "adding key, auto-increment, or unique constraints requires a separate reviewed online index strategy",
                        "table": desired_table.name,
                        "column": desired_column.name,
                    }));
                    continue;
                }
                if !is_safe_migration_sql_type(&desired_column.sql_type) {
                    unsupported.push(json!({
                        "reason": "column type is outside the supported SQL type subset",
                        "table": desired_table.name,
                        "column": desired_column.name,
                    }));
                    continue;
                }
                if desired_column.nullable && desired_column.default.is_some() {
                    unsupported.push(json!({
                        "reason": "adding an optional column with a default needs a separately reviewed online DDL strategy",
                        "table": desired_table.name,
                        "column": desired_column.name,
                    }));
                    continue;
                }
                let table = migration_identifier(&desired_table.name, backend);
                let column = migration_identifier(&desired_column.name, backend);
                let expand_sql = format!(
                    "ALTER TABLE {table} ADD COLUMN IF NOT EXISTS {column} {} NULL;",
                    desired_column.sql_type
                );
                if desired_column.nullable {
                    expand.push(json!({
                        "kind": "add_nullable_column",
                        "table": desired_table.name,
                        "column": desired_column.name,
                        "sql": expand_sql,
                        "compatibility": "old and new application versions may coexist",
                    }));
                    continue;
                }
                let Some(default) = desired_column.default.as_deref() else {
                    unsupported.push(json!({
                        "reason": "a required added column needs a literal default for a bounded automatic backfill",
                        "table": desired_table.name,
                        "column": desired_column.name,
                    }));
                    continue;
                };
                if !is_safe_backfill_literal(default) {
                    unsupported.push(json!({
                        "reason": "the default is not a supported deterministic SQL literal",
                        "table": desired_table.name,
                        "column": desired_column.name,
                    }));
                    continue;
                }
                expand.push(json!({
                    "kind": "add_nullable_column",
                    "table": desired_table.name,
                    "column": desired_column.name,
                    "sql": expand_sql,
                    "compatibility": "old and new application versions may coexist while the column remains nullable",
                }));
                let primary_keys = current_table
                    .columns
                    .iter()
                    .filter(|column| column.primary_key)
                    .collect::<Vec<_>>();
                if primary_keys.len() != 1 || !is_safe_migration_identifier(&primary_keys[0].name) {
                    unsupported.push(json!({
                        "reason": "bounded resumable backfill requires exactly one supported primary-key column",
                        "table": desired_table.name,
                        "column": desired_column.name,
                    }));
                    continue;
                }
                let key = migration_identifier(&primary_keys[0].name, backend);
                let progress_key = format!("{}.{}", desired_table.name, primary_keys[0].name);
                let batch_sql = match backend {
                    Backend::MariaDb => format!(
                        "UPDATE {table} SET {column} = {default} WHERE {column} IS NULL ORDER BY {key} LIMIT {ZERO_DOWNTIME_BATCH_SIZE};"
                    ),
                    Backend::Postgres => format!(
                        "WITH batch AS (SELECT {key} FROM {table} WHERE {column} IS NULL ORDER BY {key} LIMIT {ZERO_DOWNTIME_BATCH_SIZE} FOR UPDATE SKIP LOCKED) UPDATE {table} AS target SET {column} = {default} FROM batch WHERE target.{key} = batch.{key};"
                    ),
                    Backend::Sqlite => unreachable!("SQLite was rejected above"),
                };
                backfill.push(json!({
                    "kind": "fill_nulls_in_bounded_batches",
                    "table": desired_table.name,
                    "column": desired_column.name,
                    "progress_key": progress_key,
                    "batch_size": ZERO_DOWNTIME_BATCH_SIZE,
                    "idempotent": true,
                    "repeat_until_rows_affected_is_zero": true,
                    "sql": batch_sql,
                    "value_source": "declared literal default",
                    "risk_estimate": "unknown; row counts and lock duration were not measured",
                }));
                let contract_sql = match backend {
                    Backend::MariaDb => format!(
                        "ALTER TABLE {table} MODIFY COLUMN {column} {} NOT NULL DEFAULT {default};",
                        desired_column.sql_type
                    ),
                    Backend::Postgres => format!(
                        "ALTER TABLE {table} ALTER COLUMN {column} SET DEFAULT {default}; ALTER TABLE {table} ALTER COLUMN {column} SET NOT NULL;"
                    ),
                    Backend::Sqlite => unreachable!("SQLite was rejected above"),
                };
                contract.push(json!({
                    "kind": "require_column_and_set_default",
                    "table": desired_table.name,
                    "column": desired_column.name,
                    "precondition": "a live database check confirms no NULL values remain",
                    "sql": contract_sql,
                    "compatibility": "operator must confirm deployed writers do not explicitly insert NULL",
                    "rollback_boundary": "restoring the prior schema can discard values written after contraction; require a verified backup",
                }));
            }
        }
    }

    for (index, change) in plan.changes.iter().enumerate() {
        if !handled_changes.contains(&index) {
            unsupported.push(json!({
                "reason": "change has no reviewed online migration strategy",
                "description": change.description,
                "risk": match change.risk {
                    Risk::Safe => "safe",
                    Risk::RequiresApproval => "requires_approval",
                    Risk::Destructive => "destructive",
                    Risk::Unsupported => "unsupported",
                },
            }));
        }
    }

    let identity = json!({
        "format": "zelyra.zero-downtime-plan/v1",
        "backend": schema_backend_name(desired),
        "from_schema_sha256": schema_fingerprint(&current),
        "to_schema_sha256": schema_fingerprint(desired),
        "batch_size": ZERO_DOWNTIME_BATCH_SIZE,
        "phases": [
            {"name": "expand", "actions": expand},
            {"name": "backfill", "actions": backfill},
            {"name": "contract", "actions": contract},
        ],
        "unsupported": unsupported,
        "execution": "planning_only",
        "application_compatibility": {
            "status": "requires_operator_review",
            "versions_checked": false,
            "incompatible_application_versions": null,
            "contract_requires_explicit_operator_confirmation": true,
        },
        "assumptions": [
            "DDL lock duration depends on database version, table shape, and server load and was not measured",
            "application-version compatibility must be checked by the operator before contract",
            "backfill values come only from deterministic literal defaults in the source schema",
        ],
    });
    let id = format!(
        "sha256:{:x}",
        Sha256::digest(serde_json::to_vec(&identity).expect("zero-downtime plan is serializable"))
    );
    let mut output = identity;
    output
        .as_object_mut()
        .expect("zero-downtime plan JSON is an object")
        .insert("plan_id".into(), json!(id));
    output
}

fn is_safe_migration_identifier(value: &str) -> bool {
    let mut bytes = value.bytes();
    matches!(bytes.next(), Some(b'A'..=b'Z' | b'a'..=b'z' | b'_'))
        && bytes.all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
        && value.len() <= 63
}

fn migration_identifier(value: &str, backend: Backend) -> String {
    match backend {
        Backend::Postgres => format!("\"{value}\""),
        Backend::MariaDb => format!("`{value}`"),
        Backend::Sqlite => format!("\"{value}\""),
    }
}

fn is_safe_migration_sql_type(value: &str) -> bool {
    !value.is_empty()
        && value.bytes().all(|byte| {
            byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'(' | b')' | b',' | b' ')
        })
        && !value.contains("--")
}

fn is_safe_backfill_literal(value: &str) -> bool {
    let value = value.trim();
    if value.eq_ignore_ascii_case("true") || value.eq_ignore_ascii_case("false") {
        return true;
    }
    let numeric = value.strip_prefix(['+', '-']).unwrap_or(value);
    if !numeric.is_empty()
        && numeric
            .bytes()
            .all(|byte| byte.is_ascii_digit() || byte == b'.')
        && numeric.bytes().filter(|byte| *byte == b'.').count() <= 1
        && numeric.bytes().any(|byte| byte.is_ascii_digit())
    {
        return true;
    }
    if value.len() < 2 || !value.starts_with('\'') || !value.ends_with('\'') {
        return false;
    }
    let interior = &value[1..value.len() - 1];
    let bytes = interior.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'\'' {
            if bytes.get(index + 1) != Some(&b'\'') {
                return false;
            }
            index += 2;
        } else if bytes[index].is_ascii_control() || bytes[index] == b'\\' {
            return false;
        } else {
            index += 1;
        }
    }
    true
}

fn print_zero_downtime_plan(plan: &Value) {
    println!(
        "Zero-downtime plan {} ({})",
        plan["plan_id"].as_str().unwrap_or("unavailable"),
        plan["backend"].as_str().unwrap_or("unknown backend")
    );
    for phase in plan["phases"].as_array().into_iter().flatten() {
        println!("\n[{}]", phase["name"].as_str().unwrap_or("unknown"));
        let actions = phase["actions"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        if actions.is_empty() {
            println!("  No actions.");
        }
        for action in actions {
            println!(
                "  {} {}{}",
                action["kind"].as_str().unwrap_or("action"),
                action["table"].as_str().unwrap_or(""),
                action["column"]
                    .as_str()
                    .map(|column| format!(".{column}"))
                    .unwrap_or_default()
            );
            if let Some(sql) = action["sql"].as_str() {
                println!("    {sql}");
            }
            if let Some(compatibility) = action["compatibility"].as_str() {
                println!("    Compatibility: {compatibility}");
            }
        }
    }
    let unsupported = plan["unsupported"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    if !unsupported.is_empty() {
        println!("\n[UNSUPPORTED]");
        for item in unsupported {
            println!(
                "  {}: {}",
                item["description"]
                    .as_str()
                    .or_else(|| item["table"].as_str())
                    .unwrap_or("schema change"),
                item["reason"].as_str().unwrap_or("unsupported change")
            );
        }
    }
    println!("\nExecution: planning only; no database changes were made.");
    println!("Risk estimate: unknown; database lock duration and row counts were not measured.");
}

const ZERO_DOWNTIME_HISTORY_TABLE: &str = "_zelyra_zero_downtime_migrations";
const ZERO_DOWNTIME_MAX_BATCHES_PER_RUN: usize = 100;

#[derive(Debug)]
struct ZeroDowntimeMigrationRecord {
    plan: Value,
    completed_phases: usize,
    completed_actions: usize,
    completed_batches: u64,
    last_batch_rows: u64,
    status: String,
}

fn zero_downtime_history_exists(
    backend: Backend,
    database_url: &str,
) -> Result<bool, DatabaseError> {
    let query = match backend {
        Backend::MariaDb => format!(
            "SELECT COUNT(*) FROM information_schema.TABLES WHERE TABLE_SCHEMA=DATABASE() AND TABLE_NAME='{}'",
            ZERO_DOWNTIME_HISTORY_TABLE
        ),
        Backend::Postgres => format!(
            "SELECT COUNT(*) FROM information_schema.tables WHERE table_schema='public' AND table_name='{}'",
            ZERO_DOWNTIME_HISTORY_TABLE
        ),
        Backend::Sqlite => {
            return Err(DatabaseError {
                message: "zero-downtime migration execution supports only MariaDB and PostgreSQL"
                    .into(),
            });
        }
    };
    let output = match backend {
        Backend::MariaDb => query_mariadb(database_url, &query)?,
        Backend::Postgres => zelyra_database::query_postgres(database_url, &query)?,
        Backend::Sqlite => unreachable!("SQLite migration history is unsupported"),
    };
    match output.trim() {
        "0" => Ok(false),
        "1" => Ok(true),
        _ => Err(DatabaseError {
            message: "database returned an invalid zero-downtime migration table status".into(),
        }),
    }
}

fn zero_downtime_lock_sql() -> &'static str {
    "SELECT pg_advisory_xact_lock(hashtext('zelyra-schema-migration'), hashtext(current_database()));"
}

fn ensure_zero_downtime_history(backend: Backend, database_url: &str) -> Result<(), DatabaseError> {
    let create = match backend {
        Backend::MariaDb => format!(
            "CREATE TABLE IF NOT EXISTS `{ZERO_DOWNTIME_HISTORY_TABLE}` (\
                plan_id VARCHAR(71) NOT NULL PRIMARY KEY, \
                plan_json LONGTEXT NOT NULL, \
                desired_schema_sha256 CHAR(64) NOT NULL, \
                phase_index INT UNSIGNED NOT NULL DEFAULT 0, \
                completed_actions INT UNSIGNED NOT NULL DEFAULT 0, \
                completed_batches BIGINT UNSIGNED NOT NULL DEFAULT 0, \
                last_batch_rows BIGINT UNSIGNED NOT NULL DEFAULT 0, \
                status VARCHAR(24) NOT NULL, \
                attempt_count INT UNSIGNED NOT NULL DEFAULT 1, \
                started_at DATETIME(6) NOT NULL, \
                updated_at DATETIME(6) NOT NULL, \
                finished_at DATETIME(6) NULL\
            ) ENGINE=InnoDB"
        ),
        Backend::Postgres => format!(
            "CREATE TABLE IF NOT EXISTS {ZERO_DOWNTIME_HISTORY_TABLE} (\
                plan_id TEXT PRIMARY KEY, \
                plan_json TEXT NOT NULL, \
                desired_schema_sha256 CHAR(64) NOT NULL, \
                phase_index INTEGER NOT NULL DEFAULT 0, \
                completed_actions INTEGER NOT NULL DEFAULT 0, \
                completed_batches BIGINT NOT NULL DEFAULT 0, \
                last_batch_rows BIGINT NOT NULL DEFAULT 0, \
                status TEXT NOT NULL, \
                attempt_count INTEGER NOT NULL DEFAULT 1, \
                started_at TIMESTAMPTZ NOT NULL, \
                updated_at TIMESTAMPTZ NOT NULL, \
                finished_at TIMESTAMPTZ\
            )"
        ),
        Backend::Sqlite => {
            return Err(DatabaseError {
                message: "zero-downtime migration execution supports only MariaDB and PostgreSQL"
                    .into(),
            });
        }
    };
    match backend {
        Backend::MariaDb => apply_mariadb(database_url, &create),
        Backend::Postgres => zero_downtime_apply_sql(backend, database_url, &create),
        Backend::Sqlite => unreachable!("SQLite history creation was rejected above"),
    }
}

fn zero_downtime_apply_sql(
    backend: Backend,
    database_url: &str,
    sql: &str,
) -> Result<(), DatabaseError> {
    match backend {
        Backend::MariaDb => apply_mariadb(database_url, sql),
        Backend::Postgres => {
            let statement = format!("BEGIN; {}\n{sql}; COMMIT;", zero_downtime_lock_sql());
            zelyra_database::query_postgres(database_url, &statement).map(|_| ())
        }
        Backend::Sqlite => Err(DatabaseError {
            message: "zero-downtime migration execution supports only MariaDB and PostgreSQL"
                .into(),
        }),
    }
}

fn zero_downtime_query(
    backend: Backend,
    database_url: &str,
    sql: &str,
) -> Result<String, DatabaseError> {
    match backend {
        Backend::MariaDb => query_mariadb(database_url, sql),
        Backend::Postgres => zelyra_database::query_postgres(database_url, sql),
        Backend::Sqlite => Err(DatabaseError {
            message: "zero-downtime migration execution supports only MariaDB and PostgreSQL"
                .into(),
        }),
    }
}

fn read_zero_downtime_record(
    backend: Backend,
    database_url: &str,
    plan_id: &str,
) -> Result<Option<ZeroDowntimeMigrationRecord>, DatabaseError> {
    let output = zero_downtime_query(
        backend,
        database_url,
        &format!(
            "SELECT plan_json, phase_index, completed_actions, completed_batches, last_batch_rows, status FROM {ZERO_DOWNTIME_HISTORY_TABLE} WHERE plan_id={}",
            native_sql_literal(plan_id)
        ),
    )?;
    let Some(line) = output.lines().find(|line| !line.trim().is_empty()) else {
        return Ok(None);
    };
    let fields = line.splitn(6, '\t').collect::<Vec<_>>();
    if fields.len() != 6 {
        return Err(DatabaseError {
            message: format!(
                "database returned an invalid zero-downtime migration record with {} fields",
                fields.len()
            ),
        });
    }
    let plan = zelyra_ast::json::parse(fields[0]).map_err(|_| DatabaseError {
        message: "stored zero-downtime plan is not valid JSON".into(),
    })?;
    let parse_usize = |value: &str, label: &str| {
        value.parse::<usize>().map_err(|_| DatabaseError {
            message: format!("database returned an invalid zero-downtime {label}"),
        })
    };
    let parse_u64 = |value: &str, label: &str| {
        value.parse::<u64>().map_err(|_| DatabaseError {
            message: format!("database returned an invalid zero-downtime {label}"),
        })
    };
    Ok(Some(ZeroDowntimeMigrationRecord {
        plan,
        completed_phases: parse_usize(fields[1], "phase index")?,
        completed_actions: parse_usize(fields[2], "action count")?,
        completed_batches: parse_u64(fields[3], "batch count")?,
        last_batch_rows: parse_u64(fields[4], "last batch count")?,
        status: fields[5].to_owned(),
    }))
}

fn insert_zero_downtime_record(
    backend: Backend,
    database_url: &str,
    plan: &Value,
    plan_id: &str,
    desired_fingerprint: &str,
) -> Result<(), DatabaseError> {
    let serialized = serde_json::to_string(plan).map_err(|_| DatabaseError {
        message: "zero-downtime plan could not be serialized".into(),
    })?;
    let insert = match backend {
        Backend::MariaDb => format!(
            "INSERT IGNORE INTO `{ZERO_DOWNTIME_HISTORY_TABLE}` (plan_id, plan_json, desired_schema_sha256, status, started_at, updated_at) VALUES ({}, {}, {}, 'planned', UTC_TIMESTAMP(6), UTC_TIMESTAMP(6))",
            native_sql_literal(plan_id),
            mariadb_sql_literal(&serialized),
            mariadb_sql_literal(desired_fingerprint),
        ),
        Backend::Postgres => format!(
            "INSERT INTO {ZERO_DOWNTIME_HISTORY_TABLE} (plan_id, plan_json, desired_schema_sha256, status, started_at, updated_at) VALUES ({}, {}, {}, 'planned', CURRENT_TIMESTAMP, CURRENT_TIMESTAMP) ON CONFLICT(plan_id) DO NOTHING",
            native_sql_literal(plan_id),
            native_sql_literal(&serialized),
            native_sql_literal(desired_fingerprint),
        ),
        Backend::Sqlite => {
            return Err(DatabaseError {
                message: "zero-downtime migration execution supports only MariaDB and PostgreSQL"
                    .into(),
            });
        }
    };
    zero_downtime_apply_sql(backend, database_url, &insert)
}

fn verify_zero_downtime_plan(plan: &Value, expected_plan_id: &str, desired: &Schema) -> bool {
    if plan["format"] != "zelyra.zero-downtime-plan/v1"
        || plan["execution"] != "planning_only"
        || plan["unsupported"]
            .as_array()
            .is_none_or(|items| !items.is_empty())
        || plan["backend"].as_str() != Some(schema_backend_name(desired))
        || plan["to_schema_sha256"].as_str() != Some(schema_fingerprint(desired).as_str())
        || plan["plan_id"].as_str() != Some(expected_plan_id)
    {
        return false;
    }
    let mut identity = plan.clone();
    let Some(stored_plan_id) = identity
        .as_object_mut()
        .and_then(|object| object.remove("plan_id"))
        .and_then(|value| value.as_str().map(str::to_owned))
    else {
        return false;
    };
    stored_plan_id == expected_plan_id
        && expected_plan_id
            == format!(
                "sha256:{:x}",
                Sha256::digest(
                    serde_json::to_vec(&identity).expect("plan identity is serializable")
                )
            )
}

fn zero_downtime_phase_index(phase: &str) -> Option<usize> {
    match phase {
        "expand" => Some(0),
        "backfill" => Some(1),
        "contract" => Some(2),
        _ => None,
    }
}

fn update_zero_downtime_progress(
    backend: Backend,
    database_url: &str,
    plan_id: &str,
    status: &str,
    completed_phases: usize,
    completed_actions: usize,
    finished: bool,
) -> Result<(), DatabaseError> {
    let timestamp = match backend {
        Backend::MariaDb => "UTC_TIMESTAMP(6)",
        Backend::Postgres => "CURRENT_TIMESTAMP",
        Backend::Sqlite => unreachable!("SQLite progress updates are unsupported"),
    };
    let finished_at = if finished { timestamp } else { "NULL" };
    let sql = format!(
        "UPDATE {ZERO_DOWNTIME_HISTORY_TABLE} SET status={}, phase_index={completed_phases}, completed_actions={completed_actions}, last_batch_rows=0, updated_at={timestamp}, finished_at={finished_at} WHERE plan_id={}",
        native_sql_literal(status),
        native_sql_literal(plan_id),
    );
    zero_downtime_apply_sql(backend, database_url, &sql)
}

fn mark_zero_downtime_failed(backend: Backend, database_url: &str, plan_id: &str) {
    let timestamp = match backend {
        Backend::MariaDb => "UTC_TIMESTAMP(6)",
        Backend::Postgres => "CURRENT_TIMESTAMP",
        Backend::Sqlite => return,
    };
    let sql = format!(
        "UPDATE {ZERO_DOWNTIME_HISTORY_TABLE} SET status='failed', updated_at={timestamp} WHERE plan_id={}",
        native_sql_literal(plan_id),
    );
    let _ = zero_downtime_apply_sql(backend, database_url, &sql);
}

fn expected_expanded_schema(desired: &Schema, plan: &Value) -> Option<Schema> {
    let mut expected = desired.clone();
    let actions = plan["phases"][1]["actions"].as_array()?;
    for action in actions {
        let table_name = action["table"].as_str()?;
        let column_name = action["column"].as_str()?;
        let table = expected
            .tables
            .iter_mut()
            .find(|table| table.name == table_name)?;
        let column = table
            .columns
            .iter_mut()
            .find(|column| column.name == column_name)?;
        column.nullable = true;
        column.default = None;
    }
    Some(expected)
}

fn expected_expand_schema_prefixes(desired: &Schema, plan: &Value) -> Option<Vec<Schema>> {
    let actions = plan["phases"][0]["actions"].as_array()?;
    let mut baseline = desired.clone();
    for action in actions {
        let table_name = action["table"].as_str()?;
        match action["kind"].as_str()? {
            "create_table" => {
                baseline.tables.retain(|table| table.name != table_name);
            }
            "add_nullable_column" => {
                let column_name = action["column"].as_str()?;
                let table = baseline
                    .tables
                    .iter_mut()
                    .find(|table| table.name == table_name)?;
                table.columns.retain(|column| column.name != column_name);
            }
            _ => return None,
        }
    }
    if plan["from_schema_sha256"].as_str() != Some(schema_fingerprint(&baseline).as_str()) {
        return None;
    }

    let mut prefixes = vec![baseline.clone()];
    for action in actions {
        let table_name = action["table"].as_str()?;
        match action["kind"].as_str()? {
            "create_table" => {
                if baseline.tables.iter().any(|table| table.name == table_name) {
                    return None;
                }
                let table = desired
                    .tables
                    .iter()
                    .find(|table| table.name == table_name)?
                    .clone();
                baseline.tables.push(table);
            }
            "add_nullable_column" => {
                let column_name = action["column"].as_str()?;
                let table = baseline
                    .tables
                    .iter_mut()
                    .find(|table| table.name == table_name)?;
                if table
                    .columns
                    .iter()
                    .any(|column| column.name == column_name)
                {
                    return None;
                }
                let mut column = desired
                    .tables
                    .iter()
                    .find(|table| table.name == table_name)?
                    .columns
                    .iter()
                    .find(|column| column.name == column_name)?
                    .clone();
                column.nullable = true;
                column.default = None;
                table.columns.push(column);
            }
            _ => return None,
        }
        prefixes.push(baseline.clone());
    }
    Some(prefixes)
}

fn expected_contract_schema_prefixes(desired: &Schema, plan: &Value) -> Option<Vec<Schema>> {
    let mut expected = expected_expanded_schema(desired, plan)?;
    let mut prefixes = vec![expected.clone()];
    for action in plan["phases"][2]["actions"].as_array()? {
        validate_zero_downtime_action(action, "require_column_and_set_default").ok()?;
        let table_name = action["table"].as_str()?;
        let column_name = action["column"].as_str()?;
        let desired_column = desired
            .tables
            .iter()
            .find(|table| table.name == table_name)?
            .columns
            .iter()
            .find(|column| column.name == column_name)?;
        let column = expected
            .tables
            .iter_mut()
            .find(|table| table.name == table_name)?
            .columns
            .iter_mut()
            .find(|column| column.name == column_name)?;
        column.nullable = desired_column.nullable;
        column.default = desired_column.default.clone();
        prefixes.push(expected.clone());
    }
    Some(prefixes)
}

fn matches_reviewed_schema_state(expected: &Schema, actual: &Schema) -> bool {
    let comparison = diff(expected, actual);
    comparison.changes.is_empty() && !comparison.has_unsupported()
}

fn validate_zero_downtime_action(action: &Value, expected_kind: &str) -> Result<(), DatabaseError> {
    if action["kind"] != expected_kind
        || action["table"]
            .as_str()
            .is_none_or(|table| !is_safe_migration_identifier(table))
    {
        return Err(DatabaseError {
            message: "zero-downtime plan contains an invalid phase action".into(),
        });
    }
    if action["column"]
        .as_str()
        .is_some_and(|column| !is_safe_migration_identifier(column))
    {
        return Err(DatabaseError {
            message: "zero-downtime plan contains an invalid column identifier".into(),
        });
    }
    Ok(())
}

fn run_zero_downtime_backfill_batch(
    backend: Backend,
    database_url: &str,
    plan_id: &str,
    action: &Value,
    desired: &Schema,
) -> Result<u64, DatabaseError> {
    validate_zero_downtime_action(action, "fill_nulls_in_bounded_batches")?;
    let table_name = action["table"].as_str().expect("validated table name");
    let column_name = action["column"].as_str().expect("validated column name");
    let (key_table, key_name) = action["progress_key"]
        .as_str()
        .and_then(|value| value.split_once('.'))
        .ok_or_else(|| DatabaseError {
            message: "zero-downtime plan has an invalid backfill progress key".into(),
        })?;
    if key_table != table_name || !is_safe_migration_identifier(key_name) {
        return Err(DatabaseError {
            message: "zero-downtime plan has an invalid backfill progress key".into(),
        });
    }
    let default = desired
        .tables
        .iter()
        .find(|table| table.name == table_name)
        .and_then(|table| {
            table
                .columns
                .iter()
                .find(|column| column.name == column_name)
        })
        .and_then(|column| column.default.as_deref())
        .filter(|value| is_safe_backfill_literal(value))
        .ok_or_else(|| DatabaseError {
            message: "current source does not contain the reviewed literal backfill value".into(),
        })?;
    let table = migration_identifier(table_name, backend);
    let column = migration_identifier(column_name, backend);
    let key = migration_identifier(key_name, backend);
    let affected = match backend {
        Backend::MariaDb => {
            let plan_id = mariadb_sql_literal(plan_id);
            let sql = format!(
                "START TRANSACTION; UPDATE {table} SET {column} = {default} WHERE {column} IS NULL ORDER BY {key} LIMIT {ZERO_DOWNTIME_BATCH_SIZE}; SET @zelyra_migration_rows = ROW_COUNT(); UPDATE `{ZERO_DOWNTIME_HISTORY_TABLE}` SET last_batch_rows=@zelyra_migration_rows, completed_batches=completed_batches + IF(@zelyra_migration_rows > 0, 1, 0), updated_at=UTC_TIMESTAMP(6) WHERE plan_id={plan_id}; SELECT last_batch_rows FROM `{ZERO_DOWNTIME_HISTORY_TABLE}` WHERE plan_id={plan_id}; COMMIT;"
            );
            query_mariadb(database_url, &sql)?
        }
        Backend::Postgres => {
            let plan_id = native_sql_literal(plan_id);
            let sql = format!(
                "BEGIN; WITH lock AS MATERIALIZED (SELECT pg_advisory_xact_lock(hashtext('zelyra-schema-migration'), hashtext(current_database()))), batch AS MATERIALIZED (SELECT target.{key} FROM {table} AS target CROSS JOIN lock WHERE target.{column} IS NULL ORDER BY target.{key} LIMIT {ZERO_DOWNTIME_BATCH_SIZE} FOR UPDATE OF target SKIP LOCKED), updated AS (UPDATE {table} AS target SET {column} = {default} FROM batch WHERE target.{key} = batch.{key} RETURNING 1), batch_count AS MATERIALIZED (SELECT COUNT(*) AS rows FROM updated), progress AS (UPDATE {ZERO_DOWNTIME_HISTORY_TABLE} AS history SET last_batch_rows=batch_count.rows, completed_batches=history.completed_batches + CASE WHEN batch_count.rows > 0 THEN 1 ELSE 0 END, updated_at=CURRENT_TIMESTAMP FROM batch_count, lock WHERE history.plan_id={plan_id} RETURNING history.last_batch_rows) SELECT last_batch_rows FROM progress; COMMIT;"
            );
            zelyra_database::query_postgres(database_url, &sql)?
        }
        Backend::Sqlite => {
            return Err(DatabaseError {
                message: "zero-downtime migration execution supports only MariaDB and PostgreSQL"
                    .into(),
            });
        }
    };
    affected
        .lines()
        .rev()
        .find_map(|line| line.trim().parse::<u64>().ok())
        .ok_or_else(|| DatabaseError {
            message: "database returned no zero-downtime backfill row count".into(),
        })
}

fn execute_zero_downtime_phase(
    backend: Backend,
    database_url: &str,
    desired: &Schema,
    plan: &Value,
    plan_id: &str,
    phase_index: usize,
) -> Result<(), DatabaseError> {
    let phase = &plan["phases"][phase_index];
    let actions = phase["actions"].as_array().ok_or_else(|| DatabaseError {
        message: "zero-downtime plan has an invalid phase list".into(),
    })?;
    let record = read_zero_downtime_record(backend, database_url, plan_id)?.ok_or_else(|| {
        DatabaseError {
            message: "zero-downtime migration record disappeared during execution".into(),
        }
    })?;
    if record.completed_actions > actions.len() {
        return Err(DatabaseError {
            message: "stored zero-downtime action progress exceeds the reviewed phase".into(),
        });
    }
    let mut completed_actions = record.completed_actions;
    update_zero_downtime_progress(
        backend,
        database_url,
        plan_id,
        "running",
        phase_index,
        completed_actions,
        false,
    )?;

    match phase["name"].as_str() {
        Some("expand") | Some("contract") => {
            for (index, action) in actions.iter().enumerate().skip(completed_actions) {
                let kind = if phase_index == 0 {
                    match action["kind"].as_str() {
                        Some("create_table") => "create_table",
                        Some("add_nullable_column") => "add_nullable_column",
                        _ => {
                            return Err(DatabaseError {
                                message:
                                    "zero-downtime expand phase contains an unsupported action"
                                        .into(),
                            });
                        }
                    }
                } else {
                    "require_column_and_set_default"
                };
                validate_zero_downtime_action(action, kind)?;
                if phase_index == 2 {
                    let table = action["table"].as_str().expect("validated table name");
                    let column = action["column"].as_str().expect("validated column name");
                    let null_count = count_null_values(database_url, backend, table, column)
                        .map_err(|_| DatabaseError {
                            message: format!(
                                "could not verify `{table}.{column}` has no NULL values; contract was not applied"
                            ),
                        })?;
                    if null_count != 0 {
                        return Err(DatabaseError {
                            message: format!(
                                "`{table}.{column}` still contains {null_count} NULL value(s); contract was not applied"
                            ),
                        });
                    }
                }
                let sql = action["sql"].as_str().ok_or_else(|| DatabaseError {
                    message: "zero-downtime plan action has no SQL".into(),
                })?;
                zero_downtime_apply_sql(backend, database_url, sql)?;
                completed_actions = index + 1;
                update_zero_downtime_progress(
                    backend,
                    database_url,
                    plan_id,
                    "running",
                    phase_index,
                    completed_actions,
                    false,
                )?;
            }
        }
        Some("backfill") => {
            for (index, action) in actions.iter().enumerate().skip(completed_actions) {
                let mut batches_this_run = 0;
                loop {
                    let rows = run_zero_downtime_backfill_batch(
                        backend,
                        database_url,
                        plan_id,
                        action,
                        desired,
                    )?;
                    batches_this_run += usize::from(rows > 0);
                    if rows < ZERO_DOWNTIME_BATCH_SIZE as u64 {
                        completed_actions = index + 1;
                        update_zero_downtime_progress(
                            backend,
                            database_url,
                            plan_id,
                            "running",
                            phase_index,
                            completed_actions,
                            false,
                        )?;
                        break;
                    }
                    if batches_this_run >= ZERO_DOWNTIME_MAX_BATCHES_PER_RUN {
                        update_zero_downtime_progress(
                            backend,
                            database_url,
                            plan_id,
                            "backfill_paused",
                            phase_index,
                            completed_actions,
                            false,
                        )?;
                        println!(
                            "Backfill paused after {batches_this_run} bounded batches; rerun `zelyra db apply` with the same plan id and `--phase backfill` to resume."
                        );
                        return Ok(());
                    }
                }
            }
        }
        _ => {
            return Err(DatabaseError {
                message: "zero-downtime plan has an unknown phase".into(),
            });
        }
    }

    let completed_phases = phase_index + 1;
    let status = if completed_phases == 3 {
        let current = inspect_for_backend(backend, database_url)?;
        let final_diff = diff(desired, &current);
        if !final_diff.changes.is_empty() || final_diff.has_unsupported() {
            return Err(DatabaseError {
                message:
                    "final schema does not match the declared target; migration remains incomplete"
                        .into(),
            });
        }
        "applied"
    } else {
        match phase_index {
            0 => "expand_complete",
            1 => "backfill_complete",
            _ => unreachable!("phase index is validated"),
        }
    };
    update_zero_downtime_progress(
        backend,
        database_url,
        plan_id,
        status,
        completed_phases,
        0,
        completed_phases == 3,
    )?;
    println!(
        "Zero-downtime phase `{}` completed ({}/3).",
        phase["name"].as_str().unwrap_or("unknown"),
        completed_phases
    );
    Ok(())
}

fn apply_zero_downtime_phase_locked(
    backend: Backend,
    database_url: &str,
    desired: &Schema,
    expected_plan_id: &str,
    phase_name: &str,
    confirm_contract: bool,
) -> Result<(), DatabaseError> {
    if !matches!(schema_backend_name(desired), "mariadb" | "postgres") {
        return Err(DatabaseError {
            message: "zero-downtime migration execution supports only MariaDB and PostgreSQL"
                .into(),
        });
    }
    let requested_phase = zero_downtime_phase_index(phase_name).ok_or_else(|| DatabaseError {
        message: "phase must be expand, backfill, or contract".into(),
    })?;
    if confirm_contract && phase_name != "contract" {
        return Err(DatabaseError {
            message: "--confirm-contract is valid only with --phase contract".into(),
        });
    }
    if phase_name == "contract" && !confirm_contract {
        return Err(DatabaseError {
            message: "contract changes require the explicit --confirm-contract option".into(),
        });
    }
    let history_exists = zero_downtime_history_exists(backend, database_url)?;
    let existing = if history_exists {
        read_zero_downtime_record(backend, database_url, expected_plan_id)?
    } else {
        None
    };
    let (plan, record) = if let Some(record) = existing {
        if !verify_zero_downtime_plan(&record.plan, expected_plan_id, desired) {
            return Err(DatabaseError {
                message: "stored migration plan hash or target schema does not match the reviewed plan id".into(),
            });
        }
        (record.plan.clone(), Some(record))
    } else {
        if requested_phase != 0 {
            return Err(DatabaseError {
                message: "expand must be applied before backfill or contract".into(),
            });
        }
        let current = inspect_for_backend(backend, database_url)?;
        let schema_diff = diff(desired, &current);
        let plan = zero_downtime_plan_json(desired, &current, &schema_diff);
        if plan["unsupported"]
            .as_array()
            .is_some_and(|items| !items.is_empty())
        {
            return Err(DatabaseError {
                message:
                    "zero-downtime plan contains unsupported schema changes; no SQL was applied"
                        .into(),
            });
        }
        if !verify_zero_downtime_plan(&plan, expected_plan_id, desired) {
            return Err(DatabaseError {
                message: "reviewed zero-downtime plan id does not match the current schema; no change was applied"
                    .into(),
            });
        }
        let desired_fingerprint = plan["to_schema_sha256"]
            .as_str()
            .expect("validated plan has target fingerprint");
        ensure_zero_downtime_history(backend, database_url)?;
        insert_zero_downtime_record(
            backend,
            database_url,
            &plan,
            expected_plan_id,
            desired_fingerprint,
        )?;
        let record = read_zero_downtime_record(backend, database_url, expected_plan_id)?;
        (plan, record)
    };
    if record.is_none() {
        return Err(DatabaseError {
            message: "could not persist the zero-downtime migration plan".into(),
        });
    }
    let record = record.expect("record was verified or just inserted");
    if record.completed_phases > 3
        || !matches!(
            record.status.as_str(),
            "planned"
                | "running"
                | "backfill_paused"
                | "expand_complete"
                | "backfill_complete"
                | "failed"
                | "applied"
        )
    {
        return Err(DatabaseError {
            message: "stored zero-downtime migration progress has an unknown state".into(),
        });
    }
    println!(
        "Migration state: {}; completed batches: {}; last batch rows: {}.",
        record.status, record.completed_batches, record.last_batch_rows
    );
    if !record.plan["unsupported"]
        .as_array()
        .is_some_and(Vec::is_empty)
    {
        return Err(DatabaseError {
            message: "zero-downtime plan contains unsupported schema changes; no SQL was applied"
                .into(),
        });
    }
    if record.completed_phases > requested_phase {
        println!("Zero-downtime phase `{phase_name}` is already complete.");
        return Ok(());
    }
    if record.completed_phases < requested_phase {
        return Err(DatabaseError {
            message: format!(
                "phase `{phase_name}` cannot run yet; complete the previous phase first"
            ),
        });
    }
    if requested_phase == 0 {
        let mut current = inspect_for_backend(backend, database_url)?;
        if current.database.is_none() {
            current.database = desired.database.clone();
        }
        let prefixes =
            expected_expand_schema_prefixes(desired, &plan).ok_or_else(|| DatabaseError {
                message: "stored plan cannot reconstruct its reviewed expand states".into(),
            })?;
        let expand_actions = plan["phases"][0]["actions"]
            .as_array()
            .expect("verified zero-downtime plan has expand actions");
        if record.completed_actions > expand_actions.len()
            || !prefixes
                .iter()
                .take(record.completed_actions.saturating_add(2))
                .any(|prefix| matches_reviewed_schema_state(prefix, &current))
        {
            return Err(DatabaseError {
                message: "current schema is not a reviewed expand-phase state; no new expand action was applied"
                    .into(),
            });
        }
        if plan["from_schema_sha256"].as_str() != Some(schema_fingerprint(&prefixes[0]).as_str()) {
            return Err(DatabaseError {
                message: "stored plan does not match its reconstructed pre-migration schema".into(),
            });
        }
    } else {
        let current = inspect_for_backend(backend, database_url)?;
        let reviewed_states = if requested_phase == 2 {
            let states =
                expected_contract_schema_prefixes(desired, &plan).ok_or_else(|| DatabaseError {
                    message: "stored plan has an invalid contract target".into(),
                })?;
            let contract_actions = plan["phases"][2]["actions"]
                .as_array()
                .expect("verified zero-downtime plan has contract actions");
            if record.completed_actions > contract_actions.len() {
                return Err(DatabaseError {
                    message: "stored zero-downtime action progress exceeds the contract phase"
                        .into(),
                });
            }
            states
                .into_iter()
                .take(record.completed_actions.saturating_add(2))
                .collect::<Vec<_>>()
        } else {
            vec![
                expected_expanded_schema(desired, &plan).ok_or_else(|| DatabaseError {
                    message: "stored plan has an invalid backfill target".into(),
                })?,
            ]
        };
        if !reviewed_states
            .iter()
            .any(|state| matches_reviewed_schema_state(state, &current))
        {
            return Err(DatabaseError {
                message: "live schema is not at a reviewed phase state; no phase was applied"
                    .into(),
            });
        }
    }
    let execution = execute_zero_downtime_phase(
        backend,
        database_url,
        desired,
        &plan,
        expected_plan_id,
        requested_phase,
    );
    if execution.is_err() {
        mark_zero_downtime_failed(backend, database_url, expected_plan_id);
    }
    execution
}

fn apply_zero_downtime_phase(
    backend: Backend,
    database_url: &str,
    desired: &Schema,
    expected_plan_id: &str,
    phase_name: &str,
    confirm_contract: bool,
) -> Result<(), DatabaseError> {
    if backend == Backend::MariaDb {
        with_mariadb_schema_lock(database_url, || {
            apply_zero_downtime_phase_locked(
                backend,
                database_url,
                desired,
                expected_plan_id,
                phase_name,
                confirm_contract,
            )
        })
    } else {
        apply_zero_downtime_phase_locked(
            backend,
            database_url,
            desired,
            expected_plan_id,
            phase_name,
            confirm_contract,
        )
    }
}

fn schema_plan_identifier(
    backend: &str,
    current_fingerprint: &str,
    desired_fingerprint: &str,
    changes: &[Value],
    preflights: &[Value],
) -> String {
    let identity = json!({
        "format": "zelyra.schema-plan/v1",
        "backend": backend,
        "current_schema_sha256": current_fingerprint,
        "desired_schema_sha256": desired_fingerprint,
        "changes": changes,
        "preflights": preflights,
    });
    let bytes = serde_json::to_vec(&identity).expect("schema plan identity is serializable");
    format!("sha256:{:x}", Sha256::digest(bytes))
}

const MARIADB_SCHEMA_HISTORY_TABLE: &str = "_zelyra_schema_history";

fn native_sql_literal(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

fn mariadb_sql_literal(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

fn ensure_mariadb_schema_history(database_url: &str) -> Result<(), DatabaseError> {
    apply_mariadb(
        database_url,
        &format!(
            "CREATE TABLE IF NOT EXISTS `{MARIADB_SCHEMA_HISTORY_TABLE}` (\
                plan_id VARCHAR(71) NOT NULL PRIMARY KEY, \
                before_schema_sha256 CHAR(64) NOT NULL, \
                desired_schema_sha256 CHAR(64) NOT NULL, \
                status VARCHAR(16) NOT NULL, \
                attempt_count INT UNSIGNED NOT NULL DEFAULT 1, \
                change_count INT UNSIGNED NOT NULL, \
                completed_changes INT UNSIGNED NOT NULL DEFAULT 0, \
                current_change_index INT UNSIGNED NULL, \
                current_change_description TEXT NULL, \
                started_at DATETIME(6) NOT NULL, \
                updated_at DATETIME(6) NOT NULL, \
                finished_at DATETIME(6) NULL\
            ) ENGINE=InnoDB"
        ),
    )
}

fn start_mariadb_migration(
    database_url: &str,
    plan_id: &str,
    before_fingerprint: &str,
    desired_fingerprint: &str,
    change_count: usize,
) -> Result<(), DatabaseError> {
    ensure_mariadb_schema_history(database_url)?;
    apply_mariadb(
        database_url,
        &format!(
            "INSERT INTO `{MARIADB_SCHEMA_HISTORY_TABLE}` \
                (plan_id, before_schema_sha256, desired_schema_sha256, status, attempt_count, change_count, completed_changes, current_change_index, current_change_description, started_at, updated_at, finished_at) \
             VALUES ({}, {}, {}, 'running', 1, {change_count}, 0, NULL, NULL, UTC_TIMESTAMP(6), UTC_TIMESTAMP(6), NULL) \
             ON DUPLICATE KEY UPDATE before_schema_sha256=VALUES(before_schema_sha256), desired_schema_sha256=VALUES(desired_schema_sha256), status='running', attempt_count=attempt_count+1, change_count=VALUES(change_count), completed_changes=0, current_change_index=NULL, current_change_description=NULL, started_at=UTC_TIMESTAMP(6), updated_at=UTC_TIMESTAMP(6), finished_at=NULL",
            mariadb_sql_literal(plan_id),
            mariadb_sql_literal(before_fingerprint),
            mariadb_sql_literal(desired_fingerprint),
        ),
    )
}

fn update_mariadb_migration(
    database_url: &str,
    plan_id: &str,
    status: &str,
    completed_changes: usize,
    current_change: Option<(usize, &str)>,
    finished: bool,
) -> Result<(), DatabaseError> {
    let (current_index, description) = current_change.map_or(
        ("NULL".to_owned(), "NULL".to_owned()),
        |(index, description)| (index.to_string(), mariadb_sql_literal(description)),
    );
    let finished_at = if finished { "UTC_TIMESTAMP(6)" } else { "NULL" };
    apply_mariadb(
        database_url,
        &format!(
            "UPDATE `{MARIADB_SCHEMA_HISTORY_TABLE}` SET status={}, completed_changes={completed_changes}, current_change_index={current_index}, current_change_description={description}, updated_at=UTC_TIMESTAMP(6), finished_at={finished_at} WHERE plan_id={}",
            mariadb_sql_literal(status),
            mariadb_sql_literal(plan_id),
        ),
    )
}

fn read_mariadb_migration_history(database_url: &str) -> Result<Value, DatabaseError> {
    let table_exists = query_mariadb(
        database_url,
        &format!(
            "SELECT COUNT(*) FROM information_schema.TABLES WHERE TABLE_SCHEMA=DATABASE() AND TABLE_NAME='{}'",
            MARIADB_SCHEMA_HISTORY_TABLE
        ),
    )?;
    match table_exists.trim() {
        "0" => return Ok(json!([])),
        "1" => {}
        _ => {
            return Err(DatabaseError {
                message: "database server returned an invalid migration history table status"
                    .into(),
            });
        }
    }
    let output = query_mariadb(
        database_url,
        &format!(
            "SELECT COALESCE(JSON_ARRAYAGG(JSON_OBJECT(\
                'plan_id', plan_id, \
                'before_schema_sha256', before_schema_sha256, \
                'desired_schema_sha256', desired_schema_sha256, \
                'status', status, \
                'attempt_count', attempt_count, \
                'change_count', change_count, \
                'completed_changes', completed_changes, \
                'current_change_index', current_change_index, \
                'current_change_description', current_change_description, \
                'started_at', DATE_FORMAT(started_at, '%Y-%m-%dT%H:%i:%s.%fZ'), \
                'updated_at', DATE_FORMAT(updated_at, '%Y-%m-%dT%H:%i:%s.%fZ'), \
                'finished_at', IF(finished_at IS NULL, NULL, DATE_FORMAT(finished_at, '%Y-%m-%dT%H:%i:%s.%fZ'))\
            )), JSON_ARRAY()) FROM `{MARIADB_SCHEMA_HISTORY_TABLE}`"
        ),
    )?;
    let mut history: Value =
        zelyra_ast::json::parse(output.trim()).map_err(|error| DatabaseError {
            message: format!("database server returned invalid migration history JSON: {error}"),
        })?;
    if let Some(entries) = history.as_array_mut() {
        entries.sort_by(|left, right| {
            right["started_at"]
                .as_str()
                .cmp(&left["started_at"].as_str())
                .then_with(|| right["plan_id"].as_str().cmp(&left["plan_id"].as_str()))
        });
    }
    Ok(history)
}

fn read_zero_downtime_history(
    backend: Backend,
    database_url: &str,
) -> Result<Value, DatabaseError> {
    let exists_sql = match backend {
        Backend::MariaDb => format!(
            "SELECT COUNT(*) FROM information_schema.TABLES WHERE TABLE_SCHEMA=DATABASE() AND TABLE_NAME='{}'",
            ZERO_DOWNTIME_HISTORY_TABLE
        ),
        Backend::Postgres => format!(
            "SELECT COUNT(*) FROM information_schema.tables WHERE table_schema='public' AND table_name='{}'",
            ZERO_DOWNTIME_HISTORY_TABLE
        ),
        Backend::Sqlite => {
            return Ok(json!([]));
        }
    };
    let exists = match backend {
        Backend::MariaDb => query_mariadb(database_url, &exists_sql)?,
        Backend::Postgres => zelyra_database::query_postgres(database_url, &exists_sql)?,
        Backend::Sqlite => unreachable!("SQLite history is empty"),
    };
    match exists.trim() {
        "0" => return Ok(json!([])),
        "1" => {}
        _ => {
            return Err(DatabaseError {
                message: "database returned an invalid zero-downtime history table status".into(),
            });
        }
    }
    let query = match backend {
        Backend::MariaDb => format!(
            "SELECT COALESCE(JSON_ARRAYAGG(JSON_OBJECT(\
                'migration_kind', 'zero_downtime', \
                'plan_id', plan_id, \
                'desired_schema_sha256', desired_schema_sha256, \
                'status', status, \
                'phase_index', phase_index, \
                'completed_actions', completed_actions, \
                'completed_batches', completed_batches, \
                'last_batch_rows', last_batch_rows, \
                'attempt_count', attempt_count, \
                'started_at', DATE_FORMAT(started_at, '%Y-%m-%dT%H:%i:%s.%fZ'), \
                'updated_at', DATE_FORMAT(updated_at, '%Y-%m-%dT%H:%i:%s.%fZ'), \
                'finished_at', IF(finished_at IS NULL, NULL, DATE_FORMAT(finished_at, '%Y-%m-%dT%H:%i:%s.%fZ'))\
            )), JSON_ARRAY()) FROM (SELECT * FROM `{ZERO_DOWNTIME_HISTORY_TABLE}` ORDER BY started_at DESC, plan_id DESC) AS migrations"
        ),
        Backend::Postgres => format!(
            "SELECT COALESCE(json_agg(json_build_object(\
                'migration_kind', 'zero_downtime', \
                'plan_id', plan_id, \
                'desired_schema_sha256', desired_schema_sha256, \
                'status', status, \
                'phase_index', phase_index, \
                'completed_actions', completed_actions, \
                'completed_batches', completed_batches, \
                'last_batch_rows', last_batch_rows, \
                'attempt_count', attempt_count, \
                'started_at', to_char(started_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"'), \
                'updated_at', to_char(updated_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"'), \
                'finished_at', CASE WHEN finished_at IS NULL THEN NULL ELSE to_char(finished_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"') END\
            ) ORDER BY started_at DESC, plan_id DESC), '[]'::json)::text FROM {ZERO_DOWNTIME_HISTORY_TABLE}"
        ),
        Backend::Sqlite => unreachable!("SQLite history is empty"),
    };
    let output = match backend {
        Backend::MariaDb => query_mariadb(database_url, &query)?,
        Backend::Postgres => zelyra_database::query_postgres(database_url, &query)?,
        Backend::Sqlite => unreachable!("SQLite history is empty"),
    };
    zelyra_ast::json::parse(output.trim()).map_err(|_| DatabaseError {
        message: "database returned invalid zero-downtime migration history JSON".into(),
    })
}

fn extend_history_with_zero_downtime(
    backend: Backend,
    database_url: &str,
    history: &mut Value,
) -> Result<(), DatabaseError> {
    let mut zero_downtime = read_zero_downtime_history(backend, database_url)?;
    let entries = history.as_array_mut().ok_or_else(|| DatabaseError {
        message: "migration history must be a JSON array".into(),
    })?;
    let zero_entries = zero_downtime.as_array_mut().ok_or_else(|| DatabaseError {
        message: "zero-downtime history must be a JSON array".into(),
    })?;
    entries.append(zero_entries);
    entries.sort_by(|left, right| {
        right["started_at"]
            .as_str()
            .cmp(&left["started_at"].as_str())
            .then_with(|| right["plan_id"].as_str().cmp(&left["plan_id"].as_str()))
    });
    Ok(())
}

fn apply_mariadb_plan(
    database_url: &str,
    desired: &Schema,
    planned: &zelyra_database::SchemaPlan,
    expected_plan_id: &str,
) -> Result<(), DatabaseError> {
    with_mariadb_schema_lock(database_url, || {
        let current = inspect_mariadb(database_url)?;
        let fresh_plan = diff(desired, &current);
        let fresh_json = schema_plan_json(desired, &current, &fresh_plan);
        let fresh_plan_id = fresh_json["plan_id"].as_str().unwrap_or_default();
        if fresh_plan_id != expected_plan_id {
            return Err(DatabaseError {
                message: "E-DB-007: the database schema changed before the migration lock was acquired; no SQL was applied. Run `zelyra db plan --format=json` again and review the new plan id".into(),
            });
        }
        let before_fingerprint = fresh_json["current_schema_sha256"]
            .as_str()
            .expect("schema plan JSON contains current schema fingerprint");
        let desired_fingerprint = fresh_json["desired_schema_sha256"]
            .as_str()
            .expect("schema plan JSON contains desired schema fingerprint");
        start_mariadb_migration(
            database_url,
            expected_plan_id,
            before_fingerprint,
            desired_fingerprint,
            planned.changes.len(),
        )?;

        let strict_mode = !planned.nullability_preflights.is_empty()
            || !planned.required_column_preflights.is_empty();
        for (index, change) in planned.changes.iter().enumerate() {
            let step = index + 1;
            update_mariadb_migration(
                database_url,
                expected_plan_id,
                "running",
                index,
                Some((step, &change.description)),
                false,
            )?;
            let sql = if strict_mode {
                format!(
                    "SET SESSION sql_mode = CONCAT_WS(',', NULLIF(@@SESSION.sql_mode, ''), 'STRICT_ALL_TABLES');\n{}",
                    change.sql
                )
            } else {
                change.sql.clone()
            };
            if let Err(error) = apply_mariadb(database_url, &sql) {
                let _ = update_mariadb_migration(
                    database_url,
                    expected_plan_id,
                    "failed",
                    index,
                    Some((step, &change.description)),
                    true,
                );
                return Err(error);
            }
            update_mariadb_migration(database_url, expected_plan_id, "running", step, None, false)?;
        }
        update_mariadb_migration(
            database_url,
            expected_plan_id,
            "applied",
            planned.changes.len(),
            None,
            true,
        )
    })
}

fn print_mariadb_migration_history(
    database_url: &str,
    json_format: bool,
) -> Result<(), DatabaseError> {
    let mut history = read_mariadb_migration_history(database_url)?;
    extend_history_with_zero_downtime(Backend::MariaDb, database_url, &mut history)?;
    let lock_held = mariadb_schema_migration_lock_is_held(database_url)?;
    if let Some(entries) = history.as_array_mut() {
        for entry in entries {
            if entry["status"] == "running" && !lock_held {
                entry["status"] = Value::String("interrupted".into());
            }
        }
    }
    if json_format {
        println!(
            "{}",
            serde_json::to_string_pretty(&history).expect("migration history JSON is serializable")
        );
    } else if let Some(entries) = history.as_array() {
        if entries.is_empty() {
            println!("No schema migrations recorded for this database.");
        }
        for entry in entries {
            if entry["migration_kind"] == "zero_downtime" {
                println!(
                    "{}  {}  phase {}/3  {} batch(es)  {}",
                    entry["status"].as_str().unwrap_or("unknown"),
                    entry["plan_id"].as_str().unwrap_or("unknown plan"),
                    entry["phase_index"].as_u64().unwrap_or_default(),
                    entry["completed_batches"].as_u64().unwrap_or_default(),
                    entry["started_at"].as_str().unwrap_or("unknown time"),
                );
            } else {
                println!(
                    "{}  {}  {}/{} changes  {}",
                    entry["status"].as_str().unwrap_or("unknown"),
                    entry["plan_id"].as_str().unwrap_or("unknown plan"),
                    entry["completed_changes"].as_u64().unwrap_or_default(),
                    entry["change_count"].as_u64().unwrap_or_default(),
                    entry["started_at"].as_str().unwrap_or("unknown time"),
                );
            }
            if let Some(description) = entry["current_change_description"].as_str() {
                println!("  current change: {description}");
            }
        }
    }
    Ok(())
}

fn ensure_native_schema_history(backend: Backend, database_url: &str) -> Result<(), DatabaseError> {
    let create = format!(
        "CREATE TABLE IF NOT EXISTS {MARIADB_SCHEMA_HISTORY_TABLE} (\
            plan_id TEXT PRIMARY KEY, before_schema_sha256 TEXT NOT NULL, \
            desired_schema_sha256 TEXT NOT NULL, status TEXT NOT NULL, \
            attempt_count INTEGER NOT NULL DEFAULT 1, change_count INTEGER NOT NULL, \
            completed_changes INTEGER NOT NULL DEFAULT 0, current_change_index INTEGER, \
            current_change_description TEXT, started_at TEXT NOT NULL, updated_at TEXT NOT NULL, \
            finished_at TEXT)"
    );
    match backend {
        Backend::Sqlite => zelyra_database::query_sqlite(database_url, &create).map(|_| ()),
        Backend::Postgres => apply_postgres(database_url, &create),
        Backend::MariaDb => unreachable!("native history is only used for SQLite and PostgreSQL"),
    }
}

fn native_history_query(backend: Backend) -> &'static str {
    match backend {
        Backend::Sqlite => {
            "SELECT COALESCE(json_group_array(json_object(\
            'plan_id', plan_id, 'before_schema_sha256', before_schema_sha256, \
            'desired_schema_sha256', desired_schema_sha256, 'status', status, \
            'attempt_count', attempt_count, 'change_count', change_count, \
            'completed_changes', completed_changes, 'current_change_index', current_change_index, \
            'current_change_description', current_change_description, 'started_at', started_at, \
            'updated_at', updated_at, 'finished_at', finished_at)), '[]') \
            FROM (SELECT * FROM _zelyra_schema_history ORDER BY started_at DESC, plan_id DESC)"
        }
        Backend::Postgres => {
            "SELECT COALESCE(json_agg(json_build_object(\
            'plan_id', plan_id, 'before_schema_sha256', before_schema_sha256, \
            'desired_schema_sha256', desired_schema_sha256, 'status', status, \
            'attempt_count', attempt_count, 'change_count', change_count, \
            'completed_changes', completed_changes, 'current_change_index', current_change_index, \
            'current_change_description', current_change_description, 'started_at', started_at, \
            'updated_at', updated_at, 'finished_at', finished_at) \
            ORDER BY started_at DESC, plan_id DESC), '[]'::json)::text \
            FROM _zelyra_schema_history"
        }
        Backend::MariaDb => unreachable!("native history is only used for SQLite and PostgreSQL"),
    }
}

fn read_native_migration_history(
    backend: Backend,
    database_url: &str,
) -> Result<Value, DatabaseError> {
    let exists_query = match backend {
        Backend::Sqlite => "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='_zelyra_schema_history'",
        Backend::Postgres => "SELECT COUNT(*) FROM information_schema.tables WHERE table_schema='public' AND table_name='_zelyra_schema_history'",
        Backend::MariaDb => unreachable!("native history is only used for SQLite and PostgreSQL"),
    };
    let exists = match backend {
        Backend::Sqlite => zelyra_database::query_sqlite(database_url, exists_query)?,
        Backend::Postgres => zelyra_database::query_postgres(database_url, exists_query)?,
        Backend::MariaDb => unreachable!("native history is only used for SQLite and PostgreSQL"),
    };
    if exists.trim() == "0" {
        return Ok(json!([]));
    }
    let result = match backend {
        Backend::Sqlite => zelyra_database::query_sqlite(
            database_url,
            &format!(
                "BEGIN IMMEDIATE; UPDATE _zelyra_schema_history SET status='interrupted', updated_at=CURRENT_TIMESTAMP, finished_at=CURRENT_TIMESTAMP WHERE status='running'; {}; COMMIT;",
                native_history_query(backend)
            ),
        )?,
        Backend::Postgres => zelyra_database::query_postgres(
            database_url,
            &format!(
                "BEGIN; SELECT pg_advisory_xact_lock(hashtext('zelyra-schema-migration'), hashtext(current_database())); UPDATE _zelyra_schema_history SET status='interrupted', updated_at=CURRENT_TIMESTAMP, finished_at=CURRENT_TIMESTAMP WHERE status='running'; {}; COMMIT;",
                native_history_query(backend)
            ),
        )?,
        Backend::MariaDb => unreachable!("native history is only used for SQLite and PostgreSQL"),
    };
    let json_line = result
        .lines()
        .find(|line| line.trim_start().starts_with('['))
        .unwrap_or(result.trim());
    zelyra_ast::json::parse(json_line).map_err(|error| DatabaseError {
        message: format!("database returned invalid migration history JSON: {error}"),
    })
}

fn apply_native_plan(
    backend: Backend,
    database_url: &str,
    sql: &str,
    plan_id: &str,
    before_fingerprint: &str,
    desired_fingerprint: &str,
    change_count: usize,
) -> Result<(), DatabaseError> {
    ensure_native_schema_history(backend, database_url)?;
    let now = "CURRENT_TIMESTAMP";
    let start = format!(
        "INSERT INTO _zelyra_schema_history \
         (plan_id, before_schema_sha256, desired_schema_sha256, status, attempt_count, change_count, completed_changes, started_at, updated_at) \
         VALUES ({}, {}, {}, 'running', 1, {change_count}, 0, {now}, {now}) \
         ON CONFLICT(plan_id) DO UPDATE SET before_schema_sha256=excluded.before_schema_sha256, \
         desired_schema_sha256=excluded.desired_schema_sha256, status='running', \
         attempt_count=_zelyra_schema_history.attempt_count+1, change_count=excluded.change_count, \
         completed_changes=0, current_change_index=NULL, current_change_description=NULL, \
         started_at={now}, updated_at={now}, finished_at=NULL",
        native_sql_literal(plan_id), native_sql_literal(before_fingerprint),
        native_sql_literal(desired_fingerprint),
    );
    match backend {
        Backend::Sqlite => {
            zelyra_database::query_sqlite(database_url, &start)?;
        }
        Backend::Postgres => {
            apply_postgres(database_url, &start)?;
        }
        Backend::MariaDb => unreachable!("native history is only used for SQLite and PostgreSQL"),
    }

    let complete = format!(
        "UPDATE _zelyra_schema_history SET status='applied', completed_changes={change_count}, \
         current_change_index=NULL, current_change_description=NULL, updated_at=CURRENT_TIMESTAMP, \
         finished_at=CURRENT_TIMESTAMP WHERE plan_id={}",
        native_sql_literal(plan_id)
    );
    let migration = match backend {
        Backend::Sqlite => format!("{sql}\n{complete};"),
        Backend::Postgres => format!(
            "SELECT pg_advisory_xact_lock(hashtext('zelyra-schema-migration'), hashtext(current_database()));\n{sql}\n{complete};"
        ),
        Backend::MariaDb => unreachable!("native history is only used for SQLite and PostgreSQL"),
    };
    let result = match backend {
        Backend::Sqlite => apply_sqlite(database_url, &migration),
        Backend::Postgres => apply_postgres(database_url, &migration),
        Backend::MariaDb => unreachable!("native history is only used for SQLite and PostgreSQL"),
    };
    if let Err(error) = result {
        let failed = format!(
            "UPDATE _zelyra_schema_history SET status='failed', updated_at=CURRENT_TIMESTAMP, \
             finished_at=CURRENT_TIMESTAMP WHERE plan_id={}",
            native_sql_literal(plan_id)
        );
        let _ = match backend {
            Backend::Sqlite => zelyra_database::query_sqlite(database_url, &failed).map(|_| ()),
            Backend::Postgres => apply_postgres(database_url, &failed),
            Backend::MariaDb => {
                unreachable!("native history is only used for SQLite and PostgreSQL")
            }
        };
        return Err(error);
    }
    Ok(())
}

fn print_native_migration_history(
    backend: Backend,
    database_url: &str,
    json_format: bool,
) -> Result<(), DatabaseError> {
    let mut history = read_native_migration_history(backend, database_url)?;
    extend_history_with_zero_downtime(backend, database_url, &mut history)?;
    if json_format {
        println!(
            "{}",
            serde_json::to_string_pretty(&history).expect("history JSON is serializable")
        );
    } else if let Some(entries) = history.as_array() {
        if entries.is_empty() {
            println!("No schema migrations recorded.");
        }
        for entry in entries {
            if entry["migration_kind"] == "zero_downtime" {
                println!(
                    "{}  {}  phase {}/3  {} batch(es)  {}",
                    entry["status"].as_str().unwrap_or("unknown"),
                    entry["plan_id"].as_str().unwrap_or("unknown plan"),
                    entry["phase_index"].as_u64().unwrap_or_default(),
                    entry["completed_batches"].as_u64().unwrap_or_default(),
                    entry["started_at"].as_str().unwrap_or("unknown time"),
                );
            } else {
                println!(
                    "{}  {}  {}/{} changes  {}",
                    entry["status"].as_str().unwrap_or("unknown"),
                    entry["plan_id"].as_str().unwrap_or("unknown plan"),
                    entry["completed_changes"].as_u64().unwrap_or_default(),
                    entry["change_count"].as_u64().unwrap_or_default(),
                    entry["started_at"].as_str().unwrap_or("unknown time")
                );
            }
        }
    }
    Ok(())
}

fn database_map_column_json(column: &zelyra_database::Column) -> Value {
    json!({
        "name": column.name,
        "type": column.sql_type,
        "nullable": column.nullable,
        "primary_key": column.primary_key,
        "auto_increment": column.auto,
        "unique": column.unique,
    })
}

fn database_map_table_json(
    table: Option<&zelyra_database::Table>,
    live_table: Option<&zelyra_database::Table>,
    module: &str,
    status: &str,
) -> Value {
    let mut declared_columns = table
        .into_iter()
        .flat_map(|table| table.columns.iter())
        .collect::<Vec<_>>();
    declared_columns.sort_by(|left, right| left.name.cmp(&right.name));
    let mut live_columns = live_table
        .into_iter()
        .flat_map(|table| table.columns.iter())
        .collect::<Vec<_>>();
    live_columns.sort_by(|left, right| left.name.cmp(&right.name));
    let mut foreign_keys = table
        .into_iter()
        .flat_map(|table| table.foreign_keys.iter())
        .collect::<Vec<_>>();
    foreign_keys.sort_by_key(|key| {
        (
            key.column.as_str(),
            key.referenced_table.as_str(),
            key.referenced_column.as_str(),
        )
    });
    let mut live_foreign_keys = live_table
        .into_iter()
        .flat_map(|table| table.foreign_keys.iter())
        .collect::<Vec<_>>();
    live_foreign_keys.sort_by_key(|key| {
        (
            key.column.as_str(),
            key.referenced_table.as_str(),
            key.referenced_column.as_str(),
        )
    });
    json!({
        "name": table.map(|table| table.name.as_str()).or_else(|| live_table.map(|table| table.name.as_str())),
        "module": module,
        "status": status,
        "declared_columns": declared_columns.iter().map(|column| database_map_column_json(column)).collect::<Vec<_>>(),
        "live_columns": live_columns.iter().map(|column| database_map_column_json(column)).collect::<Vec<_>>(),
        "foreign_keys": foreign_keys.iter().map(|key| json!({
            "column": key.column,
            "references_table": key.referenced_table,
            "references_column": key.referenced_column,
            "on_delete": key.on_delete.to_string(),
        })).collect::<Vec<_>>(),
        "live_foreign_keys": live_foreign_keys.iter().map(|key| json!({
            "column": key.column,
            "references_table": key.referenced_table,
            "references_column": key.referenced_column,
            "on_delete": key.on_delete.to_string(),
        })).collect::<Vec<_>>(),
    })
}

pub(super) fn database_map_json(
    declared: &Schema,
    live: &Schema,
    owners: &HashMap<String, String>,
) -> Value {
    let live_tables = live
        .tables
        .iter()
        .map(|table| (table.name.as_str(), table))
        .collect::<HashMap<_, _>>();
    let declared_names = declared
        .tables
        .iter()
        .map(|table| table.name.as_str())
        .collect::<HashSet<_>>();
    let mut modules = BTreeMap::<String, Vec<Value>>::new();
    let mut declared_tables = declared.tables.iter().collect::<Vec<_>>();
    declared_tables.sort_by(|left, right| left.name.cmp(&right.name));
    for table in declared_tables {
        let module = owners
            .get(&format!("table:{}", table.name))
            .cloned()
            .unwrap_or_else(|| "(source module unknown)".into());
        let status = if live_tables.contains_key(table.name.as_str()) {
            "matched"
        } else {
            "declared_missing_live"
        };
        modules
            .entry(module.clone())
            .or_default()
            .push(database_map_table_json(
                Some(table),
                live_tables.get(table.name.as_str()).copied(),
                &module,
                status,
            ));
    }
    let mut live_only = live
        .tables
        .iter()
        .filter(|table| !declared_names.contains(table.name.as_str()))
        .collect::<Vec<_>>();
    live_only.sort_by(|left, right| left.name.cmp(&right.name));
    let unmapped_live_tables = live_only
        .iter()
        .map(|table| database_map_table_json(None, Some(table), "(unmapped)", "live_unmapped"))
        .collect::<Vec<_>>();
    json!({
        "schema_version": 1,
        "read_only": true,
        "ownership_enforced": false,
        "backend": schema_backend_name(declared),
        "database": declared.database.as_ref().and_then(|database| database.database.clone()),
        "modules": modules.into_iter().map(|(path, tables)| json!({
            "source_module": path,
            "tables": tables,
        })).collect::<Vec<_>>(),
        "unmapped_live_tables": unmapped_live_tables,
    })
}

fn print_database_map(declared: &Schema, live: &Schema, owners: &HashMap<String, String>) {
    println!("Database map (read-only; module ownership is advisory)");
    println!("Backend: {}", schema_backend_name(declared));
    if let Some(database) = declared
        .database
        .as_ref()
        .and_then(|database| database.database.as_deref())
    {
        println!("Database: {database}");
    }
    let live_names = live
        .tables
        .iter()
        .map(|table| table.name.as_str())
        .collect::<HashSet<_>>();
    let declared_names = declared
        .tables
        .iter()
        .map(|table| table.name.as_str())
        .collect::<HashSet<_>>();
    let mut modules = BTreeMap::<String, Vec<&zelyra_database::Table>>::new();
    for table in &declared.tables {
        let module = owners
            .get(&format!("table:{}", table.name))
            .cloned()
            .unwrap_or_else(|| "(source module unknown)".into());
        modules.entry(module).or_default().push(table);
    }
    for (module, mut tables) in modules {
        tables.sort_by(|left, right| left.name.cmp(&right.name));
        println!("\nSource module: {module}");
        for table in tables {
            let status = if live_names.contains(table.name.as_str()) {
                "matched"
            } else {
                "declared, missing from live database"
            };
            println!("  {} [{status}]", table.name);
            let mut columns = table.columns.iter().collect::<Vec<_>>();
            columns.sort_by(|left, right| left.name.cmp(&right.name));
            for column in columns {
                println!("    {}: {}", column.name, column.sql_type);
            }
            for key in &table.foreign_keys {
                println!(
                    "    {} -> {}.{} ON DELETE {}",
                    key.column, key.referenced_table, key.referenced_column, key.on_delete
                );
            }
        }
    }
    let mut unmapped = live
        .tables
        .iter()
        .filter(|table| !declared_names.contains(table.name.as_str()))
        .collect::<Vec<_>>();
    unmapped.sort_by(|left, right| left.name.cmp(&right.name));
    println!("\nLive tables without a source declaration:");
    if unmapped.is_empty() {
        println!("  (none)");
    } else {
        for table in unmapped {
            println!("  {}", table.name);
            let mut columns = table.columns.iter().collect::<Vec<_>>();
            columns.sort_by(|left, right| left.name.cmp(&right.name));
            for column in columns {
                println!("    {}: {}", column.name, column.sql_type);
            }
        }
    }
    println!("\nThis map does not enforce database ownership or change the schema.");
}

fn database_check(path: &str, expected: &Schema) -> ExitCode {
    let directory = project_directory_from(Path::new(path)).unwrap_or_else(|| {
        Path::new(path)
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."))
            .to_path_buf()
    });
    let database_name = expected
        .database
        .as_ref()
        .map(|database| database.name.as_str());
    let url = match database_url_for_project(&directory, database_name) {
        Ok(Some(url)) => url,
        Ok(None) => {
            eprintln!("error[E-DB-003]: database configuration is missing");
            eprintln!("hint: set ZELYRA_DATABASE_<NAME>_URL or DATABASE_URL in the project `.env`");
            eprintln!(
                "  example: DATABASE_URL=mariadb://<user>:<password>@127.0.0.1:3306/<database>"
            );
            return ExitCode::from(1);
        }
        Err(error) => {
            eprintln!("error[E-DB-003]: database configuration could not be read: {error}");
            return ExitCode::from(1);
        }
    };
    let credentials = match zelyra_database::ParsedDatabaseCredentials::parse(&url) {
        Ok(credentials) => credentials,
        Err(_) => {
            eprintln!("error[E-DB-003]: database connection URL is invalid");
            eprintln!("hint: use mariadb:// or postgres:// with a host, port, and database name");
            return ExitCode::from(1);
        }
    };
    if credentials.backend != expected.backend() {
        eprintln!(
            "error[E-DB-003]: configured URL backend does not match the declared database engine"
        );
        return ExitCode::from(1);
    }
    println!("configuration: pass (source values are not displayed)");
    println!("connection URL: pass (credentials hidden)");

    let live = match inspect_for_backend(expected.backend(), &url) {
        Ok(live) => live,
        Err(error) => {
            let (category, hint) = database_connection_failure(&error.to_string());
            eprintln!("connection/authentication/database: failed ({category})");
            eprintln!("hint: {hint}");
            return ExitCode::from(1);
        }
    };
    println!("server, authentication, and database: pass");

    let permissions_ok = match expected.backend() {
        Backend::MariaDb => query_mariadb(&url, "SHOW GRANTS")
            .map(|grants| mariadb_schema_permissions_sufficient(&grants, &credentials.database))
            .unwrap_or(false),
        Backend::Postgres => zelyra_database::query_postgres(
            &url,
            "SELECT (has_database_privilege(current_user, current_database(), 'CONNECT') AND has_schema_privilege(current_user, 'public', 'USAGE') AND has_schema_privilege(current_user, 'public', 'CREATE'))::text",
        )
        .map(|result| result.trim().eq_ignore_ascii_case("true"))
        .unwrap_or(false),
        Backend::Sqlite => true,
    };
    if permissions_ok {
        println!("schema permissions: pass (schema changes are permitted)");
    } else {
        eprintln!("schema permissions: failed or could not be determined");
        eprintln!("hint: grant the application account CREATE, ALTER, INDEX, and REFERENCES on this database/schema");
    }

    let missing_tables = expected
        .tables
        .iter()
        .filter(|table| {
            !live
                .tables
                .iter()
                .any(|existing| existing.name.eq_ignore_ascii_case(&table.name))
        })
        .map(|table| table.name.as_str())
        .collect::<Vec<_>>();
    if missing_tables.is_empty() {
        println!("initialization: pass (declared tables are present)");
    } else {
        eprintln!(
            "initialization: incomplete ({} declared table(s) are missing)",
            missing_tables.len()
        );
        eprintln!("hint: review `zelyra db plan {path}` and run `zelyra db setup {path}` to initialize the schema");
    }
    if permissions_ok && missing_tables.is_empty() {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

fn mariadb_schema_permissions_sufficient(grants: &str, database: &str) -> bool {
    let database = database.to_ascii_lowercase();
    let mut permissions = HashSet::new();
    for line in grants.lines() {
        let line = line.trim();
        let Some(grant) = line
            .strip_prefix("GRANT ")
            .or_else(|| line.strip_prefix("grant "))
        else {
            continue;
        };
        let Some((privileges, scope_and_grantee)) = grant
            .split_once(" ON ")
            .or_else(|| grant.split_once(" on "))
        else {
            continue;
        };
        let scope = scope_and_grantee
            .split_once(" TO ")
            .or_else(|| scope_and_grantee.split_once(" to "))
            .map(|(scope, _)| scope.trim().replace('`', "").to_ascii_lowercase());
        let Some(scope) = scope else {
            continue;
        };
        if scope != "*.*" && scope != format!("{database}.*") {
            continue;
        }
        if privileges.trim().eq_ignore_ascii_case("ALL PRIVILEGES") {
            return true;
        }
        permissions.extend(
            privileges
                .split(',')
                .map(|privilege| privilege.trim().to_ascii_uppercase()),
        );
    }
    ["CREATE", "ALTER", "INDEX", "REFERENCES"]
        .iter()
        .all(|permission| permissions.contains(*permission))
}

fn database_connection_failure(message: &str) -> (&'static str, &'static str) {
    let message = message.to_ascii_lowercase();
    if [
        "connection refused",
        "could not connect",
        "can't connect",
        "no servers could be reached",
        "timed out",
        "timeout",
        "no route to host",
        "network is unreachable",
    ]
    .iter()
    .any(|marker| message.contains(marker))
    {
        return (
            "server unreachable",
            "verify that the database server is running and the configured host and port are reachable",
        );
    }
    if [
        "access denied",
        "authentication failed",
        "password authentication failed",
        "no password supplied",
    ]
    .iter()
    .any(|marker| message.contains(marker))
    {
        return (
            "authentication failed",
            "verify the database username and password in `.env`; credentials are not shown",
        );
    }
    if [
        "unknown database",
        "database does not exist",
        "database \"",
        "does not exist",
    ]
    .iter()
    .any(|marker| message.contains(marker))
    {
        return (
            "database missing",
            "create the named database with an administrator-approved database operation, then rerun this read-only check",
        );
    }
    if [
        "permission denied",
        "not enough privileges",
        "insufficient privilege",
    ]
    .iter()
    .any(|marker| message.contains(marker))
    {
        return (
            "permissions missing",
            "grant the application account the required database/schema permissions",
        );
    }
    ("connection failed", "verify the database server, access credentials, and database name; detailed driver output is omitted to protect secrets")
}

pub(super) fn database_command(mut args: impl Iterator<Item = String>) -> ExitCode {
    let Some(subcommand) = args.next() else {
        database_usage();
        return ExitCode::from(2);
    };
    let path = args.next().unwrap_or_else(|| "main.zyl".into());
    let remaining_args = args.collect::<Vec<_>>();
    if subcommand == "console" {
        return database_console(&path, &remaining_args);
    }
    if subcommand == "query" {
        return database_query(&path, &remaining_args);
    }
    let allow_risky = remaining_args.iter().any(|arg| arg == "--allow-risky");
    let allow_destructive = remaining_args
        .iter()
        .any(|arg| arg == "--allow-destructive");
    let schema = match load_schema(&path) {
        Ok(schema) => schema,
        Err(()) => return ExitCode::from(1),
    };
    if schema.tables.iter().any(|table| {
        table
            .name
            .eq_ignore_ascii_case(MARIADB_SCHEMA_HISTORY_TABLE)
            || table.name.eq_ignore_ascii_case(ZERO_DOWNTIME_HISTORY_TABLE)
    }) {
        eprintln!(
            "error[E-DB-001]: `{MARIADB_SCHEMA_HISTORY_TABLE}` and `{ZERO_DOWNTIME_HISTORY_TABLE}` are reserved for Zelyra migration history"
        );
        return ExitCode::from(1);
    }
    match subcommand.as_str() {
        "check" => database_check(&path, &schema),
        "create" => {
            println!("{}", schema.create_sql());
            ExitCode::SUCCESS
        }
        "setup" | "bootstrap" => {
            let Some(url) = database_url_from_schema(&schema) else {
                eprintln!(
                    "error[E-DB-003]: DATABASE_URL is required for db {}",
                    subcommand
                );
                if subcommand == "setup" {
                    let scheme = match schema.backend() {
                        Backend::Postgres => "postgresql",
                        Backend::MariaDb
                            if schema.database.as_ref().is_some_and(|database| {
                                database.engine.eq_ignore_ascii_case("mysql")
                            }) =>
                        {
                            "mysql"
                        }
                        Backend::MariaDb => "mariadb",
                        Backend::Sqlite => "sqlite",
                    };
                    let port = if schema.backend() == Backend::Postgres {
                        5432
                    } else {
                        3306
                    };
                    let user_placeholder = if scheme == "mysql" { "user" } else { "<user>" };
                    eprintln!("hint: add the connection URL to the project `.env`; Zelyra loads it automatically and `.env` is ignored by Git");
                    eprintln!(
                        "  DATABASE_URL={scheme}://{user_placeholder}:<password>@127.0.0.1:{port}/<database>"
                    );
                }
                return ExitCode::from(1);
            };
            let result = match schema.backend() {
                Backend::MariaDb => match inspect_mariadb(&url) {
                    Ok(_) => apply_mariadb(&url, &schema.create_sql()),
                    Err(_) => create_mariadb_database(&url)
                        .and_then(|()| apply_mariadb(&url, &schema.create_sql())),
                },
                Backend::Postgres => apply_postgres(&url, &schema.create_sql()),
                Backend::Sqlite => apply_sqlite(&url, &schema.create_sql()),
            };
            match result {
                Ok(()) => {
                    println!("database {} completed successfully", subcommand);
                    ExitCode::SUCCESS
                }
                Err(error) => {
                    eprintln!("error[E-DB-005]: {}", safe_database_error(&error, &url));
                    eprintln!("hint: run `zelyra db check {path}` for a credential-safe diagnosis");
                    ExitCode::from(1)
                }
            }
        }
        "inspect" => match database_url_from_schema(&schema) {
            Some(url) => match inspect_for_backend(schema.backend(), &url) {
                Ok(current) => {
                    println!("{}", current.summary());
                    ExitCode::SUCCESS
                }
                Err(error) => {
                    eprintln!("error[E-DB-002]: {}", safe_database_error(&error, &url));
                    ExitCode::from(1)
                }
            },
            None => {
                eprintln!("error[E-DB-003]: DATABASE_URL is required for db inspect");
                ExitCode::from(1)
            }
        },
        "map" => {
            let json_format = match remaining_args.as_slice() {
                [] => false,
                [format] if format == "--format=text" => false,
                [format] if format == "--format=json" => true,
                _ => {
                    database_usage();
                    return ExitCode::from(2);
                }
            };
            let Some(url) = database_url_from_schema(&schema) else {
                eprintln!("error[E-DB-003]: DATABASE_URL is required for db map");
                return ExitCode::from(1);
            };
            let live = match inspect_for_backend(schema.backend(), &url) {
                Ok(current) => current,
                Err(error) => {
                    eprintln!("error[E-DB-002]: {}", safe_database_error(&error, &url));
                    return ExitCode::from(1);
                }
            };
            let project = match load_project(&path) {
                Ok(project) => project,
                Err(()) => return ExitCode::from(1),
            };
            let owners = module_declaration_owners(&project.program);
            if json_format {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&database_map_json(&schema, &live, &owners))
                        .expect("database map JSON is serializable")
                );
            } else {
                print_database_map(&schema, &live, &owners);
            }
            ExitCode::SUCCESS
        }
        "history" => {
            let json_format =
                if remaining_args.is_empty() || remaining_args.as_slice() == ["--format=text"] {
                    false
                } else if remaining_args.as_slice() == ["--format=json"] {
                    true
                } else {
                    database_usage();
                    return ExitCode::from(2);
                };
            let Some(url) = database_url_from_schema(&schema) else {
                eprintln!("error[E-DB-003]: DATABASE_URL is required for db history");
                return ExitCode::from(1);
            };
            let result = match schema.backend() {
                Backend::MariaDb => print_mariadb_migration_history(&url, json_format),
                backend => print_native_migration_history(backend, &url, json_format),
            };
            match result {
                Ok(()) => ExitCode::SUCCESS,
                Err(error) => {
                    eprintln!("error[E-DB-005]: {}", safe_database_error(&error, &url));
                    ExitCode::from(1)
                }
            }
        }
        "plan" => {
            let mut zero_downtime = false;
            let mut json_format = false;
            let mut format_seen = false;
            for argument in &remaining_args {
                match argument.as_str() {
                    "--zero-downtime" if !zero_downtime => zero_downtime = true,
                    "--format=text" if !format_seen => format_seen = true,
                    "--format=json" if !format_seen => {
                        format_seen = true;
                        json_format = true;
                    }
                    _ => {
                        database_usage();
                        return ExitCode::from(2);
                    }
                }
            }
            let current = match database_url_from_schema(&schema) {
                Some(url) => match inspect_for_backend(schema.backend(), &url) {
                    Ok(current) => current,
                    Err(error) => {
                        eprintln!("error[E-DB-002]: {}", safe_database_error(&error, &url));
                        return ExitCode::from(1);
                    }
                },
                None => {
                    eprintln!("note: DATABASE_URL is not set; planning against an empty database");
                    Schema {
                        database: None,
                        tables: Vec::new(),
                    }
                }
            };
            let plan = diff(&schema, &current);
            if zero_downtime {
                let plan = zero_downtime_plan_json(&schema, &current, &plan);
                if json_format {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&plan)
                            .expect("zero-downtime plan JSON is serializable")
                    );
                } else {
                    print_zero_downtime_plan(&plan);
                }
            } else if json_format {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&schema_plan_json(&schema, &current, &plan))
                        .expect("schema plan JSON is serializable")
                );
            } else {
                print_plan(&plan);
            }
            ExitCode::SUCCESS
        }
        "apply" => {
            let mut expected_plan_id = None;
            let mut zero_downtime = false;
            let mut phase = None;
            let mut confirm_contract = false;
            let mut index = 0;
            while index < remaining_args.len() {
                match remaining_args[index].as_str() {
                    "--allow-risky" | "--allow-destructive" => index += 1,
                    "--zero-downtime" if !zero_downtime => {
                        zero_downtime = true;
                        index += 1;
                    }
                    "--confirm-contract" if !confirm_contract => {
                        confirm_contract = true;
                        index += 1;
                    }
                    "--phase" => {
                        let Some(value) = remaining_args.get(index + 1) else {
                            database_usage();
                            return ExitCode::from(2);
                        };
                        if phase.replace(value.as_str()).is_some() {
                            database_usage();
                            return ExitCode::from(2);
                        }
                        index += 2;
                    }
                    "--plan-id" => {
                        let Some(value) = remaining_args.get(index + 1) else {
                            database_usage();
                            return ExitCode::from(2);
                        };
                        if expected_plan_id.replace(value.as_str()).is_some() {
                            database_usage();
                            return ExitCode::from(2);
                        }
                        index += 2;
                    }
                    value if value.starts_with("--plan-id=") => {
                        let value = &value["--plan-id=".len()..];
                        if value.is_empty() || expected_plan_id.replace(value).is_some() {
                            database_usage();
                            return ExitCode::from(2);
                        }
                        index += 1;
                    }
                    _ => {
                        database_usage();
                        return ExitCode::from(2);
                    }
                }
            }
            if (!zero_downtime && (phase.is_some() || confirm_contract))
                || (zero_downtime && (phase.is_none() || allow_risky || allow_destructive))
            {
                database_usage();
                return ExitCode::from(2);
            }
            let Some(url) = database_url_from_schema(&schema) else {
                eprintln!("error[E-DB-003]: DATABASE_URL is required for db apply");
                return ExitCode::from(1);
            };
            if zero_downtime {
                let Some(expected_plan_id) = expected_plan_id else {
                    database_usage();
                    return ExitCode::from(2);
                };
                let result = apply_zero_downtime_phase(
                    schema.backend(),
                    &url,
                    &schema,
                    expected_plan_id,
                    phase.expect("zero-downtime phase was validated"),
                    confirm_contract,
                );
                return match result {
                    Ok(()) => ExitCode::SUCCESS,
                    Err(error) => {
                        eprintln!("error[E-DB-005]: {}", safe_database_error(&error, &url));
                        ExitCode::from(1)
                    }
                };
            }
            let current = match inspect_for_backend(schema.backend(), &url) {
                Ok(current) => current,
                Err(error) => {
                    eprintln!("error[E-DB-002]: {}", safe_database_error(&error, &url));
                    return ExitCode::from(1);
                }
            };
            let plan = diff(&schema, &current);
            print_plan(&plan);
            if let Some(expected_plan_id) = expected_plan_id {
                let actual_plan_id = schema_plan_json(&schema, &current, &plan)["plan_id"]
                    .as_str()
                    .expect("schema plan JSON always contains a plan id")
                    .to_owned();
                if expected_plan_id != actual_plan_id {
                    eprintln!("error[E-DB-007]: the database schema changed after this plan was reviewed; no SQL was applied. Run `zelyra db plan --format=json` again and review the new plan id");
                    return ExitCode::from(1);
                }
            }
            if plan.has_unsupported() {
                eprintln!(
                    "error[E-DB-006]: schema plan contains unsupported changes; no SQL was applied"
                );
                return ExitCode::from(1);
            }
            let has_review_changes = plan
                .changes
                .iter()
                .any(|change| change.risk == Risk::RequiresApproval);
            let legacy_approval_is_sufficient = allow_destructive && !has_review_changes;
            if plan.requires_approval() && !allow_risky && !legacy_approval_is_sufficient {
                eprintln!("error[E-DB-004]: schema changes requiring review were refused; review the plan and use --allow-risky to approve it");
                return ExitCode::from(1);
            }
            if plan.changes.is_empty() {
                return ExitCode::SUCCESS;
            }
            for check in &plan.nullability_preflights {
                match count_null_values(&url, schema.backend(), &check.table, &check.column) {
                    Ok(0) => {}
                    Ok(_) => {
                        eprintln!(
                            "error[E-DB-005]: cannot require `{}.{}` because existing rows contain NULL values; no schema SQL was applied",
                            check.table, check.column
                        );
                        return ExitCode::from(1);
                    }
                    Err(_) => {
                        eprintln!(
                            "error[E-DB-005]: could not verify that `{}.{}` contains no NULL values; no schema SQL was applied",
                            check.table, check.column
                        );
                        return ExitCode::from(1);
                    }
                }
            }
            let mut table_row_presence = HashMap::new();
            for check in &plan.required_column_preflights {
                let has_rows = *table_row_presence
                    .entry(check.table.as_str())
                    .or_insert_with(|| {
                        table_has_rows(&url, schema.backend(), &check.table).map_err(|_| ())
                    });
                match has_rows {
                    Ok(false) => {}
                    Ok(true) => {
                        eprintln!(
                            "error[E-DB-005]: cannot add required column `{}.{}` without a default because the table contains existing rows; no schema SQL was applied. Add a default or stage the change: add it as nullable, backfill the rows, then require it",
                            check.table, check.column
                        );
                        return ExitCode::from(1);
                    }
                    Err(_) => {
                        eprintln!(
                            "error[E-DB-005]: could not verify that table `{}` is empty before adding required column `{}.{}`; no schema SQL was applied",
                            check.table, check.table, check.column
                        );
                        return ExitCode::from(1);
                    }
                }
            }
            for check in &plan.unique_index_preflights {
                // A newly added nullable column without a default is NULL for
                // every pre-migration row. MariaDB, PostgreSQL and SQLite
                // permit multiple NULL entries in a unique key, so querying a
                // column that does not exist yet is both invalid and needless.
                if !unique_preflight_needs_existing_data_check(check, &schema, &current) {
                    continue;
                }
                match count_duplicate_value_groups(
                    &url,
                    schema.backend(),
                    &check.table,
                    &check.columns,
                ) {
                    Ok(0) => {}
                    Ok(count) => {
                        eprintln!(
                            "error[E-DB-005]: cannot add a unique index on `{}.{}` because {count} duplicate value group(s) exist; no schema SQL was applied",
                            check.table,
                            check.columns.join(", ")
                        );
                        return ExitCode::from(1);
                    }
                    Err(_) => {
                        eprintln!(
                            "error[E-DB-005]: could not verify uniqueness of `{}.{}`; no schema SQL was applied",
                            check.table,
                            check.columns.join(", ")
                        );
                        return ExitCode::from(1);
                    }
                }
            }
            for check in &plan.foreign_key_preflights {
                // Every old row receives NULL in a new nullable source column
                // without a default, so no old row can be an FK orphan. Skip
                // a query that references the column before its ALTER runs.
                if !foreign_key_preflight_needs_existing_data_check(check, &schema, &current) {
                    continue;
                }
                match count_foreign_key_orphans(&url, schema.backend(), check) {
                    Ok(0) => {}
                    Ok(count) => {
                        let columns = if check.columns.is_empty() {
                            check.column.clone()
                        } else {
                            check.columns.join(", ")
                        };
                        let referenced_columns = if check.referenced_columns.is_empty() {
                            check.referenced_column.clone()
                        } else {
                            check.referenced_columns.join(", ")
                        };
                        eprintln!(
                            "error[E-DB-005]: cannot add foreign key `{}.{}` because {count} existing row(s) have no matching `{}.{}` key; no schema SQL was applied",
                            check.table,
                            columns,
                            check.referenced_table,
                            referenced_columns
                        );
                        return ExitCode::from(1);
                    }
                    Err(_) => {
                        let columns = if check.columns.is_empty() {
                            check.column.clone()
                        } else {
                            check.columns.join(", ")
                        };
                        eprintln!(
                            "error[E-DB-005]: could not verify foreign-key values in `{}.{}`; no schema SQL was applied",
                            check.table, columns
                        );
                        return ExitCode::from(1);
                    }
                }
            }
            let actual_plan_id = schema_plan_json(&schema, &current, &plan)["plan_id"]
                .as_str()
                .expect("schema plan JSON always contains a plan id")
                .to_owned();
            let mut sql = plan.sql();
            if schema.backend() == Backend::MariaDb
                && (!plan.nullability_preflights.is_empty()
                    || !plan.required_column_preflights.is_empty())
            {
                sql = format!(
                    "SET SESSION sql_mode = CONCAT_WS(',', NULLIF(@@SESSION.sql_mode, ''), 'STRICT_ALL_TABLES');\n{sql}"
                );
            }
            let plan_json = schema_plan_json(&schema, &current, &plan);
            let before_fingerprint = plan_json["current_schema_sha256"]
                .as_str()
                .expect("schema plan includes current fingerprint");
            let desired_fingerprint = plan_json["desired_schema_sha256"]
                .as_str()
                .expect("schema plan includes desired fingerprint");
            let result = match schema.backend() {
                Backend::Postgres | Backend::Sqlite => apply_native_plan(
                    schema.backend(),
                    &url,
                    &sql,
                    &actual_plan_id,
                    before_fingerprint,
                    desired_fingerprint,
                    plan.changes.len(),
                ),
                Backend::MariaDb => apply_mariadb_plan(&url, &schema, &plan, &actual_plan_id),
            };
            match result {
                Ok(()) => ExitCode::SUCCESS,
                Err(error) => {
                    if let Some(message) = error.message.strip_prefix("E-DB-007: ") {
                        eprintln!(
                            "error[E-DB-007]: {}",
                            safe_database_error(
                                &zelyra_database::DatabaseError {
                                    message: message.to_owned()
                                },
                                &url
                            )
                        );
                    } else {
                        eprintln!("error[E-DB-005]: {}", safe_database_error(&error, &url));
                    }
                    ExitCode::from(1)
                }
            }
        }
        _ => {
            database_usage();
            ExitCode::from(2)
        }
    }
}

fn project_database_url(path: &str) -> Result<String, String> {
    let project = load_project(path).map_err(|_| "project could not be loaded".to_owned())?;
    let database_name = project
        .program
        .databases
        .first()
        .map(|database| database.name.as_str());
    let entry = std::path::Path::new(path);
    let directory = entry
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| std::path::Path::new("."));
    let directory = std::fs::canonicalize(directory)
        .map_err(|error| format!("could not resolve project directory: {error}"))?;
    database_url_for_project(&directory, database_name)?
        .ok_or_else(|| "DATABASE_URL is not configured for this project".to_owned())
}

fn database_console(path: &str, args: &[String]) -> ExitCode {
    if !args.is_empty() {
        database_usage();
        return ExitCode::from(2);
    }
    let url = match project_database_url(path) {
        Ok(url) => url,
        Err(error) => {
            eprintln!("error[E-CLI-DB-002]: {error}");
            return ExitCode::from(1);
        }
    };
    let credentials = match zelyra_database::ParsedDatabaseCredentials::parse(&url) {
        Ok(credentials) => credentials,
        Err(error) => {
            eprintln!("error[E-CLI-DB-002]: {error}");
            return ExitCode::from(1);
        }
    };
    let (binary, arguments) = match credentials.backend {
        Backend::MariaDb => {
            let Some(binary) = find_executable(&["mariadb", "mysql"]) else {
                eprintln!("error[E-CLI-DB-001]: database client binary 'mariadb' or 'mysql' not found in PATH. Install the client or run inside the container.");
                return ExitCode::from(1);
            };
            (
                binary,
                vec![
                    "--host".into(),
                    credentials.host,
                    "--port".into(),
                    credentials.port.to_string(),
                    "--user".into(),
                    credentials.user,
                    "--database".into(),
                    credentials.database,
                ],
            )
        }
        Backend::Postgres => {
            let Some(binary) = find_executable(&["psql"]) else {
                eprintln!("error[E-CLI-DB-001]: database client binary 'psql' not found in PATH. Install the PostgreSQL client or run inside the container.");
                return ExitCode::from(1);
            };
            (
                binary,
                vec![
                    "-h".into(),
                    credentials.host,
                    "-p".into(),
                    credentials.port.to_string(),
                    "-U".into(),
                    credentials.user,
                    "-d".into(),
                    credentials.database,
                ],
            )
        }
        Backend::Sqlite => unreachable!("credential parser does not return SQLite"),
    };
    let mut command = std::process::Command::new(binary);
    command
        .args(arguments)
        .stdin(std::process::Stdio::inherit())
        .stdout(std::process::Stdio::inherit())
        .stderr(std::process::Stdio::inherit());
    match credentials.backend {
        Backend::MariaDb => {
            if let Some(password) = credentials.password {
                command.env("MYSQL_PWD", password);
            }
        }
        Backend::Postgres => {
            if let Some(password) = credentials.password {
                command.env("PGPASSWORD", password);
            }
        }
        Backend::Sqlite => {}
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        let error = command.exec();
        eprintln!("error[E-CLI-DB-001]: failed to start database client: {error}");
        ExitCode::from(1)
    }
    #[cfg(not(unix))]
    {
        match command.status() {
            Ok(status) => ExitCode::from(status.code().unwrap_or(1).clamp(0, 255) as u8),
            Err(error) => {
                eprintln!("error[E-CLI-DB-001]: failed to start database client: {error}");
                ExitCode::from(1)
            }
        }
    }
}

fn find_executable(candidates: &[&str]) -> Option<std::path::PathBuf> {
    env::split_paths(&env::var_os("PATH")?)
        .flat_map(|directory| candidates.iter().map(move |name| directory.join(name)))
        .find(|path| {
            if !path.is_file() {
                return false;
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                fs::metadata(path).is_ok_and(|metadata| metadata.permissions().mode() & 0o111 != 0)
            }
            #[cfg(not(unix))]
            {
                true
            }
        })
}

fn database_query(path: &str, args: &[String]) -> ExitCode {
    let mut sql = None;
    let mut format = "table";
    let mut tenant = None;
    let mut limit = None;
    let mut allow_mutation = false;
    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--format" => {
                let Some(value) = args.get(index + 1) else {
                    database_usage();
                    return ExitCode::from(2);
                };
                format = value;
                index += 2;
            }
            "--tenant" => {
                let Some(value) = args.get(index + 1) else {
                    database_usage();
                    return ExitCode::from(2);
                };
                tenant = Some(value.clone());
                index += 2;
            }
            "--limit" => {
                let Some(value) = args
                    .get(index + 1)
                    .and_then(|value| value.parse::<u64>().ok())
                    .filter(|value| *value > 0)
                else {
                    eprintln!("error[E-CLI-DB-003]: --limit requires a positive integer");
                    return ExitCode::from(2);
                };
                limit = Some(value);
                index += 2;
            }
            "--allow-mutation" => {
                allow_mutation = true;
                index += 1;
            }
            value if value.starts_with("--format=") => {
                format = &value[9..];
                index += 1;
            }
            value if value.starts_with("--tenant=") => {
                tenant = Some(value[9..].to_owned());
                index += 1;
            }
            value if value.starts_with("--limit=") => {
                limit = value[8..].parse::<u64>().ok().filter(|value| *value > 0);
                if limit.is_none() {
                    eprintln!("error[E-CLI-DB-003]: --limit requires a positive integer");
                    return ExitCode::from(2);
                }
                index += 1;
            }
            value if value.starts_with('-') => {
                eprintln!("error[E-CLI-DB-003]: unknown option `{value}`");
                return ExitCode::from(2);
            }
            value if sql.is_none() => {
                sql = Some(value.to_owned());
                index += 1;
            }
            _ => {
                database_usage();
                return ExitCode::from(2);
            }
        }
    }
    if !matches!(format, "table" | "json" | "csv") {
        eprintln!("error[E-CLI-DB-003]: --format must be table, json, or csv");
        return ExitCode::from(2);
    }
    let Some(mut sql) = sql else {
        database_usage();
        return ExitCode::from(2);
    };
    let url = match project_database_url(path) {
        Ok(url) => url,
        Err(error) => {
            eprintln!("error[E-CLI-DB-002]: {error}");
            return ExitCode::from(1);
        }
    };
    let postgres = zelyra_database::is_postgres_url(&url);
    if !single_sql_statement(&sql, postgres) {
        eprintln!("error[E-CLI-DB-004]: db query accepts exactly one SQL statement");
        return ExitCode::from(2);
    }
    if !allow_mutation && !read_only_statement(&sql, postgres) {
        eprintln!("error[E-CLI-DB-004]: only SELECT, WITH, SHOW, DESCRIBE, and EXPLAIN queries are allowed by default; pass --allow-mutation to opt in");
        return ExitCode::from(1);
    }
    if allow_mutation && !read_only_statement(&sql, postgres) && !transactional_dml_statement(&sql)
    {
        eprintln!("error[E-CLI-DB-004]: db query supports transactional INSERT, UPDATE, DELETE, and REPLACE mutations; use `db apply` or `db console` for DDL and other administrative statements");
        return ExitCode::from(1);
    }
    if let Some(limit) = limit {
        if allow_mutation {
            eprintln!("error[E-CLI-DB-003]: --limit is only supported for read-only queries");
            return ExitCode::from(2);
        }
        if !matches!(first_sql_keyword(&sql).as_str(), "SELECT" | "WITH") {
            eprintln!("error[E-CLI-DB-003]: --limit is supported only for SELECT and WITH queries");
            return ExitCode::from(2);
        }
        let statement = strip_sql_terminator(&sql, postgres);
        sql = format!("SELECT * FROM (\n{statement}\n) AS _zelyra_query_limit LIMIT {limit}");
    }
    if tenant.is_some() && !has_named_parameter(&sql, "tenant_id") {
        eprintln!("error[E-CLI-DB-005]: --tenant requires an explicit :tenant_id placeholder; it does not add row filtering automatically");
        return ExitCode::from(2);
    }
    let params = tenant
        .map(|value| {
            let parsed = value
                .parse::<i64>()
                .map(zelyra_database::QueryValue::Int)
                .unwrap_or(zelyra_database::QueryValue::String(value));
            vec![("tenant_id".to_owned(), parsed)]
        })
        .unwrap_or_default();
    let result = if allow_mutation {
        zelyra_database::execute_transactional_query(&url, &sql, params)
    } else {
        zelyra_database::execute_read_only_query(&url, &sql, params)
    };
    match result {
        Ok(result) => {
            print_query_result(&result, format);
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("error[E-CLI-DB-006]: {}", safe_database_error(&error, &url));
            ExitCode::from(1)
        }
    }
}

pub(super) fn read_only_statement(sql: &str, postgres: bool) -> bool {
    let first = first_sql_keyword(sql);
    let Some(compact) = compact_sql_for_safety(sql, postgres) else {
        return false;
    };
    matches!(
        first.as_str(),
        "SELECT" | "WITH" | "SHOW" | "DESCRIBE" | "DESC" | "EXPLAIN"
    ) && ![
        "INTOOUTFILE",
        "INTODUMPFILE",
        "FORUPDATE",
        "LOCKINSHAREMODE",
        "LOAD_FILE(",
        "GET_LOCK(",
        "RELEASE_LOCK(",
        "IS_FREE_LOCK(",
        "IS_USED_LOCK(",
        "SLEEP(",
        "BENCHMARK(",
        "PG_SLEEP",
        "PG_ADVISORY_",
        "PG_NOTIFY(",
        "PG_READ_FILE(",
        "PG_READ_BINARY_FILE(",
        "PG_RELOAD_CONF(",
        "PG_CANCEL_BACKEND(",
        "PG_TERMINATE_BACKEND(",
        "PG_STAT_RESET(",
        "PG_LOGICAL_EMIT_MESSAGE(",
        "DBLINK(",
        "DBLINK_",
        "LAST_INSERT_ID(",
        "LO_CREATE(",
        "LO_UNLINK(",
        "LO_PUT(",
        "LO_IMPORT(",
        "LO_EXPORT(",
        "SYS_EXEC(",
        "SYS_EVAL(",
        "NEXTVAL(",
        "SETVAL(",
        "SET_CONFIG(",
        ":=",
    ]
    .iter()
    .any(|unsafe_clause| compact.contains(unsafe_clause))
}

fn compact_sql_for_safety(sql: &str, postgres: bool) -> Option<String> {
    let characters = sql.chars().collect::<Vec<_>>();
    let mut compact = String::with_capacity(sql.len());
    let mut index = 0;

    while index < characters.len() {
        let character = characters[index];
        let next = characters.get(index + 1).copied();

        if character == '/' && next == Some('*') {
            let executable = characters.get(index + 2) == Some(&'!')
                || (characters.get(index + 2) == Some(&'M')
                    && characters.get(index + 3) == Some(&'!'));
            let body_start = index
                + if characters.get(index + 2) == Some(&'M') {
                    4
                } else {
                    3
                };
            index += if executable { body_start - index } else { 2 };
            while index < characters.len() {
                if characters[index] == '*' && characters.get(index + 1) == Some(&'/') {
                    index += 2;
                    break;
                }
                if executable {
                    compact.push(characters[index]);
                }
                index += 1;
            }
            compact.push(' ');
            continue;
        }

        if character == '#' && !postgres {
            while index < characters.len() && characters[index] != '\n' {
                index += 1;
            }
            compact.push(' ');
            continue;
        }

        if character == '-'
            && next == Some('-')
            && (postgres
                || characters
                    .get(index + 2)
                    .is_none_or(|next| next.is_whitespace() || next.is_control()))
        {
            while index < characters.len() && characters[index] != '\n' {
                index += 1;
            }
            compact.push(' ');
            continue;
        }

        if character == '\'' {
            let quote = character;
            let backslash_escapes = !postgres || postgres_escape_string_at(&characters, index);
            index += 1;
            let mut closed = false;
            while index < characters.len() {
                if backslash_escapes && characters[index] == '\\' {
                    let slash_start = index;
                    while characters.get(index) == Some(&'\\') {
                        index += 1;
                    }
                    let slash_count = index - slash_start;
                    if characters.get(index) == Some(&quote) {
                        if slash_count % 2 == 1 {
                            index += 1;
                            continue;
                        }
                        index += 1;
                        closed = true;
                        break;
                    }
                } else if characters[index] == quote {
                    if characters.get(index + 1) == Some(&quote) {
                        index += 2;
                        continue;
                    }
                    index += 1;
                    closed = true;
                    break;
                }
                index += 1;
            }
            if !closed {
                return None;
            }
            compact.push(' ');
            continue;
        }

        if character == '`' || character == '"' {
            let quote = character;
            index += 1;
            let mut closed = false;
            while index < characters.len() {
                if !postgres && quote == '"' && characters[index] == '\\' {
                    let slash_start = index;
                    while characters.get(index) == Some(&'\\') {
                        index += 1;
                    }
                    let slash_count = index - slash_start;
                    if characters.get(index) == Some(&quote) {
                        if slash_count % 2 == 1 {
                            if postgres {
                                return None;
                            }
                            compact.push(quote);
                            index += 1;
                            continue;
                        }
                        index += 1;
                        closed = true;
                        break;
                    }
                    compact.push_str(&" ".repeat(slash_count));
                } else if characters[index] == quote {
                    if characters.get(index + 1) == Some(&quote) {
                        compact.push(quote);
                        index += 2;
                        continue;
                    }
                    index += 1;
                    closed = true;
                    break;
                }
                compact.push(characters[index]);
                index += 1;
            }
            if !closed {
                return None;
            }
            continue;
        }

        compact.push(character.to_ascii_uppercase());
        index += 1;
    }

    Some(
        compact
            .to_ascii_uppercase()
            .chars()
            .filter(|character| !character.is_whitespace())
            .collect(),
    )
}

fn postgres_escape_string_at(characters: &[char], quote_index: usize) -> bool {
    if quote_index == 0 || !matches!(characters[quote_index - 1], 'e' | 'E') {
        return false;
    }
    quote_index == 1 || !is_sql_identifier_character(characters[quote_index - 2])
}

fn is_sql_identifier_character(character: char) -> bool {
    character.is_alphanumeric() || matches!(character, '_' | '$')
}

fn transactional_dml_statement(sql: &str) -> bool {
    matches!(
        first_sql_keyword(sql).as_str(),
        "INSERT" | "UPDATE" | "DELETE" | "REPLACE"
    )
}

pub(super) fn first_sql_keyword(sql: &str) -> String {
    sql.trim_start()
        .split(|character: char| !character.is_ascii_alphabetic())
        .next()
        .unwrap_or("")
        .to_ascii_uppercase()
}

pub(super) fn single_sql_statement(sql: &str, postgres: bool) -> bool {
    let bytes = sql.as_bytes();
    let (mut index, mut quote, mut line_comment, mut block_comment) = (0, None, false, false);
    let mut quote_backslash_escapes = false;
    while index < bytes.len() {
        let byte = bytes[index];
        if line_comment {
            if byte == b'\n' {
                line_comment = false;
            }
            index += 1;
            continue;
        }
        if block_comment {
            if byte == b'*' && bytes.get(index + 1) == Some(&b'/') {
                block_comment = false;
                index += 2;
            } else {
                index += 1;
            }
            continue;
        }
        if let Some(delimiter) = quote {
            if byte == delimiter {
                if bytes.get(index + 1) == Some(&delimiter) {
                    index += 2;
                } else {
                    quote = None;
                    quote_backslash_escapes = false;
                    index += 1;
                }
            } else if byte == b'\\' && quote_backslash_escapes && matches!(delimiter, b'\'' | b'"')
            {
                index = (index + 2).min(bytes.len());
            } else {
                index += 1;
            }
            continue;
        }
        if byte == b'-'
            && bytes.get(index + 1) == Some(&b'-')
            && (postgres
                || bytes
                    .get(index + 2)
                    .is_none_or(|next| next.is_ascii_whitespace() || next.is_ascii_control()))
        {
            line_comment = true;
            index += 2;
            continue;
        }
        if byte == b'#' && !postgres {
            line_comment = true;
            index += 1;
            continue;
        }
        if byte == b'/' && bytes.get(index + 1) == Some(&b'*') {
            block_comment = true;
            index += 2;
            continue;
        }
        if matches!(byte, b'\'' | b'"' | b'`') {
            quote_backslash_escapes =
                !postgres || (byte == b'\'' && postgres_escape_string_at_bytes(bytes, index));
            quote = Some(byte);
            index += 1;
            continue;
        }
        if byte == b';' {
            return only_sql_trivia(&bytes[index + 1..], postgres);
        }
        index += 1;
    }
    quote.is_none() && !block_comment
}

pub(super) fn strip_sql_terminator(sql: &str, postgres: bool) -> String {
    let bytes = sql.as_bytes();
    let (mut index, mut quote, mut line_comment, mut block_comment) = (0, None, false, false);
    let mut quote_backslash_escapes = false;
    while index < bytes.len() {
        let byte = bytes[index];
        if line_comment {
            if byte == b'\n' {
                line_comment = false;
            }
            index += 1;
            continue;
        }
        if block_comment {
            if byte == b'*' && bytes.get(index + 1) == Some(&b'/') {
                block_comment = false;
                index += 2;
            } else {
                index += 1;
            }
            continue;
        }
        if let Some(delimiter) = quote {
            if byte == delimiter {
                if bytes.get(index + 1) == Some(&delimiter) {
                    index += 2;
                } else {
                    quote = None;
                    quote_backslash_escapes = false;
                    index += 1;
                }
            } else if byte == b'\\' && quote_backslash_escapes && matches!(delimiter, b'\'' | b'"')
            {
                index = (index + 2).min(bytes.len());
            } else {
                index += 1;
            }
            continue;
        }
        if byte == b'-'
            && bytes.get(index + 1) == Some(&b'-')
            && (postgres
                || bytes
                    .get(index + 2)
                    .is_none_or(|next| next.is_ascii_whitespace() || next.is_ascii_control()))
        {
            line_comment = true;
            index += 2;
            continue;
        }
        if byte == b'#' && !postgres {
            line_comment = true;
            index += 1;
            continue;
        }
        if byte == b'/' && bytes.get(index + 1) == Some(&b'*') {
            block_comment = true;
            index += 2;
            continue;
        }
        if matches!(byte, b'\'' | b'"' | b'`') {
            quote_backslash_escapes =
                !postgres || (byte == b'\'' && postgres_escape_string_at_bytes(bytes, index));
            quote = Some(byte);
            index += 1;
            continue;
        }
        if byte == b';' {
            return sql[..index].trim().to_owned();
        }
        index += 1;
    }
    sql.trim().to_owned()
}

fn postgres_escape_string_at_bytes(bytes: &[u8], quote_index: usize) -> bool {
    if quote_index == 0 || !matches!(bytes[quote_index - 1], b'e' | b'E') {
        return false;
    }
    quote_index == 1 || !is_sql_identifier_byte(bytes[quote_index - 2])
}

fn is_sql_identifier_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'$')
}

fn has_named_parameter(sql: &str, name: &str) -> bool {
    let bytes = sql.as_bytes();
    let (mut index, mut quote, mut line_comment, mut block_comment) = (0, None, false, false);
    while index < bytes.len() {
        let byte = bytes[index];
        if line_comment {
            if byte == b'\n' {
                line_comment = false;
            }
            index += 1;
            continue;
        }
        if block_comment {
            if byte == b'*' && bytes.get(index + 1) == Some(&b'/') {
                block_comment = false;
                index += 2;
            } else {
                index += 1;
            }
            continue;
        }
        if let Some(delimiter) = quote {
            if byte == delimiter {
                if bytes.get(index + 1) == Some(&delimiter) {
                    index += 2;
                } else {
                    quote = None;
                    index += 1;
                }
            } else if byte == b'\\' && matches!(delimiter, b'\'' | b'"') {
                index = (index + 2).min(bytes.len());
            } else {
                index += 1;
            }
            continue;
        }
        if byte == b'-' && bytes.get(index + 1) == Some(&b'-') {
            line_comment = true;
            index += 2;
            continue;
        }
        if byte == b'/' && bytes.get(index + 1) == Some(&b'*') {
            block_comment = true;
            index += 2;
            continue;
        }
        if matches!(byte, b'\'' | b'"' | b'`') {
            quote = Some(byte);
            index += 1;
            continue;
        }
        if byte == b':'
            && bytes.get(index.wrapping_sub(1)) != Some(&b':')
            && bytes.get(index + 1).is_some_and(u8::is_ascii_alphabetic)
        {
            let begin = index + 1;
            index = begin + 1;
            while bytes
                .get(index)
                .is_some_and(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
            {
                index += 1;
            }
            if &sql[begin..index] == name {
                return true;
            }
            continue;
        }
        index += 1;
    }
    false
}

fn only_sql_trivia(bytes: &[u8], postgres: bool) -> bool {
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index].is_ascii_whitespace() {
            index += 1;
        } else if bytes[index] == b'-'
            && bytes.get(index + 1) == Some(&b'-')
            && (postgres
                || bytes
                    .get(index + 2)
                    .is_none_or(|next| next.is_ascii_whitespace() || next.is_ascii_control()))
        {
            index += 2;
            while index < bytes.len() && bytes[index] != b'\n' {
                index += 1;
            }
        } else if bytes[index] == b'#' && !postgres {
            index += 1;
            while index < bytes.len() && bytes[index] != b'\n' {
                index += 1;
            }
        } else if bytes[index] == b'/' && bytes.get(index + 1) == Some(&b'*') {
            index += 2;
            let Some(end) = bytes[index..].windows(2).position(|pair| pair == b"*/") else {
                return false;
            };
            index += end + 2;
        } else {
            return false;
        }
    }
    true
}

fn print_query_result(result: &zelyra_database::QueryResult, format: &str) {
    match format {
        "json" => {
            let rows = result
                .rows
                .iter()
                .enumerate()
                .map(|(row_index, row)| {
                    let mut object = serde_json::Map::new();
                    for (column_index, value) in row.iter().enumerate() {
                        let null = result
                            .nulls
                            .get(row_index)
                            .and_then(|values| values.get(column_index))
                            .copied()
                            .unwrap_or(false);
                        let kind = result
                            .column_types
                            .get(column_index)
                            .copied()
                            .unwrap_or(zelyra_database::QueryColumnType::Text);
                        let json = if null {
                            Value::Null
                        } else {
                            query_cell_json(value, kind)
                        };
                        let name = result
                            .columns
                            .get(column_index)
                            .cloned()
                            .unwrap_or_else(|| format!("column{}", column_index + 1));
                        let mut unique_name = name.clone();
                        let mut suffix = 2;
                        while object.contains_key(&unique_name) {
                            unique_name = format!("{name}#{suffix}");
                            suffix += 1;
                        }
                        object.insert(unique_name, json);
                    }
                    Value::Object(object)
                })
                .collect::<Vec<_>>();
            println!("{}", Value::Array(rows));
        }
        "csv" => {
            print!("{}", format_query_csv(result));
        }
        _ => print_ascii_table(result),
    }
}

fn query_cell_json(value: &str, kind: zelyra_database::QueryColumnType) -> Value {
    use zelyra_database::QueryColumnType as T;
    match kind {
        T::Integer => value
            .parse::<i64>()
            .map_or_else(|_| Value::String(value.to_owned()), |v| json!(v)),
        T::Decimal | T::Float => serde_json::from_str::<serde_json::Number>(value)
            .map(Value::Number)
            .unwrap_or_else(|_| Value::String(value.to_owned())),
        T::Bool => match value {
            "1" | "true" | "TRUE" => Value::Bool(true),
            "0" | "false" | "FALSE" => Value::Bool(false),
            _ => Value::String(value.to_owned()),
        },
        T::Json => serde_json::from_str(value).unwrap_or_else(|_| Value::String(value.to_owned())),
        _ => Value::String(value.to_owned()),
    }
}

fn csv_field(value: &str) -> String {
    if value
        .bytes()
        .any(|byte| matches!(byte, b',' | b'"' | b'\r' | b'\n'))
    {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value.to_owned()
    }
}

fn format_query_csv(result: &zelyra_database::QueryResult) -> String {
    let mut output = String::new();
    output.push_str(
        &result
            .columns
            .iter()
            .map(|value| csv_field(value))
            .collect::<Vec<_>>()
            .join(","),
    );
    output.push_str("\r\n");
    for (row_index, row) in result.rows.iter().enumerate() {
        let fields = row
            .iter()
            .enumerate()
            .map(|(column_index, value)| {
                let is_null = result
                    .nulls
                    .get(row_index)
                    .and_then(|nulls| nulls.get(column_index))
                    .copied()
                    .unwrap_or(false);
                if is_null {
                    String::new()
                } else {
                    csv_field(value)
                }
            })
            .collect::<Vec<_>>();
        output.push_str(&fields.join(","));
        output.push_str("\r\n");
    }
    output
}

fn print_ascii_table(result: &zelyra_database::QueryResult) {
    let widths = (0..result.columns.len())
        .map(|column| {
            std::iter::once(result.columns[column].len())
                .chain(
                    result
                        .rows
                        .iter()
                        .enumerate()
                        .filter_map(|(row_index, row)| {
                            row.get(column).map(|value| {
                                if result
                                    .nulls
                                    .get(row_index)
                                    .and_then(|nulls| nulls.get(column))
                                    .copied()
                                    .unwrap_or(false)
                                {
                                    4
                                } else {
                                    value.chars().count()
                                }
                            })
                        }),
                )
                .max()
                .unwrap_or(0)
        })
        .collect::<Vec<_>>();
    let border = format!(
        "+{}+",
        widths
            .iter()
            .map(|width| "-".repeat(width + 2))
            .collect::<Vec<_>>()
            .join("+")
    );
    println!("{border}");
    print_table_row(&result.columns, &widths);
    println!("{border}");
    for (row_index, row) in result.rows.iter().enumerate() {
        let display_row = row
            .iter()
            .enumerate()
            .map(|(column_index, value)| {
                if result
                    .nulls
                    .get(row_index)
                    .and_then(|nulls| nulls.get(column_index))
                    .copied()
                    .unwrap_or(false)
                {
                    "NULL".to_owned()
                } else {
                    value.clone()
                }
            })
            .collect::<Vec<_>>();
        print_table_row(&display_row, &widths);
    }
    println!("{border}");
}

fn print_table_row(row: &[String], widths: &[usize]) {
    print!("|");
    for (index, width) in widths.iter().enumerate() {
        let value = row.get(index).map(String::as_str).unwrap_or("");
        print!(" {value:<width$} |", width = width);
    }
    println!();
}

pub(super) fn inspect_for_backend(
    backend: Backend,
    database_url: &str,
) -> Result<Schema, zelyra_database::DatabaseError> {
    match backend {
        Backend::Postgres => inspect_postgres(database_url),
        Backend::MariaDb => inspect_mariadb(database_url),
        Backend::Sqlite => inspect_sqlite(database_url),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn database_driver_diagnostics_redact_raw_and_encoded_credentials() {
        let url = "postgresql://app%20user:p%40ss%3Aword@127.0.0.1:5432/accounts";
        let error = zelyra_database::DatabaseError {
            message: "failed for app user with p@ss:word (postgresql://app%20user:p%40ss%3Aword@127.0.0.1:5432/accounts)".into(),
        };
        let safe = safe_database_error(&error, url);
        assert!(!safe.contains("app user"));
        assert!(!safe.contains("p@ss:word"));
        assert!(!safe.contains("p%40ss%3Aword"));
        assert!(safe.contains("[redacted]"));
    }

    #[test]
    fn mariadb_schema_permission_check_respects_grant_scope() {
        assert!(mariadb_schema_permissions_sufficient(
            "GRANT ALL PRIVILEGES ON `accounts`.* TO 'app'@'%';",
            "accounts"
        ));
        assert!(mariadb_schema_permissions_sufficient(
            "GRANT CREATE, ALTER ON *.* TO 'app'@'%';\nGRANT INDEX, REFERENCES ON `accounts`.* TO 'app'@'%';",
            "accounts"
        ));
        assert!(!mariadb_schema_permissions_sufficient(
            "GRANT ALL PRIVILEGES ON `other`.* TO 'app'@'%';",
            "accounts"
        ));
        assert!(!mariadb_schema_permissions_sufficient(
            "GRANT SELECT, CREATE, ALTER, INDEX, REFERENCES ON `accounts_archive`.* TO 'app'@'%';",
            "accounts"
        ));
    }

    fn migration_schema(columns: Vec<zelyra_database::Column>) -> Schema {
        Schema {
            database: Some(zelyra_database::DatabaseConfig {
                name: "main".into(),
                engine: "mariadb".into(),
                database: Some("zelyra_test".into()),
            }),
            tables: vec![zelyra_database::Table {
                name: "customers".into(),
                tenant_scope_column: None,
                columns,
                foreign_keys: Vec::new(),
                indexes: Vec::new(),
                uniques: Vec::new(),
            }],
        }
    }

    fn migration_id_column() -> zelyra_database::Column {
        zelyra_database::Column {
            name: "id".into(),
            sql_type: "BIGINT".into(),
            nullable: false,
            primary_key: true,
            auto: true,
            unique: false,
            default: None,
        }
    }

    #[test]
    fn unique_preflight_skips_only_new_nullable_columns_with_no_default() {
        let current = migration_schema(vec![migration_id_column()]);
        let index = zelyra_database::UniqueIndexPreflight {
            table: "customers".into(),
            columns: vec!["tenant_id".into(), "id".into()],
        };
        let nullable_added = migration_schema(vec![
            migration_id_column(),
            zelyra_database::Column {
                name: "tenant_id".into(),
                sql_type: "BIGINT".into(),
                nullable: true,
                primary_key: false,
                auto: false,
                unique: false,
                default: None,
            },
        ]);
        assert!(!unique_preflight_needs_existing_data_check(
            &index,
            &nullable_added,
            &current
        ));

        let required_added = migration_schema(vec![
            migration_id_column(),
            zelyra_database::Column {
                name: "tenant_id".into(),
                sql_type: "BIGINT".into(),
                nullable: false,
                primary_key: false,
                auto: false,
                unique: false,
                default: Some("1".into()),
            },
        ]);
        assert!(unique_preflight_needs_existing_data_check(
            &index,
            &required_added,
            &current
        ));

        let foreign_key = zelyra_database::ForeignKeyPreflight {
            table: "customers".into(),
            column: "tenant_id".into(),
            columns: vec!["tenant_id".into()],
            referenced_table: "tenants".into(),
            referenced_column: "id".into(),
            referenced_columns: vec!["id".into()],
            referenced_table_exists: true,
        };
        assert!(!foreign_key_preflight_needs_existing_data_check(
            &foreign_key,
            &nullable_added,
            &current
        ));
        assert!(foreign_key_preflight_needs_existing_data_check(
            &foreign_key,
            &required_added,
            &current
        ));
    }

    #[test]
    fn zero_downtime_plan_is_stable_and_splits_literal_backfill_into_three_phases() {
        let current = migration_schema(vec![migration_id_column()]);
        let desired = migration_schema(vec![
            migration_id_column(),
            zelyra_database::Column {
                name: "status".into(),
                sql_type: "VARCHAR(60)".into(),
                nullable: false,
                primary_key: false,
                auto: false,
                unique: false,
                default: Some("'active'".into()),
            },
        ]);
        let schema_diff = diff(&desired, &current);
        let first = zero_downtime_plan_json(&desired, &current, &schema_diff);
        let second = zero_downtime_plan_json(&desired, &current, &schema_diff);

        assert_eq!(first, second);
        assert_eq!(first["format"], "zelyra.zero-downtime-plan/v1");
        assert_eq!(first["execution"], "planning_only");
        assert!(first["unsupported"].as_array().unwrap().is_empty());
        assert_eq!(first["phases"][0]["name"], "expand");
        assert!(first["phases"][0]["actions"][0]["sql"]
            .as_str()
            .unwrap()
            .contains("ADD COLUMN IF NOT EXISTS `status` VARCHAR(60) NULL"));
        assert_eq!(first["phases"][1]["name"], "backfill");
        assert_eq!(
            first["phases"][1]["actions"][0]["batch_size"],
            ZERO_DOWNTIME_BATCH_SIZE
        );
        assert_eq!(first["phases"][1]["actions"][0]["idempotent"], true);
        assert!(first["phases"][1]["actions"][0]["sql"]
            .as_str()
            .unwrap()
            .contains("ORDER BY `id` LIMIT 500"));
        assert_eq!(first["phases"][2]["name"], "contract");
        assert!(first["plan_id"].as_str().unwrap().starts_with("sha256:"));

        let mut postgres_current = current.clone();
        postgres_current.database.as_mut().unwrap().engine = "postgres".into();
        let mut postgres_desired = desired.clone();
        postgres_desired.database.as_mut().unwrap().engine = "postgres".into();
        let postgres_diff = diff(&postgres_desired, &postgres_current);
        let postgres_plan =
            zero_downtime_plan_json(&postgres_desired, &postgres_current, &postgres_diff);
        assert!(postgres_plan["unsupported"].as_array().unwrap().is_empty());
        assert!(postgres_plan["phases"][1]["actions"][0]["sql"]
            .as_str()
            .unwrap()
            .contains("FOR UPDATE SKIP LOCKED"));
        assert_eq!(
            postgres_plan["application_compatibility"]["versions_checked"],
            false
        );
    }

    #[test]
    fn zero_downtime_plan_fails_closed_for_expression_defaults_and_unsupported_backends() {
        let current = migration_schema(vec![migration_id_column()]);
        let expression_default = migration_schema(vec![
            migration_id_column(),
            zelyra_database::Column {
                name: "created_at".into(),
                sql_type: "DATETIME(6)".into(),
                nullable: false,
                primary_key: false,
                auto: false,
                unique: false,
                default: Some("CURRENT_TIMESTAMP(6)".into()),
            },
        ]);
        let expression_plan = zero_downtime_plan_json(
            &expression_default,
            &current,
            &diff(&expression_default, &current),
        );
        assert_eq!(
            expression_plan["phases"][1]["actions"]
                .as_array()
                .unwrap()
                .len(),
            0
        );
        assert!(
            expression_plan["unsupported"].as_array().unwrap()[0]["reason"]
                .as_str()
                .unwrap()
                .contains("deterministic SQL literal")
        );

        let mut sqlite = current.clone();
        sqlite.database.as_mut().unwrap().engine = "sqlite".into();
        let sqlite_plan = zero_downtime_plan_json(&sqlite, &sqlite, &diff(&sqlite, &sqlite));
        assert!(sqlite_plan["unsupported"].as_array().unwrap()[0]["reason"]
            .as_str()
            .unwrap()
            .contains("only for MariaDB and PostgreSQL"));

        let mut mysql = current.clone();
        mysql.database.as_mut().unwrap().engine = "mysql".into();
        let mysql_plan = zero_downtime_plan_json(&mysql, &mysql, &diff(&mysql, &mysql));
        assert!(mysql_plan["unsupported"].as_array().unwrap()[0]["reason"]
            .as_str()
            .unwrap()
            .contains("only for MariaDB and PostgreSQL"));

        let optional_with_default = migration_schema(vec![
            migration_id_column(),
            zelyra_database::Column {
                name: "nickname".into(),
                sql_type: "VARCHAR(60)".into(),
                nullable: true,
                primary_key: false,
                auto: false,
                unique: false,
                default: Some("'guest'".into()),
            },
        ]);
        let optional_plan = zero_downtime_plan_json(
            &optional_with_default,
            &current,
            &diff(&optional_with_default, &current),
        );
        assert!(
            optional_plan["unsupported"].as_array().unwrap()[0]["reason"]
                .as_str()
                .unwrap()
                .contains("optional column with a default")
        );
    }

    #[test]
    fn zero_downtime_plan_reconstructs_interrupted_expand_and_contract_states() {
        let current = migration_schema(vec![migration_id_column()]);
        let desired = migration_schema(vec![
            migration_id_column(),
            zelyra_database::Column {
                name: "status".into(),
                sql_type: "VARCHAR(60)".into(),
                nullable: false,
                primary_key: false,
                auto: false,
                unique: false,
                default: Some("'active'".into()),
            },
        ]);
        let plan = zero_downtime_plan_json(&desired, &current, &diff(&desired, &current));
        let expand_prefixes = expected_expand_schema_prefixes(&desired, &plan).unwrap();
        assert_eq!(expand_prefixes.len(), 2);
        assert_eq!(
            schema_fingerprint(&expand_prefixes[0]),
            plan["from_schema_sha256"]
        );
        assert!(expand_prefixes[1].tables[0].columns[1].nullable);
        assert_eq!(expand_prefixes[1].tables[0].columns[1].default, None);

        let contract_prefixes = expected_contract_schema_prefixes(&desired, &plan).unwrap();
        assert_eq!(contract_prefixes.len(), 2);
        assert!(contract_prefixes[0].tables[0].columns[1].nullable);
        assert!(!contract_prefixes[1].tables[0].columns[1].nullable);
        assert_eq!(
            contract_prefixes[1].tables[0].columns[1].default.as_deref(),
            Some("'active'")
        );
    }

    #[test]
    fn accepts_one_statement_with_trailing_semicolon_and_quoted_semicolons() {
        assert!(single_sql_statement(
            "SELECT ';' AS value; -- trailing comment",
            false
        ));
        assert!(single_sql_statement("SELECT 1 /* ; */;", false));
        assert!(!single_sql_statement("SELECT 1; DROP TABLE users", false));
        assert!(single_sql_statement("SELECT 1 # ; hidden\n", false));
        assert!(single_sql_statement("SELECT pg_sleep--hidden\n(30)", true));
    }

    #[test]
    fn default_query_allowlist_is_read_oriented() {
        assert!(read_only_statement("SELECT 1", false));
        assert!(read_only_statement(
            "WITH rows AS (SELECT 1) SELECT * FROM rows",
            false
        ));
        assert!(read_only_statement("SHOW TABLES", false));
        assert!(!read_only_statement("DELETE FROM users", false));
        assert!(!read_only_statement(
            "UPDATE users SET active = false",
            false
        ));
        assert!(!read_only_statement(
            "SELECT id FROM users FOR UPDATE",
            false
        ));
        assert!(!read_only_statement("SELECT GET_LOCK('name', 0)", false));
        assert!(!read_only_statement("SELECT @value := 1", false));
        assert!(!read_only_statement(
            "SELECT SLEEP/* hidden gap */ (1)",
            false
        ));
        assert!(!read_only_statement(
            "SELECT LOAD_FILE/**/('/etc/passwd')",
            false
        ));
        assert!(!read_only_statement("SELECT /*!80000 SLEEP(1) */ 1", false));
        let escaped = r#"SELECT 'a\'b' AS x, SLEEP(30)"#;
        assert!(single_sql_statement(escaped, false));
        assert!(!read_only_statement(escaped, false));
        assert!(read_only_statement("SELECT 'customer\\'s name'", false));
        assert!(!read_only_statement(
            r#"SELECT 'a\\'b' AS x, SLEEP(30)"#,
            false
        ));
        assert!(!read_only_statement(
            r#"SELECT "a\"b" AS x, SLEEP(30)"#,
            false
        ));
        assert!(read_only_statement(r#"SELECT 'a\\' AS x"#, false));
        assert!(!read_only_statement(
            r#"SELECT 'a\\' AS x, SLEEP(30)"#,
            false
        ));
        assert!(!read_only_statement(
            r#"SELECT "a\\" AS x, SLEEP(30)"#,
            false
        ));
        assert!(!read_only_statement(
            "SELECT pg_notify('channel', 'payload')",
            true
        ));
        assert!(!read_only_statement(
            "SELECT pg_advisory_lock_shared(1)",
            true
        ));
        assert!(!read_only_statement("SELECT pg_sleep--hidden\n(30)", true));
        assert!(!read_only_statement("SELECT SLEEP# hidden\n(30)", false));
        assert!(!read_only_statement(
            "SELECT * FROM dblink('remote', 'DELETE FROM customers') AS result(id INT)",
            true
        ));
        assert!(!read_only_statement("SELECT LAST_INSERT_ID(123)", false));
        assert!(!read_only_statement(
            "SELECT \"pg_notify\"('channel', 'payload')",
            true
        ));
        assert!(!read_only_statement(
            "SELECT document #>> '{}' FROM items WHERE pg_notify('channel', 'payload') IS NULL",
            true
        ));
        assert!(read_only_statement(
            "SELECT 'SLEEP(1)' AS harmless_text",
            false
        ));
        assert!(transactional_dml_statement("INSERT INTO users VALUES (1)"));
        assert!(!transactional_dml_statement("DROP TABLE users"));
    }

    #[test]
    fn tenant_parameter_detection_ignores_sql_literals_and_comments() {
        assert!(has_named_parameter(
            "SELECT * FROM t WHERE tenant_id = :tenant_id",
            "tenant_id"
        ));
        assert!(!has_named_parameter("SELECT ':tenant_id'", "tenant_id"));
        assert!(!has_named_parameter(
            "SELECT 1 -- :tenant_id\n",
            "tenant_id"
        ));
        assert!(!has_named_parameter("SELECT 1::integer", "tenant_id"));
    }

    #[test]
    fn limit_wrapper_removes_only_the_statement_terminator() {
        assert_eq!(
            strip_sql_terminator("SELECT ';' AS value; -- done", false),
            "SELECT ';' AS value"
        );
    }

    #[test]
    fn csv_fields_follow_rfc4180_quoting_rules() {
        assert_eq!(csv_field("simple"), "simple");
        assert_eq!(csv_field("a,b"), "\"a,b\"");
        assert_eq!(csv_field("a\"b"), "\"a\"\"b\"");
        assert_eq!(csv_field("a\nb"), "\"a\nb\"");
    }

    #[test]
    fn csv_output_uses_crlf_and_represents_sql_null_as_empty() {
        let result = zelyra_database::QueryResult {
            columns: vec!["name".into(), "note".into()],
            rows: vec![vec!["a,b".into(), "\\N".into()]],
            nulls: vec![vec![false, true]],
            column_types: Vec::new(),
        };
        assert_eq!(format_query_csv(&result), "name,note\r\n\"a,b\",\r\n");
    }

    #[test]
    fn json_values_retain_scalar_types_and_text() {
        assert_eq!(
            query_cell_json("1", zelyra_database::QueryColumnType::Integer),
            json!(1)
        );
        assert_eq!(
            query_cell_json("12.50", zelyra_database::QueryColumnType::Decimal),
            serde_json::from_str::<Value>("12.50").unwrap()
        );
        assert_eq!(
            query_cell_json("hello", zelyra_database::QueryColumnType::Text),
            json!("hello")
        );
    }
}
