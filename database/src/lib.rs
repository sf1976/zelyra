use mysql::prelude::Queryable;
use mysql::{Conn, OptsBuilder, SslOpts, Value};
use r2d2::{ManageConnection, Pool};
use r2d2_postgres::postgres::config::{Host as PostgresHost, SslMode};
use r2d2_postgres::postgres::{
    fallible_iterator::FallibleIterator,
    types::{ToSql as PostgresToSql, Type as PostgresType},
    Client as PostgresClient, Config as PostgresConfig, NoTls,
};
use r2d2_postgres::PostgresConnectionManager;
use sha2::{Digest, Sha256};
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::env;
use std::fmt;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::str::FromStr;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};
use zelyra_ast::*;

mod advisory;
pub use advisory::{mariadb_advisory_lock_name, with_mariadb_advisory_transaction};
mod decision;
pub use decision::{
    with_advisory_decision_transaction, with_decision_transaction, with_rollback_transaction,
    DecisionTransaction,
};
pub mod inbox;
mod numeric;
pub mod outbox;
pub mod privacy_retention;
pub mod sql;
pub mod storage_transfers;
mod temporal;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DatabaseConfig {
    pub name: String,
    pub engine: String,
    pub database: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Schema {
    pub database: Option<DatabaseConfig>,
    pub tables: Vec<Table>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Table {
    pub name: String,
    /// Logical tenant scope metadata; it does not alter generated DDL.
    pub tenant_scope_column: Option<String>,
    pub columns: Vec<Column>,
    pub foreign_keys: Vec<ForeignKey>,
    pub indexes: Vec<Index>,
    pub uniques: Vec<Index>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Column {
    pub name: String,
    pub sql_type: String,
    pub nullable: bool,
    pub primary_key: bool,
    pub auto: bool,
    pub unique: bool,
    pub default: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForeignKey {
    pub name: Option<String>,
    /// First source column, retained for compatibility with existing callers.
    pub column: String,
    /// Additional source columns for composite foreign keys. Empty for a
    /// single-column key; otherwise `column` is the first entry.
    pub columns: Vec<String>,
    pub referenced_table: String,
    /// First target column, retained for compatibility with existing callers.
    pub referenced_column: String,
    /// Additional target columns for composite foreign keys. Empty for a
    /// single-column key; otherwise `referenced_column` is the first entry.
    pub referenced_columns: Vec<String>,
    pub on_delete: ReferentialAction,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Index {
    pub name: String,
    pub columns: Vec<String>,
    pub unique: bool,
    pub constraint_owned: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SchemaError {
    pub message: String,
    pub span: Span,
}

impl fmt::Display for SchemaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.message)
    }
}

pub fn build_schema(program: &Program) -> Result<Schema, Vec<SchemaError>> {
    let mut errors = Vec::new();
    if program.databases.len() > 1 {
        errors.push(SchemaError {
            message: "only one database definition is supported per project graph; the runtime uses a single project-wide DATABASE_URL connection".into(),
            span: program.databases[1].span,
        });
    }
    let backend = program
        .databases
        .first()
        .map(|database| Backend::from_engine(&database.engine));
    if let Some(Err(error)) = &backend {
        let database = program.databases.first().expect("backend has a database");
        errors.push(SchemaError {
            message: error.message.clone(),
            span: database.span,
        });
    }
    let backend = backend.and_then(Result::ok).unwrap_or(Backend::MariaDb);
    let mut table_names = HashSet::new();
    for table in &program.tables {
        if let Some(limit) = identifier_limit(backend).filter(|limit| table.name.len() > *limit) {
            errors.push(SchemaError {
                message: format!(
                    "table identifier `{}` exceeds the {}-byte {} limit",
                    table.name,
                    limit,
                    backend.name()
                ),
                span: table.span,
            });
        }
        if !table_names.insert(table.name.clone()) {
            errors.push(SchemaError {
                message: format!("duplicate table definition {}", table.name),
                span: table.span,
            });
        }
    }
    let mut tables = Vec::new();
    for table in &program.tables {
        let mut column_names = HashSet::new();
        let mut column_storage_names = HashMap::new();
        let mut columns = Vec::new();
        let mut foreign_keys = Vec::new();
        for definition in &table.columns {
            if !column_names.insert(definition.name.clone()) {
                errors.push(SchemaError {
                    message: format!(
                        "duplicate column {} in table {}",
                        definition.name, table.name
                    ),
                    span: definition.span,
                });
                continue;
            }
            if definition.auto_sequence.is_some() && backend == Backend::Sqlite {
                errors.push(SchemaError {
                    message: "auto_sequence is not supported by the SQLite backend; use MariaDB or PostgreSQL".into(),
                    span: definition.span,
                });
                continue;
            }
            if let Some(format) = definition.auto_sequence.as_deref() {
                if resolved_sequence_format(format).is_none() {
                    errors.push(SchemaError {
                        message: "auto_sequence format must contain exactly one `{0001}`-style counter token and may contain `{year}`".into(),
                        span: definition.span,
                    });
                    continue;
                }
                if definition.length.is_some_and(|limit| {
                    sequence_format_output_length(format)
                        .is_none_or(|length| length > limit as usize)
                }) {
                    errors.push(SchemaError {
                        message: "auto_sequence's maximum formatted value does not fit the String column length".into(),
                        span: definition.span,
                    });
                    continue;
                }
                let sequence_type = resolve_type(&definition.ty, &program.types);
                let sequence_type = match sequence_type {
                    Type::Option(inner) => *inner,
                    other => other,
                };
                if sequence_type != Type::String {
                    errors.push(SchemaError {
                        message: "auto_sequence is supported only on String columns".into(),
                        span: definition.span,
                    });
                    continue;
                }
            }
            let resolved = resolve_type(&definition.ty, &program.types);
            let resolved_inner = match &resolved {
                Type::Option(inner) => inner.as_ref(),
                other => other,
            };
            if matches!(resolved_inner, Type::Unknown) {
                errors.push(SchemaError {
                    message: "cyclic or unresolved database column type alias".into(),
                    span: definition.span,
                });
                continue;
            }
            if contains_function_type(&definition.ty, &program.types, &mut HashSet::new()) {
                errors.push(SchemaError {
                    message: format!(
                        "function values cannot be stored in database column {}.{}",
                        table.name, definition.name
                    ),
                    span: definition.span,
                });
                continue;
            }
            if contains_applied_type(&definition.ty) {
                errors.push(SchemaError {
                    message: format!(
                        "generic user-defined types cannot be stored in database column {}.{} yet",
                        table.name, definition.name
                    ),
                    span: definition.span,
                });
                continue;
            }
            if let Some((precision, scale)) = definition.decimal_precision {
                if resolved_inner != &Type::Decimal
                    || !(1..=39).contains(&precision)
                    || scale >= precision
                    || scale > 9
                {
                    errors.push(SchemaError {
                        message: "fixed-point column precision must be 1 to 39, with a scale from 0 to 9 smaller than precision, on a Decimal column".into(),
                        span: definition.span,
                    });
                    continue;
                }
            }
            if let Type::Named(name) = &definition.ty {
                let known_named_type = ["Id", "Email", "Url", "Uuid", "Money", "FileRef"]
                    .contains(&name.as_str())
                    || program
                        .types
                        .iter()
                        .any(|type_definition| type_definition.name == *name);
                if table_for_type(name, &table_names).is_none() && !known_named_type {
                    errors.push(SchemaError {
                        message: format!(
                            "unknown column type or relation target {} for {}.{}",
                            name, table.name, definition.name
                        ),
                        span: definition.span,
                    });
                    continue;
                }
            }
            if let Some(text_storage) = definition.text_storage {
                if resolved_inner != &Type::String || definition.length.is_some() {
                    errors.push(SchemaError {
                        message: "`text_storage` requires an unbounded String column".into(),
                        span: definition.span,
                    });
                }
                if backend == Backend::MariaDb
                    && matches!(
                        text_storage,
                        zelyra_ast::TextStorage::MediumText | zelyra_ast::TextStorage::LongText
                    )
                    && (definition.unique
                        || definition.unique_within_tenant
                        || definition.primary_key
                        || definition.auto_sequence.is_some())
                {
                    errors.push(SchemaError {
                        message: "MariaDB MEDIUMTEXT/LONGTEXT columns cannot be used as ordinary or unique indexed columns".into(),
                        span: definition.span,
                    });
                }
            }
            let unsigned_storage_supported = match resolved_inner {
                Type::UInt => true,
                Type::Named(name) => name == "Id" || table_for_type(name, &table_names).is_some(),
                _ => false,
            };
            if definition.unsigned_storage.is_some() && !unsigned_storage_supported {
                errors.push(SchemaError {
                    message: "`unsigned_storage` requires a UInt, Id, or table-relation column"
                        .into(),
                    span: definition.span,
                });
            }
            if definition.auto
                && resolve_type(&definition.ty, &program.types) == Type::Named("Id".into())
                && definition
                    .unsigned_storage
                    .is_some_and(|storage| storage != zelyra_ast::UnsignedStorage::BigInt)
            {
                errors.push(SchemaError {
                    message: "auto-incrementing Id columns require `unsigned_storage bigint`"
                        .into(),
                    span: definition.span,
                });
            }
            let (default_storage_name, sql_type, inferred_relation) =
                column_mapping(definition, &table_names, &program.types, backend);
            let relation = if let Some(target_name) = definition.references.as_deref() {
                if inferred_relation.is_some() {
                    errors.push(SchemaError {
                        message: format!(
                            "column {}.{} cannot combine a relation type with an explicit `references` target",
                            table.name, definition.name
                        ),
                        span: definition.span,
                    });
                    None
                } else if !table_names.contains(target_name) {
                    errors.push(SchemaError {
                        message: format!(
                            "reference target {target_name} for column {}.{} does not exist",
                            table.name, definition.name
                        ),
                        span: definition.span,
                    });
                    None
                } else {
                    let source_type = resolve_type(&definition.ty, &program.types);
                    let source_type = match source_type {
                        Type::Option(inner) => *inner,
                        other => other,
                    };
                    let target_id_is_primary = program
                        .tables
                        .iter()
                        .find(|candidate| candidate.name == target_name)
                        .is_some_and(|candidate| {
                            candidate
                                .columns
                                .iter()
                                .any(|column| column.name == "id" && column.primary_key)
                        });
                    if source_type != Type::Named("Id".into()) || !target_id_is_primary {
                        errors.push(SchemaError {
                            message: format!(
                                "reference {}.{} -> {target_name}.id requires an ID-typed source and an `id` primary key",
                                table.name, definition.name
                            ),
                            span: definition.span,
                        });
                        None
                    } else {
                        Some(target_name.to_owned())
                    }
                }
            } else {
                inferred_relation
            };
            let storage_name = definition
                .storage_name
                .as_deref()
                .unwrap_or(&default_storage_name)
                .to_owned();
            if !is_portable_column_identifier(&storage_name) {
                errors.push(SchemaError {
                    message: format!(
                        "database storage name `{storage_name}` for {}.{} must be a portable identifier",
                        table.name, definition.name
                    ),
                    span: definition.span,
                });
                continue;
            }
            if columns
                .iter()
                .any(|column: &Column| column.name == storage_name)
            {
                errors.push(SchemaError {
                    message: format!(
                        "duplicate database storage column `{storage_name}` in table {}",
                        table.name
                    ),
                    span: definition.span,
                });
                continue;
            }
            column_storage_names.insert(definition.name.clone(), storage_name.clone());
            let nullable = !definition.required && !definition.primary_key && !definition.auto;
            if let Some(action) = definition.on_delete {
                if relation.is_none() {
                    errors.push(SchemaError {
                        message:
                            "`on_delete` is valid only for a column that references another table"
                                .into(),
                        span: definition.span,
                    });
                }
                if action == ReferentialAction::SetNull && !nullable {
                    errors.push(SchemaError {
                        message: "`on_delete set_null` requires a nullable relation column".into(),
                        span: definition.span,
                    });
                }
                if action == ReferentialAction::SetDefault && definition.default.is_none() {
                    errors.push(SchemaError {
                        message: "`on_delete set_default` requires a column default".into(),
                        span: definition.span,
                    });
                }
                if action == ReferentialAction::SetDefault && backend == Backend::MariaDb {
                    errors.push(SchemaError {
                        message: "MariaDB does not support `ON DELETE SET DEFAULT`".into(),
                        span: definition.span,
                    });
                }
            }
            if let Some(limit) =
                identifier_limit(backend).filter(|limit| storage_name.len() > *limit)
            {
                errors.push(SchemaError {
                    message: format!(
                        "column identifier `{storage_name}` exceeds the {limit}-byte {} limit",
                        backend.name()
                    ),
                    span: definition.span,
                });
                continue;
            }
            if let Some(relation) = relation {
                if definition
                    .unsigned_storage
                    .is_some_and(|storage| storage != zelyra_ast::UnsignedStorage::BigInt)
                {
                    errors.push(SchemaError {
                        message: "table relations currently require `unsigned_storage bigint` to match the target Id".into(),
                        span: definition.span,
                    });
                }
                if !table_names.contains(&relation) {
                    errors.push(SchemaError {
                        message: format!(
                            "relation target {} for column {} does not exist",
                            relation, definition.name
                        ),
                        span: definition.span,
                    });
                } else {
                    let target_table = program.tables.iter().find(|target| target.name == relation);
                    let target_id_storage = target_table.and_then(|target| {
                        target
                            .columns
                            .iter()
                            .find(|column| column.name == "id" && column.primary_key)
                            .and_then(|column| column.unsigned_storage)
                    });
                    if target_id_storage != definition.unsigned_storage
                        && (target_id_storage.is_some() || definition.unsigned_storage.is_some())
                    {
                        errors.push(SchemaError {
                            message: format!(
                                "relation {}.{} must use the same `unsigned_storage` as {}.id",
                                table.name, definition.name, relation
                            ),
                            span: definition.span,
                        });
                    }
                    let target_scope = target_table.and_then(|target| target.tenant_scope.as_ref());
                    let matching_scope_types =
                        table.tenant_scope.as_ref().zip(target_scope).is_some_and(
                            |(source, target)| {
                                // Keep this comparison nominal. Resolving two
                                // distinct domain aliases down to `Id` here
                                // would erase the tenant identity boundary.
                                source.tenant_type == target.tenant_type
                            },
                        );
                    if table.tenant_scope.is_some() && target_scope.is_some() {
                        if !matching_scope_types {
                            errors.push(SchemaError {
                                message: format!(
                                    "tenant-scoped relation {}.{} connects incompatible tenant identity types",
                                    table.name, definition.name
                                ),
                                span: definition.span,
                            });
                        }
                        if definition.on_delete == Some(ReferentialAction::SetNull) {
                            errors.push(SchemaError {
                                message: "`on_delete set_null` cannot be used for a tenant-scoped relation because it would also null the required tenant key".into(),
                                span: definition.span,
                            });
                        }
                    }
                    let source_scope_column = table
                        .tenant_scope
                        .as_ref()
                        .filter(|_| matching_scope_types)
                        .and_then(|scope| {
                            table
                                .columns
                                .iter()
                                .find(|column| column.name == scope.column)
                                .map(|column| {
                                    column
                                        .storage_name
                                        .clone()
                                        .unwrap_or_else(|| scope.column.clone())
                                })
                        });
                    let mut columns = Vec::new();
                    let mut referenced_columns = Vec::new();
                    if let (Some(tenant_column), Some(target_scope)) =
                        (source_scope_column, target_scope)
                    {
                        columns.push(tenant_column);
                        columns.push(storage_name.clone());
                        let target_scope = target_table
                            .and_then(|table| {
                                table
                                    .columns
                                    .iter()
                                    .find(|column| column.name == target_scope.column)
                                    .map(|column| {
                                        column
                                            .storage_name
                                            .clone()
                                            .unwrap_or_else(|| target_scope.column.clone())
                                    })
                            })
                            .unwrap_or_else(|| target_scope.column.clone());
                        referenced_columns.push(target_scope);
                        referenced_columns.push("id".into());
                    }
                    let tenant_scoped_relation = !columns.is_empty();
                    foreign_keys.push(ForeignKey {
                        name: Some(generated_identifier(
                            &format!("fk_{}_{}", table.name, storage_name),
                            backend,
                        )),
                        column: storage_name.clone(),
                        columns,
                        referenced_table: relation,
                        referenced_column: "id".into(),
                        referenced_columns,
                        on_delete: definition.on_delete.unwrap_or_else(|| {
                            if tenant_scoped_relation {
                                ReferentialAction::Restrict
                            } else {
                                ReferentialAction::default()
                            }
                        }),
                    });
                }
            }
            let default = definition
                .default
                .as_ref()
                .map(|value| default_sql_for_column(value, definition.decimal_precision))
                .or_else(|| {
                    (definition.auto && matches!(definition.ty, Type::Timestamp))
                        .then(|| "CURRENT_TIMESTAMP".into())
                });
            let default = default.map(|value| {
                if value == "CURRENT_TIMESTAMP"
                    && matches!(sql_type.as_str(), "DATETIME(3)" | "TIMESTAMPTZ(3)")
                {
                    "CURRENT_TIMESTAMP(3)".into()
                } else {
                    value
                }
            });
            columns.push(Column {
                name: storage_name,
                sql_type,
                nullable,
                primary_key: definition.primary_key,
                auto: definition.auto,
                unique: definition.unique,
                default,
            });
        }
        let storage_names = columns
            .iter()
            .map(|column| column.name.clone())
            .collect::<HashSet<_>>();
        let indexes = table
            .indexes
            .iter()
            .filter_map(|index| {
                build_index(
                    table,
                    index,
                    false,
                    &storage_names,
                    &columns,
                    &mut errors,
                    backend,
                )
            })
            .collect();
        let mut uniques: Vec<Index> = table
            .uniques
            .iter()
            .filter_map(|index| {
                build_index(
                    table,
                    index,
                    true,
                    &storage_names,
                    &columns,
                    &mut errors,
                    backend,
                )
            })
            .collect();
        for definition in table
            .columns
            .iter()
            .filter(|definition| definition.unique_within_tenant)
        {
            let Some(scope) = table.tenant_scope.as_ref() else {
                errors.push(SchemaError {
                    message: "`unique within tenant` requires a table declared with `scoped by`"
                        .into(),
                    span: definition.span,
                });
                continue;
            };
            if definition.unique {
                errors.push(SchemaError {
                    message: "a column cannot be both globally `unique` and `unique within tenant`"
                        .into(),
                    span: definition.span,
                });
                continue;
            }
            if scope.column == definition.name {
                errors.push(SchemaError {
                    message: "the tenant scope column cannot be `unique within tenant`".into(),
                    span: definition.span,
                });
                continue;
            }
            let (Some(tenant_column), Some(value_column)) = (
                column_storage_names.get(&scope.column),
                column_storage_names.get(&definition.name),
            ) else {
                errors.push(SchemaError {
                    message: "`unique within tenant` requires both the tenant scope column and constrained column to be declared".into(),
                    span: definition.span,
                });
                continue;
            };
            let columns = vec![tenant_column.clone(), value_column.clone()];
            if !uniques.iter().any(|index: &Index| index.columns == columns) {
                uniques.push(Index {
                    name: generated_identifier(
                        &format!("uq_{}_tenant_{}", table.name, value_column),
                        backend,
                    ),
                    columns,
                    unique: true,
                    constraint_owned: true,
                });
            }
        }
        if table.is_ledger {
            let has_debit = table.columns.iter().any(|column| column.name == "debit");
            let has_credit = table.columns.iter().any(|column| column.name == "credit");
            if !has_debit || !has_credit {
                errors.push(SchemaError {
                    message: format!(
                        "ledger `{}` must declare both `debit` and `credit` columns",
                        table.name
                    ),
                    span: table.span,
                });
            }
        }
        if table.is_auditable {
            let ts_type = match backend {
                Backend::MariaDb => "DATETIME(3)",
                Backend::Postgres => "TIMESTAMPTZ",
                Backend::Sqlite => "TEXT",
            };
            let id_type = match backend {
                Backend::MariaDb => "BIGINT",
                Backend::Postgres => "BIGINT",
                Backend::Sqlite => "INTEGER",
            };
            for (name, sql_type, nullable) in [
                ("valid_from", ts_type, false),
                ("valid_to", ts_type, true),
                ("recorded_at", ts_type, false),
                ("recorded_by", id_type, true),
            ] {
                if !columns.iter().any(|column| column.name == name) {
                    columns.push(Column {
                        name: name.into(),
                        sql_type: sql_type.into(),
                        nullable,
                        primary_key: false,
                        auto: false,
                        unique: false,
                        default: None,
                    });
                }
            }
        }
        tables.push(Table {
            name: table.name.clone(),
            tenant_scope_column: table
                .tenant_scope
                .as_ref()
                .map(|scope| scope.column.clone()),
            columns,
            foreign_keys,
            indexes,
            uniques,
        });
        validate_table_state_machines(table, &program.types, &mut errors);
    }
    let needs_number_sequences = program
        .tables
        .iter()
        .flat_map(|table| &table.columns)
        .any(|column| column.auto_sequence.is_some());
    if needs_number_sequences && table_names.contains("_zelyra_number_sequences") {
        errors.push(SchemaError {
            message: "`_zelyra_number_sequences` is reserved for Zelyra's automatic number series"
                .into(),
            span: program
                .tables
                .iter()
                .find(|table| table.name == "_zelyra_number_sequences")
                .map_or(Span::default(), |table| table.span),
        });
    }
    if errors.is_empty() {
        ensure_tenant_reference_keys(&mut tables, backend);
        if needs_number_sequences {
            let series_table = "_zelyra_number_sequences";
            tables.push(Table {
                name: series_table.into(),
                tenant_scope_column: None,
                columns: vec![
                    Column {
                        name: "series_key".into(),
                        sql_type: match backend {
                            Backend::MariaDb => "VARCHAR(191)",
                            Backend::Postgres => "VARCHAR(255)",
                            Backend::Sqlite => "TEXT",
                        }
                        .into(),
                        nullable: false,
                        primary_key: false,
                        auto: false,
                        unique: false,
                        default: None,
                    },
                    Column {
                        name: "scope_key".into(),
                        sql_type: match backend {
                            Backend::MariaDb => "VARCHAR(191)",
                            Backend::Postgres => "VARCHAR(255)",
                            Backend::Sqlite => "TEXT",
                        }
                        .into(),
                        nullable: false,
                        primary_key: false,
                        auto: false,
                        unique: false,
                        default: None,
                    },
                    Column {
                        name: "next_value".into(),
                        sql_type: match backend {
                            Backend::MariaDb => "BIGINT",
                            Backend::Postgres => "BIGINT",
                            Backend::Sqlite => "INTEGER",
                        }
                        .into(),
                        nullable: false,
                        primary_key: false,
                        auto: false,
                        unique: false,
                        default: None,
                    },
                ],
                foreign_keys: Vec::new(),
                indexes: Vec::new(),
                uniques: vec![Index {
                    name: "uq_zelyra_number_series_scope".into(),
                    columns: vec!["series_key".into(), "scope_key".into()],
                    unique: true,
                    constraint_owned: true,
                }],
            });
        }
        Ok(Schema {
            database: program.databases.first().map(|database| DatabaseConfig {
                name: database.name.clone(),
                engine: database.engine.clone(),
                database: database.database.clone(),
            }),
            tables,
        })
    } else {
        Err(errors)
    }
}

/// Accepts literal text plus `{year}` and exactly one zero-padded counter
/// token such as `{0001}`. Keeping this grammar small makes allocation
/// deterministic and avoids runtime formatting mini-languages.
fn resolved_sequence_format(format: &str) -> Option<usize> {
    let mut rest = format;
    let mut counter_width = None;
    while let Some(open) = rest.find('{') {
        if rest[..open].contains('}') {
            return None;
        }
        rest = &rest[open + 1..];
        let close = rest.find('}')?;
        let token = &rest[..close];
        if token == "year" {
            // Year can appear at most once to avoid surprising duplicate data.
        } else if !token.is_empty()
            && token.as_bytes().last() == Some(&b'1')
            && token.as_bytes()[..token.len() - 1]
                .iter()
                .all(|byte| *byte == b'0')
        {
            if counter_width.replace(token.len()).is_some() {
                return None;
            }
        } else {
            return None;
        }
        rest = &rest[close + 1..];
    }
    if rest.contains('}') {
        return None;
    }
    counter_width
}

fn sequence_format_output_length(format: &str) -> Option<usize> {
    let mut length = 0;
    let mut rest = format;
    while let Some(open) = rest.find('{') {
        let literal = &rest[..open];
        if literal.contains('}') {
            return None;
        }
        length += literal.chars().count();
        rest = &rest[open + 1..];
        let close = rest.find('}')?;
        let token = &rest[..close];
        length += if token == "year" {
            4
        } else {
            if token.is_empty()
                || token.as_bytes().last() != Some(&b'1')
                || !token.as_bytes()[..token.len() - 1]
                    .iter()
                    .all(|byte| *byte == b'0')
            {
                return None;
            }
            token.len()
        };
        rest = &rest[close + 1..];
    }
    if rest.contains('}') {
        return None;
    }
    Some(length + rest.chars().count())
}

fn ensure_tenant_reference_keys(tables: &mut [Table], backend: Backend) {
    let required = tables
        .iter()
        .flat_map(|table| table.foreign_keys.iter())
        .filter(|foreign_key| !foreign_key.columns.is_empty())
        .map(|foreign_key| {
            (
                foreign_key.referenced_table.clone(),
                foreign_key.referenced_columns.clone(),
            )
        })
        .collect::<Vec<_>>();
    let mut required = required;
    required.sort();
    for (target_name, columns) in required {
        let Some(target) = tables.iter_mut().find(|table| table.name == target_name) else {
            continue;
        };
        let has_unique_key = target
            .uniques
            .iter()
            .chain(target.indexes.iter().filter(|index| index.unique))
            .any(|index| index.columns == columns);
        if !has_unique_key {
            let name = available_generated_index_name(
                target,
                &format!("uq_{}_tenant_id", target.name),
                backend,
            );
            target.uniques.push(Index {
                name,
                columns,
                unique: true,
                constraint_owned: true,
            });
        }
    }
}

fn available_generated_index_name(table: &Table, base: &str, backend: Backend) -> String {
    let is_occupied = |candidate: &str| {
        table
            .indexes
            .iter()
            .chain(table.uniques.iter())
            .any(|index| index.name == candidate)
            || table
                .foreign_keys
                .iter()
                .any(|foreign_key| foreign_key.name.as_deref() == Some(candidate))
    };

    let mut candidate = generated_identifier(base, backend);
    let mut suffix = 2_u32;
    while is_occupied(&candidate) {
        candidate = generated_identifier(&format!("{base}_{suffix}"), backend);
        suffix += 1;
    }
    candidate
}

fn identifier_limit(backend: Backend) -> Option<usize> {
    match backend {
        Backend::MariaDb => Some(64),
        Backend::Postgres => Some(63),
        Backend::Sqlite => None,
    }
}

fn is_portable_column_identifier(value: &str) -> bool {
    let mut bytes = value.bytes();
    bytes
        .next()
        .is_some_and(|byte| byte.is_ascii_alphabetic() || byte == b'_')
        && bytes.all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

/// Preserve established short names; shorten generated names with a stable
/// digest of the entire original name so different suffixes remain distinct.
fn generated_identifier(name: &str, backend: Backend) -> String {
    let Some(limit) = identifier_limit(backend).filter(|limit| name.len() > *limit) else {
        return name.to_owned();
    };
    let digest = format!("{:x}", Sha256::digest(name.as_bytes()));
    let mut end = limit - 17;
    while !name.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}_{}", &name[..end], &digest[..16])
}

fn build_index(
    table: &TableDef,
    definition: &IndexDef,
    unique: bool,
    storage_names: &HashSet<String>,
    columns: &[Column],
    errors: &mut Vec<SchemaError>,
    backend: Backend,
) -> Option<Index> {
    let mut storage_columns = Vec::new();
    for name in &definition.columns {
        if backend == Backend::MariaDb
            && table.columns.iter().any(|column| {
                column.name == *name
                    && matches!(
                        column.text_storage,
                        Some(
                            zelyra_ast::TextStorage::MediumText | zelyra_ast::TextStorage::LongText
                        )
                    )
            })
        {
            errors.push(SchemaError {
                message: format!(
                    "MariaDB MEDIUMTEXT/LONGTEXT column `{name}` cannot be indexed without a prefix length"
                ),
                span: definition.span,
            });
            return None;
        }
        let storage_name = if storage_names.contains(name) {
            name.clone()
        } else {
            format!("{}_id", name)
        };
        if !columns.iter().any(|column| column.name == storage_name) {
            errors.push(SchemaError {
                message: format!(
                    "index refers to unknown column {} in table {}",
                    name, table.name
                ),
                span: definition.span,
            });
            return None;
        }
        storage_columns.push(storage_name);
    }
    let prefix = if unique { "uq" } else { "idx" };
    Some(Index {
        name: generated_identifier(
            &format!("{}_{}_{}", prefix, table.name, storage_columns.join("_")),
            backend,
        ),
        columns: storage_columns,
        unique,
        constraint_owned: unique,
    })
}

fn column_mapping(
    definition: &ColumnDef,
    table_names: &HashSet<String>,
    type_definitions: &[TypeDef],
    backend: Backend,
) -> (String, String, Option<String>) {
    let resolved = match resolve_type(&definition.ty, type_definitions) {
        Type::Option(inner) => *inner,
        resolved => resolved,
    };
    if let Type::Named(name) = &resolved {
        if let Some(table) = table_for_type(name, table_names) {
            return (
                format!("{}_id", definition.name),
                definition.unsigned_storage.map_or_else(
                    || match backend {
                        Backend::Sqlite => "INTEGER".into(),
                        Backend::Postgres | Backend::MariaDb => "BIGINT".into(),
                    },
                    |storage| match backend {
                        Backend::MariaDb => unsigned_storage_sql(storage, backend).into(),
                        Backend::Postgres => "BIGINT".into(),
                        Backend::Sqlite => "INTEGER".into(),
                    },
                ),
                Some(table),
            );
        }
    }
    let sql_type = match resolved {
        Type::Int => {
            if definition.auto {
                match backend {
                    Backend::Postgres => "BIGSERIAL",
                    Backend::MariaDb => "BIGINT",
                    Backend::Sqlite => "INTEGER",
                }
            } else {
                match backend {
                    Backend::Sqlite => "INTEGER",
                    Backend::Postgres | Backend::MariaDb => "BIGINT",
                }
            }
        }
        Type::UInt => definition.unsigned_storage.map_or(
            match backend {
                Backend::Postgres | Backend::Sqlite => "NUMERIC(20,0)",
                Backend::MariaDb => "DECIMAL(20,0)",
            },
            |storage| unsigned_storage_sql(storage, backend),
        ),
        Type::Float => match backend {
            Backend::Postgres => "DOUBLE PRECISION",
            Backend::MariaDb => "DOUBLE",
            Backend::Sqlite => "REAL",
        },
        Type::Decimal => match (backend, definition.decimal_precision) {
            (Backend::MariaDb, Some((precision, scale))) => {
                return (
                    definition.name.clone(),
                    format!("DECIMAL({precision},{scale})"),
                    None,
                );
            }
            (Backend::Postgres | Backend::Sqlite, Some((precision, scale))) => {
                return (
                    definition.name.clone(),
                    format!("NUMERIC({precision},{scale})"),
                    None,
                );
            }
            (Backend::MariaDb, None) => "DECIMAL(39,9)",
            (Backend::Postgres | Backend::Sqlite, None) => "NUMERIC(39,9)",
        },
        Type::Bool => match backend {
            Backend::Postgres | Backend::MariaDb => "BOOLEAN",
            Backend::Sqlite => "INTEGER",
        },
        Type::String => match definition.length {
            Some(length) => return (definition.name.clone(), format!("VARCHAR({length})"), None),
            None => match (backend, definition.text_storage) {
                (Backend::MariaDb, Some(zelyra_ast::TextStorage::MediumText)) => "MEDIUMTEXT",
                (Backend::MariaDb, Some(zelyra_ast::TextStorage::LongText)) => "LONGTEXT",
                (Backend::Postgres | Backend::Sqlite, _)
                | (Backend::MariaDb, None | Some(zelyra_ast::TextStorage::Text)) => "TEXT",
            },
        },
        Type::Json => match backend {
            Backend::Postgres => "JSONB",
            Backend::MariaDb => "JSON",
            Backend::Sqlite => "TEXT",
        },
        Type::Char => "CHAR(1)",
        Type::Bytes => match backend {
            Backend::Postgres => "BYTEA",
            Backend::MariaDb => "BLOB",
            Backend::Sqlite => "BLOB",
        },
        Type::Timestamp => match backend {
            Backend::Postgres => "TIMESTAMPTZ(3)",
            Backend::MariaDb => "DATETIME(3)",
            Backend::Sqlite => "TEXT",
        },
        Type::Date => "DATE",
        Type::Time => match backend {
            Backend::Postgres => "TIME(0)",
            Backend::MariaDb | Backend::Sqlite => "TIME",
        },
        Type::Duration => match backend {
            Backend::Sqlite => "INTEGER",
            Backend::Postgres | Backend::MariaDb => "BIGINT",
        },
        Type::Named(ref name) if name == "Id" => {
            if definition.auto {
                return (
                    definition.name.clone(),
                    match (backend, definition.unsigned_storage) {
                        (Backend::MariaDb, Some(storage)) => {
                            unsigned_storage_sql(storage, backend).into()
                        }
                        (Backend::Postgres, _) => "BIGSERIAL".into(),
                        (Backend::MariaDb, None) => "BIGINT".into(),
                        (Backend::Sqlite, _) => "INTEGER".into(),
                    },
                    None,
                );
            }
            if let Some(storage) = definition.unsigned_storage {
                return (
                    definition.name.clone(),
                    unsigned_storage_sql(storage, backend).into(),
                    None,
                );
            }
            if definition.auto {
                match backend {
                    Backend::Postgres => "BIGSERIAL",
                    Backend::MariaDb => "BIGINT",
                    Backend::Sqlite => "INTEGER",
                }
            } else {
                match backend {
                    Backend::Sqlite => "INTEGER",
                    Backend::Postgres | Backend::MariaDb => "BIGINT",
                }
            }
        }
        Type::Named(ref name) if name == "Email" => "VARCHAR(255)",
        Type::Named(ref name) if name == "Url" => "VARCHAR(2048)",
        Type::Named(ref name) if name == "Uuid" => match backend {
            Backend::Postgres => "UUID",
            Backend::MariaDb => "CHAR(36)",
            Backend::Sqlite => "TEXT",
        },
        Type::Named(ref name) if name == "FileRef" => match backend {
            Backend::Postgres => "UUID",
            Backend::MariaDb => "CHAR(36)",
            Backend::Sqlite => "TEXT",
        },
        Type::Named(ref name) if name == "Money" => match backend {
            Backend::MariaDb => "DECIMAL(19,4)",
            Backend::Postgres | Backend::Sqlite => "NUMERIC(19,4)",
        },
        Type::Named(_)
        | Type::Option(_)
        | Type::Result(_, _)
        | Type::Array(_)
        | Type::Tuple(_)
        | Type::Set(_)
        | Type::Map(_, _)
        | Type::HttpResult(_)
        | Type::Function { .. }
        | Type::Applied { .. }
        | Type::Unit
        | Type::Unknown => "TEXT",
    };
    (definition.name.clone(), sql_type.into(), None)
}

fn unsigned_storage_sql(storage: zelyra_ast::UnsignedStorage, backend: Backend) -> &'static str {
    if backend != Backend::MariaDb {
        // PostgreSQL and SQLite have no native unsigned integer family. A
        // fixed precision numeric column retains UInt's nonnegative range;
        // the MariaDB importer can preserve the exact Laravel width.
        return "NUMERIC(20,0)";
    }
    match storage {
        zelyra_ast::UnsignedStorage::TinyInt => "TINYINT UNSIGNED",
        zelyra_ast::UnsignedStorage::SmallInt => "SMALLINT UNSIGNED",
        zelyra_ast::UnsignedStorage::MediumInt => "MEDIUMINT UNSIGNED",
        zelyra_ast::UnsignedStorage::Int => "INT UNSIGNED",
        zelyra_ast::UnsignedStorage::BigInt => "BIGINT UNSIGNED",
    }
}

fn resolve_type(ty: &Type, definitions: &[TypeDef]) -> Type {
    fn resolve(ty: &Type, definitions: &[TypeDef], visiting: &mut HashSet<String>) -> Type {
        match ty {
            Type::Named(name) => {
                let Some(definition) = definitions
                    .iter()
                    .find(|definition| definition.name == *name)
                else {
                    return ty.clone();
                };
                if visiting.len() >= 64 || !visiting.insert(name.clone()) {
                    return Type::Unknown;
                }
                let resolved = resolve(&definition.target, definitions, visiting);
                visiting.remove(name);
                resolved
            }
            Type::Option(inner) => Type::Option(Box::new(resolve(inner, definitions, visiting))),
            Type::Array(inner) => Type::Array(Box::new(resolve(inner, definitions, visiting))),

            _ => ty.clone(),
        }
    }
    resolve(ty, definitions, &mut HashSet::new())
}

fn contains_function_type(
    ty: &Type,
    definitions: &[TypeDef],
    visiting: &mut HashSet<String>,
) -> bool {
    match ty {
        Type::Function { .. } => true,
        Type::Option(inner) | Type::Array(inner) | Type::Set(inner) | Type::HttpResult(inner) => {
            contains_function_type(inner, definitions, visiting)
        }
        Type::Result(ok, error) | Type::Map(ok, error) => {
            contains_function_type(ok, definitions, visiting)
                || contains_function_type(error, definitions, visiting)
        }
        Type::Tuple(items) => items
            .iter()
            .any(|item| contains_function_type(item, definitions, visiting)),
        Type::Named(name) => {
            if !visiting.insert(name.clone()) {
                return false;
            }
            let found = definitions
                .iter()
                .find(|definition| definition.name == *name)
                .is_some_and(|definition| {
                    contains_function_type(&definition.target, definitions, visiting)
                });
            visiting.remove(name);
            found
        }
        _ => false,
    }
}

fn contains_applied_type(ty: &Type) -> bool {
    match ty {
        Type::Applied { .. } => true,
        Type::Option(inner) | Type::Array(inner) | Type::Set(inner) | Type::HttpResult(inner) => {
            contains_applied_type(inner)
        }
        Type::Result(ok, error) | Type::Map(ok, error) => {
            contains_applied_type(ok) || contains_applied_type(error)
        }
        Type::Tuple(items) => items.iter().any(contains_applied_type),
        Type::Function {
            params,
            return_type,
            ..
        } => params.iter().any(contains_applied_type) || contains_applied_type(return_type),
        _ => false,
    }
}

fn camel_to_snake(name: &str) -> String {
    let mut out = String::with_capacity(name.len() + 4);
    for (index, ch) in name.chars().enumerate() {
        if ch.is_ascii_uppercase() {
            if index > 0 && !out.ends_with('_') {
                out.push('_');
            }
            out.push(ch.to_ascii_lowercase());
        } else {
            out.push(ch);
        }
    }
    out
}

fn validate_table_state_machines(
    table: &TableDef,
    type_defs: &[TypeDef],
    errors: &mut Vec<SchemaError>,
) {
    let mut seen_columns = HashSet::new();
    for machine in &table.state_machines {
        if !seen_columns.insert(machine.column.clone()) {
            errors.push(SchemaError {
                message: format!(
                    "table `{}` declares more than one `states` machine for column `{}`",
                    table.name, machine.column
                ),
                span: machine.span,
            });
            continue;
        }
        let Some(column) = table
            .columns
            .iter()
            .find(|column| column.name == machine.column)
        else {
            errors.push(SchemaError {
                message: format!(
                    "state machine column `{}` does not exist on table `{}`",
                    machine.column, table.name
                ),
                span: machine.span,
            });
            continue;
        };
        let resolved = resolve_type(&column.ty, type_defs);
        let inner = match &resolved {
            Type::Option(inner) => inner.as_ref(),
            other => other,
        };
        if inner != &Type::String {
            errors.push(SchemaError {
                message: format!(
                    "state machine column `{}.{}` must have type `String` or `String?`, found `{}`",
                    table.name, column.name, column.ty
                ),
                span: machine.span,
            });
            continue;
        }
        if machine.transitions.is_empty() {
            errors.push(SchemaError {
                message: format!(
                    "state machine `{}.{}` must declare at least one state",
                    table.name, machine.column
                ),
                span: machine.span,
            });
            continue;
        }
        let mut declared_states = HashSet::new();
        let mut final_states = HashSet::new();
        let mut non_final_states = HashSet::new();
        for rule in &machine.transitions {
            declared_states.insert(rule.from.as_str());
            if rule.is_final {
                if !final_states.insert(rule.from.as_str()) {
                    errors.push(SchemaError {
                        message: format!(
                            "final state `{}` is declared more than once in `{}.{}`",
                            rule.from, table.name, machine.column
                        ),
                        span: rule.span,
                    });
                }
            } else {
                non_final_states.insert(rule.from.as_str());
            }
            if let Some(guard) = &rule.guard {
                if guard.message.trim().is_empty() {
                    errors.push(SchemaError {
                        message: format!(
                            "transition guard message from `{}` in `{}.{}` must not be empty",
                            rule.from, table.name, machine.column
                        ),
                        span: guard.span,
                    });
                }
            }
            for role in &rule.required_roles {
                if role.trim().is_empty() {
                    errors.push(SchemaError {
                        message: format!(
                            "transition role requirement from `{}` in `{}.{}` must not be empty",
                            rule.from, table.name, machine.column
                        ),
                        span: rule.span,
                    });
                }
            }
            if let Some(creator_col_name) = &rule.four_eyes_column {
                if creator_col_name == &machine.column {
                    errors.push(SchemaError {
                        message: format!(
                            "`four_eyes({creator_col_name})` on `{}.{}` cannot reference the state column itself",
                            table.name, machine.column
                        ),
                        span: rule.span,
                    });
                } else if let Some(creator_col) = table
                    .columns
                    .iter()
                    .find(|candidate| &candidate.name == creator_col_name)
                {
                    let resolved_creator = resolve_type(&creator_col.ty, type_defs);
                    let inner_creator = match &resolved_creator {
                        Type::Option(inner) => inner.as_ref(),
                        other => other,
                    };
                    let is_identity = matches!(
                        inner_creator,
                        Type::Int | Type::UInt | Type::String
                    ) || matches!(inner_creator, Type::Named(name) if matches!(name.as_str(), "Id" | "Uuid"));
                    if !is_identity {
                        errors.push(SchemaError {
                            message: format!(
                                "`four_eyes({creator_col_name})` on `{}.{}` requires an identity column (`Id`, `Int`, `UInt`, or `String`), found `{}`",
                                table.name, machine.column, creator_col.ty
                            ),
                            span: rule.span,
                        });
                    }
                } else {
                    errors.push(SchemaError {
                        message: format!(
                            "`four_eyes({creator_col_name})` on `{}.{}` references unknown column `{creator_col_name}`",
                            table.name, machine.column
                        ),
                        span: rule.span,
                    });
                }
            }
            if let Some(limit) = column.length {
                if rule.from.chars().count() > limit as usize {
                    errors.push(SchemaError {
                        message: format!(
                            "state `{}` exceeds the `String({limit})` length of `{}.{}`",
                            rule.from, table.name, column.name
                        ),
                        span: rule.span,
                    });
                }
            }
        }
        for state in final_states.intersection(&non_final_states) {
            errors.push(SchemaError {
                message: format!(
                    "state `{state}` in `{}.{}` cannot be both `final` and have outgoing transitions",
                    table.name, machine.column
                ),
                span: machine.span,
            });
        }
        let mut seen_edges = HashSet::new();
        for rule in &machine.transitions {
            for target in &rule.to {
                if !seen_edges.insert((rule.from.as_str(), target.as_str())) {
                    errors.push(SchemaError {
                        message: format!(
                            "duplicate transition target `{target}` from state `{}` in `{}.{}`",
                            rule.from, table.name, machine.column
                        ),
                        span: rule.span,
                    });
                }
                if !declared_states.contains(target.as_str()) {
                    errors.push(SchemaError {
                        message: format!(
                            "transition target `{target}` from state `{}` is not declared in `{}.{}`",
                            rule.from, table.name, machine.column
                        ),
                        span: rule.span,
                    });
                }
            }
        }
        if let Some(DefaultValue::String(default)) = &column.default {
            if !declared_states.contains(default.as_str()) {
                errors.push(SchemaError {
                    message: format!(
                        "default value `{default}` of `{}.{}` is not a declared state",
                        table.name, column.name
                    ),
                    span: column.span,
                });
            }
        }
    }
}

fn table_for_type(name: &str, table_names: &HashSet<String>) -> Option<String> {
    let name = name.rsplit("::").next().unwrap_or(name);
    for candidate in [name.to_ascii_lowercase(), camel_to_snake(name)] {
        if table_names.contains(&candidate) {
            return Some(candidate);
        }
        let plural = if candidate.ends_with('y')
            && !candidate.ends_with("ay")
            && !candidate.ends_with("ey")
            && !candidate.ends_with("oy")
            && !candidate.ends_with("uy")
        {
            format!("{}ies", &candidate[..candidate.len() - 1])
        } else if candidate.ends_with('s')
            || candidate.ends_with('x')
            || candidate.ends_with('z')
            || candidate.ends_with("ch")
            || candidate.ends_with("sh")
        {
            format!("{candidate}es")
        } else {
            format!("{candidate}s")
        };
        if table_names.contains(&plural) {
            return Some(plural);
        }
        let simple_plural = format!("{candidate}s");
        if simple_plural != plural && table_names.contains(&simple_plural) {
            return Some(simple_plural);
        }
    }
    None
}

fn default_sql(value: &DefaultValue) -> String {
    match value {
        DefaultValue::Int(value) => value.to_string(),
        DefaultValue::Bool(value) => value.to_string().to_uppercase(),
        DefaultValue::String(value) => quote_string(value),
        DefaultValue::Ident(value) if value.eq_ignore_ascii_case("now") => {
            "CURRENT_TIMESTAMP".into()
        }
        DefaultValue::Ident(value) => quote_string(value),
    }
}

fn default_sql_for_column(value: &DefaultValue, decimal: Option<(u32, u32)>) -> String {
    match (value, decimal) {
        (DefaultValue::Int(integer), Some((_, scale))) if scale > 0 => {
            format!("{integer}.{}", "0".repeat(scale as usize))
        }
        _ => default_sql(value),
    }
}

fn quote_identifier(value: &str, backend: Backend) -> String {
    match backend {
        Backend::MariaDb => format!("`{}`", value.replace('`', "``")),
        Backend::Postgres | Backend::Sqlite => {
            format!("\"{}\"", value.replace('"', "\"\""))
        }
    }
}

fn alter_column_default_sql(table: &Table, column: &Column, backend: Backend) -> String {
    let table_name = quote_identifier(&table.name, backend);
    let column_name = quote_identifier(&column.name, backend);
    match &column.default {
        Some(default) => {
            format!("ALTER TABLE {table_name} ALTER COLUMN {column_name} SET DEFAULT {default};")
        }
        None => format!("ALTER TABLE {table_name} ALTER COLUMN {column_name} DROP DEFAULT;"),
    }
}

fn alter_column_nullability_sql(table: &Table, column: &Column, backend: Backend) -> String {
    let table_name = quote_identifier(&table.name, backend);
    let column_name = quote_identifier(&column.name, backend);
    match backend {
        Backend::Postgres => format!(
            "ALTER TABLE {table_name} ALTER COLUMN {column_name} {};",
            if column.nullable {
                "DROP NOT NULL"
            } else {
                "SET NOT NULL"
            }
        ),
        Backend::MariaDb => {
            let mut definition = format!("{column_name} {}", column.sql_type);
            definition.push_str(if column.nullable { " NULL" } else { " NOT NULL" });
            if column.auto {
                definition.push_str(" AUTO_INCREMENT");
            }
            if let Some(default) = &column.default {
                definition.push_str(" DEFAULT ");
                definition.push_str(default);
            }
            format!("ALTER TABLE {table_name} MODIFY COLUMN {definition};")
        }
        Backend::Sqlite => format!(
            "-- Changing nullability of {}.{} requires a SQLite table rebuild, which is not supported by the current schema planner.",
            table.name, column.name
        ),
    }
}

fn nullability_count_sql(table: &str, column: &str, backend: Backend) -> String {
    format!(
        "SELECT COUNT(*) FROM {} WHERE {} IS NULL",
        quote_identifier(table, backend),
        quote_identifier(column, backend)
    )
}

fn table_has_rows_sql(table: &str, backend: Backend) -> String {
    format!(
        "SELECT CASE WHEN EXISTS (SELECT 1 FROM {} LIMIT 1) THEN 1 ELSE 0 END",
        quote_identifier(table, backend)
    )
}

fn quote_string(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

impl Schema {
    pub fn create_sql(&self) -> String {
        let backend = self.backend();
        let names = self
            .tables
            .iter()
            .map(|table| table.name.as_str())
            .collect::<HashSet<_>>();
        let mut pending = self.tables.iter().collect::<Vec<_>>();
        let mut created = HashSet::<&str>::new();
        let mut ordered = Vec::with_capacity(pending.len());
        while !pending.is_empty() {
            let next = pending.iter().position(|table| {
                table.foreign_keys.iter().all(|foreign_key| {
                    !names.contains(foreign_key.referenced_table.as_str())
                        || created.contains(foreign_key.referenced_table.as_str())
                })
            });
            let Some(index) = next else {
                // Keep the output deterministic for cyclic schemas. The database
                // will return its own constraint diagnostic when the DDL is run.
                ordered.append(&mut pending);
                break;
            };
            let table = pending.remove(index);
            created.insert(table.name.as_str());
            ordered.push(table);
        }
        ordered
            .iter()
            .map(|table| table_create_with_indexes_sql(table, backend))
            .collect::<Vec<_>>()
            .join("\n\n")
    }

    pub fn summary(&self) -> String {
        let columns = self
            .tables
            .iter()
            .map(|table| table.columns.len())
            .sum::<usize>();
        let foreign_keys = self
            .tables
            .iter()
            .map(|table| table.foreign_keys.len())
            .sum::<usize>();
        let indexes = self
            .tables
            .iter()
            .map(|table| table.indexes.len() + table.uniques.len())
            .sum::<usize>();
        format!(
            "{} tables\n{} foreign keys\n{} indexes\n{} columns",
            self.tables.len(),
            foreign_keys,
            indexes,
            columns
        )
    }
}

fn table_create_sql(table: &Table, backend: Backend) -> String {
    let mut definitions = table
        .columns
        .iter()
        .map(|column| column_sql(column, backend))
        .collect::<Vec<_>>();
    definitions.extend(table.uniques.iter().map(|index| {
        let columns = index
            .columns
            .iter()
            .map(|column| quote_identifier(column, backend))
            .collect::<Vec<_>>()
            .join(", ");
        format!(
            "CONSTRAINT {} UNIQUE ({columns})",
            quote_identifier(&index.name, backend)
        )
    }));
    definitions.extend(table.foreign_keys.iter().map(|foreign_key| {
        let name = foreign_key.name.clone().unwrap_or_else(|| {
            generated_identifier(
                &format!("fk_{}_{}", table.name, foreign_key.column),
                backend,
            )
        });
        format!(
            "CONSTRAINT {} FOREIGN KEY ({}) REFERENCES {} ({}){}",
            quote_identifier(&name, backend),
            quoted_identifiers(foreign_key_source_columns(foreign_key), backend),
            quote_identifier(&foreign_key.referenced_table, backend),
            quoted_identifiers(foreign_key_target_columns(foreign_key), backend),
            referential_action_sql(foreign_key.on_delete)
        )
    }));
    let table_options = match backend {
        Backend::MariaDb => {
            " ENGINE=InnoDB DEFAULT CHARACTER SET=utf8mb4 COLLATE=utf8mb4_unicode_ci"
        }
        Backend::Sqlite | Backend::Postgres => "",
    };
    format!(
        "CREATE TABLE IF NOT EXISTS {} (\n    {}\n){};",
        quote_identifier(&table.name, backend),
        definitions.join(",\n    "),
        table_options
    )
}

fn table_create_with_indexes_sql(table: &Table, backend: Backend) -> String {
    let mut statements = vec![table_create_sql(table, backend)];
    statements.extend(
        table
            .indexes
            .iter()
            .map(|index| index_sql(table, index, backend)),
    );
    statements.join("\n\n")
}

fn index_sql(table: &Table, index: &Index, backend: Backend) -> String {
    let columns = index
        .columns
        .iter()
        .map(|column| quote_identifier(column, backend))
        .collect::<Vec<_>>()
        .join(", ");
    let unique = if index.unique { " UNIQUE" } else { "" };
    format!(
        "CREATE{unique} INDEX IF NOT EXISTS {} ON {} ({columns});",
        quote_identifier(&index.name, backend),
        quote_identifier(&table.name, backend)
    )
}

fn column_sql(column: &Column, backend: Backend) -> String {
    let mut sql = format!(
        "{} {}",
        quote_identifier(&column.name, backend),
        column.sql_type
    );
    if backend == Backend::Sqlite && column.primary_key && column.auto {
        sql.push_str(" PRIMARY KEY AUTOINCREMENT");
        return sql;
    }
    if column.primary_key {
        sql.push_str(" PRIMARY KEY");
    }
    sql.push_str(if column.nullable {
        " NULL"
    } else {
        " NOT NULL"
    });
    if column.unique {
        sql.push_str(" UNIQUE");
    }
    if backend == Backend::MariaDb && column.auto {
        sql.push_str(" AUTO_INCREMENT");
    }
    if let Some(default) = &column.default {
        sql.push_str(" DEFAULT ");
        sql.push_str(default);
    }
    sql
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Risk {
    Safe,
    RequiresApproval,
    Destructive,
    Unsupported,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SchemaChange {
    pub description: String,
    pub sql: String,
    pub risk: Risk,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NullabilityPreflight {
    pub table: String,
    pub column: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RequiredColumnPreflight {
    pub table: String,
    pub column: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UniqueIndexPreflight {
    pub table: String,
    pub columns: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForeignKeyPreflight {
    pub table: String,
    pub column: String,
    pub columns: Vec<String>,
    pub referenced_table: String,
    pub referenced_column: String,
    pub referenced_columns: Vec<String>,
    pub referenced_table_exists: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SchemaPlan {
    pub changes: Vec<SchemaChange>,
    pub nullability_preflights: Vec<NullabilityPreflight>,
    pub required_column_preflights: Vec<RequiredColumnPreflight>,
    pub unique_index_preflights: Vec<UniqueIndexPreflight>,
    pub foreign_key_preflights: Vec<ForeignKeyPreflight>,
}

impl SchemaPlan {
    pub fn requires_approval(&self) -> bool {
        self.changes
            .iter()
            .any(|change| matches!(change.risk, Risk::RequiresApproval | Risk::Destructive))
    }

    pub fn has_unsupported(&self) -> bool {
        self.changes
            .iter()
            .any(|change| change.risk == Risk::Unsupported)
    }

    pub fn is_destructive(&self) -> bool {
        self.changes
            .iter()
            .any(|change| change.risk == Risk::Destructive)
    }
    pub fn sql(&self) -> String {
        self.changes
            .iter()
            .map(|change| change.sql.clone())
            .collect::<Vec<_>>()
            .join("\n\n")
    }
}

pub fn diff(desired: &Schema, current: &Schema) -> SchemaPlan {
    let backend = desired.backend();
    let mut plan = SchemaPlan::default();
    let current_tables = current
        .tables
        .iter()
        .map(|table| (table.name.as_str(), table))
        .collect::<HashMap<_, _>>();
    for desired_table in &desired.tables {
        let Some(current_table) = current_tables.get(desired_table.name.as_str()) else {
            plan.changes.push(SchemaChange {
                description: format!("create table {}", desired_table.name),
                sql: table_create_with_indexes_sql(desired_table, backend),
                risk: Risk::Safe,
            });
            continue;
        };
        let current_columns = current_table
            .columns
            .iter()
            .map(|column| (column.name.as_str(), column))
            .collect::<HashMap<_, _>>();
        let desired_columns = desired_table
            .columns
            .iter()
            .map(|column| (column.name.as_str(), column))
            .collect::<HashMap<_, _>>();
        for desired_column in &desired_table.columns {
            if let Some(current_column) = current_columns.get(desired_column.name.as_str()) {
                let type_changed = !sql_types_equivalent(
                    &current_column.sql_type,
                    &desired_column.sql_type,
                    backend,
                );
                if type_changed {
                    plan.changes.push(SchemaChange {
                        description: format!(
                            "change type of {}.{}",
                            desired_table.name, desired_column.name
                        ),
                        sql: alter_column_sql(desired_table, desired_column, backend),
                        risk: type_change_risk(
                            &current_column.sql_type,
                            &desired_column.sql_type,
                            backend,
                        ),
                    });
                }
                if current_column.nullable != desired_column.nullable {
                    if current_column.nullable
                        && !desired_column.nullable
                        && backend != Backend::Sqlite
                    {
                        plan.nullability_preflights.push(NullabilityPreflight {
                            table: desired_table.name.clone(),
                            column: desired_column.name.clone(),
                        });
                    }
                    match backend {
                        Backend::MariaDb | Backend::Postgres => {
                            if backend == Backend::MariaDb && type_changed {
                                if let Some(change) = plan.changes.iter_mut().find(|change| {
                                    change.description
                                        == format!(
                                            "change type of {}.{}",
                                            desired_table.name, desired_column.name
                                        )
                                }) {
                                    change.description = format!(
                                        "change type and nullability of {}.{}",
                                        desired_table.name, desired_column.name
                                    );
                                    if change.risk == Risk::Safe {
                                        change.risk = Risk::RequiresApproval;
                                    }
                                }
                            } else {
                                plan.changes.push(SchemaChange {
                                    description: format!(
                                        "change nullability of {}.{}",
                                        desired_table.name, desired_column.name
                                    ),
                                    sql: alter_column_nullability_sql(
                                        desired_table,
                                        desired_column,
                                        backend,
                                    ),
                                    risk: Risk::RequiresApproval,
                                });
                            }
                        }
                        Backend::Sqlite => plan.changes.push(SchemaChange {
                            description: format!(
                                "change nullability of {}.{}",
                                desired_table.name, desired_column.name
                            ),
                            sql: format!(
                                "-- Changing nullability of {}.{} requires a SQLite table rebuild, which is not supported by the current schema planner.",
                                desired_table.name, desired_column.name
                            ),
                            risk: Risk::Unsupported,
                        }),
                    }
                }
            } else {
                if !desired_column.nullable && desired_column.default.is_none() {
                    plan.required_column_preflights
                        .push(RequiredColumnPreflight {
                            table: desired_table.name.clone(),
                            column: desired_column.name.clone(),
                        });
                }
                plan.changes.push(SchemaChange {
                    description: if !desired_column.nullable && desired_column.default.is_none() {
                        format!(
                            "add required column {}.{} without a default; review existing rows",
                            desired_table.name, desired_column.name
                        )
                    } else {
                        format!("add column {}.{}", desired_table.name, desired_column.name)
                    },
                    sql: format!(
                        "ALTER TABLE {} ADD COLUMN {};",
                        quote_identifier(&desired_table.name, backend),
                        column_sql(desired_column, backend)
                    ),
                    risk: if !desired_column.nullable && desired_column.default.is_none() {
                        Risk::RequiresApproval
                    } else {
                        Risk::Safe
                    },
                });
            }
            if let Some(current_column) = current_columns.get(desired_column.name.as_str()) {
                if current_column.primary_key != desired_column.primary_key {
                    plan.changes.push(SchemaChange {
                        description: format!(
                            "change primary-key status of {}.{}",
                            desired_table.name, desired_column.name
                        ),
                        sql: format!(
                            "-- Changing primary-key status of {}.{} is not supported by the current schema planner.",
                            desired_table.name, desired_column.name
                        ),
                        risk: Risk::Unsupported,
                    });
                }
                if current_column.auto != desired_column.auto {
                    plan.changes.push(SchemaChange {
                        description: format!(
                            "change auto-increment status of {}.{}",
                            desired_table.name, desired_column.name
                        ),
                        sql: format!(
                            "-- Changing auto-increment status of {}.{} is not supported by the current schema planner.",
                            desired_table.name, desired_column.name
                        ),
                        risk: Risk::Unsupported,
                    });
                }
                let defaults_match = if backend == Backend::Postgres {
                    postgres_defaults_equivalent(
                        current_column.default.as_deref(),
                        desired_column.default.as_deref(),
                    )
                } else {
                    defaults_equivalent(
                        current_column.default.as_deref(),
                        desired_column.default.as_deref(),
                    )
                };
                if !defaults_match {
                    let (sql, risk) = match backend {
                        Backend::MariaDb | Backend::Postgres => (
                            alter_column_default_sql(desired_table, desired_column, backend),
                            Risk::RequiresApproval,
                        ),
                        Backend::Sqlite => (
                            format!(
                                "-- Changing the default of {}.{} requires a SQLite table rebuild, which is not supported by the current schema planner.",
                                desired_table.name, desired_column.name
                            ),
                            Risk::Unsupported,
                        ),
                    };
                    plan.changes.push(SchemaChange {
                        description: format!(
                            "change default of {}.{}",
                            desired_table.name, desired_column.name
                        ),
                        sql,
                        risk,
                    });
                }
            }
        }
        for current_column in &current_table.columns {
            if !desired_columns.contains_key(current_column.name.as_str()) {
                plan.changes.push(SchemaChange {
                    description: format!(
                        "drop column {}.{}",
                        desired_table.name, current_column.name
                    ),
                    sql: format!(
                        "ALTER TABLE {} DROP COLUMN {};",
                        quote_identifier(&desired_table.name, backend),
                        quote_identifier(&current_column.name, backend)
                    ),
                    risk: Risk::Destructive,
                });
            }
        }
        let current_indexes = table_indexes(current_table, backend);
        let desired_indexes = table_indexes(desired_table, backend);
        for index in &desired_indexes {
            if !current_indexes
                .iter()
                .any(|current| same_index(current, index))
            {
                plan.changes.push(SchemaChange {
                    description: if index.unique {
                        format!(
                            "add unique index {} on {}; existing duplicates may block it",
                            index.name,
                            index.columns.join(", ")
                        )
                    } else {
                        format!("add index {}", index.name)
                    },
                    sql: index_sql(desired_table, index, backend),
                    risk: if index.unique {
                        Risk::RequiresApproval
                    } else {
                        Risk::Safe
                    },
                });
                if index.unique {
                    plan.unique_index_preflights.push(UniqueIndexPreflight {
                        table: desired_table.name.clone(),
                        columns: index.columns.clone(),
                    });
                }
            }
        }
        for index in &current_indexes {
            if !desired_indexes
                .iter()
                .any(|desired| same_index(index, desired))
            {
                if !is_zelyra_managed_index(desired_table, index, backend) {
                    continue;
                }
                let (sql, risk) = drop_index_sql(desired_table, index, backend);
                plan.changes.push(SchemaChange {
                    description: format!(
                        "drop {}index {}",
                        if index.unique { "unique " } else { "" },
                        index.name
                    ),
                    sql,
                    risk,
                });
            }
        }

        for foreign_key in &desired_table.foreign_keys {
            if !current_table
                .foreign_keys
                .iter()
                .any(|current| same_foreign_key(current, foreign_key, backend))
            {
                if let Some(previous) = current_table.foreign_keys.iter().find(|current| {
                    same_foreign_key_identity(current, foreign_key)
                        && !foreign_key_actions_equivalent(
                            current.on_delete,
                            foreign_key.on_delete,
                            backend,
                        )
                }) {
                    if !is_zelyra_managed_foreign_key(desired_table, previous, backend) {
                        plan.changes.push(SchemaChange {
                            description: format!(
                                "replace untracked foreign key {}.{}",
                                desired_table.name, foreign_key.column
                            ),
                            sql: format!(
                                "-- Cannot safely replace the untracked foreign key on {}.{}.",
                                desired_table.name, foreign_key.column
                            ),
                            risk: Risk::Unsupported,
                        });
                        continue;
                    }
                    let (sql, risk) = drop_foreign_key_sql(desired_table, previous, backend);
                    plan.changes.push(SchemaChange {
                        description: format!(
                            "drop foreign key {}.{} before changing its on-delete action",
                            desired_table.name, foreign_key.column
                        ),
                        sql,
                        risk,
                    });
                }
                let sql = add_foreign_key_sql(desired_table, foreign_key, backend);
                let risk = if backend == Backend::Sqlite {
                    Risk::Unsupported
                } else {
                    Risk::RequiresApproval
                };
                if backend != Backend::Sqlite {
                    plan.foreign_key_preflights.push(ForeignKeyPreflight {
                        table: desired_table.name.clone(),
                        column: foreign_key.column.clone(),
                        columns: foreign_key.columns.clone(),
                        referenced_table: foreign_key.referenced_table.clone(),
                        referenced_column: foreign_key.referenced_column.clone(),
                        referenced_columns: foreign_key.referenced_columns.clone(),
                        referenced_table_exists: current_tables
                            .contains_key(foreign_key.referenced_table.as_str()),
                    });
                }
                plan.changes.push(SchemaChange {
                    description: format!(
                        "add foreign key {}.{}; existing rows must satisfy it",
                        desired_table.name, foreign_key.column
                    ),
                    sql,
                    risk,
                });
            }
        }
        for foreign_key in &current_table.foreign_keys {
            if desired_table
                .foreign_keys
                .iter()
                .any(|desired| same_foreign_key_identity(foreign_key, desired))
            {
                continue;
            }
            if !desired_table
                .foreign_keys
                .iter()
                .any(|desired| same_foreign_key(foreign_key, desired, backend))
            {
                if !is_zelyra_managed_foreign_key(desired_table, foreign_key, backend) {
                    plan.changes.push(SchemaChange {
                        description: format!(
                            "remove untracked foreign key {}.{}",
                            desired_table.name, foreign_key.column
                        ),
                        sql: format!(
                            "-- Cannot safely remove the untracked foreign key on {}.{}.",
                            desired_table.name, foreign_key.column
                        ),
                        risk: Risk::Unsupported,
                    });
                    continue;
                }
                let (sql, risk) = drop_foreign_key_sql(desired_table, foreign_key, backend);
                plan.changes.push(SchemaChange {
                    description: format!(
                        "drop foreign key {}.{}",
                        desired_table.name, foreign_key.column
                    ),
                    sql,
                    risk,
                });
            }
        }
    }
    for current_table in &current.tables {
        if !desired
            .tables
            .iter()
            .any(|table| table.name == current_table.name)
        {
            plan.changes.push(SchemaChange {
                description: format!("drop table {}", current_table.name),
                sql: format!(
                    "DROP TABLE {};",
                    quote_identifier(&current_table.name, backend)
                ),
                risk: Risk::Destructive,
            });
        }
    }
    // Stable ordering preserves source/database order within each operation
    // class (notably table creation order for foreign-key dependencies).
    plan.changes
        .sort_by_key(|change| change_order(&change.description));
    plan.nullability_preflights.sort_by(|left, right| {
        left.table
            .cmp(&right.table)
            .then_with(|| left.column.cmp(&right.column))
    });
    plan.required_column_preflights.sort_by(|left, right| {
        left.table
            .cmp(&right.table)
            .then_with(|| left.column.cmp(&right.column))
    });
    plan.unique_index_preflights.sort_by(|left, right| {
        left.table
            .cmp(&right.table)
            .then_with(|| left.columns.cmp(&right.columns))
    });
    plan.foreign_key_preflights.sort_by(|left, right| {
        left.table
            .cmp(&right.table)
            .then_with(|| left.column.cmp(&right.column))
            .then_with(|| left.referenced_table.cmp(&right.referenced_table))
            .then_with(|| left.referenced_column.cmp(&right.referenced_column))
    });
    plan
}

fn type_change_risk(current: &str, desired: &str, backend: Backend) -> Risk {
    if backend == Backend::Sqlite {
        return Risk::Unsupported;
    }
    let parse_varchar = |value: &str| {
        value
            .strip_prefix("VARCHAR(")
            .and_then(|value| value.strip_suffix(')'))
            .and_then(|value| value.parse::<u32>().ok())
    };
    match (parse_varchar(current), parse_varchar(desired)) {
        (Some(current), Some(desired)) if desired >= current => Risk::Safe,
        _ => Risk::Destructive,
    }
}

fn sql_types_equivalent(current: &str, desired: &str, backend: Backend) -> bool {
    if backend == Backend::MariaDb {
        return mariadb_storage_type(current) == mariadb_storage_type(desired);
    }
    if backend != Backend::Postgres {
        return current == desired;
    }
    postgres_storage_type(current) == postgres_storage_type(desired)
}

fn mariadb_storage_type(sql_type: &str) -> String {
    let normalized = sql_type
        .chars()
        .filter(|character| !character.is_ascii_whitespace())
        .flat_map(char::to_uppercase)
        .collect::<String>();
    let Some((name, arguments)) = normalized.split_once('(') else {
        return match normalized.as_str() {
            "DECIMAL" | "NUMERIC" => "DECIMAL(10,0)".into(),
            _ => normalized,
        };
    };
    let arguments = arguments.trim_end_matches(')');
    if name != "DECIMAL" && name != "NUMERIC" {
        return normalized;
    }
    match arguments.split_once(',') {
        Some((precision, scale)) => format!("DECIMAL({precision},{scale})"),
        None if !arguments.is_empty() => format!("DECIMAL({arguments},0)"),
        _ => "DECIMAL(10,0)".into(),
    }
}

fn postgres_storage_type(sql_type: &str) -> &str {
    match sql_type {
        "BIGSERIAL" => "BIGINT",
        "SERIAL" => "INTEGER",
        "SMALLSERIAL" => "SMALLINT",
        other => other,
    }
}

fn defaults_equivalent(current: Option<&str>, desired: Option<&str>) -> bool {
    let Some(current) = current else {
        return desired.is_none();
    };
    let Some(desired) = desired else {
        return false;
    };
    let current = normalize_default(current);
    let desired = normalize_default(desired);
    current == desired
        || matches!(
            (current.as_str(), desired.as_str()),
            ("1", "TRUE") | ("TRUE", "1")
        )
        || matches!(
            (current.as_str(), desired.as_str()),
            ("0", "FALSE") | ("FALSE", "0")
        )
}

fn postgres_defaults_equivalent(current: Option<&str>, desired: Option<&str>) -> bool {
    let normalize = |value: &str| {
        let Some((literal, cast_type)) = value.rsplit_once("::") else {
            return value.trim().to_string();
        };
        let cast_type = cast_type.trim().to_ascii_lowercase();
        if is_postgres_literal_cast(&cast_type) && is_simple_sql_literal(literal.trim()) {
            literal.trim().to_string()
        } else {
            value.trim().to_string()
        }
    };
    let current = current.map(normalize);
    let desired = desired.map(normalize);
    defaults_equivalent(current.as_deref(), desired.as_deref())
}

fn is_postgres_literal_cast(cast_type: &str) -> bool {
    matches!(
        cast_type,
        "text"
            | "character varying"
            | "character"
            | "varchar"
            | "char"
            | "boolean"
            | "bool"
            | "smallint"
            | "integer"
            | "bigint"
            | "int2"
            | "int4"
            | "int8"
            | "numeric"
            | "decimal"
            | "real"
            | "double precision"
            | "float4"
            | "float8"
            | "date"
            | "time without time zone"
            | "time with time zone"
            | "timestamp without time zone"
            | "timestamp with time zone"
            | "uuid"
            | "bytea"
    ) || [
        "character varying",
        "character",
        "varchar",
        "char",
        "numeric",
        "decimal",
    ]
    .iter()
    .any(|prefix| {
        cast_type
            .strip_prefix(prefix)
            .is_some_and(|suffix| suffix.starts_with('(') && suffix.ends_with(')'))
    })
}

fn is_simple_sql_literal(value: &str) -> bool {
    if matches!(
        value.to_ascii_lowercase().as_str(),
        "true" | "false" | "null"
    ) {
        return true;
    }
    let bytes = value.as_bytes();
    if bytes.len() >= 2 && bytes[0] == b'\'' && bytes[bytes.len() - 1] == b'\'' {
        let mut index = 1;
        while index < bytes.len() - 1 {
            if bytes[index] == b'\'' {
                if bytes.get(index + 1) != Some(&b'\'') || index + 1 >= bytes.len() - 1 {
                    return false;
                }
                index += 2;
            } else {
                index += 1;
            }
        }
        return true;
    }

    is_numeric_sql_literal(bytes)
}

fn is_numeric_sql_literal(bytes: &[u8]) -> bool {
    let mut index = 0;
    if matches!(bytes.first(), Some(b'+') | Some(b'-')) {
        index += 1;
    }
    let mut digits = 0;
    while bytes.get(index).is_some_and(u8::is_ascii_digit) {
        digits += 1;
        index += 1;
    }
    if bytes.get(index) == Some(&b'.') {
        index += 1;
        while bytes.get(index).is_some_and(u8::is_ascii_digit) {
            digits += 1;
            index += 1;
        }
    }
    if digits == 0 {
        return false;
    }
    if matches!(bytes.get(index), Some(b'e') | Some(b'E')) {
        index += 1;
        if matches!(bytes.get(index), Some(b'+') | Some(b'-')) {
            index += 1;
        }
        let exponent_start = index;
        while bytes.get(index).is_some_and(u8::is_ascii_digit) {
            index += 1;
        }
        if index == exponent_start {
            return false;
        }
    }
    index == bytes.len()
}

fn normalize_default(value: &str) -> String {
    let trimmed = value.trim();
    let upper = trimmed.to_ascii_uppercase();
    if upper
        .strip_prefix("CURRENT_TIMESTAMP(")
        .and_then(|value| value.strip_suffix(')'))
        .is_some_and(|value| matches!(value, "0" | "1" | "2" | "3" | "4" | "5" | "6"))
    {
        return upper;
    }
    match upper.as_str() {
        "CURRENT_TIMESTAMP()" => "CURRENT_TIMESTAMP".into(),
        "TRUE" | "FALSE" | "CURRENT_TIMESTAMP" => upper,
        _ => trimmed.into(),
    }
}

fn table_indexes(table: &Table, backend: Backend) -> Vec<Index> {
    let mut indexes = table
        .indexes
        .iter()
        .chain(table.uniques.iter())
        .cloned()
        .collect::<Vec<_>>();
    for column in table.columns.iter().filter(|column| column.unique) {
        if !indexes
            .iter()
            .any(|index| index.unique && index.columns.as_slice() == [column.name.as_str()])
        {
            indexes.push(Index {
                name: generated_identifier(&format!("ux_{}_{}", table.name, column.name), backend),
                columns: vec![column.name.clone()],
                unique: true,
                constraint_owned: true,
            });
        }
    }
    indexes.sort_by(|left, right| {
        left.unique
            .cmp(&right.unique)
            .then_with(|| left.columns.cmp(&right.columns))
            .then_with(|| left.name.cmp(&right.name))
    });
    indexes.dedup_by(|left, right| same_index(left, right));
    indexes
}

fn same_index(left: &Index, right: &Index) -> bool {
    left.unique == right.unique && left.columns == right.columns
}

fn is_zelyra_managed_index(table: &Table, index: &Index, backend: Backend) -> bool {
    if backend == Backend::Sqlite && index.name.starts_with("sqlite_autoindex") {
        return index.unique;
    }
    let columns = index.columns.join("_");
    let mut generated_names = vec![
        format!("idx_{}_{}", table.name, columns),
        format!("uq_{}_{}", table.name, columns),
    ];
    if index.unique && index.columns.len() == 1 {
        let column = &index.columns[0];
        generated_names.push(format!("ux_{}_{}", table.name, column));
        // MariaDB and PostgreSQL generate these names for inline UNIQUE
        // declarations created by Zelyra's initial CREATE TABLE statement.
        generated_names.push(column.clone());
        generated_names.push(format!("{}_{}_key", table.name, column));
    }
    generated_names
        .iter()
        .any(|name| name == &index.name || generated_identifier(name, backend) == index.name)
}

fn is_zelyra_managed_foreign_key(
    table: &Table,
    foreign_key: &ForeignKey,
    backend: Backend,
) -> bool {
    let expected = format!("fk_{}_{}", table.name, foreign_key.column);
    foreign_key
        .name
        .as_deref()
        .is_some_and(|name| name == expected || name == generated_identifier(&expected, backend))
}

fn drop_index_sql(table: &Table, index: &Index, backend: Backend) -> (String, Risk) {
    if backend == Backend::Sqlite && index.name.starts_with("sqlite_autoindex") {
        return (
            format!(
                "-- SQLite does not support dropping the automatically-created unique index {}.",
                index.name
            ),
            Risk::Unsupported,
        );
    }
    let index_name = quote_identifier(&index.name, backend);
    if backend == Backend::Postgres && index.constraint_owned {
        return (
            format!(
                "ALTER TABLE {} DROP CONSTRAINT {};",
                quote_identifier(&table.name, backend),
                index_name
            ),
            Risk::RequiresApproval,
        );
    }
    let sql = match backend {
        Backend::MariaDb => format!(
            "ALTER TABLE {} DROP INDEX {};",
            quote_identifier(&table.name, backend),
            index_name
        ),
        Backend::Postgres | Backend::Sqlite => {
            format!("DROP INDEX IF EXISTS {index_name};")
        }
    };
    (sql, Risk::RequiresApproval)
}

fn same_foreign_key(left: &ForeignKey, right: &ForeignKey, backend: Backend) -> bool {
    same_foreign_key_identity(left, right)
        && foreign_key_actions_equivalent(left.on_delete, right.on_delete, backend)
}

fn foreign_key_actions_equivalent(
    left: ReferentialAction,
    right: ReferentialAction,
    backend: Backend,
) -> bool {
    left == right
        || (backend == Backend::MariaDb
            && matches!(
                (left, right),
                (ReferentialAction::NoAction, ReferentialAction::Restrict)
                    | (ReferentialAction::Restrict, ReferentialAction::NoAction)
            ))
}

fn same_foreign_key_identity(left: &ForeignKey, right: &ForeignKey) -> bool {
    foreign_key_source_columns(left) == foreign_key_source_columns(right)
        && left.referenced_table == right.referenced_table
        && foreign_key_target_columns(left) == foreign_key_target_columns(right)
}

fn foreign_key_source_columns(foreign_key: &ForeignKey) -> Vec<&str> {
    if foreign_key.columns.is_empty() {
        vec![foreign_key.column.as_str()]
    } else {
        foreign_key.columns.iter().map(String::as_str).collect()
    }
}

fn foreign_key_target_columns(foreign_key: &ForeignKey) -> Vec<&str> {
    if foreign_key.referenced_columns.is_empty() {
        vec![foreign_key.referenced_column.as_str()]
    } else {
        foreign_key
            .referenced_columns
            .iter()
            .map(String::as_str)
            .collect()
    }
}

fn quoted_identifiers(columns: Vec<&str>, backend: Backend) -> String {
    columns
        .into_iter()
        .map(|column| quote_identifier(column, backend))
        .collect::<Vec<_>>()
        .join(", ")
}

fn referential_action_sql(action: ReferentialAction) -> &'static str {
    match action {
        ReferentialAction::NoAction => "",
        ReferentialAction::Restrict => " ON DELETE RESTRICT",
        ReferentialAction::Cascade => " ON DELETE CASCADE",
        ReferentialAction::SetNull => " ON DELETE SET NULL",
        ReferentialAction::SetDefault => " ON DELETE SET DEFAULT",
    }
}

fn add_foreign_key_sql(table: &Table, foreign_key: &ForeignKey, backend: Backend) -> String {
    let name = foreign_key.name.clone().unwrap_or_else(|| {
        generated_identifier(
            &format!("fk_{}_{}", table.name, foreign_key.column),
            backend,
        )
    });
    format!(
        "ALTER TABLE {} ADD CONSTRAINT {} FOREIGN KEY ({}) REFERENCES {} ({}){};",
        quote_identifier(&table.name, backend),
        quote_identifier(&name, backend),
        quoted_identifiers(foreign_key_source_columns(foreign_key), backend),
        quote_identifier(&foreign_key.referenced_table, backend),
        quoted_identifiers(foreign_key_target_columns(foreign_key), backend),
        referential_action_sql(foreign_key.on_delete)
    )
}

fn drop_foreign_key_sql(
    table: &Table,
    foreign_key: &ForeignKey,
    backend: Backend,
) -> (String, Risk) {
    let Some(name) = &foreign_key.name else {
        return (
            format!(
                "-- Cannot safely drop the foreign key on {}.{} because its database name is unknown.",
                table.name, foreign_key.column
            ),
            Risk::Unsupported,
        );
    };
    let sql = match backend {
        Backend::MariaDb => format!(
            "ALTER TABLE {} DROP FOREIGN KEY {};",
            quote_identifier(&table.name, backend),
            quote_identifier(name, backend)
        ),
        Backend::Postgres => format!(
            "ALTER TABLE {} DROP CONSTRAINT {};",
            quote_identifier(&table.name, backend),
            quote_identifier(name, backend)
        ),
        Backend::Sqlite => {
            return (
                format!(
                    "-- SQLite cannot drop foreign key {} without rebuilding table {}.",
                    name, table.name
                ),
                Risk::Unsupported,
            );
        }
    };
    (sql, Risk::RequiresApproval)
}

fn change_order(description: &str) -> u8 {
    if description.starts_with("create table ") {
        0
    } else if description.starts_with("drop foreign key ") {
        1
    } else if description.starts_with("drop ") && description.contains("index ") {
        // Keep old indexes until replacement indexes and foreign keys have
        // been installed. MariaDB may still need an old index to support an
        // existing FK even when the desired index has the same leading key.
        7
    } else if description.starts_with("add column ")
        || description.starts_with("add required column ")
    {
        3
    } else if description.starts_with("change ") {
        4
    } else if description.starts_with("add ") && description.contains("index ") {
        5
    } else if description.starts_with("add foreign key ") {
        6
    } else {
        8
    }
}

fn alter_column_sql(table: &Table, column: &Column, backend: Backend) -> String {
    match backend {
        Backend::Postgres => format!(
            "ALTER TABLE {} ALTER COLUMN {} TYPE {};",
            quote_identifier(&table.name, backend),
            quote_identifier(&column.name, backend),
            column.sql_type
        ),
        Backend::MariaDb => format!(
            "ALTER TABLE {} MODIFY COLUMN {};",
            quote_identifier(&table.name, backend),
            column_sql(column, backend)
        ),
        Backend::Sqlite => format!(
            "-- SQLite requires a table rebuild to change {}.{} from the current type to {};",
            table.name, column.name, column.sql_type
        ),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DatabaseError {
    pub message: String,
}

thread_local! {
    static QUERY_DEADLINE: Cell<Option<Instant>> = const { Cell::new(None) };
}

/// Temporarily bounds database work on the current thread by an absolute
/// request deadline. Dropping the guard restores the prior deadline.
pub struct QueryDeadlineGuard {
    previous: Option<Instant>,
}

impl Drop for QueryDeadlineGuard {
    fn drop(&mut self) {
        QUERY_DEADLINE.with(|deadline| deadline.set(self.previous));
    }
}

pub fn set_query_deadline(deadline: Instant) -> QueryDeadlineGuard {
    let previous = QUERY_DEADLINE.with(|active| {
        let previous = active.get();
        active.set(Some(previous.map_or(deadline, |value| value.min(deadline))));
        previous
    });
    QueryDeadlineGuard { previous }
}

fn remaining_query_budget() -> Result<Option<Duration>, DatabaseError> {
    QUERY_DEADLINE.with(|deadline| {
        deadline.get().map_or(Ok(None), |deadline| {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining < Duration::from_millis(1) {
                Err(DatabaseError {
                    message: "request deadline exceeded before database operation".into(),
                })
            } else {
                Ok(Some(remaining))
            }
        })
    })
}

const MARIADB_DEFAULT_CONNECT_TIMEOUT_SECS: u32 = 10;
const MARIADB_MAX_CONNECT_TIMEOUT_SECS: u32 = 300;
const MARIADB_DEFAULT_QUERY_TIMEOUT_SECS: u32 = 30;
const MARIADB_MAX_QUERY_TIMEOUT_SECS: u32 = 3600;
const MARIADB_DEFAULT_POOL_MAX_SIZE: u32 = 8;
const MARIADB_MAX_POOL_SIZE: u32 = 64;
const MARIADB_DEFAULT_POOL_WAIT_TIMEOUT_SECS: u32 = 10;
const MARIADB_MAX_POOL_WAIT_TIMEOUT_SECS: u32 = 300;
const MARIADB_MAX_CACHED_POOLS: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct MariaDbTimeouts {
    connect_seconds: u32,
    query_seconds: u32,
    pool_max_size: u32,
    pool_wait_seconds: u32,
}

impl MariaDbTimeouts {
    fn from_env() -> Result<Self, DatabaseError> {
        let connect_value = env::var_os("ZELYRA_DB_CONNECT_TIMEOUT_SECS");
        let query_value = env::var_os("ZELYRA_DB_QUERY_TIMEOUT_SECS");
        let pool_size_value = env::var_os("ZELYRA_DB_POOL_MAX_SIZE");
        let pool_wait_value = env::var_os("ZELYRA_DB_POOL_WAIT_TIMEOUT_SECS");
        let connect = connect_value.as_deref().and_then(|value| value.to_str());
        let query = query_value.as_deref().and_then(|value| value.to_str());
        let pool_size = pool_size_value.as_deref().and_then(|value| value.to_str());
        let pool_wait = pool_wait_value.as_deref().and_then(|value| value.to_str());
        if connect_value.is_some() && connect.is_none() {
            return Err(DatabaseError {
                message: "ZELYRA_DB_CONNECT_TIMEOUT_SECS must be a positive integer from 1 to 300"
                    .into(),
            });
        }
        if query_value.is_some() && query.is_none() {
            return Err(DatabaseError {
                message: "ZELYRA_DB_QUERY_TIMEOUT_SECS must be a positive integer from 1 to 3600"
                    .into(),
            });
        }
        if pool_size_value.is_some() && pool_size.is_none() {
            return Err(DatabaseError {
                message: "ZELYRA_DB_POOL_MAX_SIZE must be an integer from 1 to 64".into(),
            });
        }
        if pool_wait_value.is_some() && pool_wait.is_none() {
            return Err(DatabaseError {
                message: "ZELYRA_DB_POOL_WAIT_TIMEOUT_SECS must be an integer from 1 to 300".into(),
            });
        }
        Self::parse(connect, query, pool_size, pool_wait)
    }

    fn parse(
        connect: Option<&str>,
        query: Option<&str>,
        pool_size: Option<&str>,
        pool_wait: Option<&str>,
    ) -> Result<Self, DatabaseError> {
        Ok(Self {
            connect_seconds: parse_timeout(
                "ZELYRA_DB_CONNECT_TIMEOUT_SECS",
                connect,
                MARIADB_DEFAULT_CONNECT_TIMEOUT_SECS,
                MARIADB_MAX_CONNECT_TIMEOUT_SECS,
            )?,
            query_seconds: parse_timeout(
                "ZELYRA_DB_QUERY_TIMEOUT_SECS",
                query,
                MARIADB_DEFAULT_QUERY_TIMEOUT_SECS,
                MARIADB_MAX_QUERY_TIMEOUT_SECS,
            )?,
            pool_max_size: parse_timeout(
                "ZELYRA_DB_POOL_MAX_SIZE",
                pool_size,
                MARIADB_DEFAULT_POOL_MAX_SIZE,
                MARIADB_MAX_POOL_SIZE,
            )?,
            pool_wait_seconds: parse_timeout(
                "ZELYRA_DB_POOL_WAIT_TIMEOUT_SECS",
                pool_wait,
                MARIADB_DEFAULT_POOL_WAIT_TIMEOUT_SECS,
                MARIADB_MAX_POOL_WAIT_TIMEOUT_SECS,
            )?,
        })
    }

    fn connect_args(self) -> [String; 2] {
        [
            format!("--connect-timeout={}", self.connect_seconds),
            "--skip-reconnect".into(),
        ]
    }

    fn query_args(self) -> [String; 1] {
        [format!(
            "--init-command=SET SESSION max_statement_time={}",
            self.query_seconds
        )]
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct MariaDbTlsSettings {
    mode: MariaDbTlsMode,
    ca_cert_file: Option<PathBuf>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MariaDbTlsMode {
    Auto,
    Disabled,
    Required,
}

impl MariaDbTlsSettings {
    fn from_env() -> Result<Self, DatabaseError> {
        let mode = match env::var("ZELYRA_DB_TLS_MODE") {
            Ok(value) => value,
            Err(env::VarError::NotPresent) => "auto".into(),
            Err(env::VarError::NotUnicode(_)) => {
                return Err(DatabaseError {
                    message: "ZELYRA_DB_TLS_MODE must be `auto`, `disabled`, or `required`".into(),
                })
            }
        };
        let ca_cert_file = env::var_os("ZELYRA_DB_TLS_CA_CERT_FILE")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from);
        Self::parse(&mode, ca_cert_file)
    }

    fn parse(mode: &str, ca_cert_file: Option<PathBuf>) -> Result<Self, DatabaseError> {
        let mode = match mode {
            "auto" => MariaDbTlsMode::Auto,
            "disabled" => MariaDbTlsMode::Disabled,
            "required" => MariaDbTlsMode::Required,
            _ => {
                return Err(DatabaseError {
                    message: "ZELYRA_DB_TLS_MODE must be `auto`, `disabled`, or `required`".into(),
                })
            }
        };
        if ca_cert_file.is_some() && mode == MariaDbTlsMode::Disabled {
            return Err(DatabaseError {
                message:
                    "ZELYRA_DB_TLS_CA_CERT_FILE cannot be used when ZELYRA_DB_TLS_MODE=disabled"
                        .into(),
            });
        }
        if let Some(path) = &ca_cert_file {
            if !path.is_absolute() || !path.is_file() || path.to_str().is_none() {
                return Err(DatabaseError {
                    message: "ZELYRA_DB_TLS_CA_CERT_FILE must be an absolute path to a readable certificate file".into(),
                });
            }
            std::fs::File::open(path).map_err(|_| DatabaseError {
                message: "ZELYRA_DB_TLS_CA_CERT_FILE must be an absolute path to a readable certificate file".into(),
            })?;
        }
        Ok(Self { mode, ca_cert_file })
    }

    fn tls_required_for_host(&self, host: &str) -> bool {
        match self.mode {
            MariaDbTlsMode::Disabled => false,
            MariaDbTlsMode::Required => true,
            MariaDbTlsMode::Auto => self.ca_cert_file.is_some() || !is_local_database_host(host),
        }
    }

    fn ssl_opts_for_host(&self, host: &str) -> Option<SslOpts> {
        self.tls_required_for_host(host)
            .then(|| SslOpts::default().with_root_cert_path(self.ca_cert_file.clone()))
    }

    fn client_args_for_host(&self, host: &str) -> Result<Vec<String>, DatabaseError> {
        if !self.tls_required_for_host(host) {
            return Ok(Vec::new());
        }
        let mut args = vec!["--ssl".into(), "--ssl-verify-server-cert".into()];
        if let Some(path) = &self.ca_cert_file {
            let path = path.to_str().ok_or_else(|| DatabaseError {
                message: "ZELYRA_DB_TLS_CA_CERT_FILE must be an absolute path to a readable certificate file".into(),
            })?;
            args.push(format!("--ssl-ca={path}"));
        }
        Ok(args)
    }
}

fn is_local_database_host(host: &str) -> bool {
    if host.eq_ignore_ascii_case("localhost") || host.to_ascii_lowercase().ends_with(".localhost") {
        return true;
    }
    host.parse::<std::net::IpAddr>()
        .is_ok_and(|address| address.is_loopback())
}

fn parse_timeout(
    name: &str,
    value: Option<&str>,
    default: u32,
    maximum: u32,
) -> Result<u32, DatabaseError> {
    let Some(value) = value else {
        return Ok(default);
    };
    match value.parse::<u32>() {
        Ok(value) if (1..=maximum).contains(&value) => Ok(value),
        _ => Err(DatabaseError {
            message: format!("{name} must be a positive integer from 1 to {maximum}"),
        }),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backend {
    Postgres,
    MariaDb,
    Sqlite,
}

impl Backend {
    pub fn from_engine(engine: &str) -> Result<Self, DatabaseError> {
        match engine.to_ascii_lowercase().as_str() {
            "postgres" | "postgresql" => Ok(Self::Postgres),
            "mariadb" | "mysql" => Ok(Self::MariaDb),
            "sqlite" | "sqlite3" => Ok(Self::Sqlite),
            other => Err(DatabaseError {
                message: format!(
                    "unsupported database engine {other}; supported engines are postgres, mariadb, and sqlite"
                ),
            }),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Postgres => "postgres",
            Self::MariaDb => "mariadb",
            Self::Sqlite => "sqlite",
        }
    }
}

impl Schema {
    pub fn backend(&self) -> Backend {
        self.database
            .as_ref()
            .and_then(|database| Backend::from_engine(&database.engine).ok())
            .unwrap_or(Backend::MariaDb)
    }
}

impl fmt::Display for DatabaseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.message)
    }
}

pub fn inspect_postgres(database_url: &str) -> Result<Schema, DatabaseError> {
    let query = r#"
        WITH inspected_columns AS (
            SELECT
                c.table_schema,
                c.table_name,
                c.column_name,
                c.data_type,
                c.numeric_precision,
                c.numeric_scale,
                c.datetime_precision,
                c.udt_name,
                c.is_nullable,
                COALESCE(c.character_maximum_length::text, c.datetime_precision::text, '') AS character_maximum_length,
                c.ordinal_position,
                EXISTS (
                    SELECT 1
                    FROM pg_constraint constraint_row
                    JOIN pg_class table_row
                        ON table_row.oid = constraint_row.conrelid
                    JOIN pg_namespace schema_row
                        ON schema_row.oid = table_row.relnamespace
                    JOIN pg_attribute column_row
                        ON column_row.attrelid = table_row.oid
                        AND column_row.attname = c.column_name
                        AND NOT column_row.attisdropped
                    WHERE constraint_row.contype = 'p'
                        AND schema_row.nspname = c.table_schema
                        AND table_row.relname = c.table_name
                        AND column_row.attnum = ANY (constraint_row.conkey)
                ) AS is_primary_key,
                COALESCE((
                    c.is_identity = 'YES'
                    OR left(lower(c.column_default), 8) = 'nextval('
                ), false) AS is_auto_generated,
                c.column_default
            FROM information_schema.columns c
            WHERE c.table_schema = 'public'
                AND c.table_name NOT IN ('_zelyra_schema_history', '_zelyra_outbox', '_zelyra_zero_downtime_migrations')
        )
        SELECT
            table_name,
            column_name,
            CASE WHEN data_type = 'numeric' AND numeric_precision IS NOT NULL
                THEN 'NUMERIC(' || numeric_precision::text || ',' || numeric_scale::text || ')'
                ELSE data_type END AS data_type,
            udt_name,
            is_nullable,
            character_maximum_length,
            is_primary_key,
            is_auto_generated,
            CASE
                WHEN is_auto_generated OR column_default IS NULL THEN 'N'
                ELSE 'V' || encode(convert_to(column_default, 'UTF8'), 'hex')
            END
        FROM inspected_columns
        ORDER BY table_name, ordinal_position
    "#;
    let output = run_psql(database_url, query)?;
    let mut schema = parse_inspection_output(&output)?;
    let index_output = run_psql(
        database_url,
        "SELECT t.relname, i.relname, pg_get_indexdef(i.oid), EXISTS (SELECT 1 FROM pg_constraint c WHERE c.conindid = i.oid AND c.contype = 'u') FROM pg_index x JOIN pg_class t ON t.oid = x.indrelid JOIN pg_class i ON i.oid = x.indexrelid JOIN pg_namespace n ON n.oid = t.relnamespace WHERE n.nspname = 'public' AND t.relname NOT IN ('_zelyra_schema_history', '_zelyra_outbox', '_zelyra_zero_downtime_migrations') AND NOT EXISTS (SELECT 1 FROM pg_constraint c WHERE c.conindid = i.oid AND c.contype = 'p') ORDER BY t.relname, i.relname",
    )?;
    parse_index_output(&mut schema, &index_output)?;
    let foreign_keys = run_psql(
        database_url,
        "SELECT child.relname, child_column.attname, parent.relname, parent_column.attname, constraint_row.conname, CASE constraint_row.confdeltype WHEN 'c' THEN 'CASCADE' WHEN 'r' THEN 'RESTRICT' WHEN 'n' THEN 'SET NULL' WHEN 'd' THEN 'SET DEFAULT' ELSE 'NO ACTION' END FROM pg_constraint constraint_row JOIN pg_class child ON child.oid = constraint_row.conrelid JOIN pg_namespace child_schema ON child_schema.oid = child.relnamespace JOIN pg_class parent ON parent.oid = constraint_row.confrelid JOIN LATERAL unnest(constraint_row.conkey) WITH ORDINALITY AS child_key(attnum, position) ON TRUE JOIN LATERAL unnest(constraint_row.confkey) WITH ORDINALITY AS parent_key(attnum, position) ON parent_key.position = child_key.position JOIN pg_attribute child_column ON child_column.attrelid = child.oid AND child_column.attnum = child_key.attnum JOIN pg_attribute parent_column ON parent_column.attrelid = parent.oid AND parent_column.attnum = parent_key.attnum WHERE constraint_row.contype = 'f' AND child_schema.nspname = 'public' AND child.relname NOT IN ('_zelyra_schema_history', '_zelyra_outbox', '_zelyra_zero_downtime_migrations') ORDER BY child.relname, constraint_row.conname, child_key.position",
    )?;
    parse_foreign_key_output(&mut schema, &foreign_keys)?;
    Ok(schema)
}

fn run_psql(database_url: &str, query: &str) -> Result<String, DatabaseError> {
    let (connection_url, password) = psql_connection_parts(database_url)?;
    let mut command = Command::new("psql");
    command.args(["-X", "-At", "-F", "\t", "-d", &connection_url, "-c", query]);
    if let Some(password) = password {
        command.env("PGPASSWORD", password);
    }
    let output = command.output().map_err(|error| DatabaseError {
        message: format!("could not start psql: {error}"),
    })?;
    if !output.status.success() {
        return Err(DatabaseError {
            message: String::from_utf8_lossy(&output.stderr).trim().to_string(),
        });
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn psql_connection_parts(database_url: &str) -> Result<(String, Option<String>), DatabaseError> {
    let credentials = ParsedDatabaseCredentials::parse(database_url)?;
    if credentials.backend != Backend::Postgres {
        return Err(DatabaseError {
            message: "psql requires a PostgreSQL connection URL".into(),
        });
    }
    let mut connection_url = url::Url::parse(database_url).map_err(|_| DatabaseError {
        message: "database URL is invalid".into(),
    })?;
    connection_url
        .set_password(None)
        .map_err(|()| DatabaseError {
            message: "database URL credentials cannot be separated safely".into(),
        })?;
    Ok((connection_url.to_string(), credentials.password))
}

fn parse_inspection_output(output: &str) -> Result<Schema, DatabaseError> {
    let mut tables: Vec<Table> = Vec::new();
    for line in output.lines().filter(|line| !line.trim().is_empty()) {
        let fields = line.split('\t').collect::<Vec<_>>();
        if fields.len() != 9 {
            return Err(DatabaseError {
                message: format!(
                    "unexpected PostgreSQL column metadata with {} fields",
                    fields.len()
                ),
            });
        }
        let table_name = fields[0].to_string();
        let sql_type = inspected_sql_type(fields[2], fields[3], fields[5]);
        let primary_key = parse_postgres_bool(fields[6])?;
        let auto = parse_postgres_bool(fields[7])?;
        let column = Column {
            name: fields[1].to_string(),
            sql_type,
            nullable: fields[4] == "YES",
            primary_key,
            auto,
            unique: false,
            default: postgres_default_value(fields[8], auto)?,
        };
        if let Some(table) = tables.iter_mut().find(|table| table.name == table_name) {
            table.columns.push(column);
        } else {
            tables.push(Table {
                name: table_name,
                tenant_scope_column: None,
                columns: vec![column],
                foreign_keys: Vec::new(),
                indexes: Vec::new(),
                uniques: Vec::new(),
            });
        }
    }
    Ok(Schema {
        database: None,
        tables,
    })
}

fn parse_postgres_bool(value: &str) -> Result<bool, DatabaseError> {
    match value {
        "t" => Ok(true),
        "f" => Ok(false),
        _ => Err(DatabaseError {
            message: "unexpected PostgreSQL boolean metadata".into(),
        }),
    }
}

fn postgres_default_value(
    encoded: &str,
    auto_generated: bool,
) -> Result<Option<String>, DatabaseError> {
    if auto_generated || encoded == "N" {
        return Ok(None);
    }
    let Some(hex) = encoded.strip_prefix('V') else {
        return Err(DatabaseError {
            message: "unexpected PostgreSQL default metadata marker".into(),
        });
    };
    decode_hex_metadata(hex).map(Some)
}

fn inspected_sql_type(data_type: &str, _udt_name: &str, length: &str) -> String {
    match data_type {
        "character varying" if !length.is_empty() => format!("VARCHAR({length})"),
        "character varying" => "TEXT".into(),
        "timestamp with time zone" if !length.is_empty() => format!("TIMESTAMPTZ({length})"),
        "timestamp with time zone" => "TIMESTAMPTZ".into(),
        "time without time zone" if !length.is_empty() => {
            format!("TIME({length})")
        }
        "time without time zone" => "TIME".into(),
        "double precision" => "DOUBLE PRECISION".into(),
        "integer" => "INTEGER".into(),
        "bigint" => "BIGINT".into(),
        "boolean" => "BOOLEAN".into(),
        "numeric" => "NUMERIC".into(),
        "text" => "TEXT".into(),
        other => other.to_uppercase(),
    }
}

fn parse_index_output(schema: &mut Schema, output: &str) -> Result<(), DatabaseError> {
    for line in output.lines().filter(|line| !line.trim().is_empty()) {
        let fields = line.split('\t').collect::<Vec<_>>();
        if fields.len() < 3 {
            return Err(DatabaseError {
                message: format!("unexpected psql index row: {line}"),
            });
        }
        if fields[1].ends_with("_pkey") {
            continue;
        }
        let definition = fields[2];
        let Some(open) = definition.rfind('(') else {
            continue;
        };
        let Some(close) = definition[open..].find(')') else {
            continue;
        };
        let columns = definition[open + 1..open + close]
            .split(',')
            .map(|column| column.trim().trim_matches('"').to_string())
            .collect::<Vec<_>>();
        if let Some(table) = schema
            .tables
            .iter_mut()
            .find(|table| table.name == fields[0])
        {
            table.indexes.push(Index {
                name: fields[1].to_string(),
                columns,
                unique: definition.starts_with("CREATE UNIQUE INDEX"),
                constraint_owned: fields.get(3) == Some(&"t"),
            });
        }
    }
    Ok(())
}

pub fn apply_postgres(database_url: &str, sql: &str) -> Result<(), DatabaseError> {
    let (connection_url, password) = psql_connection_parts(database_url)?;
    let mut child = Command::new("psql")
        .args([
            "-X",
            "-1",
            "-v",
            "ON_ERROR_STOP=1",
            "-d",
            &connection_url,
            "-f",
            "-",
        ])
        .envs(
            password
                .map(|password| [("PGPASSWORD", password)])
                .into_iter()
                .flatten(),
        )
        .stdin(Stdio::piped())
        .stdout(Stdio::inherit())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| DatabaseError {
            message: format!("could not start psql: {error}"),
        })?;
    child
        .stdin
        .take()
        .unwrap()
        .write_all(sql.as_bytes())
        .map_err(|error| DatabaseError {
            message: format!("could not send SQL to psql: {error}"),
        })?;
    let output = child.wait_with_output().map_err(|error| DatabaseError {
        message: format!("could not wait for psql: {error}"),
    })?;
    if output.status.success() {
        Ok(())
    } else {
        Err(DatabaseError {
            message: String::from_utf8_lossy(&output.stderr).trim().to_string(),
        })
    }
}

pub fn inspect_mariadb(database_url: &str) -> Result<Schema, DatabaseError> {
    // Laravel commonly selects its `mysql` driver while running against a
    // MariaDB server. Select the server-specific, bounded statement timeout
    // from the server version, not from the URL scheme.
    let server_version = run_mariadb_command(database_url, "SELECT VERSION()", None, None)?;
    let mysql_server = mysql_server_from_version(&server_version);
    let output = run_mariadb_command(
        database_url,
        "SELECT c.TABLE_NAME, c.COLUMN_NAME, c.COLUMN_TYPE, c.IS_NULLABLE, c.COLUMN_KEY, c.EXTRA, COALESCE(c.CHARACTER_MAXIMUM_LENGTH, c.DATETIME_PRECISION, ''), COALESCE(c.NUMERIC_PRECISION, ''), COALESCE(c.NUMERIC_SCALE, ''), CASE WHEN c.COLUMN_DEFAULT IS NULL THEN 'N' ELSE CONCAT('V', HEX(CAST(c.COLUMN_DEFAULT AS CHAR CHARACTER SET utf8mb4))) END, EXISTS (SELECT 1 FROM information_schema.KEY_COLUMN_USAGE pk WHERE pk.CONSTRAINT_SCHEMA = c.TABLE_SCHEMA AND pk.TABLE_NAME = c.TABLE_NAME AND pk.COLUMN_NAME = c.COLUMN_NAME AND pk.CONSTRAINT_NAME = 'PRIMARY') FROM information_schema.COLUMNS c WHERE c.TABLE_SCHEMA = DATABASE() AND c.TABLE_NAME NOT IN ('_zelyra_schema_history', '_zelyra_outbox', '_zelyra_zero_downtime_migrations') ORDER BY c.TABLE_NAME, c.ORDINAL_POSITION",
        None,
        Some(mysql_server),
    )?;
    let mut schema = parse_mariadb_columns(&output)?;
    let json_checks = run_mariadb_command(
        database_url,
        "SELECT tc.TABLE_NAME, HEX(cc.CHECK_CLAUSE) FROM information_schema.TABLE_CONSTRAINTS tc JOIN information_schema.CHECK_CONSTRAINTS cc ON cc.CONSTRAINT_SCHEMA = tc.CONSTRAINT_SCHEMA AND cc.CONSTRAINT_NAME = tc.CONSTRAINT_NAME WHERE tc.CONSTRAINT_SCHEMA = DATABASE() AND tc.TABLE_NAME NOT IN ('_zelyra_schema_history', '_zelyra_outbox', '_zelyra_zero_downtime_migrations') AND tc.CONSTRAINT_TYPE = 'CHECK' ORDER BY tc.TABLE_NAME, tc.CONSTRAINT_NAME",
        None,
        Some(mysql_server),
    )?;
    parse_mariadb_json_checks(&mut schema, &json_checks)?;
    let indexes = run_mariadb_command(
        database_url,
        "SELECT TABLE_NAME, INDEX_NAME, NON_UNIQUE, SEQ_IN_INDEX, COLUMN_NAME FROM information_schema.STATISTICS WHERE TABLE_SCHEMA = DATABASE() AND TABLE_NAME NOT IN ('_zelyra_schema_history', '_zelyra_outbox', '_zelyra_zero_downtime_migrations') AND INDEX_NAME <> 'PRIMARY' ORDER BY TABLE_NAME, INDEX_NAME, SEQ_IN_INDEX",
        None,
        Some(mysql_server),
    )?;
    parse_mariadb_indexes(&mut schema, &indexes)?;
    let foreign_keys = run_mariadb_command(
        database_url,
        "SELECT kcu.TABLE_NAME, kcu.COLUMN_NAME, kcu.REFERENCED_TABLE_NAME, kcu.REFERENCED_COLUMN_NAME, kcu.CONSTRAINT_NAME, rules.DELETE_RULE FROM information_schema.KEY_COLUMN_USAGE kcu JOIN information_schema.REFERENTIAL_CONSTRAINTS rules ON rules.CONSTRAINT_SCHEMA = kcu.CONSTRAINT_SCHEMA AND rules.CONSTRAINT_NAME = kcu.CONSTRAINT_NAME AND rules.TABLE_NAME = kcu.TABLE_NAME WHERE kcu.TABLE_SCHEMA = DATABASE() AND kcu.TABLE_NAME NOT IN ('_zelyra_schema_history', '_zelyra_outbox', '_zelyra_zero_downtime_migrations') AND kcu.REFERENCED_TABLE_NAME IS NOT NULL ORDER BY kcu.TABLE_NAME, kcu.CONSTRAINT_NAME, kcu.ORDINAL_POSITION",
        None,
        Some(mysql_server),
    )?;
    parse_foreign_key_output(&mut schema, &foreign_keys)?;
    Ok(schema)
}

fn mysql_server_from_version(version: &str) -> bool {
    !version.to_ascii_lowercase().contains("mariadb")
}

pub fn apply_mariadb(database_url: &str, sql: &str) -> Result<(), DatabaseError> {
    run_mariadb_sql(database_url, sql, None)
}

/// Runs an operation while holding a database-scoped MariaDB advisory lock.
/// The server releases the lock if the process or connection is interrupted.
pub fn with_mariadb_schema_lock<T>(
    database_url: &str,
    operation: impl FnOnce() -> Result<T, DatabaseError>,
) -> Result<T, DatabaseError> {
    let settings = MariaDbTimeouts::from_env()?;
    let tls = MariaDbTlsSettings::from_env()?;
    let pool = mariadb_pool(database_url, settings, tls)?;
    let mut connection = acquire_mariadb_connection(&pool, settings)?;
    let lock_name = mariadb_schema_lock_name(database_url)?;
    let acquired: Option<i64> = connection
        .connection
        .exec_first("SELECT GET_LOCK(?, 0)", (lock_name.as_str(),))
        .map_err(mariadb_driver_error)?;
    if acquired != Some(1) {
        return Err(DatabaseError {
            message: "another Zelyra schema migration is active for this database".into(),
        });
    }
    let guard = MariaDbSchemaLockGuard {
        connection: &mut connection.connection,
        lock_name,
    };
    let result = operation();
    drop(guard);
    result
}

/// Returns whether a Zelyra schema migration currently holds this database's
/// advisory lock. A journal entry marked `running` without this lock is stale
/// and can be reported as interrupted.
pub fn mariadb_schema_migration_lock_is_held(database_url: &str) -> Result<bool, DatabaseError> {
    let lock_name = mariadb_schema_lock_name(database_url)?;
    let held = run_mariadb(
        database_url,
        &format!("SELECT IS_USED_LOCK('{}') IS NOT NULL", lock_name),
        None,
    )?;
    match held.trim() {
        "1" => Ok(true),
        "0" => Ok(false),
        _ => Err(DatabaseError {
            message: "MariaDB returned an invalid schema migration lock status".into(),
        }),
    }
}

/// Runs a read-only query through the configured MariaDB client connection.
pub fn query_mariadb(database_url: &str, query: &str) -> Result<String, DatabaseError> {
    run_mariadb(database_url, query, None)
}

struct MariaDbSchemaLockGuard<'a> {
    connection: &'a mut Conn,
    lock_name: String,
}

impl Drop for MariaDbSchemaLockGuard<'_> {
    fn drop(&mut self) {
        let _ = self
            .connection
            .exec_first::<Option<i64>, _, _>("SELECT RELEASE_LOCK(?)", (self.lock_name.as_str(),));
    }
}

fn mariadb_schema_lock_name(database_url: &str) -> Result<String, DatabaseError> {
    let connection = parse_mariadb_url(database_url)?;
    // Named locks are scoped to a MariaDB server, not a database. Key only on
    // the database name so aliases such as a service DNS name and its IP still
    // coordinate migrations. Same-name databases on different servers may
    // contend unnecessarily, but migrations through host aliases cannot race.
    let database = connection.database.to_ascii_lowercase();
    let digest = format!("{:x}", Sha256::digest(database.as_bytes()));
    Ok(format!("zelyra:mig:{}", &digest[..52]))
}

pub fn count_null_values(
    database_url: &str,
    backend: Backend,
    table: &str,
    column: &str,
) -> Result<u64, DatabaseError> {
    let query = nullability_count_sql(table, column, backend);
    let output = match backend {
        Backend::MariaDb => run_mariadb(database_url, &query, None)?,
        Backend::Postgres => run_psql(database_url, &query)?,
        Backend::Sqlite => {
            return Err(DatabaseError {
                message: "nullability preflight is not supported for SQLite schema changes".into(),
            });
        }
    };
    output.trim().parse().map_err(|_| DatabaseError {
        message: "database returned an invalid NULL row count".into(),
    })
}

pub fn count_duplicate_value_groups(
    database_url: &str,
    backend: Backend,
    table: &str,
    columns: &[String],
) -> Result<u64, DatabaseError> {
    if columns.is_empty() {
        return Err(DatabaseError {
            message: "unique-index preflight requires at least one column".into(),
        });
    }
    let query = duplicate_value_groups_sql(table, columns, backend);
    let output = match backend {
        Backend::MariaDb => run_mariadb(database_url, &query, None)?,
        Backend::Postgres => run_psql(database_url, &query)?,
        Backend::Sqlite => run_sqlite(&sqlite_path(database_url)?, &query)?,
    };
    output.trim().parse().map_err(|_| DatabaseError {
        message: "database returned an invalid duplicate group count".into(),
    })
}

pub fn count_foreign_key_orphans(
    database_url: &str,
    backend: Backend,
    preflight: &ForeignKeyPreflight,
) -> Result<u64, DatabaseError> {
    let query = foreign_key_orphans_sql(preflight, backend);
    let output = match backend {
        Backend::MariaDb => run_mariadb(database_url, &query, None)?,
        Backend::Postgres => run_psql(database_url, &query)?,
        Backend::Sqlite => run_sqlite(&sqlite_path(database_url)?, &query)?,
    };
    output.trim().parse().map_err(|_| DatabaseError {
        message: "database returned an invalid foreign-key orphan count".into(),
    })
}

fn duplicate_value_groups_sql(table: &str, columns: &[String], backend: Backend) -> String {
    let table = quote_identifier(table, backend);
    let columns = columns
        .iter()
        .map(|column| quote_identifier(column, backend))
        .collect::<Vec<_>>();
    let non_null = columns
        .iter()
        .map(|column| format!("{column} IS NOT NULL"))
        .collect::<Vec<_>>()
        .join(" AND ");
    let grouped_columns = columns.join(", ");
    format!(
        "SELECT COUNT(*) FROM (SELECT {grouped_columns} FROM {table} WHERE {non_null} GROUP BY {grouped_columns} HAVING COUNT(*) > 1) AS zelyra_duplicate_groups"
    )
}

fn foreign_key_orphans_sql(preflight: &ForeignKeyPreflight, backend: Backend) -> String {
    let table = quote_identifier(&preflight.table, backend);
    let child_columns = if preflight.columns.is_empty() {
        vec![preflight.column.as_str()]
    } else {
        preflight.columns.iter().map(String::as_str).collect()
    };
    let parent_columns = if preflight.referenced_columns.is_empty() {
        vec![preflight.referenced_column.as_str()]
    } else {
        preflight
            .referenced_columns
            .iter()
            .map(String::as_str)
            .collect()
    };
    let child_non_null = child_columns
        .iter()
        .map(|column| {
            format!(
                "zelyra_child.{} IS NOT NULL",
                quote_identifier(column, backend)
            )
        })
        .collect::<Vec<_>>()
        .join(" AND ");
    if !preflight.referenced_table_exists {
        return format!("SELECT COUNT(*) FROM {table} AS zelyra_child WHERE {child_non_null}");
    }
    let referenced_table = quote_identifier(&preflight.referenced_table, backend);
    let join = child_columns
        .iter()
        .zip(parent_columns.iter())
        .map(|(child, parent)| {
            format!(
                "zelyra_child.{} = zelyra_parent.{}",
                quote_identifier(child, backend),
                quote_identifier(parent, backend)
            )
        })
        .collect::<Vec<_>>()
        .join(" AND ");
    let parent_key = quote_identifier(parent_columns[0], backend);
    format!(
        "SELECT COUNT(*) FROM {table} AS zelyra_child LEFT JOIN {referenced_table} AS zelyra_parent ON {join} WHERE {child_non_null} AND zelyra_parent.{parent_key} IS NULL"
    )
}

pub fn table_has_rows(
    database_url: &str,
    backend: Backend,
    table: &str,
) -> Result<bool, DatabaseError> {
    let query = table_has_rows_sql(table, backend);
    let output = match backend {
        Backend::MariaDb => run_mariadb(database_url, &query, None)?,
        Backend::Postgres => run_psql(database_url, &query)?,
        Backend::Sqlite => run_sqlite(&sqlite_path(database_url)?, &query)?,
    };
    match output.trim().parse::<u8>() {
        Ok(0) => Ok(false),
        Ok(1) => Ok(true),
        _ => Err(DatabaseError {
            message: "database returned an invalid table row-presence result".into(),
        }),
    }
}

#[derive(Clone, Debug)]
pub enum QueryValue {
    Null,
    Int(i64),
    UInt(u64),
    Float(f64),
    /// Exact fixed-point text; bound as a numeric value rather than binary Float.
    Decimal(String),
    Date(String),
    Time(String),
    Timestamp(i64),
    Bool(bool),
    String(String),
    Json(String),
}

/// Native result families retained independently of the legacy text view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueryColumnType {
    Null,
    Text,
    Integer,
    Decimal,
    Float,
    Bool,
    Date,
    Time,
    Timestamp,
    Json,
    Unsupported,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct QueryResult {
    pub columns: Vec<String>,
    /// Compatibility view: SQL NULL remains `\\N`; never infer nullness from it.
    pub rows: Vec<Vec<String>>,
    pub nulls: Vec<Vec<bool>>,
    pub column_types: Vec<QueryColumnType>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BoundedQueryResult {
    pub result: QueryResult,
    pub cells_truncated: bool,
}

#[derive(Clone, Copy, Default)]
struct QueryResultLimits {
    max_rows: Option<usize>,
    max_cell_characters: Option<usize>,
}

/// Credentials extracted from a supported database connection URL.
/// The password is kept out of diagnostic formatting and command arguments.
#[derive(Clone, PartialEq, Eq)]
pub struct ParsedDatabaseCredentials {
    pub backend: Backend,
    pub host: String,
    pub port: u16,
    pub user: String,
    pub password: Option<String>,
    pub database: String,
}

impl ParsedDatabaseCredentials {
    pub fn parse(database_url: &str) -> Result<Self, DatabaseError> {
        let url = url::Url::parse(database_url).map_err(|_| DatabaseError {
            message: "database URL is invalid".into(),
        })?;
        let backend = match url.scheme() {
            "mysql" | "mariadb" => Backend::MariaDb,
            "postgres" | "postgresql" => Backend::Postgres,
            other => {
                return Err(DatabaseError {
                    message: format!("database console does not support URL scheme `{other}`"),
                })
            }
        };
        let default_port = match backend {
            Backend::MariaDb => 3306,
            Backend::Postgres => 5432,
            Backend::Sqlite => unreachable!(),
        };
        let host = url.host_str().ok_or_else(|| DatabaseError {
            message: "database URL has no host".into(),
        })?;
        let database = url.path().trim_start_matches('/');
        if database.is_empty() {
            return Err(DatabaseError {
                message: "database URL has no database name".into(),
            });
        }
        Ok(Self {
            backend,
            host: host.to_owned(),
            port: url.port().unwrap_or(default_port),
            user: percent_decode_url_component(url.username())?,
            password: url
                .password()
                .map(percent_decode_url_component)
                .transpose()?,
            database: percent_decode_url_component(database)?,
        })
    }
}

fn percent_decode_url_component(value: &str) -> Result<String, DatabaseError> {
    let bytes = value.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            if index + 2 >= bytes.len() {
                return Err(DatabaseError {
                    message: "database URL contains invalid percent encoding".into(),
                });
            }
            let hex =
                std::str::from_utf8(&bytes[index + 1..index + 3]).map_err(|_| DatabaseError {
                    message: "database URL contains invalid percent encoding".into(),
                })?;
            decoded.push(u8::from_str_radix(hex, 16).map_err(|_| DatabaseError {
                message: "database URL contains invalid percent encoding".into(),
            })?);
            index += 3;
        } else {
            decoded.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(decoded).map_err(|_| DatabaseError {
        message: "database URL contains invalid UTF-8 encoding".into(),
    })
}

#[derive(Clone, Debug)]
pub struct Query {
    pub sql: String,
    pub params: Vec<(String, QueryValue)>,
}

pub fn execute_mariadb_query(
    database_url: &str,
    sql: &str,
    params: Vec<(String, QueryValue)>,
) -> Result<QueryResult, DatabaseError> {
    let mut results = execute_mariadb_queries(
        database_url,
        &[Query {
            sql: sql.into(),
            params,
        }],
        false,
    )?;
    Ok(results.pop().unwrap_or_default())
}

/// Executes one parameterized PostgreSQL query using the process-wide pool.
/// Supported native scalar results retain their type family and nullness;
/// the legacy string view matches the MariaDB query API. Unsupported native
/// result types are rejected.
pub fn execute_postgres_query(
    database_url: &str,
    sql: &str,
    params: Vec<(String, QueryValue)>,
) -> Result<QueryResult, DatabaseError> {
    let query = Query {
        sql: sql.into(),
        params,
    };
    let (sql, params) = prepare_postgres_query(&query)?;
    let settings = MariaDbTimeouts::from_env()?;
    let tls = MariaDbTlsSettings::from_env()?;
    execute_postgres_batch(
        database_url,
        settings,
        tls,
        &[(sql, params)],
        false,
        false,
        QueryResultLimits::default(),
    )
    .map(|mut results| results.pop().map(|(result, _)| result).unwrap_or_default())
}

/// Executes a PostgreSQL batch on one connection. When `transaction` is true,
/// the batch is committed only after all statements succeed.
pub fn execute_postgres_queries(
    database_url: &str,
    queries: &[Query],
    transaction: bool,
) -> Result<Vec<QueryResult>, DatabaseError> {
    let prepared = queries
        .iter()
        .map(prepare_postgres_query)
        .collect::<Result<Vec<_>, _>>()?;
    if prepared.is_empty() && !transaction {
        return Ok(Vec::new());
    }
    let settings = MariaDbTimeouts::from_env()?;
    let tls = MariaDbTlsSettings::from_env()?;
    execute_postgres_batch(
        database_url,
        settings,
        tls,
        &prepared,
        transaction,
        false,
        QueryResultLimits::default(),
    )
    .map(|results| results.into_iter().map(|(result, _)| result).collect())
}

/// Executes one query in a database-enforced read-only transaction.
pub fn execute_read_only_query(
    database_url: &str,
    sql: &str,
    params: Vec<(String, QueryValue)>,
) -> Result<QueryResult, DatabaseError> {
    if is_postgres_url(database_url) {
        let query = Query {
            sql: sql.into(),
            params,
        };
        let prepared = vec![prepare_postgres_query(&query)?];
        let settings = MariaDbTimeouts::from_env()?;
        let tls = MariaDbTlsSettings::from_env()?;
        return execute_postgres_batch(
            database_url,
            settings,
            tls,
            &prepared,
            true,
            true,
            QueryResultLimits::default(),
        )
        .map(|mut results| results.pop().map(|(result, _)| result).unwrap_or_default());
    }
    execute_mariadb_queries_with_options(
        database_url,
        &[Query {
            sql: sql.into(),
            params,
        }],
        true,
        true,
    )
    .map(|mut results| results.pop().unwrap_or_default())
}

/// Executes a read-only query while bounding each decoded text result cell.
/// The returned value is clipped to `max_characters` and marked with an ellipsis.
pub fn execute_read_only_query_with_cell_limit(
    database_url: &str,
    sql: &str,
    params: Vec<(String, QueryValue)>,
    max_characters: usize,
) -> Result<BoundedQueryResult, DatabaseError> {
    execute_read_only_query_with_limits(database_url, sql, params, None, max_characters)
}

/// Executes a read-only query while retaining at most `max_rows` decoded rows
/// and bounding each decoded text result cell. Drivers continue consuming the
/// result stream so pooled connections remain synchronized.
pub fn execute_read_only_query_with_limits(
    database_url: &str,
    sql: &str,
    params: Vec<(String, QueryValue)>,
    max_rows: Option<usize>,
    max_characters: usize,
) -> Result<BoundedQueryResult, DatabaseError> {
    if is_postgres_url(database_url) {
        let query = Query {
            sql: sql.into(),
            params,
        };
        let prepared = vec![prepare_postgres_query(&query)?];
        let settings = MariaDbTimeouts::from_env()?;
        let tls = MariaDbTlsSettings::from_env()?;
        return execute_postgres_batch(
            database_url,
            settings,
            tls,
            &prepared,
            true,
            true,
            QueryResultLimits {
                max_rows,
                max_cell_characters: Some(max_characters),
            },
        )
        .map(|mut results| {
            let (result, cells_truncated) = results.pop().unwrap_or_default();
            BoundedQueryResult {
                result,
                cells_truncated,
            }
        });
    }
    execute_mariadb_queries_with_cell_limit(
        database_url,
        &[Query {
            sql: sql.into(),
            params,
        }],
        true,
        max_rows,
        Some(max_characters),
    )
    .map(|mut results| {
        let (result, cells_truncated) = results.pop().unwrap_or_default();
        BoundedQueryResult {
            result,
            cells_truncated,
        }
    })
}

/// Executes one explicitly authorized mutation in a transaction and returns
/// its result. The caller must make the opt-in visible to the operator.
pub fn execute_transactional_query(
    database_url: &str,
    sql: &str,
    params: Vec<(String, QueryValue)>,
) -> Result<QueryResult, DatabaseError> {
    if is_postgres_url(database_url) {
        let query = Query {
            sql: sql.into(),
            params,
        };
        let prepared = vec![prepare_postgres_query(&query)?];
        let settings = MariaDbTimeouts::from_env()?;
        let tls = MariaDbTlsSettings::from_env()?;
        return execute_postgres_batch(
            database_url,
            settings,
            tls,
            &prepared,
            true,
            false,
            QueryResultLimits::default(),
        )
        .map(|mut results| results.pop().map(|(result, _)| result).unwrap_or_default());
    }
    execute_mariadb_queries_with_options(
        database_url,
        &[Query {
            sql: sql.into(),
            params,
        }],
        true,
        false,
    )
    .map(|mut results| results.pop().unwrap_or_default())
}

fn execute_postgres_batch(
    database_url: &str,
    settings: MariaDbTimeouts,
    tls: MariaDbTlsSettings,
    prepared: &[(String, Vec<Box<dyn PostgresToSql + Sync>>)],
    transaction: bool,
    read_only: bool,
    result_limits: QueryResultLimits,
) -> Result<Vec<(QueryResult, bool)>, DatabaseError> {
    let pool = postgres_pool(database_url, settings, tls)?;
    let pool_wait = postgres_pool_wait_timeout(settings)?;
    match &pool {
        PostgresPool::Plain(pool) => {
            let mut client = pool.get_timeout(pool_wait).map_err(postgres_pool_error)?;
            execute_postgres_prepared_batch(
                &mut client,
                settings,
                prepared,
                transaction,
                read_only,
                result_limits.max_rows,
                result_limits.max_cell_characters,
            )
        }
        PostgresPool::Tls(pool) => {
            let mut client = pool.get_timeout(pool_wait).map_err(postgres_pool_error)?;
            execute_postgres_prepared_batch(
                &mut client,
                settings,
                prepared,
                transaction,
                read_only,
                result_limits.max_rows,
                result_limits.max_cell_characters,
            )
        }
    }
}

fn postgres_pool_wait_timeout(settings: MariaDbTimeouts) -> Result<Duration, DatabaseError> {
    let configured = Duration::from_secs(u64::from(settings.pool_wait_seconds));
    remaining_query_budget()
        .map(|budget| budget.map_or(configured, |remaining| configured.min(remaining)))
}

fn postgres_statement_timeout_millis(settings: MariaDbTimeouts) -> Result<u32, DatabaseError> {
    let configured = settings.query_seconds.saturating_mul(1000);
    let Some(remaining) = remaining_query_budget()? else {
        return Ok(configured);
    };
    let remaining_millis = u32::try_from(remaining.as_millis()).unwrap_or(u32::MAX);
    let timeout = configured.min(remaining_millis);
    if timeout == 0 {
        return Err(DatabaseError {
            message: "request deadline exceeded before database statement".into(),
        });
    }
    Ok(timeout)
}

fn execute_postgres_prepared_batch(
    client: &mut PostgresClient,
    settings: MariaDbTimeouts,
    prepared: &[(String, Vec<Box<dyn PostgresToSql + Sync>>)],
    transaction: bool,
    read_only: bool,
    max_rows: Option<usize>,
    max_cell_characters: Option<usize>,
) -> Result<Vec<(QueryResult, bool)>, DatabaseError> {
    if transaction {
        client
            .batch_execute(if read_only {
                "BEGIN READ ONLY"
            } else {
                "BEGIN"
            })
            .map_err(postgres_driver_error)?;
    }
    let mut results = Vec::with_capacity(prepared.len());
    for (sql, params) in prepared {
        let timeout_millis = match postgres_statement_timeout_millis(settings) {
            Ok(timeout) => timeout,
            Err(error) => {
                if transaction {
                    let _ = client.batch_execute("ROLLBACK");
                }
                return Err(error);
            }
        };
        if let Err(error) =
            client.batch_execute(&format!("SET statement_timeout = {timeout_millis}"))
        {
            if transaction {
                let _ = client.batch_execute("ROLLBACK");
            }
            return Err(postgres_driver_error(error));
        }
        match execute_prepared_postgres_query(
            &mut *client,
            sql,
            params,
            max_rows,
            max_cell_characters,
        ) {
            Ok(result) => results.push(result),
            Err(error) => {
                if transaction {
                    let _ = client.batch_execute("ROLLBACK");
                }
                return Err(error);
            }
        }
    }
    if transaction {
        client
            .batch_execute("COMMIT")
            .map_err(postgres_driver_error)?;
    }
    Ok(results)
}

fn prepare_postgres_query(
    query: &Query,
) -> Result<(String, Vec<Box<dyn PostgresToSql + Sync>>), DatabaseError> {
    let exact_parameters = query
        .params
        .iter()
        .filter_map(|(name, value)| {
            matches!(value, QueryValue::Decimal(_) | QueryValue::UInt(_)).then_some(name.as_str())
        })
        .collect::<HashSet<_>>();
    let (postgres_sql, parameter_order) =
        bind_exact_parameters(&query.sql, true, &exact_parameters)?;
    let parameters = parameter_order
        .iter()
        .map(|parameter_name| {
            query
                .params
                .iter()
                .find(|(name, _)| name == parameter_name)
                .map(|(_, value)| postgres_parameter_value(value))
                .ok_or_else(|| DatabaseError {
                    message: format!("missing SQL parameter `:{parameter_name}`"),
                })
                .and_then(|value| value)
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok((postgres_sql, parameters))
}

fn postgres_parameter_value(
    value: &QueryValue,
) -> Result<Box<dyn PostgresToSql + Sync>, DatabaseError> {
    match value {
        QueryValue::Null => Ok(Box::new(numeric::SqlNull)),
        QueryValue::Int(value) => Ok(Box::new(*value)),
        QueryValue::UInt(value) => Ok(Box::new(value.to_string())),
        QueryValue::Decimal(value) => {
            validate_exact_parameter(value)?;
            Ok(Box::new(value.clone()))
        }
        QueryValue::Float(value) if value.is_finite() => Ok(Box::new(*value)),
        QueryValue::Float(_) => Err(DatabaseError {
            message: "PostgreSQL floating-point parameters must be finite".into(),
        }),
        QueryValue::Date(value) => Ok(Box::new(temporal::Parameter::Date(value.clone()))),
        QueryValue::Time(value) => Ok(Box::new(temporal::Parameter::Time(value.clone()))),
        QueryValue::Timestamp(value) => Ok(Box::new(temporal::Parameter::Timestamp(*value))),
        QueryValue::Bool(value) => Ok(Box::new(*value)),
        QueryValue::String(value) => Ok(Box::new(value.clone())),
        QueryValue::Json(value) => {
            let parsed = serde_json::from_str::<serde_json::Value>(value).map_err(|error| {
                DatabaseError {
                    message: format!("invalid JSON SQL parameter: {error}"),
                }
            })?;
            Ok(Box::new(postgres::types::Json(parsed)))
        }
    }
}

fn execute_prepared_postgres_query(
    client: &mut impl postgres::GenericClient,
    sql: &str,
    params: &[Box<dyn PostgresToSql + Sync>],
    max_rows: Option<usize>,
    max_cell_characters: Option<usize>,
) -> Result<(QueryResult, bool), DatabaseError> {
    let params = params
        .iter()
        .map(|parameter| parameter.as_ref() as &(dyn PostgresToSql + Sync))
        .collect::<Vec<_>>();
    let statement = client.prepare(sql).map_err(postgres_driver_error)?;
    if !statement.columns().is_empty() {
        let columns = statement
            .columns()
            .iter()
            .map(|column| column.name().to_owned())
            .collect();
        let column_types = statement
            .columns()
            .iter()
            .map(|column| postgres_column_type(column.type_()))
            .collect();
        let mut rows = client
            .query_raw(&statement, params.iter().copied())
            .map_err(postgres_driver_error)?;
        let mut cells_truncated = false;
        let mut cells = Vec::new();
        while let Some(row) = rows.next().map_err(postgres_driver_error)? {
            if max_rows.is_some_and(|max_rows| cells.len() >= max_rows) {
                continue;
            }
            let (row_cells, truncated) = postgres_row_cells(&row, max_cell_characters)?;
            cells_truncated |= truncated;
            cells.push(row_cells);
        }
        let nulls = cells
            .iter()
            .map(|row| row.iter().map(Option::is_none).collect())
            .collect();
        let rows = cells
            .into_iter()
            .map(|row| {
                row.into_iter()
                    .map(|cell| cell.unwrap_or_else(|| "\\N".into()))
                    .collect()
            })
            .collect();
        Ok((
            QueryResult {
                columns,
                rows,
                nulls,
                column_types,
            },
            cells_truncated,
        ))
    } else {
        client
            .execute(&statement, &params)
            .map_err(postgres_driver_error)?;
        Ok((QueryResult::default(), false))
    }
}

#[derive(Debug)]
struct PostgresUuidText(String);

impl std::fmt::Display for PostgresUuidText {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str(&self.0)
    }
}

impl<'a> postgres::types::FromSql<'a> for PostgresUuidText {
    fn from_sql(
        _: &PostgresType,
        raw: &'a [u8],
    ) -> Result<Self, Box<dyn std::error::Error + Sync + Send>> {
        if raw.len() != 16 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "invalid PostgreSQL UUID result width",
            )
            .into());
        }
        let hex = raw
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        Ok(Self(format!(
            "{}-{}-{}-{}-{}",
            &hex[..8],
            &hex[8..12],
            &hex[12..16],
            &hex[16..20],
            &hex[20..]
        )))
    }

    fn accepts(ty: &PostgresType) -> bool {
        *ty == PostgresType::UUID
    }
}

fn postgres_column_type(ty: &PostgresType) -> QueryColumnType {
    match *ty {
        PostgresType::JSON | PostgresType::JSONB => QueryColumnType::Json,
        PostgresType::BOOL => QueryColumnType::Bool,
        PostgresType::INT2 | PostgresType::INT4 | PostgresType::INT8 => QueryColumnType::Integer,
        PostgresType::FLOAT4 | PostgresType::FLOAT8 => QueryColumnType::Float,
        PostgresType::NUMERIC => QueryColumnType::Decimal,
        PostgresType::DATE => QueryColumnType::Date,
        PostgresType::TIME => QueryColumnType::Time,
        PostgresType::TIMESTAMP | PostgresType::TIMESTAMPTZ => QueryColumnType::Timestamp,
        PostgresType::UUID => QueryColumnType::Text,
        PostgresType::TEXT | PostgresType::VARCHAR | PostgresType::BPCHAR | PostgresType::NAME => {
            QueryColumnType::Text
        }
        _ => QueryColumnType::Unsupported,
    }
}

fn postgres_row_cells(
    row: &r2d2_postgres::postgres::Row,
    max_cell_characters: Option<usize>,
) -> Result<(Vec<Option<String>>, bool), DatabaseError> {
    let mut cells_truncated = false;
    let cells = row.columns()
        .iter()
        .enumerate()
        .map(|(index, column)| {
            macro_rules! value {
                ($type:ty) => {
                    row.try_get::<_, Option<$type>>(index)
                        .map(|value| value.map(|value| value.to_string()))
                        .map_err(postgres_driver_error)
                };
            }
            let value = match *column.type_() {
                PostgresType::BOOL => value!(bool),
                PostgresType::INT2 => value!(i16),
                PostgresType::INT4 => value!(i32),
                PostgresType::INT8 => value!(i64),
                PostgresType::FLOAT4 => value!(f32),
                PostgresType::FLOAT8 => value!(f64),
                PostgresType::NUMERIC => value!(numeric::NumericText),
                PostgresType::JSON | PostgresType::JSONB => {
                    if max_cell_characters.is_some() {
                        row.try_get::<_, Option<postgres::types::Json<&serde_json::value::RawValue>>>(index)
                            .map(|value| value.map(|value| {
                                let (text, truncated) = truncate_result_text(value.0.get(), max_cell_characters);
                                cells_truncated |= truncated;
                                text
                            }))
                            .map_err(postgres_driver_error)
                    } else {
                        row.try_get::<_, Option<postgres::types::Json<serde_json::Value>>>(index)
                            .map_err(postgres_driver_error)?
                            .map(|postgres::types::Json(value)| serde_json::to_string(&value))
                            .transpose()
                            .map_err(postgres_driver_error)
                    }
                }
                PostgresType::DATE | PostgresType::TIME | PostgresType::TIMESTAMP | PostgresType::TIMESTAMPTZ => value!(temporal::TemporalText),
                PostgresType::UUID => value!(PostgresUuidText),
                PostgresType::TEXT | PostgresType::VARCHAR | PostgresType::BPCHAR | PostgresType::NAME => row
                    .try_get::<_, Option<&str>>(index)
                    .map(|value| value.map(|value| {
                        let (text, truncated) = truncate_result_text(value, max_cell_characters);
                        cells_truncated |= truncated;
                        text
                    }))
                    .map_err(postgres_driver_error),
                _ => Err(DatabaseError {
                    message: format!("PostgreSQL result type `{}` is not supported by the bounded runtime query API", column.type_()),
                }),
            };
            value.map(|value| {
                value.map(|value| {
                    let (text, truncated) = truncate_result_text(&value, max_cell_characters);
                    cells_truncated |= truncated;
                    text
                })
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok((cells, cells_truncated))
}

fn postgres_driver_error(error: impl std::fmt::Display) -> DatabaseError {
    DatabaseError {
        message: error.to_string(),
    }
}

fn postgres_pool_error(error: r2d2::Error) -> DatabaseError {
    DatabaseError {
        message: format!("could not acquire a PostgreSQL connection: {error}"),
    }
}

pub fn execute_mariadb_queries(
    database_url: &str,
    queries: &[Query],
    transaction: bool,
) -> Result<Vec<QueryResult>, DatabaseError> {
    let results = execute_mariadb_queries_in_transaction(database_url, queries, transaction)?;
    if transaction {
        Ok(Vec::new())
    } else {
        Ok(results)
    }
}

/// Executes a query using the database engine selected by the connection URL.
/// PostgreSQL support is currently limited to the types and SQL subset accepted
/// by [`execute_postgres_query`]; all other URLs retain MariaDB behavior.
pub fn execute_query(
    database_url: &str,
    sql: &str,
    params: Vec<(String, QueryValue)>,
) -> Result<QueryResult, DatabaseError> {
    if is_postgres_url(database_url) {
        execute_postgres_query(database_url, sql, params)
    } else {
        execute_mariadb_query(database_url, sql, params)
    }
}

/// Check declared fixed-point storage before application queries. This performs
/// read-only metadata access; it never migrates an existing schema.
pub fn validate_decimal_storage(database_url: &str, schema: &Schema) -> Result<(), DatabaseError> {
    if !schema.tables.iter().any(|table| {
        table
            .columns
            .iter()
            .any(|column| decimal_storage_precision(&column.sql_type).is_some())
    }) {
        return Ok(());
    }
    let sql = if is_postgres_url(database_url) {
        "SELECT table_name::text, column_name::text, COALESCE(numeric_precision::text, '') AS precision, COALESCE(numeric_scale::text, '') AS scale FROM information_schema.columns WHERE table_schema = 'public' AND data_type = 'numeric'"
    } else {
        "SELECT TABLE_NAME, COLUMN_NAME, COALESCE(CAST(NUMERIC_PRECISION AS CHAR), '') AS precision_value, COALESCE(CAST(NUMERIC_SCALE AS CHAR), '') AS scale_value FROM information_schema.COLUMNS WHERE TABLE_SCHEMA = DATABASE() AND DATA_TYPE IN ('decimal', 'numeric')"
    };
    let result = execute_query(database_url, sql, Vec::new()).map_err(|_| DatabaseError {
        message: "could not verify declared Decimal/Money/UInt storage; check database access and metadata privileges".into()
    })?;
    check_decimal_metadata(schema, &result.rows)
}

/// Return whether the declared schema needs a backend storage metadata check
/// before runtime SQL can safely use its fixed-point or temporal columns.
pub fn schema_requires_storage_validation(schema: &Schema, postgres: bool) -> bool {
    schema.tables.iter().any(|table| {
        table.columns.iter().any(|column| {
            decimal_storage_precision(&column.sql_type).is_some()
                || temporal_storage_kind(&column.sql_type, postgres).is_some()
        })
    })
}

fn decimal_storage_precision(sql_type: &str) -> Option<(&str, &str)> {
    sql_type
        .strip_prefix("DECIMAL(")
        .or_else(|| sql_type.strip_prefix("NUMERIC("))?
        .strip_suffix(')')?
        .split_once(',')
}

fn check_decimal_metadata(schema: &Schema, rows: &[Vec<String>]) -> Result<(), DatabaseError> {
    for table in &schema.tables {
        for column in &table.columns {
            let Some((precision, scale)) = decimal_storage_precision(&column.sql_type) else {
                continue;
            };
            let row = rows
                .iter()
                .find(|row| row.len() == 4 && row[0] == table.name && row[1] == column.name);
            if !row.is_some_and(|row| row[2] == precision && row[3] == scale) {
                return Err(DatabaseError { message: format!(
                    "fixed-point storage for `{}.{}` must match {}; run `zelyra db plan` and review/apply the schema before starting the application; no automatic migration was performed",
                    table.name, column.name, column.sql_type) });
            }
        }
    }
    Ok(())
}

/// Verify calendar, whole-second clock, and UTC millisecond storage before use.
/// This read-only check never approves or executes a schema migration.
pub fn validate_temporal_storage(database_url: &str, schema: &Schema) -> Result<(), DatabaseError> {
    if !schema.tables.iter().any(|table| {
        table.columns.iter().any(|column| {
            temporal_storage_kind(&column.sql_type, is_postgres_url(database_url)).is_some()
        })
    }) {
        return Ok(());
    }
    let sql = if is_postgres_url(database_url) {
        "SELECT table_name::text, column_name::text, data_type::text, COALESCE(datetime_precision::text, '') AS precision_value FROM information_schema.columns WHERE table_schema = 'public'"
    } else {
        "SELECT TABLE_NAME, COLUMN_NAME, DATA_TYPE, COALESCE(CAST(DATETIME_PRECISION AS CHAR), '') AS precision_value FROM information_schema.COLUMNS WHERE TABLE_SCHEMA = DATABASE()"
    };
    let result = execute_query(database_url, sql, Vec::new()).map_err(|_| DatabaseError {
        message: "could not verify Date/Time/UTC Timestamp storage; check database access and metadata privileges".into(),
    })?;
    check_temporal_metadata(schema, &result.rows, is_postgres_url(database_url))
}

fn temporal_storage_kind(sql_type: &str, postgres: bool) -> Option<(&'static str, &'static str)> {
    match sql_type {
        "DATE" => Some(("date", "")),
        "TIME" | "TIME(0)" => Some((
            if postgres {
                "time without time zone"
            } else {
                "time"
            },
            "0",
        )),
        "DATETIME(3)" | "TIMESTAMPTZ(3)" => Some((
            if postgres {
                "timestamp with time zone"
            } else {
                "datetime"
            },
            "3",
        )),
        _ => None,
    }
}

fn check_temporal_metadata(
    schema: &Schema,
    rows: &[Vec<String>],
    postgres: bool,
) -> Result<(), DatabaseError> {
    for table in &schema.tables {
        for column in &table.columns {
            let Some((kind, precision)) = temporal_storage_kind(&column.sql_type, postgres) else {
                continue;
            };
            if !rows.iter().any(|row| {
                row.len() == 4
                    && row[0] == table.name
                    && row[1] == column.name
                    && row[2] == kind
                    && (kind == "date" || row[3] == precision)
            }) {
                return Err(DatabaseError { message: format!("temporal storage for `{}.{}` must match {}; run `zelyra db plan` and review/apply the schema; no automatic migration was performed", table.name, column.name, column.sql_type) });
            }
        }
    }
    Ok(())
}

fn configure_postgres_utc(config: &mut PostgresConfig) {
    let options = config
        .get_options()
        .map(|value| format!("{value} -c TimeZone=UTC"))
        .unwrap_or_else(|| "-c TimeZone=UTC".into());
    config.options(&options);
}

/// Executes a statement batch using the engine selected by the connection URL.
pub fn execute_queries(
    database_url: &str,
    queries: &[Query],
    transaction: bool,
) -> Result<Vec<QueryResult>, DatabaseError> {
    if is_postgres_url(database_url) {
        execute_postgres_queries(database_url, queries, transaction)
    } else {
        execute_mariadb_queries(database_url, queries, transaction)
    }
}

pub fn is_postgres_url(database_url: &str) -> bool {
    database_url.starts_with("postgres://") || database_url.starts_with("postgresql://")
}

/// Executes a batch and returns each query result, including when the batch is
/// transactional. Callers should prefer `execute_mariadb_queries` unless they
/// need to inspect a result before committing a security-sensitive update.
pub fn execute_mariadb_queries_in_transaction(
    database_url: &str,
    queries: &[Query],
    transaction: bool,
) -> Result<Vec<QueryResult>, DatabaseError> {
    let settings = MariaDbTimeouts::from_env()?;
    let tls = MariaDbTlsSettings::from_env()?;
    let pool = mariadb_pool(database_url, settings, tls)?;
    execute_mariadb_queries_on_pool(&pool, settings, queries, transaction)
}

fn execute_mariadb_queries_with_options(
    database_url: &str,
    queries: &[Query],
    transaction: bool,
    read_only: bool,
) -> Result<Vec<QueryResult>, DatabaseError> {
    let settings = MariaDbTimeouts::from_env()?;
    let tls = MariaDbTlsSettings::from_env()?;
    let pool = mariadb_pool(database_url, settings, tls)?;
    execute_mariadb_queries_on_pool_options(
        &pool,
        settings,
        queries,
        transaction,
        read_only,
        None,
        None,
    )
    .map(|results| results.into_iter().map(|(result, _)| result).collect())
}

fn execute_mariadb_queries_with_cell_limit(
    database_url: &str,
    queries: &[Query],
    transaction: bool,
    max_rows: Option<usize>,
    max_cell_characters: Option<usize>,
) -> Result<Vec<(QueryResult, bool)>, DatabaseError> {
    let settings = MariaDbTimeouts::from_env()?;
    let tls = MariaDbTlsSettings::from_env()?;
    let pool = mariadb_pool(database_url, settings, tls)?;
    execute_mariadb_queries_on_pool_options(
        &pool,
        settings,
        queries,
        transaction,
        true,
        max_rows,
        max_cell_characters,
    )
}

/// A single connection inside a MariaDB transaction. The value cannot escape
/// the closure passed to `with_mariadb_transaction`.
pub struct MariaDbTransaction<'a> {
    connection: &'a mut Conn,
    mysql: bool,
    settings: MariaDbTimeouts,
}

impl MariaDbTransaction<'_> {
    fn execute_insert_affected_rows(&mut self, query: &Query) -> Result<u64, DatabaseError> {
        if let Some(remaining) = remaining_query_budget()? {
            let seconds = remaining
                .as_secs_f64()
                .min(f64::from(self.settings.query_seconds));
            if seconds < 0.001 {
                return Err(DatabaseError {
                    message: "request deadline exceeded before database statement".into(),
                });
            }
            let timeout_sql = mysql_timeout_statement(self.mysql, seconds)?;
            self.connection
                .query_drop(timeout_sql)
                .map_err(mariadb_driver_error)?;
        }
        let (sql, parameters) = prepare_mariadb_query(query)?;
        self.connection
            .exec_iter(sql, parameters)
            .map(|result| result.affected_rows())
            .map_err(mariadb_driver_error)
    }

    fn execute_write_affected_rows(&mut self, query: &Query) -> Result<u64, DatabaseError> {
        if let Some(remaining) = remaining_query_budget()? {
            let seconds = remaining
                .as_secs_f64()
                .min(f64::from(self.settings.query_seconds));
            if seconds < 0.001 {
                return Err(DatabaseError {
                    message: "request deadline exceeded before database statement".into(),
                });
            }
            let timeout_sql = mysql_timeout_statement(self.mysql, seconds)?;
            self.connection
                .query_drop(timeout_sql)
                .map_err(mariadb_driver_error)?;
        }
        let (sql, parameters) = prepare_mariadb_query(query)?;
        self.connection
            .exec_iter(sql, parameters)
            .map(|result| result.affected_rows())
            .map_err(mariadb_driver_error)
    }

    pub fn execute(&mut self, query: &Query) -> Result<QueryResult, DatabaseError> {
        if let Some(remaining) = remaining_query_budget()? {
            let seconds = remaining
                .as_secs_f64()
                .min(f64::from(self.settings.query_seconds));
            if seconds < 0.001 {
                return Err(DatabaseError {
                    message: "request deadline exceeded before database statement".into(),
                });
            }
            let timeout_sql = mysql_timeout_statement(self.mysql, seconds)?;
            self.connection
                .query_drop(timeout_sql)
                .map_err(mariadb_driver_error)?;
        }
        let (sql, parameters) = prepare_mariadb_query(query)?;
        execute_prepared_mariadb_query(self.connection, &sql, parameters, None, None)
            .map(|(result, _)| result)
    }
}

struct MariaDbTransactionGuard<'a> {
    connection: &'a mut ManagedMariaDbConnection,
    finished: bool,
}
impl Drop for MariaDbTransactionGuard<'_> {
    fn drop(&mut self) {
        if !self.finished {
            self.connection.discard = true;
            let _ = self.connection.connection.query_drop("ROLLBACK");
        }
    }
}

/// Runs a decision-making transaction on one MariaDB connection. Returning
/// `Ok` commits; error, expired deadline or unwind rolls back/discards it.
pub fn with_mariadb_transaction<T>(
    database_url: &str,
    operation: impl FnOnce(&mut MariaDbTransaction<'_>) -> Result<T, DatabaseError>,
) -> Result<T, DatabaseError> {
    let settings = MariaDbTimeouts::from_env()?;
    let tls = MariaDbTlsSettings::from_env()?;
    let pool = mariadb_pool(database_url, settings, tls)?;
    let mut connection = acquire_mariadb_connection(&pool, settings)?;
    let mysql = connection.mysql;
    if let Err(error) = connection.connection.query_drop("START TRANSACTION") {
        connection.discard = true;
        return Err(mariadb_driver_error(error));
    }
    let mut guard = MariaDbTransactionGuard {
        connection: &mut connection,
        finished: false,
    };
    let result = {
        let mut transaction = MariaDbTransaction {
            connection: &mut guard.connection.connection,
            mysql,
            settings,
        };
        operation(&mut transaction)
    };
    match result {
        Ok(value) => {
            remaining_query_budget()?;
            if QUERY_DEADLINE.with(Cell::get).is_some() {
                let reset_timeout =
                    mysql_timeout_statement(mysql, f64::from(settings.query_seconds))?;
                if let Err(error) = guard.connection.connection.query_drop(reset_timeout) {
                    guard.connection.discard = true;
                    return Err(mariadb_driver_error(error));
                }
            }
            guard
                .connection
                .connection
                .query_drop("COMMIT")
                .map_err(mariadb_driver_error)?;
            guard.finished = true;
            Ok(value)
        }
        Err(error) => {
            let _ = guard.connection.connection.query_drop("ROLLBACK");
            guard.connection.discard = true;
            guard.finished = true;
            Err(error)
        }
    }
}

fn execute_mariadb_queries_on_pool(
    pool: &MariaDbPool,
    settings: MariaDbTimeouts,
    queries: &[Query],
    transaction: bool,
) -> Result<Vec<QueryResult>, DatabaseError> {
    execute_mariadb_queries_on_pool_options(pool, settings, queries, transaction, false, None, None)
        .map(|results| results.into_iter().map(|(result, _)| result).collect())
}

fn execute_mariadb_queries_on_pool_options(
    pool: &MariaDbPool,
    settings: MariaDbTimeouts,
    queries: &[Query],
    transaction: bool,
    read_only: bool,
    max_rows: Option<usize>,
    max_cell_characters: Option<usize>,
) -> Result<Vec<(QueryResult, bool)>, DatabaseError> {
    let prepared = queries
        .iter()
        .map(prepare_mariadb_query)
        .collect::<Result<Vec<_>, _>>()?;
    if prepared.is_empty() && !transaction {
        return Ok(Vec::new());
    }

    let mut connection = acquire_mariadb_connection(pool, settings)?;
    if transaction {
        let begin = if read_only {
            "START TRANSACTION READ ONLY"
        } else {
            "START TRANSACTION"
        };
        if let Err(error) = connection.connection.query_drop(begin) {
            connection.discard = true;
            return Err(mariadb_driver_error(error));
        }
    }

    let mut results = Vec::with_capacity(prepared.len());
    for (sql, parameters) in prepared {
        let budget = match remaining_query_budget() {
            Ok(budget) => budget,
            Err(error) => {
                if transaction {
                    let _ = connection.connection.query_drop("ROLLBACK");
                }
                connection.discard = true;
                return Err(error);
            }
        };
        if let Some(remaining) = budget {
            let seconds = remaining
                .as_secs_f64()
                .min(f64::from(settings.query_seconds));
            if seconds < 0.001 {
                if transaction {
                    let _ = connection.connection.query_drop("ROLLBACK");
                }
                connection.discard = true;
                return Err(DatabaseError {
                    message: "request deadline exceeded before database statement".into(),
                });
            }
            let timeout_sql = mysql_timeout_statement(connection.mysql, seconds)?;
            if let Err(error) = connection.connection.query_drop(timeout_sql) {
                if transaction {
                    let _ = connection.connection.query_drop("ROLLBACK");
                }
                connection.discard = true;
                return Err(mariadb_driver_error(error));
            }
        }
        match execute_prepared_mariadb_query(
            &mut connection.connection,
            &sql,
            parameters,
            max_rows,
            max_cell_characters,
        ) {
            Ok(result) => results.push(result),
            Err(error) => {
                if transaction {
                    let _ = connection.connection.query_drop("ROLLBACK");
                }
                connection.discard = true;
                return Err(error);
            }
        }
    }

    if QUERY_DEADLINE.with(Cell::get).is_some() {
        let timeout_sql =
            mysql_timeout_statement(connection.mysql, f64::from(settings.query_seconds))?;
        if let Err(error) = connection.connection.query_drop(timeout_sql) {
            if transaction {
                let _ = connection.connection.query_drop("ROLLBACK");
            }
            connection.discard = true;
            return Err(mariadb_driver_error(error));
        }
    }

    if transaction {
        if let Err(error) = connection.connection.query_drop("COMMIT") {
            connection.discard = true;
            return Err(mariadb_driver_error(error));
        }
    }
    Ok(results)
}

fn prepare_mariadb_query(query: &Query) -> Result<(String, Vec<Value>), DatabaseError> {
    let exact_parameters = query
        .params
        .iter()
        .filter_map(|(name, value)| {
            matches!(value, QueryValue::Decimal(_)).then_some(name.as_str())
        })
        .collect::<HashSet<_>>();
    let (sql, parameter_order) = bind_exact_parameters(&query.sql, false, &exact_parameters)?;
    let parameters = parameter_order
        .iter()
        .map(|parameter_name| {
            query
                .params
                .iter()
                .find(|(name, _)| name == parameter_name)
                .map(|(_, value)| mysql_parameter_value(value))
                .ok_or_else(|| DatabaseError {
                    message: format!("missing SQL parameter `:{parameter_name}`"),
                })
                .and_then(|value| value)
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok((sql, parameters))
}

fn mysql_parameter_value(value: &QueryValue) -> Result<Value, DatabaseError> {
    Ok(match value {
        QueryValue::Null => Value::NULL,
        QueryValue::Int(value) => Value::Int(*value),
        QueryValue::UInt(value) => Value::UInt(*value),
        QueryValue::Float(value) if value.is_finite() => Value::Double(*value),
        QueryValue::Float(_) => {
            return Err(DatabaseError {
                message: "MariaDB/MySQL floating-point parameters must be finite".into(),
            })
        }
        QueryValue::Decimal(value) => {
            validate_exact_parameter(value)?;
            Value::Bytes(value.as_bytes().to_vec())
        }
        QueryValue::Date(value) => {
            temporal::mysql_parameter(&temporal::Parameter::Date(value.clone()))
                .map_err(postgres_driver_error)?
        }
        QueryValue::Time(value) => {
            temporal::mysql_parameter(&temporal::Parameter::Time(value.clone()))
                .map_err(postgres_driver_error)?
        }
        QueryValue::Timestamp(value) => {
            temporal::mysql_parameter(&temporal::Parameter::Timestamp(*value))
                .map_err(postgres_driver_error)?
        }
        QueryValue::Bool(value) => Value::Int(i64::from(*value)),
        QueryValue::String(value) => Value::Bytes(value.as_bytes().to_vec()),
        QueryValue::Json(value) => {
            serde_json::from_str::<serde_json::Value>(value).map_err(|error| DatabaseError {
                message: format!("invalid JSON SQL parameter: {error}"),
            })?;
            Value::Bytes(value.as_bytes().to_vec())
        }
    })
}

fn validate_exact_parameter(value: &str) -> Result<(), DatabaseError> {
    zelyra_ast::decimal::parse_scaled(value, 9).map(|_| ()).ok_or_else(|| DatabaseError {
        message: "SQL Decimal parameter must be a finite exact Decimal with at most 9 fractional digits".into(),
    })
}

fn execute_prepared_mariadb_query(
    connection: &mut Conn,
    sql: &str,
    parameters: Vec<Value>,
    max_rows: Option<usize>,
    max_cell_characters: Option<usize>,
) -> Result<(QueryResult, bool), DatabaseError> {
    let result = connection
        .exec_iter(sql, parameters)
        .map_err(mariadb_driver_error)?;
    let columns = result
        .columns()
        .as_ref()
        .iter()
        .map(|column| column.name_str().into_owned())
        .collect();
    let column_types = result
        .columns()
        .as_ref()
        .iter()
        .map(mysql_column_type)
        .collect();
    let mut rows = Vec::new();
    let mut nulls = Vec::new();
    let mut cells_truncated = false;
    for row in result {
        let values = row.map_err(mariadb_driver_error)?.unwrap();
        if max_rows.is_some_and(|max_rows| rows.len() >= max_rows) {
            continue;
        }
        nulls.push(
            values
                .iter()
                .map(|value| matches!(value, Value::NULL))
                .collect(),
        );
        rows.push(
            values
                .into_iter()
                .map(|value| {
                    let (text, truncated) =
                        mariadb_value_string_limited(value, max_cell_characters);
                    cells_truncated |= truncated;
                    text
                })
                .collect(),
        );
    }
    Ok((
        QueryResult {
            columns,
            rows,
            nulls,
            column_types,
        },
        cells_truncated,
    ))
}

fn mysql_column_type(column: &mysql::Column) -> QueryColumnType {
    use mysql::consts::ColumnType::*;
    match column.column_type() {
        MYSQL_TYPE_NULL => QueryColumnType::Null,
        MYSQL_TYPE_JSON => QueryColumnType::Json,
        MYSQL_TYPE_TINY | MYSQL_TYPE_SHORT | MYSQL_TYPE_LONG | MYSQL_TYPE_LONGLONG
        | MYSQL_TYPE_INT24 | MYSQL_TYPE_YEAR => QueryColumnType::Integer,
        MYSQL_TYPE_DECIMAL | MYSQL_TYPE_NEWDECIMAL => QueryColumnType::Decimal,
        MYSQL_TYPE_FLOAT | MYSQL_TYPE_DOUBLE => QueryColumnType::Float,
        MYSQL_TYPE_DATE | MYSQL_TYPE_NEWDATE => QueryColumnType::Date,
        MYSQL_TYPE_TIME | MYSQL_TYPE_TIME2 => QueryColumnType::Time,
        MYSQL_TYPE_TIMESTAMP
        | MYSQL_TYPE_TIMESTAMP2
        | MYSQL_TYPE_DATETIME
        | MYSQL_TYPE_DATETIME2 => QueryColumnType::Timestamp,
        MYSQL_TYPE_VARCHAR
        | MYSQL_TYPE_VAR_STRING
        | MYSQL_TYPE_STRING
        | MYSQL_TYPE_TINY_BLOB
        | MYSQL_TYPE_MEDIUM_BLOB
        | MYSQL_TYPE_LONG_BLOB
        | MYSQL_TYPE_BLOB => {
            if column.character_set() == 63 {
                QueryColumnType::Unsupported
            } else {
                QueryColumnType::Text
            }
        }
        _ => QueryColumnType::Unsupported,
    }
}

fn mariadb_value_string_limited(value: Value, max_characters: Option<usize>) -> (String, bool) {
    match value {
        Value::NULL => ("\\N".into(), false),
        Value::Bytes(bytes) => {
            let max_bytes =
                max_characters.map_or(bytes.len(), |characters| characters.saturating_mul(4));
            let shortened_at_bytes = bytes.len() > max_bytes;
            let value = String::from_utf8_lossy(&bytes[..bytes.len().min(max_bytes)]);
            let (mut text, truncated) = truncate_result_text(&value, max_characters);
            if shortened_at_bytes && !truncated {
                text.push('…');
            }
            (text, truncated || shortened_at_bytes)
        }
        Value::Int(value) => (value.to_string(), false),
        Value::UInt(value) => (value.to_string(), false),
        Value::Float(value) => (value.to_string(), false),
        Value::Double(value) => (value.to_string(), false),
        Value::Date(year, month, day, hour, minute, second, micros) => {
            if hour == 0 && minute == 0 && second == 0 && micros == 0 {
                (format!("{year:04}-{month:02}-{day:02}"), false)
            } else if micros == 0 {
                (
                    format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02}"),
                    false,
                )
            } else {
                (
                    format!(
                    "{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02}.{micros:06}"
                ),
                    false,
                )
            }
        }
        Value::Time(negative, days, hour, minute, second, micros) => {
            let hours = days * 24 + u32::from(hour);
            let sign = if negative { "-" } else { "" };
            if micros == 0 {
                (format!("{sign}{hours:02}:{minute:02}:{second:02}"), false)
            } else {
                (
                    format!("{sign}{hours:02}:{minute:02}:{second:02}.{micros:06}"),
                    false,
                )
            }
        }
    }
}

fn truncate_result_text(value: &str, max_characters: Option<usize>) -> (String, bool) {
    let Some(max_characters) = max_characters else {
        return (value.to_owned(), false);
    };
    let mut characters = value.chars();
    let mut bounded = characters.by_ref().take(max_characters).collect::<String>();
    if characters.next().is_some() {
        bounded.push('…');
        (bounded, true)
    } else {
        (bounded, false)
    }
}

fn mariadb_driver_error(error: mysql::Error) -> DatabaseError {
    DatabaseError {
        message: error.to_string(),
    }
}

#[cfg(any(test, feature = "fuzzing"))]
fn bind_named_parameters(sql: &str) -> Result<(String, Vec<String>), DatabaseError> {
    bind_named_parameters_for(sql, false)
}

/// Returns the named SQL parameters found outside quoted strings, identifiers,
/// and comments, using the same scanner as the database binder.
pub fn named_parameter_names(sql: &str) -> Result<Vec<String>, String> {
    bind_named_parameters_for(sql, false)
        .map(|(_, names)| names)
        .map_err(|error| error.to_string())
}

fn bind_named_parameters_for(
    sql: &str,
    postgres: bool,
) -> Result<(String, Vec<String>), DatabaseError> {
    bind_exact_parameters(sql, postgres, &HashSet::new())
}

fn bind_exact_parameters(
    sql: &str,
    postgres: bool,
    exact_parameters: &HashSet<&str>,
) -> Result<(String, Vec<String>), DatabaseError> {
    let bytes = sql.as_bytes();
    let mut bound = String::with_capacity(sql.len());
    let mut parameters = Vec::new();
    let mut index = 0;
    let mut quote = None;
    let mut line_comment = false;
    let mut block_comment = false;
    let mut dollar_quote: Option<Vec<u8>> = None;
    while index < bytes.len() {
        let byte = bytes[index];
        if byte >= 0x80 {
            let character = sql[index..].chars().next().expect("valid UTF-8 boundary");
            bound.push(character);
            index += character.len_utf8();
            continue;
        }
        if line_comment {
            bound.push(byte as char);
            index += 1;
            if byte == b'\n' {
                line_comment = false;
            }
            continue;
        }
        if block_comment {
            bound.push(byte as char);
            if byte == b'*' && bytes.get(index + 1) == Some(&b'/') {
                bound.push('/');
                index += 2;
                block_comment = false;
            } else {
                index += 1;
            }
            continue;
        }
        if let Some(delimiter) = &dollar_quote {
            if bytes[index..].starts_with(delimiter) {
                bound.push_str(std::str::from_utf8(delimiter).unwrap_or("$$"));
                index += delimiter.len();
                dollar_quote = None;
            } else {
                bound.push(byte as char);
                index += 1;
            }
            continue;
        }
        if let Some(active_quote) = quote {
            if postgres && active_quote == b'`' {
                if byte == b'`' && bytes.get(index + 1) == Some(&b'`') {
                    bound.push('`');
                    index += 2;
                    continue;
                }
                if byte == b'`' {
                    bound.push('"');
                    quote = None;
                } else if byte == b'"' {
                    bound.push_str("\"\"");
                } else {
                    bound.push(byte as char);
                }
                index += 1;
                continue;
            }

            bound.push(byte as char);
            if byte == b'\\' && (active_quote == b'\'' || active_quote == b'"') {
                if let Some(next) = bytes.get(index + 1) {
                    if next.is_ascii() {
                        bound.push(*next as char);
                        index += 2;
                    } else {
                        index += 1;
                    }
                    continue;
                }
            }
            if byte == active_quote {
                if bytes.get(index + 1) == Some(&active_quote) {
                    bound.push(active_quote as char);
                    index += 2;
                    continue;
                }
                quote = None;
            }
            index += 1;
            continue;
        }
        if postgres && byte == b'$' {
            let mut end = index + 1;
            while end < bytes.len() && (bytes[end].is_ascii_alphanumeric() || bytes[end] == b'_') {
                end += 1;
            }
            if bytes.get(end) == Some(&b'$') {
                let delimiter = bytes[index..=end].to_vec();
                bound.push_str(std::str::from_utf8(&delimiter).unwrap_or("$$"));
                dollar_quote = Some(delimiter);
                index = end + 1;
                continue;
            }
        }
        if byte == b'\'' || byte == b'"' || byte == b'`' {
            quote = Some(byte);
            bound.push(if postgres && byte == b'`' {
                '"'
            } else {
                byte as char
            });
            index += 1;
            continue;
        }
        if byte == b'-' && bytes.get(index + 1) == Some(&b'-') {
            bound.push_str("--");
            index += 2;
            line_comment = true;
            continue;
        }
        if byte == b'/' && bytes.get(index + 1) == Some(&b'*') {
            bound.push_str("/*");
            index += 2;
            block_comment = true;
            continue;
        }
        if byte == b':' {
            let start = index + 1;
            let mut end = start;
            while end < bytes.len() && (bytes[end].is_ascii_alphanumeric() || bytes[end] == b'_') {
                end += 1;
            }
            if end == start
                || bytes.get(start) == Some(&b':')
                || bytes.get(index.wrapping_sub(1)) == Some(&b':')
            {
                bound.push(':');
                index += 1;
                continue;
            }
            let name = sql[start..end].to_owned();
            let exact = exact_parameters.contains(name.as_str());
            parameters.push(name);
            if exact {
                bound.push_str("CAST(");
            }
            if postgres {
                bound.push('$');
                bound.push_str(&parameters.len().to_string());
            } else {
                bound.push('?');
            }
            if exact {
                bound.push_str(if postgres {
                    "::TEXT AS NUMERIC)"
                } else {
                    " AS DECIMAL(39,9))"
                });
            }
            index = end;
            continue;
        }
        bound.push(byte as char);
        index += 1;
    }
    Ok((bound, parameters))
}

/// Returns named SQL parameters while ignoring quoted text, comments, and casts.
pub fn sql_parameter_names(sql: &str) -> Result<Vec<String>, DatabaseError> {
    bind_named_parameters_for(sql, true).map(|(_, names)| names)
}

/// Exposes the named-parameter scanner only to the dedicated fuzz target.
#[cfg(feature = "fuzzing")]
#[doc(hidden)]
pub fn fuzz_bind_named_parameters(sql: &str) -> Result<(String, Vec<String>), String> {
    bind_named_parameters(sql).map_err(|error| error.to_string())
}

pub fn create_mariadb_database(database_url: &str) -> Result<(), DatabaseError> {
    create_mariadb_database_with_admin_url(database_url, database_url)
}

/// Creates the database named by `database_url` through a separate MariaDB
/// account that has database-creation privileges. The admin URL is only used
/// to connect to the server; its database path is ignored.
pub fn create_mariadb_database_with_admin_url(
    database_url: &str,
    admin_url: &str,
) -> Result<(), DatabaseError> {
    let target = parse_mariadb_url(database_url)?;
    let database = &target.database;
    if database.is_empty() {
        return Err(DatabaseError {
            message: "MariaDB DATABASE_URL must include a database name".into(),
        });
    }
    let sql = format!(
        "CREATE DATABASE IF NOT EXISTS {} CHARACTER SET utf8mb4 COLLATE utf8mb4_unicode_ci;",
        quote_identifier(database, Backend::MariaDb)
    );
    let mut connection = server_level_mariadb_connection(admin_url)?;
    connection.query_drop(sql).map_err(mariadb_driver_error)
}

fn server_level_mariadb_connection(database_url: &str) -> Result<Conn, DatabaseError> {
    let connection = parse_mariadb_url(database_url)?;
    let port = connection.port.parse::<u16>().map_err(|_| DatabaseError {
        message: "MariaDB URL has an invalid TCP port".into(),
    })?;
    let timeouts = MariaDbTimeouts::from_env()?;
    let tls = MariaDbTlsSettings::from_env()?;
    let options = OptsBuilder::new()
        .ip_or_hostname(Some(connection.host.clone()))
        .tcp_port(port)
        .prefer_socket(false)
        .user(Some(connection.user))
        .pass(Some(connection.password))
        .db_name(None::<String>)
        .connect_attrs(None::<HashMap<String, String>>)
        .tcp_connect_timeout(Some(Duration::from_secs(u64::from(
            timeouts.connect_seconds,
        ))))
        .read_timeout(Some(Duration::from_secs(u64::from(timeouts.query_seconds))))
        .init(vec![mysql_session_timeout_statement(
            database_url,
            timeouts.query_seconds,
        )]);
    let options = match tls.ssl_opts_for_host(&connection.host) {
        Some(ssl_opts) => options.ssl_opts(Some(ssl_opts)),
        None => options,
    };
    Conn::new(options).map_err(mariadb_driver_error)
}

pub fn inspect_sqlite(database_url: &str) -> Result<Schema, DatabaseError> {
    let path = sqlite_path(database_url)?;
    let tables_output = run_sqlite(&path, "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' AND name NOT IN ('_zelyra_schema_history', '_zelyra_zero_downtime_migrations') ORDER BY name;")?;
    let mut schema = Schema {
        database: Some(DatabaseConfig {
            name: "sqlite".into(),
            engine: "sqlite".into(),
            database: Some(path.clone()),
        }),
        tables: Vec::new(),
    };
    for table_name in tables_output.lines().filter(|line| !line.is_empty()) {
        let create_sql = run_sqlite(
            &path,
            &format!(
                "SELECT CASE WHEN sql IS NULL THEN 'N' ELSE 'V' || hex(CAST(sql AS BLOB)) END FROM sqlite_master WHERE type = 'table' AND name = {};",
                quote_string(table_name)
            ),
        )?;
        let has_autoincrement = sqlite_table_has_autoincrement(&create_sql)?;
        let pragma = format!(
            "SELECT cid, name, type, \"notnull\", CASE WHEN dflt_value IS NULL THEN 'N' ELSE 'V' || hex(CAST(dflt_value AS BLOB)) END, pk FROM pragma_table_info({}) ORDER BY cid;",
            quote_string(table_name)
        );
        let output = run_sqlite(&path, &pragma)?;
        let columns = parse_sqlite_columns(&output, has_autoincrement)?;
        schema.tables.push(Table {
            name: table_name.into(),
            tenant_scope_column: None,
            columns,
            foreign_keys: Vec::new(),
            indexes: Vec::new(),
            uniques: Vec::new(),
        });
    }
    for table in &mut schema.tables {
        let pragma = format!(
            "PRAGMA index_list({});",
            quote_identifier(&table.name, Backend::Sqlite)
        );
        let output = run_sqlite(&path, &pragma)?;
        parse_sqlite_indexes(table, &path, &output)?;
        let pragma = format!(
            "PRAGMA foreign_key_list({});",
            quote_identifier(&table.name, Backend::Sqlite)
        );
        let output = run_sqlite(&path, &pragma)?;
        parse_sqlite_foreign_keys(table, &output)?;
    }
    Ok(schema)
}

pub fn query_postgres(database_url: &str, query: &str) -> Result<String, DatabaseError> {
    run_psql(database_url, query)
}

pub fn query_sqlite(database_url: &str, query: &str) -> Result<String, DatabaseError> {
    run_sqlite(&sqlite_path(database_url)?, query)
}

pub fn apply_sqlite(database_url: &str, sql: &str) -> Result<(), DatabaseError> {
    let path = sqlite_path(database_url)?;
    run_sqlite_sql(
        &path,
        &format!("PRAGMA foreign_keys = ON;\nBEGIN IMMEDIATE;\n{sql}\nCOMMIT;\n"),
    )
}

fn parse_mariadb_url(url: &str) -> Result<MariaConnection, DatabaseError> {
    let rest = url
        .strip_prefix("mariadb://")
        .or_else(|| url.strip_prefix("mysql://"))
        .ok_or_else(|| DatabaseError {
            message: "MariaDB URL must use mariadb:// or mysql://".into(),
        })?;
    let (authority, database) = rest.split_once('/').ok_or_else(|| DatabaseError {
        message: "MariaDB URL must include a database name".into(),
    })?;
    let (credentials, hostport) = authority.split_once('@').ok_or_else(|| DatabaseError {
        message: "MariaDB URL must include user and host".into(),
    })?;
    let (user, password) = credentials.split_once(':').unwrap_or((credentials, ""));
    let (host, port) = hostport.split_once(':').unwrap_or((hostport, "3306"));
    if user.is_empty() || host.is_empty() || database.is_empty() {
        return Err(DatabaseError {
            message: "MariaDB URL contains an empty user, host, or database".into(),
        });
    }
    Ok(MariaConnection {
        user: percent_decode(user),
        password: percent_decode(password),
        host: percent_decode(host),
        port: port.into(),
        database: percent_decode(database.trim_start_matches('/')),
    })
}

#[derive(Debug)]
struct MariaConnection {
    user: String,
    password: String,
    host: String,
    port: String,
    database: String,
}

struct MariaDbConnectionManager {
    options: mysql::Opts,
    mysql: bool,
}

struct ManagedMariaDbConnection {
    connection: Conn,
    mysql: bool,
    discard: bool,
}

impl ManageConnection for MariaDbConnectionManager {
    type Connection = ManagedMariaDbConnection;
    type Error = mysql::Error;

    fn connect(&self) -> Result<Self::Connection, Self::Error> {
        Conn::new(self.options.clone()).map(|connection| ManagedMariaDbConnection {
            connection,
            discard: false,
            mysql: self.mysql,
        })
    }

    fn is_valid(&self, connection: &mut Self::Connection) -> Result<(), Self::Error> {
        connection.connection.ping()
    }

    fn has_broken(&self, connection: &mut Self::Connection) -> bool {
        connection.discard
    }
}

type MariaDbPool = Pool<MariaDbConnectionManager>;

struct MariaDbPoolEntry {
    settings: MariaDbTimeouts,
    tls: MariaDbTlsSettings,
    pool: MariaDbPool,
}

#[derive(Default)]
struct MariaDbPoolRegistry {
    entries: HashMap<[u8; 32], MariaDbPoolEntry>,
    #[cfg(test)]
    builds: usize,
}

impl MariaDbPoolRegistry {
    fn get_or_build(
        &mut self,
        database_url: &str,
        settings: MariaDbTimeouts,
        tls: MariaDbTlsSettings,
    ) -> Result<MariaDbPool, DatabaseError> {
        let fingerprint: [u8; 32] = Sha256::digest(database_url.as_bytes()).into();
        if let Some(entry) = self.entries.get(&fingerprint) {
            if entry.settings != settings {
                return Err(DatabaseError {
                    message: "MariaDB pool settings changed while the process is running; restart the process to apply them".into(),
                });
            }
            if entry.tls != tls {
                return Err(DatabaseError {
                    message: "MariaDB TLS settings changed while the process is running; restart the process to apply them".into(),
                });
            }
            return Ok(entry.pool.clone());
        }
        if self.entries.len() >= MARIADB_MAX_CACHED_POOLS {
            return Err(DatabaseError {
                message: format!(
                    "this process already owns the maximum number of distinct MariaDB pools ({MARIADB_MAX_CACHED_POOLS})"
                ),
            });
        }

        let pool = build_mariadb_pool(database_url, settings, &tls)?;
        #[cfg(test)]
        {
            self.builds += 1;
        }
        self.entries.insert(
            fingerprint,
            MariaDbPoolEntry {
                settings,
                tls,
                pool: pool.clone(),
            },
        );
        Ok(pool)
    }
}

static MARIADB_POOLS: OnceLock<Mutex<MariaDbPoolRegistry>> = OnceLock::new();

type PostgresPlainPool = Pool<PostgresConnectionManager<NoTls>>;
type PostgresTlsPool = Pool<PostgresConnectionManager<tokio_postgres_rustls::MakeRustlsConnect>>;

#[derive(Clone)]
enum PostgresPool {
    Plain(PostgresPlainPool),
    Tls(PostgresTlsPool),
}

struct PostgresPoolEntry {
    settings: MariaDbTimeouts,
    tls: MariaDbTlsSettings,
    pool: PostgresPool,
}

#[derive(Default)]
struct PostgresPoolRegistry {
    entries: HashMap<[u8; 32], PostgresPoolEntry>,
}

impl PostgresPoolRegistry {
    fn get_or_build(
        &mut self,
        database_url: &str,
        settings: MariaDbTimeouts,
        tls: MariaDbTlsSettings,
    ) -> Result<PostgresPool, DatabaseError> {
        let fingerprint: [u8; 32] = Sha256::digest(database_url.as_bytes()).into();
        if let Some(entry) = self.entries.get(&fingerprint) {
            if entry.settings != settings || entry.tls != tls {
                return Err(DatabaseError {
                    message: "PostgreSQL pool settings changed while the process is running; restart the process to apply them".into(),
                });
            }
            return Ok(entry.pool.clone());
        }
        if self.entries.len() >= MARIADB_MAX_CACHED_POOLS {
            return Err(DatabaseError {
                message: format!("this process already owns the maximum number of distinct PostgreSQL pools ({MARIADB_MAX_CACHED_POOLS})"),
            });
        }
        let pool = build_postgres_pool(database_url, settings, &tls)?;
        self.entries.insert(
            fingerprint,
            PostgresPoolEntry {
                settings,
                tls,
                pool: pool.clone(),
            },
        );
        Ok(pool)
    }
}

static POSTGRES_POOLS: OnceLock<Mutex<PostgresPoolRegistry>> = OnceLock::new();

fn postgres_pool(
    database_url: &str,
    settings: MariaDbTimeouts,
    tls: MariaDbTlsSettings,
) -> Result<PostgresPool, DatabaseError> {
    let registry = POSTGRES_POOLS.get_or_init(|| Mutex::new(PostgresPoolRegistry::default()));
    let mut registry = registry.lock().map_err(|_| DatabaseError {
        message: "PostgreSQL connection-pool state is unavailable".into(),
    })?;
    registry.get_or_build(database_url, settings, tls)
}

fn build_postgres_pool(
    database_url: &str,
    settings: MariaDbTimeouts,
    tls: &MariaDbTlsSettings,
) -> Result<PostgresPool, DatabaseError> {
    let mut config = PostgresConfig::from_str(database_url).map_err(postgres_driver_error)?;
    if config.get_hosts().is_empty() {
        return Err(DatabaseError {
            message: "PostgreSQL DATABASE_URL must include a host".into(),
        });
    }
    configure_postgres_utc(&mut config);
    config.connect_timeout(Duration::from_secs(u64::from(settings.connect_seconds)));
    let use_tls = tls.mode == MariaDbTlsMode::Required
        || (tls.mode == MariaDbTlsMode::Auto
            && (tls.ca_cert_file.is_some()
                || config.get_hosts().iter().any(|host| match host {
                    PostgresHost::Tcp(host) => !is_local_database_host(host),
                    #[cfg(unix)]
                    PostgresHost::Unix(_) => false,
                })));
    if !use_tls {
        config.ssl_mode(SslMode::Disable);
        let manager = PostgresConnectionManager::new(config, NoTls);
        return build_postgres_pool_inner(manager, settings).map(PostgresPool::Plain);
    }
    ensure_ring_crypto_provider();
    config.ssl_mode(SslMode::Require);
    let mut roots = rustls::RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    if let Some(path) = &tls.ca_cert_file {
        let file = std::fs::File::open(path).map_err(|_| DatabaseError {
            message:
                "ZELYRA_DB_TLS_CA_CERT_FILE must be an absolute path to a readable certificate file"
                    .into(),
        })?;
        let certificates = rustls_pemfile::certs(&mut std::io::BufReader::new(file))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| DatabaseError {
                message: "ZELYRA_DB_TLS_CA_CERT_FILE must contain PEM-encoded certificates".into(),
            })?;
        for certificate in certificates {
            roots.add(certificate).map_err(|_| DatabaseError {
                message: "ZELYRA_DB_TLS_CA_CERT_FILE contains an invalid certificate".into(),
            })?;
        }
    }
    let tls_config = rustls::ClientConfig::builder()
        .with_root_certificates(roots)
        .with_no_client_auth();
    let manager = PostgresConnectionManager::new(
        config,
        tokio_postgres_rustls::MakeRustlsConnect::new(tls_config),
    );
    build_postgres_pool_inner(manager, settings).map(PostgresPool::Tls)
}

fn build_postgres_pool_inner<M>(
    manager: M,
    settings: MariaDbTimeouts,
) -> Result<Pool<M>, DatabaseError>
where
    M: ManageConnection<Connection = PostgresClient> + Send + Sync + 'static,
    M::Error: std::fmt::Display,
{
    Pool::builder()
        .max_size(settings.pool_max_size)
        .min_idle(Some(0))
        .connection_timeout(Duration::from_secs(u64::from(settings.pool_wait_seconds)))
        .test_on_check_out(true)
        .error_handler(Box::new(r2d2::NopErrorHandler))
        .build(manager)
        .map_err(|_| DatabaseError {
            message: "could not initialize the PostgreSQL connection pool".into(),
        })
}

fn mariadb_pool(
    database_url: &str,
    settings: MariaDbTimeouts,
    tls: MariaDbTlsSettings,
) -> Result<MariaDbPool, DatabaseError> {
    let cache = MARIADB_POOLS.get_or_init(|| Mutex::new(MariaDbPoolRegistry::default()));
    let mut cache = cache.lock().map_err(|_| DatabaseError {
        message: "MariaDB connection-pool state is unavailable".into(),
    })?;
    cache.get_or_build(database_url, settings, tls)
}

fn build_mariadb_pool(
    database_url: &str,
    settings: MariaDbTimeouts,
    tls: &MariaDbTlsSettings,
) -> Result<MariaDbPool, DatabaseError> {
    let connection = parse_mariadb_url(database_url)?;
    let port = connection.port.parse::<u16>().map_err(|_| DatabaseError {
        message: "MariaDB URL has an invalid TCP port".into(),
    })?;
    let ssl_opts = tls.ssl_opts_for_host(&connection.host);
    if ssl_opts.is_some() {
        ensure_ring_crypto_provider();
    }
    let options = OptsBuilder::new()
        .ip_or_hostname(Some(connection.host))
        .tcp_port(port)
        .prefer_socket(false)
        .user(Some(connection.user))
        .pass(Some(connection.password))
        .db_name(Some(connection.database))
        .connect_attrs(None::<HashMap<String, String>>)
        .tcp_connect_timeout(Some(Duration::from_secs(u64::from(
            settings.connect_seconds,
        ))))
        .read_timeout(Some(Duration::from_secs(u64::from(settings.query_seconds))))
        .init(vec![
            mysql_session_timeout_statement(database_url, settings.query_seconds),
            "SET SESSION time_zone = '+00:00'".into(),
        ]);
    let options = match ssl_opts {
        Some(ssl_opts) => options.ssl_opts(Some(ssl_opts)),
        None => options,
    };
    let manager = MariaDbConnectionManager {
        options: options.into(),
        mysql: database_url.starts_with("mysql://"),
    };
    Pool::builder()
        .max_size(settings.pool_max_size)
        .min_idle(Some(0))
        .connection_timeout(Duration::from_secs(u64::from(settings.pool_wait_seconds)))
        .test_on_check_out(true)
        .error_handler(Box::new(r2d2::NopErrorHandler))
        .build(manager)
        .map_err(|_| DatabaseError {
            message: "could not initialize the MariaDB connection pool".into(),
        })
}

fn ensure_ring_crypto_provider() {
    static INSTALLATION: OnceLock<()> = OnceLock::new();
    INSTALLATION.get_or_init(|| {
        // Storage's AWS client enables aws-lc-rs; Zelyra's database TLS and
        // existing HTTPS clients use ring. Install one process default before
        // starting a TLS connection so Rustls never has to guess between them.
        let _ = rustls::crypto::ring::default_provider().install_default();
    });
}

fn mysql_timeout_statement(mysql: bool, seconds: f64) -> Result<String, DatabaseError> {
    if !seconds.is_finite() || seconds < 0.001 || seconds * 1000.0 > f64::from(u32::MAX) {
        return Err(DatabaseError {
            message: "request deadline exceeded before database statement".into(),
        });
    }
    Ok(if mysql {
        let lock_wait_seconds = (seconds.ceil() as u32).max(1);
        format!(
            "SET SESSION max_execution_time={}, innodb_lock_wait_timeout={}",
            (seconds * 1000.0).floor() as u32,
            lock_wait_seconds
        )
    } else {
        format!("SET SESSION max_statement_time={seconds:.6}")
    })
}

fn mysql_session_timeout_statement(database_url: &str, query_seconds: u32) -> String {
    if database_url.starts_with("mysql://") {
        let lock_wait_seconds = query_seconds.max(1);
        format!(
            "SET SESSION max_execution_time={}, innodb_lock_wait_timeout={}",
            query_seconds * 1000,
            lock_wait_seconds
        )
    } else {
        format!("SET SESSION max_statement_time={query_seconds}")
    }
}

fn acquire_mariadb_connection(
    pool: &MariaDbPool,
    settings: MariaDbTimeouts,
) -> Result<r2d2::PooledConnection<MariaDbConnectionManager>, DatabaseError> {
    let configured_wait = Duration::from_secs(u64::from(settings.pool_wait_seconds));
    let wait = remaining_query_budget()?
        .map_or(configured_wait, |remaining| configured_wait.min(remaining));
    pool.get_timeout(wait).map_err(|error| DatabaseError {
        message: mariadb_pool_acquisition_message(&error.to_string()).into(),
    })
}

fn mariadb_pool_acquisition_message(detail: &str) -> &'static str {
    let detail = detail.to_ascii_lowercase();
    if detail.contains("certificate") || detail.contains("tls") || detail.contains("ssl") {
        "could not establish a verified MariaDB/MySQL TLS connection; check CA trust, the certificate hostname, and server TLS configuration"
    } else if detail.contains("access denied") {
        "the MariaDB/MySQL server rejected authentication; check the database username and grants"
    } else {
        "timed out obtaining a MariaDB/MySQL connection; check connectivity and pool saturation"
    }
}

/// A MariaDB/MySQL connection held inside one open transaction. Dropping an
/// unfinished session always rolls the transaction back before returning the
/// connection to the pool.
pub struct MariaDbInteractiveTransaction {
    connection: Option<r2d2::PooledConnection<MariaDbConnectionManager>>,
    mysql: bool,
    settings: MariaDbTimeouts,
    finished: bool,
}

impl MariaDbInteractiveTransaction {
    /// Start a transaction that remains open across multiple console inputs.
    pub fn begin(database_url: &str) -> Result<Self, DatabaseError> {
        let settings = MariaDbTimeouts::from_env()?;
        let tls = MariaDbTlsSettings::from_env()?;
        let pool = mariadb_pool(database_url, settings, tls)?;
        let mut connection = acquire_mariadb_connection(&pool, settings)?;
        if let Err(error) = connection.connection.query_drop("START TRANSACTION") {
            connection.discard = true;
            return Err(mariadb_driver_error(error));
        }
        Ok(Self {
            mysql: connection.mysql,
            connection: Some(connection),
            settings,
            finished: false,
        })
    }

    /// Execute one compiler-checked statement on the held connection.
    pub fn execute(&mut self, query: &Query) -> Result<QueryResult, DatabaseError> {
        // MySQL-family DDL may implicitly commit an open transaction. Allow
        // only statement forms with well-defined transactional behavior so a
        // REPL sandbox cannot escape its rollback guarantee with CREATE,
        // ALTER, DROP, transaction control, or session-level statements.
        if !interactive_transaction_query_allowed(&query.sql) {
            return Err(DatabaseError {
                message: "sandbox transactions accept only SELECT/INSERT/UPDATE/DELETE; DDL and transaction control are rejected because they can bypass rollback".into(),
            });
        }
        let connection = self.connection.as_mut().ok_or_else(|| DatabaseError {
            message: "interactive database transaction is no longer active".into(),
        })?;
        if let Some(remaining) = remaining_query_budget()? {
            let seconds = remaining
                .as_secs_f64()
                .min(f64::from(self.settings.query_seconds));
            if seconds < 0.001 {
                return Err(DatabaseError {
                    message: "request deadline exceeded before database statement".into(),
                });
            }
            let timeout_sql = mysql_timeout_statement(self.mysql, seconds)?;
            connection
                .connection
                .query_drop(timeout_sql)
                .map_err(mariadb_driver_error)?;
        }
        let (sql, parameters) = prepare_mariadb_query(query)?;
        execute_prepared_mariadb_query(&mut connection.connection, &sql, parameters, None, None)
            .map(|(result, _)| result)
    }

    /// Execute a logical transaction block atomically inside the console's
    /// outer transaction using a savepoint.
    pub fn execute_batch(&mut self, queries: &[Query]) -> Result<Vec<QueryResult>, DatabaseError> {
        self.connection
            .as_mut()
            .ok_or_else(|| DatabaseError {
                message: "interactive database transaction is no longer active".into(),
            })?
            .connection
            .query_drop("SAVEPOINT _zelyra_repl_batch")
            .map_err(mariadb_driver_error)?;
        let mut results = Vec::with_capacity(queries.len());
        for query in queries {
            match self.execute(query) {
                Ok(result) => results.push(result),
                Err(error) => {
                    if let Some(connection) = self.connection.as_mut() {
                        let _ = connection
                            .connection
                            .query_drop("ROLLBACK TO SAVEPOINT _zelyra_repl_batch");
                        let _ = connection
                            .connection
                            .query_drop("RELEASE SAVEPOINT _zelyra_repl_batch");
                    }
                    return Err(error);
                }
            }
        }
        self.connection
            .as_mut()
            .ok_or_else(|| DatabaseError {
                message: "interactive database transaction is no longer active".into(),
            })?
            .connection
            .query_drop("RELEASE SAVEPOINT _zelyra_repl_batch")
            .map_err(mariadb_driver_error)?;
        Ok(results)
    }

    /// Mark the beginning of one console input so runtime failures can undo
    /// that input without discarding earlier successful inputs.
    pub fn begin_input(&mut self) -> Result<(), DatabaseError> {
        self.connection
            .as_mut()
            .ok_or_else(|| DatabaseError {
                message: "interactive database transaction is no longer active".into(),
            })?
            .connection
            .query_drop("SAVEPOINT _zelyra_repl_input")
            .map_err(mariadb_driver_error)
    }

    /// Release the savepoint for a successfully evaluated console input.
    pub fn finish_input(&mut self) -> Result<(), DatabaseError> {
        self.connection
            .as_mut()
            .ok_or_else(|| DatabaseError {
                message: "interactive database transaction is no longer active".into(),
            })?
            .connection
            .query_drop("RELEASE SAVEPOINT _zelyra_repl_input")
            .map_err(mariadb_driver_error)
    }

    /// Roll back only the current input after a parse/runtime failure.
    pub fn rollback_input(&mut self) -> Result<(), DatabaseError> {
        let connection = self.connection.as_mut().ok_or_else(|| DatabaseError {
            message: "interactive database transaction is no longer active".into(),
        })?;
        connection
            .connection
            .query_drop("ROLLBACK TO SAVEPOINT _zelyra_repl_input")
            .map_err(mariadb_driver_error)?;
        connection
            .connection
            .query_drop("RELEASE SAVEPOINT _zelyra_repl_input")
            .map_err(mariadb_driver_error)
    }

    /// Commit the current transaction explicitly.
    pub fn commit(&mut self) -> Result<(), DatabaseError> {
        let connection = self.connection.as_mut().ok_or_else(|| DatabaseError {
            message: "interactive database transaction is no longer active".into(),
        })?;
        if let Err(error) = connection.connection.query_drop("COMMIT") {
            connection.discard = true;
            return Err(mariadb_driver_error(error));
        }
        if let Err(error) = connection.connection.query_drop("START TRANSACTION") {
            connection.discard = true;
            return Err(mariadb_driver_error(error));
        }
        self.finished = false;
        Ok(())
    }

    /// Roll back the current transaction explicitly.
    pub fn rollback(&mut self) -> Result<(), DatabaseError> {
        let connection = self.connection.as_mut().ok_or_else(|| DatabaseError {
            message: "interactive database transaction is no longer active".into(),
        })?;
        if let Err(error) = connection.connection.query_drop("ROLLBACK") {
            connection.discard = true;
            return Err(mariadb_driver_error(error));
        }
        if let Err(error) = connection.connection.query_drop("START TRANSACTION") {
            connection.discard = true;
            return Err(mariadb_driver_error(error));
        }
        self.finished = false;
        Ok(())
    }
}

fn interactive_transaction_query_allowed(query: &str) -> bool {
    matches!(
        sql::analyze_table_access(query, &[]).0,
        Some("SELECT" | "INSERT" | "UPDATE" | "DELETE")
    )
}

impl Drop for MariaDbInteractiveTransaction {
    fn drop(&mut self) {
        if self.finished {
            return;
        }
        if let Some(connection) = self.connection.as_mut() {
            if connection.connection.query_drop("ROLLBACK").is_err() {
                connection.discard = true;
            }
        }
    }
}

fn run_mariadb(
    database_url: &str,
    query: &str,
    database_override: Option<&str>,
) -> Result<String, DatabaseError> {
    run_mariadb_command(
        database_url,
        query,
        database_override,
        Some(database_url.starts_with("mysql://")),
    )
}

fn run_mariadb_command(
    database_url: &str,
    query: &str,
    database_override: Option<&str>,
    mysql_server: Option<bool>,
) -> Result<String, DatabaseError> {
    let connection = parse_mariadb_url(database_url)?;
    let timeouts = MariaDbTimeouts::from_env()?;
    let tls = MariaDbTlsSettings::from_env()?;
    let database = database_override.unwrap_or(&connection.database);
    let client = if database_url.starts_with("mysql://") {
        "mysql"
    } else {
        "mariadb"
    };
    let mut command = Command::new(client);
    command
        .args([
            "--batch",
            "--skip-column-names",
            "--raw",
            "--host",
            &connection.host,
            "--port",
            &connection.port,
            "--user",
            &connection.user,
            "--database",
            database,
            "--execute",
            query,
        ])
        .args(timeouts.connect_args())
        .args(match mysql_server {
            Some(true) => vec![format!(
                "--init-command=SET SESSION max_execution_time={}, innodb_lock_wait_timeout={}",
                timeouts.query_seconds * 1000,
                timeouts.query_seconds.max(1)
            )],
            Some(false) => timeouts.query_args().to_vec(),
            None => Vec::new(),
        })
        .args(tls.client_args_for_host(&connection.host)?)
        .env("MYSQL_PWD", &connection.password);
    let output = command.output().map_err(|error| DatabaseError {
        message: format!("could not start {client}: {error}"),
    })?;
    if !output.status.success() {
        return Err(DatabaseError {
            message: String::from_utf8_lossy(&output.stderr).trim().to_string(),
        });
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn run_mariadb_sql(
    database_url: &str,
    sql: &str,
    database_override: Option<&str>,
) -> Result<(), DatabaseError> {
    let connection = parse_mariadb_url(database_url)?;
    let timeouts = MariaDbTimeouts::from_env()?;
    let tls = MariaDbTlsSettings::from_env()?;
    let database = database_override.unwrap_or(&connection.database);
    let client = if database_url.starts_with("mysql://") {
        "mysql"
    } else {
        "mariadb"
    };
    let mut command = Command::new(client);
    command
        .args([
            "--batch",
            "--host",
            &connection.host,
            "--port",
            &connection.port,
            "--user",
            &connection.user,
            "--database",
            database,
        ])
        .args(timeouts.connect_args())
        .args(if database_url.starts_with("mysql://") {
            let lock_wait_seconds = timeouts.query_seconds.max(1);
            [format!(
                "--init-command=SET SESSION max_execution_time={}, innodb_lock_wait_timeout={}",
                timeouts.query_seconds * 1000,
                lock_wait_seconds
            )]
        } else {
            timeouts.query_args()
        })
        .args(tls.client_args_for_host(&connection.host)?)
        .env("MYSQL_PWD", &connection.password)
        .stdin(Stdio::piped())
        .stdout(Stdio::inherit())
        .stderr(Stdio::piped());
    let mut child = command.spawn().map_err(|error| DatabaseError {
        message: format!("could not start {client}: {error}"),
    })?;
    let write_result = child
        .stdin
        .take()
        .expect("mariadb stdin was piped")
        .write_all(sql.as_bytes());
    let output = child.wait_with_output().map_err(|error| DatabaseError {
        message: format!("could not wait for mariadb: {error}"),
    })?;
    if !output.status.success() {
        return Err(DatabaseError {
            message: String::from_utf8_lossy(&output.stderr).trim().to_string(),
        });
    }
    if let Err(error) = write_result {
        return Err(DatabaseError {
            message: format!("could not send SQL to mariadb: {error}"),
        });
    }
    Ok(())
}

fn parse_mariadb_columns(output: &str) -> Result<Schema, DatabaseError> {
    let mut schema = Schema {
        database: None,
        tables: Vec::new(),
    };
    for line in output.lines().filter(|line| !line.trim().is_empty()) {
        let fields = line.split('\t').collect::<Vec<_>>();
        if !matches!(fields.len(), 10 | 11) {
            return Err(DatabaseError {
                message: format!(
                    "unexpected MariaDB column metadata with {} fields",
                    fields.len()
                ),
            });
        }
        let sql_type = mariadb_sql_type(fields[2], fields[6], fields[7], fields[8]);
        let default = mariadb_default_value(fields[9], &sql_type, fields[3] == "YES")?;
        let column = Column {
            name: fields[1].into(),
            sql_type,
            nullable: fields[3] == "YES",
            // COLUMN_KEY can report PRI for a non-null column that belongs to
            // a composite UNIQUE key when the table has no explicit primary
            // key. Prefer the constraint-level result when available.
            primary_key: if fields.len() == 11 {
                fields[10] == "1"
            } else {
                fields[4] == "PRI"
            },
            auto: fields[5].contains("auto_increment"),
            unique: fields[4] == "UNI",
            default,
        };
        if let Some(table) = schema
            .tables
            .iter_mut()
            .find(|table| table.name == fields[0])
        {
            table.columns.push(column);
        } else {
            schema.tables.push(Table {
                name: fields[0].into(),
                tenant_scope_column: None,
                columns: vec![column],
                foreign_keys: Vec::new(),
                indexes: Vec::new(),
                uniques: Vec::new(),
            });
        }
    }
    Ok(schema)
}

fn parse_mariadb_json_checks(schema: &mut Schema, output: &str) -> Result<(), DatabaseError> {
    for line in output.lines().filter(|line| !line.trim().is_empty()) {
        let Some((table_name, clause_hex)) = line.split_once('\t') else {
            return Err(DatabaseError {
                message: "unexpected MariaDB check-constraint metadata".into(),
            });
        };
        let clause = decode_hex_metadata(clause_hex)?;
        let columns = json_valid_check_columns(&clause);
        let Some(table) = schema
            .tables
            .iter_mut()
            .find(|table| table.name == table_name)
        else {
            continue;
        };
        for column_name in columns {
            if let Some(column) = table
                .columns
                .iter_mut()
                .find(|column| column.name == column_name && column.sql_type == "LONGTEXT")
            {
                column.sql_type = "JSON".into();
            }
        }
    }
    Ok(())
}

fn json_valid_check_columns(clause: &str) -> Vec<String> {
    let bytes = clause.as_bytes();
    let mut columns = Vec::new();
    let mut offset = 0;
    while offset + "JSON_VALID".len() <= bytes.len() {
        if !clause[offset..]
            .to_ascii_uppercase()
            .starts_with("JSON_VALID")
        {
            offset += clause[offset..]
                .chars()
                .next()
                .map(char::len_utf8)
                .unwrap_or(1);
            continue;
        }
        let mut cursor = offset + "JSON_VALID".len();
        while bytes.get(cursor).is_some_and(u8::is_ascii_whitespace) {
            cursor += 1;
        }
        if bytes.get(cursor) != Some(&b'(') {
            offset += "JSON_VALID".len();
            continue;
        }
        cursor += 1;
        while bytes.get(cursor).is_some_and(u8::is_ascii_whitespace) {
            cursor += 1;
        }
        let quote = match bytes.get(cursor) {
            Some(b'`') => Some(b'`'),
            Some(b'"') => Some(b'"'),
            _ => None,
        };
        let start = if quote.is_some() { cursor + 1 } else { cursor };
        let mut end = start;
        while let Some(byte) = bytes.get(end) {
            if let Some(quote) = quote {
                if *byte == quote {
                    break;
                }
            } else if !(byte.is_ascii_alphanumeric() || *byte == b'_' || *byte == b'$') {
                break;
            }
            end += 1;
        }
        if end > start {
            let name = String::from_utf8_lossy(&bytes[start..end]).into_owned();
            let after_name = if quote.is_some() { end + 1 } else { end };
            let mut close = after_name;
            while bytes.get(close).is_some_and(u8::is_ascii_whitespace) {
                close += 1;
            }
            if bytes.get(close) == Some(&b')') {
                columns.push(name);
            }
        }
        offset = cursor.max(offset + 1);
    }
    columns.sort();
    columns.dedup();
    columns
}

fn mariadb_default_value(
    encoded: &str,
    sql_type: &str,
    nullable: bool,
) -> Result<Option<String>, DatabaseError> {
    let Some(hex) = encoded.strip_prefix('V') else {
        if encoded == "N" {
            return Ok(None);
        }
        return Err(DatabaseError {
            message: "unexpected MariaDB default metadata marker".into(),
        });
    };
    let value = decode_hex_metadata(hex)?;
    if nullable && value.eq_ignore_ascii_case("NULL") {
        return Ok(None);
    }
    let normalized = normalize_default(&value);
    let default = if (sql_type.starts_with("TIMESTAMP") || sql_type.starts_with("DATETIME"))
        && (normalized == "CURRENT_TIMESTAMP" || normalized.starts_with("CURRENT_TIMESTAMP("))
    {
        normalized
    } else if sql_type == "BOOLEAN" && (value == "1" || value == "0") {
        if value == "1" {
            "TRUE".into()
        } else {
            "FALSE".into()
        }
    } else {
        value
    };
    Ok(Some(default))
}

fn decode_hex_metadata(hex: &str) -> Result<String, DatabaseError> {
    let bytes = hex
        .as_bytes()
        .chunks(2)
        .map(|pair| {
            if pair.len() != 2 {
                return Err(DatabaseError {
                    message: "invalid encoded schema metadata".into(),
                });
            }
            let digits = std::str::from_utf8(pair).map_err(|_| DatabaseError {
                message: "invalid encoded schema metadata".into(),
            })?;
            u8::from_str_radix(digits, 16).map_err(|_| DatabaseError {
                message: "invalid encoded schema metadata".into(),
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    String::from_utf8(bytes).map_err(|_| DatabaseError {
        message: "encoded schema metadata is not valid UTF-8".into(),
    })
}

fn mariadb_sql_type(data_type: &str, length: &str, precision: &str, scale: &str) -> String {
    let upper = data_type.to_ascii_uppercase();
    let unsigned = upper.ends_with(" UNSIGNED");
    let base = upper
        .split_once('(')
        .map_or(upper.as_str(), |(base, _)| base);
    let integer = match base {
        "TINYINT" => Some("TINYINT"),
        "SMALLINT" => Some("SMALLINT"),
        "MEDIUMINT" => Some("MEDIUMINT"),
        "INT" | "INTEGER" => Some("INT"),
        "BIGINT" => Some("BIGINT"),
        _ => None,
    };
    if let Some(integer) = integer {
        if unsigned {
            return format!("{integer} UNSIGNED");
        }
        if integer == "TINYINT" && (upper.contains("(1)") || length == "1") {
            return "BOOLEAN".into();
        }
        return integer.into();
    }
    match base.to_ascii_lowercase().as_str() {
        "varchar" | "char" if !length.is_empty() => {
            format!("{base}({length})")
        }
        "decimal" | "numeric" if !precision.is_empty() && !scale.is_empty() => {
            format!("DECIMAL({precision},{scale})")
        }
        "decimal" | "numeric" if !precision.is_empty() => format!("DECIMAL({precision})"),
        "tinyint" => "TINYINT".into(),
        "int" | "integer" => "INT".into(),
        "double" => "DOUBLE".into(),
        "datetime" | "timestamp" | "time" if !length.is_empty() && length != "0" => {
            format!("{base}({length})")
        }
        "longblob" | "mediumblob" | "tinyblob" => "BLOB".into(),
        other => other.to_uppercase(),
    }
}

fn parse_mariadb_indexes(schema: &mut Schema, output: &str) -> Result<(), DatabaseError> {
    let mut grouped: HashMap<(String, String), (bool, Vec<String>)> = HashMap::new();
    for line in output.lines().filter(|line| !line.trim().is_empty()) {
        let fields = line.split('\t').collect::<Vec<_>>();
        if fields.len() != 5 {
            return Err(DatabaseError {
                message: format!("unexpected MariaDB index row: {line}"),
            });
        }
        let key = (fields[0].into(), fields[1].into());
        let entry = grouped
            .entry(key)
            .or_insert_with(|| (fields[2] == "0", Vec::new()));
        entry.1.push(fields[4].into());
    }
    for ((table_name, index_name), (unique, columns)) in grouped {
        if let Some(table) = schema
            .tables
            .iter_mut()
            .find(|table| table.name == table_name)
        {
            let index = Index {
                name: index_name,
                columns,
                unique,
                constraint_owned: unique,
            };
            if unique {
                table.uniques.push(index);
            } else {
                table.indexes.push(index);
            }
        }
    }
    Ok(())
}

fn parse_foreign_key_output(schema: &mut Schema, output: &str) -> Result<(), DatabaseError> {
    let mut parsed: Vec<(String, ForeignKey)> = Vec::new();
    for line in output.lines().filter(|line| !line.trim().is_empty()) {
        let fields = line.split('\t').collect::<Vec<_>>();
        if !matches!(fields.len(), 5 | 6) {
            return Err(DatabaseError {
                message: format!("unexpected foreign-key inspection row: {line}"),
            });
        }
        let on_delete = fields
            .get(5)
            .map_or(Ok(ReferentialAction::NoAction), |action| {
                parse_referential_action(action)
            })?;
        let key = format!("{}\0{}\0{}", fields[0], fields[4], fields[2]);
        if let Some((_, foreign_key)) = parsed.iter_mut().find(|(existing, _)| *existing == key) {
            if foreign_key.on_delete != on_delete || foreign_key.referenced_table != fields[2] {
                return Err(DatabaseError {
                    message: "database reported inconsistent rows for a foreign-key constraint"
                        .into(),
                });
            }
            foreign_key.columns.push(fields[1].into());
            foreign_key.referenced_columns.push(fields[3].into());
        } else {
            parsed.push((
                key,
                ForeignKey {
                    name: Some(fields[4].into()),
                    column: fields[1].into(),
                    columns: vec![fields[1].into()],
                    referenced_table: fields[2].into(),
                    referenced_column: fields[3].into(),
                    referenced_columns: vec![fields[3].into()],
                    on_delete,
                },
            ));
        }
    }
    for (key, mut foreign_key) in parsed {
        let table_name = key.split('\0').next().unwrap_or_default();
        if foreign_key.columns.len() == 1 {
            foreign_key.columns.clear();
            foreign_key.referenced_columns.clear();
        }
        if let Some(table) = schema
            .tables
            .iter_mut()
            .find(|table| table.name == table_name)
        {
            table.foreign_keys.push(foreign_key);
        }
    }
    Ok(())
}

fn parse_referential_action(value: &str) -> Result<ReferentialAction, DatabaseError> {
    match value.trim().to_ascii_uppercase().as_str() {
        "NO ACTION" | "NO_ACTION" | "A" => Ok(ReferentialAction::NoAction),
        "RESTRICT" | "R" => Ok(ReferentialAction::Restrict),
        "CASCADE" | "C" => Ok(ReferentialAction::Cascade),
        "SET NULL" | "SET_NULL" | "N" => Ok(ReferentialAction::SetNull),
        "SET DEFAULT" | "SET_DEFAULT" | "D" => Ok(ReferentialAction::SetDefault),
        _ => Err(DatabaseError {
            message: "database reported an unknown foreign-key delete action".into(),
        }),
    }
}

fn sqlite_path(database_url: &str) -> Result<String, DatabaseError> {
    let path = database_url
        .strip_prefix("sqlite://")
        .or_else(|| database_url.strip_prefix("sqlite:"))
        .ok_or_else(|| DatabaseError {
            message: "SQLite DATABASE_URL must use sqlite:// or sqlite:".into(),
        })?;
    let path = percent_decode(path);
    if path.is_empty() {
        return Err(DatabaseError {
            message: "SQLite DATABASE_URL must include a database path".into(),
        });
    }
    Ok(path)
}

fn run_sqlite(path: &str, query: &str) -> Result<String, DatabaseError> {
    let output = Command::new("sqlite3")
        .args(["-batch", "-tabs", "-noheader", path, query])
        .output()
        .map_err(|error| DatabaseError {
            message: format!("could not start sqlite3: {error}"),
        })?;
    if !output.status.success() {
        return Err(DatabaseError {
            message: String::from_utf8_lossy(&output.stderr).trim().to_string(),
        });
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn run_sqlite_sql(path: &str, sql: &str) -> Result<(), DatabaseError> {
    let mut child = Command::new("sqlite3")
        .args(["-batch", "-bail", path])
        .stdin(Stdio::piped())
        .stdout(Stdio::inherit())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| DatabaseError {
            message: format!("could not start sqlite3: {error}"),
        })?;
    child
        .stdin
        .take()
        .expect("sqlite3 stdin was piped")
        .write_all(sql.as_bytes())
        .map_err(|error| DatabaseError {
            message: format!("could not send SQL to sqlite3: {error}"),
        })?;
    let output = child.wait_with_output().map_err(|error| DatabaseError {
        message: format!("could not wait for sqlite3: {error}"),
    })?;
    if output.status.success() {
        Ok(())
    } else {
        Err(DatabaseError {
            message: String::from_utf8_lossy(&output.stderr).trim().to_string(),
        })
    }
}

fn parse_sqlite_columns(
    output: &str,
    table_has_autoincrement: bool,
) -> Result<Vec<Column>, DatabaseError> {
    output
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| {
            let fields = line.split('\t').collect::<Vec<_>>();
            if fields.len() != 6 {
                return Err(DatabaseError {
                    message: format!(
                        "unexpected SQLite column metadata with {} fields",
                        fields.len()
                    ),
                });
            }
            let default = if fields[4] == "N" {
                None
            } else {
                let Some(hex) = fields[4].strip_prefix('V') else {
                    return Err(DatabaseError {
                        message: "unexpected SQLite default metadata marker".into(),
                    });
                };
                Some(decode_hex_metadata(hex)?)
            };
            Ok(Column {
                name: fields[1].into(),
                sql_type: fields[2].to_ascii_uppercase(),
                // SQLite reports `notnull = 0` for `INTEGER PRIMARY KEY`,
                // although the primary key itself cannot be null.
                nullable: fields[3] != "1" && fields[5] == "0",
                primary_key: fields[5] != "0",
                auto: table_has_autoincrement
                    && fields[5] != "0"
                    && fields[2].eq_ignore_ascii_case("INTEGER"),
                unique: false,
                default,
            })
        })
        .collect()
}

fn sqlite_table_has_autoincrement(encoded_sql: &str) -> Result<bool, DatabaseError> {
    let Some(hex) = encoded_sql.trim().strip_prefix('V') else {
        if encoded_sql.trim() == "N" {
            return Ok(false);
        }
        return Err(DatabaseError {
            message: "unexpected SQLite table metadata marker".into(),
        });
    };
    let sql = decode_hex_metadata(hex)?;
    Ok(sql_contains_keyword(&sql, "AUTOINCREMENT"))
}

fn sql_contains_keyword(sql: &str, expected: &str) -> bool {
    let bytes = sql.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'\'' | b'"' | b'`' => {
                let quote = bytes[index];
                index += 1;
                while index < bytes.len() {
                    if bytes[index] == quote {
                        if bytes.get(index + 1) == Some(&quote) {
                            index += 2;
                        } else {
                            index += 1;
                            break;
                        }
                    } else {
                        index += 1;
                    }
                }
            }
            b'[' => {
                index += 1;
                while index < bytes.len() && bytes[index] != b']' {
                    index += 1;
                }
                index = (index + 1).min(bytes.len());
            }
            b'-' if bytes.get(index + 1) == Some(&b'-') => {
                index += 2;
                while index < bytes.len() && bytes[index] != b'\n' {
                    index += 1;
                }
            }
            b'/' if bytes.get(index + 1) == Some(&b'*') => {
                index += 2;
                while index + 1 < bytes.len() && &bytes[index..index + 2] != b"*/" {
                    index += 1;
                }
                index = (index + 2).min(bytes.len());
            }
            byte if is_sql_identifier_byte(byte) => {
                let start = index;
                index += 1;
                while index < bytes.len() && is_sql_identifier_byte(bytes[index]) {
                    index += 1;
                }
                if sql[start..index].eq_ignore_ascii_case(expected) {
                    return true;
                }
            }
            _ => index += 1,
        }
    }
    false
}

fn is_sql_identifier_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'$') || byte >= 0x80
}

fn parse_sqlite_indexes(table: &mut Table, path: &str, output: &str) -> Result<(), DatabaseError> {
    for line in output.lines().filter(|line| !line.trim().is_empty()) {
        let fields = line.split('\t').collect::<Vec<_>>();
        if fields.len() < 3 || fields.get(3) == Some(&"pk") {
            continue;
        }
        let index_name = fields[1];
        let info = run_sqlite(
            path,
            &format!(
                "PRAGMA index_info({});",
                quote_identifier(index_name, Backend::Sqlite)
            ),
        )?;
        let columns = info
            .lines()
            .filter_map(|row| row.split('\t').nth(2))
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let index = Index {
            name: index_name.into(),
            columns,
            unique: fields[2] == "1",
            constraint_owned: fields.get(3) == Some(&"u"),
        };
        if index.unique {
            table.uniques.push(index);
        } else {
            table.indexes.push(index);
        }
    }
    Ok(())
}

fn parse_sqlite_foreign_keys(table: &mut Table, output: &str) -> Result<(), DatabaseError> {
    let mut parsed: Vec<(String, ForeignKey)> = Vec::new();
    for line in output.lines().filter(|line| !line.trim().is_empty()) {
        let fields = line.split('\t').collect::<Vec<_>>();
        if fields.len() < 5 {
            return Err(DatabaseError {
                message: format!("unexpected SQLite foreign-key row: {line}"),
            });
        }
        let key = fields[0].to_owned();
        let on_delete = fields
            .get(6)
            .map_or(Ok(ReferentialAction::NoAction), |action| {
                parse_referential_action(action)
            })?;
        if let Some((_, foreign_key)) = parsed.iter_mut().find(|(existing, _)| *existing == key) {
            if foreign_key.on_delete != on_delete || foreign_key.referenced_table != fields[2] {
                return Err(DatabaseError {
                    message: "SQLite reported inconsistent rows for a foreign-key constraint"
                        .into(),
                });
            }
            foreign_key.columns.push(fields[3].into());
            foreign_key.referenced_columns.push(fields[4].into());
        } else {
            parsed.push((
                key,
                ForeignKey {
                    name: None,
                    column: fields[3].into(),
                    columns: vec![fields[3].into()],
                    referenced_table: fields[2].into(),
                    referenced_column: fields[4].into(),
                    referenced_columns: vec![fields[4].into()],
                    on_delete,
                },
            ));
        }
    }
    for (_, mut foreign_key) in parsed {
        if foreign_key.columns.len() == 1 {
            foreign_key.columns.clear();
            foreign_key.referenced_columns.clear();
        }
        table.foreign_keys.push(foreign_key);
    }
    Ok(())
}

fn percent_decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' && index + 2 < bytes.len() {
            let hex = &value[index + 1..index + 3];
            if let Ok(byte) = u8::from_str_radix(hex, 16) {
                decoded.push(byte);
                index += 3;
                continue;
            }
        }
        decoded.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&decoded).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    include!("../../tests/support/bounded_mutations.rs");

    #[test]
    fn bounded_read_only_cells_are_clipped_during_value_decoding() {
        let (cell, truncated) =
            mariadb_value_string_limited(Value::Bytes(vec![b'x'; 1_000_000]), Some(512));
        assert!(truncated);
        assert_eq!(cell.chars().count(), 513);
        assert!(cell.ends_with('…'));

        let unicode = "ä".repeat(600);
        let (cell, truncated) =
            mariadb_value_string_limited(Value::Bytes(unicode.into_bytes()), Some(512));
        assert!(truncated);
        assert_eq!(cell.chars().count(), 513);
        assert!(cell.ends_with('…'));
    }

    #[test]
    fn interactive_sandbox_rejects_implicit_commit_and_transaction_sql() {
        for query in [
            "CREATE TABLE invoices (id BIGINT)",
            "ALTER TABLE invoices ADD COLUMN note TEXT",
            "DROP TABLE invoices",
            "TRUNCATE TABLE invoices",
            "START TRANSACTION",
            "COMMIT",
            "ROLLBACK",
            "SET autocommit = 1",
        ] {
            assert!(
                !interactive_transaction_query_allowed(query),
                "must reject {query}"
            );
        }
        for query in [
            "SELECT id FROM invoices",
            "INSERT INTO invoices (id) VALUES (:id)",
            "UPDATE invoices SET id = :id",
            "DELETE FROM invoices WHERE id = :id",
        ] {
            assert!(
                interactive_transaction_query_allowed(query),
                "must allow {query}"
            );
        }
    }

    #[test]
    fn parses_database_console_credentials_without_losing_percent_encoded_values() {
        let parsed = ParsedDatabaseCredentials::parse(
            "mysql://sales%40app:p%40ss%2Fword@db.example:3307/invoice%20suite",
        )
        .unwrap();
        assert_eq!(parsed.backend, Backend::MariaDb);
        assert_eq!(parsed.host, "db.example");
        assert_eq!(parsed.port, 3307);
        assert_eq!(parsed.user, "sales@app");
        assert_eq!(parsed.password.as_deref(), Some("p@ss/word"));
        assert_eq!(parsed.database, "invoice suite");
    }

    #[test]
    fn postgres_console_credentials_use_default_port() {
        let parsed =
            ParsedDatabaseCredentials::parse("postgresql://user:secret@localhost/app").unwrap();
        assert_eq!(parsed.backend, Backend::Postgres);
        assert_eq!(parsed.port, 5432);
    }

    #[test]
    fn postgres_cli_connection_keeps_password_out_of_process_arguments() {
        let (connection_url, password) = psql_connection_parts(
            "postgresql://app%20user:p%40ss%3Aword@localhost:5433/accounts?sslmode=require",
        )
        .unwrap();
        assert_eq!(password.as_deref(), Some("p@ss:word"));
        assert!(!connection_url.contains("p@ss"));
        assert!(!connection_url.contains("p%40ss"));
        assert!(connection_url.contains("app%20user@localhost:5433/accounts"));
        assert!(connection_url.ends_with("?sslmode=require"));
    }

    #[test]
    fn optional_scoped_relations_use_nullable_ids_and_composite_tenant_keys() {
        let source = r#"
            type TenantId = Id
            table customers scoped by tenant_id: TenantId {
                id: Id primary auto
                tenant_id: TenantId required
            }
            table invoices scoped by tenant_id: TenantId {
                id: Id primary auto
                tenant_id: TenantId required
                customer: Customer?
            }
        "#;
        let program = parse(&lex(source).unwrap()).unwrap();
        let schema = build_schema(&program).unwrap();
        let invoices = schema
            .tables
            .iter()
            .find(|table| table.name == "invoices")
            .unwrap();
        let customer_id = invoices
            .columns
            .iter()
            .find(|column| column.name == "customer_id")
            .unwrap();
        assert_eq!(customer_id.sql_type, "BIGINT");
        assert!(customer_id.nullable);
        let relation = &invoices.foreign_keys[0];
        assert_eq!(relation.name.as_deref(), Some("fk_invoices_customer_id"));
        assert_eq!(relation.on_delete, ReferentialAction::Restrict);
        assert_eq!(relation.columns, ["tenant_id", "customer_id"]);
        assert_eq!(relation.referenced_columns, ["tenant_id", "id"]);

        let customers = schema
            .tables
            .iter()
            .find(|table| table.name == "customers")
            .unwrap();
        assert!(customers.uniques.iter().any(|index| {
            index.name == "uq_customers_tenant_id"
                && index.unique
                && index.columns == ["tenant_id", "id"]
        }));
        let ddl = schema.create_sql();
        assert!(ddl.contains("CONSTRAINT `fk_invoices_customer_id` FOREIGN KEY (`tenant_id`, `customer_id`) REFERENCES `customers` (`tenant_id`, `id`) ON DELETE RESTRICT"));
        assert!(ddl.contains("CONSTRAINT `uq_customers_tenant_id` UNIQUE (`tenant_id`, `id`)"));
        assert!(ddl.contains("`customer_id` BIGINT NULL"), "{ddl}");
    }

    #[test]
    fn explicit_scalar_references_keep_column_names_and_create_scoped_constraints() {
        let source = r#"
            type TenantId = Id
            type CustomerGroupId = Id
            table tenants {
                id: TenantId primary auto
            }
            table customer_groups scoped by tenant_id: TenantId {
                id: CustomerGroupId primary auto
                tenant_id: TenantId required references tenants on_delete cascade
            }
            table customers scoped by tenant_id: TenantId {
                id: Id primary auto
                tenant_id: TenantId required references tenants on_delete cascade
                customer_group_id: CustomerGroupId? references customer_groups
            }
        "#;
        let program = parse(&lex(source).unwrap()).unwrap();
        let schema = build_schema(&program).unwrap();
        let customers = schema
            .tables
            .iter()
            .find(|table| table.name == "customers")
            .unwrap();
        assert!(customers.columns.iter().any(|column| {
            column.name == "tenant_id" && column.sql_type == "BIGINT" && !column.nullable
        }));
        assert!(customers.columns.iter().any(|column| {
            column.name == "customer_group_id" && column.sql_type == "BIGINT" && column.nullable
        }));
        let tenant_fk = customers
            .foreign_keys
            .iter()
            .find(|foreign_key| foreign_key.column == "tenant_id")
            .unwrap();
        assert_eq!(tenant_fk.columns, Vec::<String>::new());
        assert_eq!(tenant_fk.referenced_table, "tenants");
        assert_eq!(tenant_fk.on_delete, ReferentialAction::Cascade);
        let group_fk = customers
            .foreign_keys
            .iter()
            .find(|foreign_key| foreign_key.column == "customer_group_id")
            .unwrap();
        assert_eq!(group_fk.columns, ["tenant_id", "customer_group_id"]);
        assert_eq!(group_fk.referenced_table, "customer_groups");
        assert_eq!(group_fk.referenced_columns, ["tenant_id", "id"]);
        assert_eq!(group_fk.on_delete, ReferentialAction::Restrict);
        assert!(schema.create_sql().contains(
            "CONSTRAINT `fk_customers_customer_group_id` FOREIGN KEY (`tenant_id`, `customer_group_id`) REFERENCES `customer_groups` (`tenant_id`, `id`) ON DELETE RESTRICT"
        ));
        assert!(schema
            .create_sql()
            .contains("CONSTRAINT `uq_customer_groups_tenant_id` UNIQUE (`tenant_id`, `id`)"));
    }

    #[test]
    fn scoped_reference_key_name_avoids_an_existing_tenant_unique_constraint() {
        let source = r#"
            type TenantId = Id
            type DispatchResourceId = Id
            table tenants {
                id: TenantId primary auto
            }
            table dispatch_resources scoped by tenant_id: TenantId {
                id: DispatchResourceId primary auto
                tenant_id: TenantId required references tenants
                unique { tenant_id }
            }
            table dispatch_orders scoped by tenant_id: TenantId {
                id: Id primary auto
                tenant_id: TenantId required references tenants
                resource_id: DispatchResourceId? references dispatch_resources
            }
        "#;
        let program = parse(&lex(source).unwrap()).unwrap();
        let schema = build_schema(&program).unwrap();
        let resource = schema
            .tables
            .iter()
            .find(|table| table.name == "dispatch_resources")
            .unwrap();
        let generated_reference_key = resource
            .uniques
            .iter()
            .find(|index| index.columns == ["tenant_id", "id"])
            .unwrap();
        assert_eq!(
            generated_reference_key.name,
            "uq_dispatch_resources_tenant_id_2"
        );

        let ddl = schema.create_sql();
        assert!(ddl.contains("CONSTRAINT `uq_dispatch_resources_tenant_id` UNIQUE (`tenant_id`)"));
        assert!(ddl
            .contains("CONSTRAINT `uq_dispatch_resources_tenant_id_2` UNIQUE (`tenant_id`, `id`)"));

        let mut constraint_names = Vec::new();
        for part in ddl.split("CONSTRAINT `").skip(1) {
            if let Some(name) = part.split('`').next() {
                constraint_names.push(name);
            }
        }
        let unique_names = constraint_names.iter().copied().collect::<HashSet<_>>();
        assert_eq!(constraint_names.len(), unique_names.len());
    }

    #[test]
    fn explicit_scalar_references_keep_backend_ddl_and_composite_scope_keys() {
        for (engine, scalar_type, quote) in [
            ("mariadb", "BIGINT", '`'),
            ("postgres", "BIGINT", '"'),
            ("sqlite", "INTEGER", '"'),
        ] {
            let source = format!(
                r#"
                    database main {{ engine: {engine} }}
                    type TenantId = Id
                    type DepartmentId = Id
                    table tenants {{ id: TenantId primary auto }}
                    table departments scoped by tenant_id: TenantId {{
                        id: DepartmentId primary auto
                        tenant_id: TenantId required references tenants
                    }}
                    table employees scoped by tenant_id: TenantId {{
                        id: Id primary auto
                        tenant_id: TenantId required references tenants
                        department_id: DepartmentId references departments
                    }}
                "#
            );
            let program = parse(&lex(&source).unwrap()).unwrap();
            let schema = build_schema(&program).unwrap();
            let employees = schema
                .tables
                .iter()
                .find(|table| table.name == "employees")
                .unwrap();
            let department_id = employees
                .columns
                .iter()
                .find(|column| column.name == "department_id")
                .unwrap();
            assert_eq!(department_id.sql_type, scalar_type, "{engine}");
            let foreign_key = employees
                .foreign_keys
                .iter()
                .find(|foreign_key| foreign_key.column == "department_id")
                .unwrap();
            assert_eq!(foreign_key.referenced_table, "departments", "{engine}");
            assert_eq!(
                foreign_key.columns,
                ["tenant_id", "department_id"],
                "{engine}"
            );
            assert_eq!(
                foreign_key.referenced_columns,
                ["tenant_id", "id"],
                "{engine}"
            );
            let ddl = schema.create_sql();
            assert!(ddl.contains(&format!(
                "FOREIGN KEY ({q}tenant_id{q}, {q}department_id{q}) REFERENCES {q}departments{q} ({q}tenant_id{q}, {q}id{q}) ON DELETE RESTRICT",
                q = quote
            )), "{engine}: {ddl}");
            assert!(
                ddl.contains(&format!("UNIQUE ({q}tenant_id{q}, {q}id{q})", q = quote)),
                "{engine}: {ddl}"
            );
        }
    }

    #[test]
    fn scoped_relations_reject_distinct_nominal_tenant_types_and_set_null() {
        let mismatch = r#"
            type TenantId = Id
            type OrganizationId = Id
            table customers scoped by tenant_id: TenantId {
                id: Id primary auto
                tenant_id: TenantId required
            }
            table invoices scoped by tenant_id: OrganizationId {
                id: Id primary auto
                tenant_id: OrganizationId required
                customer: Customer?
            }
        "#;
        let program = parse(&lex(mismatch).unwrap()).unwrap();
        let errors = build_schema(&program).unwrap_err();
        assert!(errors
            .iter()
            .any(|error| error.message.contains("incompatible tenant identity types")));

        let set_null = r#"
            type TenantId = Id
            type CustomerId = Id
            table tenants {
                id: TenantId primary auto
            }
            table customers scoped by tenant_id: TenantId {
                id: CustomerId primary auto
                tenant_id: TenantId required references tenants
            }
            table invoices scoped by tenant_id: TenantId {
                id: Id primary auto
                tenant_id: TenantId required references tenants
                customer_id: CustomerId? references customers on_delete set_null
            }
        "#;
        let program = parse(&lex(set_null).unwrap()).unwrap();
        let errors = build_schema(&program).unwrap_err();
        assert!(errors.iter().any(|error| error
            .message
            .contains("would also null the required tenant key")));
    }

    #[test]
    fn unique_within_tenant_builds_a_composite_unique_constraint() {
        let source = r#"
            type TenantId = Id
            table customers scoped by tenant_id: TenantId {
                id: Id primary auto
                tenant_id: TenantId required
                customer_number: String(50) required unique within tenant
            }
        "#;
        let program = parse(&lex(source).unwrap()).unwrap();
        let schema = build_schema(&program).unwrap();
        let customers = schema
            .tables
            .iter()
            .find(|table| table.name == "customers")
            .unwrap();
        let unique = customers
            .uniques
            .iter()
            .find(|index| index.columns == ["tenant_id", "customer_number"])
            .expect("tenant-scoped unique index");
        assert_eq!(unique.name, "uq_customers_tenant_customer_number");
        assert!(customers
            .columns
            .iter()
            .all(|column| !(column.name == "customer_number" && column.unique)));
        assert!(schema.create_sql().contains(
            "CONSTRAINT `uq_customers_tenant_customer_number` UNIQUE (`tenant_id`, `customer_number`)"
        ));

        let current_source = source.replace(" unique within tenant", "");
        let current_program = parse(&lex(&current_source).unwrap()).unwrap();
        let current_schema = build_schema(&current_program).unwrap();
        let plan = diff(&schema, &current_schema);
        assert!(plan.changes.iter().any(|change| {
            change.sql.contains("(`tenant_id`, `customer_number`)")
                && change.risk == Risk::RequiresApproval
        }));
        assert_eq!(
            plan.unique_index_preflights[0].columns,
            ["tenant_id", "customer_number"]
        );
    }

    #[test]
    fn unique_within_tenant_rejects_ambiguous_or_unscoped_declarations() {
        for source in [
            "table customers { customer_number: String unique within tenant }",
            "type TenantId = Id table customers scoped by tenant_id: TenantId { id: Id primary auto tenant_id: TenantId required customer_number: String unique unique within tenant }",
            "type TenantId = Id table customers scoped by tenant_id: TenantId { id: Id primary auto tenant_id: TenantId required tenant_id: TenantId unique within tenant }",
        ] {
            let program = parse(&lex(source).unwrap()).unwrap();
            assert!(build_schema(&program).is_err(), "should reject: {source}");
        }
    }

    #[test]
    fn inspected_composite_foreign_keys_are_grouped_by_constraint() {
        let mut schema = Schema {
            database: None,
            tables: vec![Table {
                name: "invoices".into(),
                tenant_scope_column: None,
                columns: Vec::new(),
                foreign_keys: Vec::new(),
                indexes: Vec::new(),
                uniques: Vec::new(),
            }],
        };
        parse_foreign_key_output(
            &mut schema,
            "invoices\ttenant_id\tcustomers\ttenant_id\tfk_invoices_customer_id\tRESTRICT\ninvoices\tcustomer_id\tcustomers\tid\tfk_invoices_customer_id\tRESTRICT\n",
        )
        .unwrap();
        assert_eq!(schema.tables[0].foreign_keys.len(), 1);
        assert_eq!(
            schema.tables[0].foreign_keys[0].columns,
            ["tenant_id", "customer_id"]
        );
        assert_eq!(
            schema.tables[0].foreign_keys[0].referenced_columns,
            ["tenant_id", "id"]
        );
    }

    #[test]
    fn explicit_decimal_defaults_follow_the_declared_scale_and_storage_names_map_columns() {
        let source = r#"
            table invoices {
                id: Id primary auto
                invoice_type: String(20) storage_name "type" required
                gross_amount: Decimal(12, 2) required default 0
            }
        "#;
        let program = parse(&lex(source).unwrap()).unwrap();
        let schema = build_schema(&program).unwrap();
        let ddl = schema.create_sql();
        assert!(ddl.contains("`type` VARCHAR(20) NOT NULL"));
        assert!(ddl.contains("`gross_amount` DECIMAL(12,2) NOT NULL DEFAULT 0.00"));
    }

    #[test]
    fn composite_tenant_preflight_checks_both_relation_and_tenant_identity() {
        let preflight = ForeignKeyPreflight {
            table: "invoices".into(),
            column: "customer_id".into(),
            columns: vec!["tenant_id".into(), "customer_id".into()],
            referenced_table: "customers".into(),
            referenced_column: "id".into(),
            referenced_columns: vec!["tenant_id".into(), "id".into()],
            referenced_table_exists: true,
        };
        assert_eq!(
            foreign_key_orphans_sql(&preflight, Backend::MariaDb),
            "SELECT COUNT(*) FROM `invoices` AS zelyra_child LEFT JOIN `customers` AS zelyra_parent ON zelyra_child.`tenant_id` = zelyra_parent.`tenant_id` AND zelyra_child.`customer_id` = zelyra_parent.`id` WHERE zelyra_child.`tenant_id` IS NOT NULL AND zelyra_child.`customer_id` IS NOT NULL AND zelyra_parent.`tenant_id` IS NULL"
        );
    }

    #[test]
    fn temporal_metadata_rejects_missing_wrong_kind_and_lossy_precision() {
        for (engine, postgres, stamp_kind, time_kind) in [
            ("mariadb", false, "datetime", "time"),
            (
                "postgres",
                true,
                "timestamp with time zone",
                "time without time zone",
            ),
        ] {
            let desired = schema(&format!("database Main {{ engine: {engine} }} table calendar {{ id: Id primary day: Date required clock: Time required stamp: Timestamp required }}"));
            let rows: Vec<Vec<String>> = vec![
                vec!["calendar".into(), "day".into(), "date".into(), "".into()],
                vec![
                    "calendar".into(),
                    "clock".into(),
                    time_kind.into(),
                    "0".into(),
                ],
                vec![
                    "calendar".into(),
                    "stamp".into(),
                    stamp_kind.into(),
                    "3".into(),
                ],
            ];
            assert!(check_temporal_metadata(&desired, &rows, postgres).is_ok());
            let mut date_precision = rows.clone();
            date_precision[0][3] = "0".into();
            assert!(check_temporal_metadata(&desired, &date_precision, postgres).is_ok());
            for (index, field, value) in [
                (0, 2, "text"),
                (1, 3, "6"),
                (2, 3, "0"),
                (2, 2, "timestamp without time zone"),
            ] {
                let mut bad = rows.clone();
                bad[index][field] = value.into();
                let error = check_temporal_metadata(&desired, &bad, postgres).unwrap_err();
                assert!(error.message.contains("db plan"));
                assert!(error
                    .message
                    .contains(&format!("calendar.{}", rows[index][1])));
            }
            assert!(check_temporal_metadata(&desired, &[], postgres).is_err());
        }
    }

    #[test]
    fn postgres_startup_options_keep_existing_settings_and_force_utc() {
        let mut config = PostgresConfig::new();
        config.options("-c search_path=public -c TimeZone=Europe/Berlin");
        configure_postgres_utc(&mut config);
        assert_eq!(
            config.get_options(),
            Some("-c search_path=public -c TimeZone=Europe/Berlin -c TimeZone=UTC")
        );
        let mut config = PostgresConfig::new();
        configure_postgres_utc(&mut config);
        assert_eq!(config.get_options(), Some("-c TimeZone=UTC"));
    }

    #[test]
    fn timestamp_now_defaults_match_the_declared_millisecond_precision() {
        for engine in ["mariadb", "mysql", "postgres"] {
            let desired = schema(&format!("database Main {{ engine: {engine} }} table dates {{ id: Id primary stamp: Timestamp default now }}"));
            assert_eq!(
                desired.tables[0].columns[1].default.as_deref(),
                Some("CURRENT_TIMESTAMP(3)")
            );
        }
    }

    #[test]
    fn timestamp_storage_retains_milliseconds_and_post_2038_instants() {
        for (engine, expected) in [("mariadb", "DATETIME(3)"), ("postgres", "TIMESTAMPTZ(3)")] {
            let schema = schema(&format!("database main {{ engine: {engine} }} table dates {{ id: Id primary stamp: Timestamp required }}"));
            assert_eq!(schema.tables[0].columns[1].sql_type, expected);
        }
    }

    #[test]
    fn file_ref_uses_uuid_storage_without_becoming_a_relation() {
        for (engine, expected) in [
            ("mariadb", "CHAR(36)"),
            ("postgres", "UUID"),
            ("sqlite", "TEXT"),
        ] {
            let schema = schema(&format!(
                "database main {{ engine: {engine} }} table documents {{ id: Id primary file_ref: FileRef? }}"
            ));
            assert_eq!(schema.tables[0].columns[1].name, "file_ref");
            assert_eq!(schema.tables[0].columns[1].sql_type, expected);
            assert!(schema.tables[0].foreign_keys.is_empty());
        }
    }

    #[test]
    fn decimal_schema_check_rejects_old_or_missing_precision() {
        let desired = schema("database Main { engine: mariadb } table amounts { id: Id primary amount: Decimal required price: Money required }");
        let rows = vec![
            vec!["amounts".into(), "amount".into(), "39".into(), "9".into()],
            vec!["amounts".into(), "price".into(), "19".into(), "4".into()],
        ];
        assert!(check_decimal_metadata(&desired, &rows).is_ok());
        let mut old = rows.clone();
        old[0][2] = "10".into();
        old[0][3] = "0".into();
        assert!(check_decimal_metadata(&desired, &old)
            .unwrap_err()
            .message
            .contains("db plan"));
        assert!(check_decimal_metadata(&desired, &rows[..1]).is_err());
        let old_schema = schema("database Main { engine: postgres } table amounts { id: Id primary amount: Decimal required }");
        let inspected =
            parse_inspection_output("amounts\tamount\tNUMERIC(39,9)\tnumeric\tNO\t\tf\tf\tN\n")
                .unwrap();
        assert_eq!(inspected.tables[0].columns[0].sql_type, "NUMERIC(39,9)");
        assert_eq!(old_schema.tables[0].columns[1].sql_type, "NUMERIC(39,9)");
    }

    #[test]
    fn cyclic_column_aliases_fail_with_a_source_span_without_recursing_forever() {
        let program = parse(
            &lex("type A = B type B = A table entries { id: Id primary amount: A? }").unwrap(),
        )
        .unwrap();
        let errors = build_schema(&program).unwrap_err();
        assert!(errors.iter().any(|error| error.message.contains("cyclic")
            && error.span.line == 1
            && error.span.column > 1));
    }

    #[test]
    fn nullable_decimal_aliases_keep_exact_storage() {
        let schema = schema("type Amount = Decimal table bills { id: Id primary amount: Amount? }");
        assert_eq!(schema.tables[0].columns[1].sql_type, "DECIMAL(39,9)");
        assert!(schema.tables[0].columns[1].nullable);
    }

    #[test]
    fn postgres_generated_identifier_translation_preserves_literals_and_parameters() {
        let (sql, names) = bind_named_parameters_for("SELECT `a:b`, `a``b`, `a\"b`, ':text `x`', $tag$`x` :ignored$tag$ /* `x` */ FROM `items` WHERE `amount`=:amount", true).unwrap();
        assert_eq!(sql, "SELECT \"a:b\", \"a`b\", \"a\"\"b\", ':text `x`', $tag$`x` :ignored$tag$ /* `x` */ FROM \"items\" WHERE \"amount\"=$1");
        assert_eq!(names, ["amount"]);
    }

    #[test]
    fn decimal_storage_preserves_the_full_language_scale() {
        for (engine, expected) in [("mariadb", "DECIMAL(39,9)"), ("postgres", "NUMERIC(39,9)")] {
            let desired = schema(&format!("database Main {{ engine: {engine} }} table amounts {{ id: Id primary amount: Decimal required }}"));
            assert_eq!(desired.tables[0].columns[1].sql_type, expected);
        }
    }

    #[test]
    fn json_columns_emit_backend_native_storage_types() {
        for (engine, expected_type) in [
            ("mariadb", "JSON"),
            ("postgres", "JSONB"),
            ("sqlite", "TEXT"),
        ] {
            let schema = schema(&format!(
                "database main {{ engine: {engine} }} table events {{ id: Id primary payload: Json required }}"
            ));
            assert_eq!(schema.tables[0].columns[1].sql_type, expected_type);
            let create_sql = schema.create_sql();
            assert!(create_sql.contains(expected_type));
            assert!(create_sql.contains("NOT NULL"));
        }
    }

    #[test]
    fn json_sql_parameters_validate_and_keep_json_encoding() {
        let query = Query {
            sql: "INSERT INTO events (payload) VALUES (:payload)".into(),
            params: vec![("payload".into(), QueryValue::Json(r#"{"ok":true}"#.into()))],
        };
        let (mariadb_sql, mariadb_values) = prepare_mariadb_query(&query).unwrap();
        assert_eq!(mariadb_sql, "INSERT INTO events (payload) VALUES (?)");
        assert_eq!(mariadb_values, [Value::Bytes(br#"{"ok":true}"#.to_vec())]);
        let (postgres_sql, postgres_values) = prepare_postgres_query(&query).unwrap();
        assert_eq!(postgres_sql, "INSERT INTO events (payload) VALUES ($1)");
        assert_eq!(postgres_values.len(), 1);
        assert!(postgres_parameter_value(&QueryValue::Json("not-json".into())).is_err());
        assert!(mysql_parameter_value(&QueryValue::Json("not-json".into())).is_err());
    }

    #[test]
    fn exact_numeric_parameters_never_pass_through_float_or_sql_null() {
        let query = Query {
            sql: "SELECT :amount, ':amount', /* :amount */ :id, :amount".into(),
            params: vec![
                (
                    "amount".into(),
                    QueryValue::Decimal("9007199254740993.123456789".into()),
                ),
                ("id".into(), QueryValue::UInt(u64::MAX)),
            ],
        };
        let (sql, values) = prepare_mariadb_query(&query).unwrap();
        assert_eq!(
            sql,
            "SELECT CAST(? AS DECIMAL(39,9)), ':amount', /* :amount */ ?, CAST(? AS DECIMAL(39,9))"
        );
        assert_eq!(
            values[0],
            Value::Bytes(b"9007199254740993.123456789".to_vec())
        );
        assert_eq!(values[1], Value::UInt(u64::MAX));
        let (sql, values) = prepare_postgres_query(&query).unwrap();
        assert_eq!(sql, "SELECT CAST($1::TEXT AS NUMERIC), ':amount', /* :amount */ CAST($2::TEXT AS NUMERIC), CAST($3::TEXT AS NUMERIC)");
        assert_eq!(values.len(), 3);
        for value in [
            QueryValue::Float(f64::NAN),
            QueryValue::Float(f64::INFINITY),
            QueryValue::Decimal("NaN".into()),
            QueryValue::Decimal("1e3".into()),
            QueryValue::Decimal("0.0000000001".into()),
        ] {
            assert!(mysql_parameter_value(&value).is_err());
            assert!(postgres_parameter_value(&value).is_err());
        }
    }

    #[test]
    fn sql_binder_keeps_utf8_after_backslash_in_quoted_text() {
        let mut input = b"SELECT '\\".to_vec();
        input.push(0xd7);
        input.extend_from_slice(b"', :value");
        let sql = String::from_utf8_lossy(&input).into_owned();

        let (bound, names) = bind_named_parameters(&sql).unwrap();

        assert_eq!(bound, sql.replace(":value", "?"));
        assert_eq!(names, ["value"]);
    }

    #[test]
    fn mariadb_sql_binder_handles_reproducible_mutated_queries() {
        let seeds = [
            "SELECT ':literal', value FROM items WHERE id = :id",
            "UPDATE customers SET name = :name WHERE id = :id",
            "SELECT `a:b`, \"c:d\" FROM t -- :ignored\nWHERE x=:x",
            "INSERT INTO events (payload) VALUES ('{\"url\":\"https://x:y\"}')",
            "SELECT \"Grüße\", city FROM customers WHERE city = :city",
            "SELECT value /* :comment */ FROM items WHERE id=:id OR parent=:id",
        ];
        let parameters = (0..32)
            .map(|index| (format!("p{index}"), QueryValue::String("safe-value".into())))
            .collect::<Vec<_>>();
        for sql in corpus(&seeds, 1024, 12) {
            let query = Query {
                sql,
                params: parameters.clone(),
            };
            let first = prepare_mariadb_query(&query);
            let second = prepare_mariadb_query(&query);
            match (first, second) {
                (Ok(first), Ok(second)) => assert_eq!(first, second),
                (Err(first), Err(second)) => assert_eq!(first.message, second.message),
                _ => panic!("SQL binder result changed between identical inputs"),
            }
        }
    }

    #[test]
    fn postgres_binder_preserves_literals_comments_and_casts() {
        let (sql, names) = bind_named_parameters_for(
            "SELECT :value::bigint, ':ignored?', $$:also_ignored$$ -- :comment\n/* :block */",
            true,
        )
        .unwrap();
        assert_eq!(
            sql,
            "SELECT $1::bigint, ':ignored?', $$:also_ignored$$ -- :comment\n/* :block */"
        );
        assert_eq!(names, ["value"]);
        assert_eq!(
            sql_parameter_names(
                "SELECT :value::bigint, ':ignored', `:identifier`, $$:dollar$$ -- :line\n/* :block */"
            )
            .unwrap(),
            ["value"]
        );
        let (sql, names) =
            bind_named_parameters_for("SELECT value FROM items WHERE key=:key", true).unwrap();
        assert_eq!(sql, "SELECT value FROM items WHERE key=$1");
        assert_eq!(names, ["key"]);
    }

    #[test]
    fn postgres_runtime_executes_a_parameterized_transaction_when_configured() {
        let Ok(database_url) = env::var("ZELYRA_POSTGRES_RUNTIME_TEST_URL") else {
            return;
        };
        let queries = [
            Query {
                sql: "CREATE TEMP TABLE zelyra_runtime_probe (value BIGINT)".into(),
                params: Vec::new(),
            },
            Query {
                sql: "INSERT INTO zelyra_runtime_probe (value) VALUES (:value) RETURNING value".into(),
                params: vec![("value".into(), QueryValue::Int(42))],
            },
            Query {
                sql: "WITH selected AS (SELECT value FROM zelyra_runtime_probe WHERE value = :value) SELECT value::bigint, true AS active, 'ok'::text AS label FROM selected".into(),
                params: vec![("value".into(), QueryValue::Int(42))],
            },
            Query {
                sql: "UPDATE zelyra_runtime_probe SET value = 43 WHERE value = :value RETURNING value".into(),
                params: vec![("value".into(), QueryValue::Int(42))],
            },
            Query {
                sql: "SELECT value FROM zelyra_runtime_probe WHERE value = 99".into(),
                params: Vec::new(),
            },
            Query {
                sql: "DELETE FROM zelyra_runtime_probe WHERE value = :value RETURNING value".into(),
                params: vec![("value".into(), QueryValue::Int(43))],
            },
            Query {
                sql: "SELECT count(*)::bigint AS count FROM zelyra_runtime_probe".into(),
                params: Vec::new(),
            },
        ];
        let results = execute_postgres_queries(&database_url, &queries, true).unwrap();
        assert_eq!(results.len(), 7);
        assert_eq!(results[1].rows, [vec!["42".to_owned()]]);
        assert_eq!(results[2].columns, ["value", "active", "label"]);
        assert_eq!(
            results[2].rows,
            [vec!["42".to_owned(), "true".into(), "ok".into()]]
        );
        assert_eq!(results[3].rows, [vec!["43".to_owned()]]);
        assert_eq!(results[4].columns, ["value"]);
        assert!(results[4].rows.is_empty());
        assert_eq!(results[5].rows, [vec!["43".to_owned()]]);
        assert_eq!(results[6].rows, [vec!["0".to_owned()]]);

        let rollback_table = format!("zelyra_runtime_rollback_{}", std::process::id());
        let failed = execute_postgres_queries(
            &database_url,
            &[
                Query {
                    sql: format!("CREATE TEMP TABLE {rollback_table} (value BIGINT)"),
                    params: Vec::new(),
                },
                Query {
                    sql: format!("INSERT INTO {rollback_table} (missing) VALUES (1)"),
                    params: Vec::new(),
                },
            ],
            true,
        );
        assert!(failed.is_err());
        let absent = execute_postgres_query(
            &database_url,
            &format!("SELECT to_regclass('pg_temp.{rollback_table}') IS NULL AS absent"),
            Vec::new(),
        )
        .unwrap();
        assert_eq!(absent.rows, [vec!["true".to_owned()]]);

        let timeout = execute_postgres_query(&database_url, "SELECT pg_sleep(2)", Vec::new());
        assert!(
            timeout.is_err(),
            "the configured statement timeout must interrupt a long query"
        );

        let started = Instant::now();
        let request_deadline = set_query_deadline(Instant::now() + Duration::from_millis(300));
        let deadline_result =
            execute_postgres_query(&database_url, "SELECT pg_sleep(2)", Vec::new());
        drop(request_deadline);
        assert!(deadline_result.is_err());
        assert!(started.elapsed() < Duration::from_millis(900));

        let pool_settings =
            MariaDbTimeouts::parse(Some("5"), Some("1"), Some("1"), Some("1")).unwrap();
        let no_tls = MariaDbTlsSettings::parse("disabled", None).unwrap();
        let pool = match build_postgres_pool(&database_url, pool_settings, &no_tls).unwrap() {
            PostgresPool::Plain(pool) => pool,
            PostgresPool::Tls(_) => panic!("TLS was disabled for this pool exhaustion check"),
        };
        let held = pool.get().unwrap();
        {
            let request_deadline = set_query_deadline(Instant::now() + Duration::from_millis(300));
            let wait = postgres_pool_wait_timeout(pool_settings).unwrap();
            let started = Instant::now();
            assert!(pool.get_timeout(wait).is_err());
            assert!(started.elapsed() < Duration::from_millis(900));
            drop(request_deadline);
        }
        let started = Instant::now();
        let saturated = match pool.get() {
            Ok(_) => panic!("a size-one PostgreSQL pool returned a second connection"),
            Err(error) => error,
        };
        assert!(saturated.to_string().contains("timed out"));
        assert!(started.elapsed() >= Duration::from_millis(900));
        drop(held);
        assert!(pool.get().is_ok(), "the pool must recover after release");
    }
    use zelyra_lexer::lex;
    use zelyra_parser::parse;

    fn schema(source: &str) -> Schema {
        let program = parse(&lex(source).unwrap()).unwrap();
        build_schema(&program).unwrap()
    }

    #[test]
    fn number_series_formats_add_a_managed_system_table() {
        let schema = schema("database main { engine: mariadb } table customers { id: Id primary auto customer_number: String(32) required auto_sequence(\"KD-{0001}\") } table quotes { id: Id primary auto quote_number: String(40) required auto_sequence(\"AG-{year}-{0001}\") }");
        let system = schema
            .tables
            .iter()
            .find(|table| table.name == "_zelyra_number_sequences")
            .unwrap();
        assert_eq!(system.uniques[0].columns, ["series_key", "scope_key"]);
        let ddl = schema.create_sql();
        assert!(ddl.contains("CREATE TABLE IF NOT EXISTS `_zelyra_number_sequences`"));
        assert!(ddl.contains(
            "CONSTRAINT `uq_zelyra_number_series_scope` UNIQUE (`series_key`, `scope_key`)"
        ));
    }

    #[test]
    fn invalid_number_series_formats_are_rejected() {
        for format in ["KD-0001", "KD-{0001}-{0002}", "KD-{counter}", "KD-{0001"] {
            let source = format!(
                "table customers {{ customer_number: String auto_sequence(\"{format}\") }}"
            );
            let program = parse(&lex(&source).unwrap()).unwrap();
            let errors = build_schema(&program).unwrap_err();
            assert!(
                errors[0].message.contains("auto_sequence format"),
                "{format}"
            );
        }
        let source = "table customers { customer_number: String(6) auto_sequence(\"KD-{0001}\") }";
        let program = parse(&lex(source).unwrap()).unwrap();
        let errors = build_schema(&program).unwrap_err();
        assert!(errors[0].message.contains("does not fit"));
        let program = parse(
            &lex("table customers { customer_number: Int auto_sequence(\"KD-{0001}\") }").unwrap(),
        )
        .unwrap();
        let errors = build_schema(&program).unwrap_err();
        assert!(errors[0].message.contains("only on String columns"));
    }

    #[test]
    fn sqlite_number_series_fail_schema_check_with_a_stable_diagnostic() {
        let program = parse(
            &lex(
                "database main { engine: sqlite } table customers { id: Id primary auto customer_number: String required auto_sequence(\"KD-{0001}\") }",
            )
            .unwrap(),
        )
        .unwrap();
        let errors = build_schema(&program)
            .expect_err("SQLite cannot provide the transactional number-series allocator");
        assert_eq!(errors.len(), 1);
        assert!(errors[0].message.contains("auto_sequence is not supported"));
        assert!(errors[0].message.contains("SQLite backend"));
        assert!(errors[0].span.end > errors[0].span.start);
    }

    #[test]
    fn compiles_foreign_key_delete_actions_and_requires_valid_nullability() {
        let schema = schema(
            "database main { engine: mariadb } table customers { id: Id primary auto } table invoices { customer: Customer required on_delete cascade template: Template on_delete set_null } table templates { id: Id primary auto }",
        );
        let invoices = schema
            .tables
            .iter()
            .find(|table| table.name == "invoices")
            .unwrap();
        assert_eq!(invoices.foreign_keys.len(), 2);
        assert_eq!(
            invoices.foreign_keys[0].on_delete,
            ReferentialAction::Cascade
        );
        assert_eq!(
            invoices.foreign_keys[1].on_delete,
            ReferentialAction::SetNull
        );
        let ddl = table_create_sql(invoices, Backend::MariaDb);
        assert!(ddl.contains("REFERENCES `customers` (`id`) ON DELETE CASCADE"));
        assert!(ddl.contains("REFERENCES `templates` (`id`) ON DELETE SET NULL"));

        let program = parse(&lex(
            "database main { engine: mariadb } table customers { id: Id primary auto } table invoices { customer: Customer required on_delete set_null }",
        ).unwrap()).unwrap();
        let errors = build_schema(&program).unwrap_err();
        assert!(errors.iter().any(|error| error
            .message
            .contains("requires a nullable relation column")));
    }

    #[test]
    fn explicit_storage_name_preserves_nonstandard_relation_column_and_delete_action() {
        let schema = schema(
            "database main { engine: mariadb } table users { id: Id primary auto } table vacation_requests { approved_by: User storage_name \"approved_by\" on_delete set_null }",
        );
        let requests = schema
            .tables
            .iter()
            .find(|table| table.name == "vacation_requests")
            .unwrap();
        assert!(requests.columns.iter().any(|column| {
            column.name == "approved_by" && column.nullable && column.sql_type == "BIGINT"
        }));
        assert_eq!(requests.foreign_keys.len(), 1);
        assert_eq!(requests.foreign_keys[0].column, "approved_by");
        assert_eq!(requests.foreign_keys[0].referenced_table, "users");
        assert_eq!(
            requests.foreign_keys[0].on_delete,
            ReferentialAction::SetNull
        );
        let sql = schema.create_sql();
        assert!(sql.contains("`approved_by` BIGINT NULL,"), "{sql}");
        assert!(
            sql.contains(
                "FOREIGN KEY (`approved_by`) REFERENCES `users` (`id`) ON DELETE SET NULL"
            ),
            "{sql}"
        );
        assert!(!sql.contains("approved_by_id"), "{sql}");
    }

    #[test]
    fn rejects_invalid_or_duplicate_explicit_storage_names() {
        for source in [
            "table items { id: Id primary auto external: UInt storage_name \"bad-name\" }",
            "table items { id: Id primary auto external: UInt storage_name \"id\" }",
        ] {
            let program = parse(&lex(source).unwrap()).unwrap();
            let errors = build_schema(&program).unwrap_err();
            assert_eq!(errors.len(), 1, "{source}: {errors:?}");
            assert!(
                errors[0].message.contains("storage name")
                    || errors[0].message.contains("storage column"),
                "{source}: {errors:?}"
            );
        }
    }

    #[test]
    fn foreign_key_delete_action_changes_are_diffed_as_constraint_changes() {
        let desired = schema("table customers { id: Id primary auto } table invoices { customer: Customer required on_delete cascade }");
        let current = schema("table customers { id: Id primary auto } table invoices { customer: Customer required on_delete restrict }");
        let plan = diff(&desired, &current);
        assert_eq!(plan.changes.len(), 2);
        assert!(plan.changes.iter().any(|change| {
            change.description.starts_with("add foreign key")
                && change.sql.contains("ON DELETE CASCADE")
        }));
        assert!(plan
            .changes
            .iter()
            .any(|change| { change.description.starts_with("drop foreign key") }));
    }

    #[test]
    fn mariadb_does_not_rediff_no_action_as_restrict() {
        let desired = schema(
            "database main { engine: mariadb } table customers { id: Id primary auto } table invoices { customer: Customer required }",
        );
        let current = schema(
            "database main { engine: mariadb } table customers { id: Id primary auto } table invoices { customer: Customer required on_delete restrict }",
        );

        assert!(diff(&desired, &current).changes.is_empty());
    }

    #[test]
    fn postgres_still_diffs_no_action_as_restrict() {
        let desired = schema(
            "database main { engine: postgres } table customers { id: Id primary auto } table invoices { customer: Customer required }",
        );
        let current = schema(
            "database main { engine: postgres } table customers { id: Id primary auto } table invoices { customer: Customer required on_delete restrict }",
        );
        let plan = diff(&desired, &current);

        assert_eq!(plan.changes.len(), 2);
        assert!(plan
            .changes
            .iter()
            .any(|change| { change.description.starts_with("drop foreign key") }));
        assert!(plan
            .changes
            .iter()
            .any(|change| { change.description.starts_with("add foreign key") }));
    }

    #[test]
    fn sqlite_schema_apply_rolls_back_all_steps_and_can_be_retried() {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "zelyra-sqlite-atomic-apply-{}-{unique}.db",
            std::process::id()
        ));
        let path = path.to_string_lossy().into_owned();
        let url = format!("sqlite://{path}");

        apply_sqlite(
            &url,
            "CREATE TABLE existing_records (id INTEGER PRIMARY KEY, label TEXT NOT NULL);\
             INSERT INTO existing_records VALUES (1, 'duplicate'), (2, 'duplicate');",
        )
        .unwrap();

        let failing_plan = "CREATE TABLE added_records (id INTEGER PRIMARY KEY);\
                            CREATE UNIQUE INDEX existing_label_unique ON existing_records(label);";
        let error = apply_sqlite(&url, failing_plan).unwrap_err();
        assert!(!error.message.is_empty());
        assert_eq!(
            run_sqlite(
                &path,
                "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = 'added_records';",
            )
            .unwrap()
            .trim(),
            "0"
        );
        assert_eq!(
            run_sqlite(
                &path,
                "SELECT count(*) FROM existing_records WHERE label = 'duplicate';"
            )
            .unwrap()
            .trim(),
            "2"
        );

        run_sqlite(
            &path,
            "UPDATE existing_records SET label = 'unique' WHERE id = 2;",
        )
        .unwrap();
        apply_sqlite(&url, failing_plan).unwrap();
        assert_eq!(
            run_sqlite(
                &path,
                "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = 'added_records';",
            )
            .unwrap()
            .trim(),
            "1"
        );
        assert_eq!(
            run_sqlite(
                &path,
                "SELECT count(*) FROM sqlite_master WHERE type = 'index' AND name = 'existing_label_unique';",
            )
            .unwrap()
            .trim(),
            "1"
        );

        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn table_result_types_accept_module_qualified_record_names() {
        let table_names = HashSet::from(["customers".to_owned()]);

        assert_eq!(
            table_for_type("src/models.zyl::Customer", &table_names),
            Some("customers".to_owned())
        );
    }

    #[test]
    fn table_result_types_accept_pascal_case_snake_table_names() {
        let table_names = HashSet::from([
            "stock_levels".to_owned(),
            "sales_order_items".to_owned(),
            "sales_invoices".to_owned(),
        ]);

        assert_eq!(
            table_for_type("domain/inventory/actions.zyl::StockLevel", &table_names),
            Some("stock_levels".to_owned())
        );
        assert_eq!(
            table_for_type("SalesOrderItem", &table_names),
            Some("sales_order_items".to_owned())
        );
        assert_eq!(
            table_for_type("SalesInvoice", &table_names),
            Some("sales_invoices".to_owned())
        );

        let es_tables = HashSet::from([
            "addresses".to_owned(),
            "order_statuses".to_owned(),
            "tax_batches".to_owned(),
            "api_keys".to_owned(),
            "categories".to_owned(),
        ]);
        assert_eq!(
            table_for_type("Address", &es_tables),
            Some("addresses".to_owned())
        );
        assert_eq!(
            table_for_type("OrderStatus", &es_tables),
            Some("order_statuses".to_owned())
        );
        assert_eq!(
            table_for_type("TaxBatch", &es_tables),
            Some("tax_batches".to_owned())
        );
        assert_eq!(
            table_for_type("ApiKey", &es_tables),
            Some("api_keys".to_owned())
        );
        assert_eq!(
            table_for_type("Category", &es_tables),
            Some("categories".to_owned())
        );
    }

    #[test]
    fn mariadb_timeouts_have_bounded_defaults_and_client_options() {
        let timeouts = MariaDbTimeouts::parse(None, None, None, None).unwrap();
        assert_eq!(
            timeouts,
            MariaDbTimeouts {
                connect_seconds: 10,
                query_seconds: 30,
                pool_max_size: 8,
                pool_wait_seconds: 10,
            }
        );
        assert_eq!(
            timeouts.connect_args(),
            ["--connect-timeout=10", "--skip-reconnect"]
        );
        assert_eq!(
            timeouts.query_args(),
            ["--init-command=SET SESSION max_statement_time=30"]
        );
    }

    #[test]
    fn mariadb_schema_lock_name_coordinates_connection_aliases() {
        let primary =
            mariadb_schema_lock_name("mariadb://zelyra:secret@127.0.0.1:3306/ProjectData").unwrap();
        let alias = mariadb_schema_lock_name(
            "mariadb://another-user:other-secret@db.internal:4406/projectdata",
        )
        .unwrap();
        assert_eq!(primary, alias);
        assert!(primary.len() <= 64);
        assert!(primary.starts_with("zelyra:mig:"));
    }

    #[test]
    fn mariadb_advisory_lock_names_coordinate_aliases_and_isolate_scopes() {
        let primary = mariadb_advisory_lock_name(
            "mariadb://zelyra:secret@127.0.0.1:3306/ProjectData",
            "password-reset:tokens:42",
        )
        .unwrap();
        let alias = mariadb_advisory_lock_name(
            "mariadb://another-user:other-secret@db.internal:4406/projectdata",
            "password-reset:tokens:42",
        )
        .unwrap();
        let other_scope = mariadb_advisory_lock_name(
            "mariadb://zelyra:secret@127.0.0.1:3306/ProjectData",
            "password-reset:tokens:43",
        )
        .unwrap();
        assert_eq!(primary, alias);
        assert_ne!(primary, other_scope);
        assert!(primary.len() <= 64);
        assert!(primary.starts_with("zelyra:app:"));
        assert!(!primary.contains("secret"));
    }

    #[test]
    fn mariadb_advisory_lock_name_rejects_empty_or_control_scope() {
        assert!(mariadb_advisory_lock_name("mariadb://user:pass@localhost/db", "").is_err());
        assert!(
            mariadb_advisory_lock_name("mariadb://user:pass@localhost/db", "bad\nscope").is_err()
        );
    }

    #[test]
    fn mariadb_pool_registry_reuses_and_isolates_named_connection_profiles() {
        let settings = MariaDbTimeouts::parse(None, None, None, None).unwrap();
        let tls = MariaDbTlsSettings::parse("disabled", None).unwrap();
        let mut registry = MariaDbPoolRegistry::default();

        registry
            .get_or_build(
                "mariadb://zelyra:secret@127.0.0.1:3307/invoices",
                settings,
                tls.clone(),
            )
            .unwrap();
        assert_eq!(registry.entries.len(), 1);
        assert_eq!(registry.builds, 1);

        registry
            .get_or_build(
                "mariadb://zelyra:secret@127.0.0.1:3307/invoices",
                settings,
                tls.clone(),
            )
            .unwrap();
        assert_eq!(registry.entries.len(), 1);
        assert_eq!(registry.builds, 1, "the same profile should reuse its pool");

        registry
            .get_or_build(
                "mariadb://inventory:secret@127.0.0.1:3307/inventory",
                settings,
                tls,
            )
            .unwrap();
        assert_eq!(registry.entries.len(), 2);
        assert_eq!(registry.builds, 2);
    }

    #[test]
    fn mariadb_pool_registry_rejects_profile_changes_without_rejecting_other_urls() {
        let settings = MariaDbTimeouts::parse(None, None, None, None).unwrap();
        let tls = MariaDbTlsSettings::parse("disabled", None).unwrap();
        let mut registry = MariaDbPoolRegistry::default();
        registry
            .get_or_build(
                "mariadb://zelyra:secret@127.0.0.1:3307/invoices",
                settings,
                tls.clone(),
            )
            .unwrap();

        let changed_settings = MariaDbTimeouts::parse(None, Some("45"), None, None).unwrap();
        let changed_profile = registry.get_or_build(
            "mariadb://zelyra:secret@127.0.0.1:3307/invoices",
            changed_settings,
            tls.clone(),
        );
        let Err(error) = changed_profile else {
            panic!("changing a live pool profile must be rejected");
        };
        assert!(error.message.contains("pool settings changed"));

        registry
            .get_or_build(
                "mariadb://inventory:secret@127.0.0.1:3307/inventory",
                changed_settings,
                tls,
            )
            .unwrap();
        assert_eq!(registry.entries.len(), 2);
        assert_eq!(registry.builds, 2);
    }

    #[test]
    fn mariadb_pool_registry_bounds_distinct_profiles() {
        let settings = MariaDbTimeouts::parse(None, None, Some("1"), None).unwrap();
        let tls = MariaDbTlsSettings::parse("disabled", None).unwrap();
        let mut registry = MariaDbPoolRegistry::default();

        for index in 0..MARIADB_MAX_CACHED_POOLS {
            registry
                .get_or_build(
                    &format!("mariadb://zelyra:secret@127.0.0.1:{}/app", 3307 + index),
                    settings,
                    tls.clone(),
                )
                .unwrap();
        }
        let over_limit =
            registry.get_or_build("mariadb://zelyra:secret@127.0.0.1:3315/app", settings, tls);
        let Err(error) = over_limit else {
            panic!("the pool registry must reject profiles beyond its bound");
        };
        assert!(error
            .message
            .contains("maximum number of distinct MariaDB pools"));
        assert_eq!(registry.entries.len(), MARIADB_MAX_CACHED_POOLS);
        assert_eq!(registry.builds, MARIADB_MAX_CACHED_POOLS);
    }

    #[test]
    fn mariadb_timeouts_accept_only_bounded_positive_integers() {
        assert_eq!(
            MariaDbTimeouts::parse(Some("15"), Some("45"), Some("12"), Some("20")).unwrap(),
            MariaDbTimeouts {
                connect_seconds: 15,
                query_seconds: 45,
                pool_max_size: 12,
                pool_wait_seconds: 20,
            }
        );
        for value in ["0", "-1", "301", "1.5", "secret"] {
            let error = MariaDbTimeouts::parse(Some(value), None, None, None).unwrap_err();
            assert_eq!(
                error.message,
                "ZELYRA_DB_CONNECT_TIMEOUT_SECS must be a positive integer from 1 to 300"
            );
        }
        for value in ["0", "-1", "3601", "1.5", "secret"] {
            let error = MariaDbTimeouts::parse(None, Some(value), None, None).unwrap_err();
            assert_eq!(
                error.message,
                "ZELYRA_DB_QUERY_TIMEOUT_SECS must be a positive integer from 1 to 3600"
            );
        }
        for value in ["0", "-1", "65", "1.5", "secret"] {
            let error = MariaDbTimeouts::parse(None, None, Some(value), None).unwrap_err();
            assert_eq!(
                error.message,
                "ZELYRA_DB_POOL_MAX_SIZE must be a positive integer from 1 to 64"
            );
        }
        for value in ["0", "-1", "301", "1.5", "secret"] {
            let error = MariaDbTimeouts::parse(None, None, None, Some(value)).unwrap_err();
            assert_eq!(
                error.message,
                "ZELYRA_DB_POOL_WAIT_TIMEOUT_SECS must be a positive integer from 1 to 300"
            );
        }
    }

    #[test]
    fn mariadb_query_timeout_aborts_long_statements_when_configured() {
        let Ok(database_url) = env::var("ZELYRA_DB_TIMEOUT_TEST_URL") else {
            eprintln!("skipping MariaDB timeout integration: test URL is not configured");
            return;
        };
        let timeouts = MariaDbTimeouts::parse(Some("5"), Some("1"), Some("1"), Some("1")).unwrap();
        let tls = MariaDbTlsSettings::parse("disabled", None).unwrap();
        let pool = build_mariadb_pool(&database_url, timeouts, &tls).unwrap();
        let first_connection = execute_mariadb_queries_on_pool(
            &pool,
            timeouts,
            &[Query {
                sql: "SELECT CONNECTION_ID() AS connection_id".into(),
                params: Vec::new(),
            }],
            false,
        )
        .unwrap()[0]
            .rows[0][0]
            .clone();
        let started = std::time::Instant::now();
        let error = execute_mariadb_queries_on_pool(
            &pool,
            timeouts,
            &[Query {
                sql: "SELECT SLEEP(5)".into(),
                params: Vec::new(),
            }],
            false,
        )
        .expect_err("MariaDB should abort a statement over its configured time limit");
        assert!(
            started.elapsed() < std::time::Duration::from_secs(5),
            "statement timeout did not bound execution"
        );
        assert!(!error.message.contains(&database_url));
        let replacement_connection = execute_mariadb_queries_on_pool(
            &pool,
            timeouts,
            &[Query {
                sql: "SELECT CONNECTION_ID() AS connection_id".into(),
                params: Vec::new(),
            }],
            false,
        )
        .unwrap()[0]
            .rows[0][0]
            .clone();
        assert_ne!(first_connection, replacement_connection);
    }

    #[test]
    fn mariadb_request_deadline_aborts_a_statement_before_the_default_timeout() {
        let Ok(database_url) = env::var("ZELYRA_DB_TIMEOUT_TEST_URL") else {
            eprintln!("skipping MariaDB request-deadline integration: test URL is not configured");
            return;
        };
        let settings = MariaDbTimeouts::parse(Some("5"), Some("5"), Some("1"), Some("2")).unwrap();
        let tls = MariaDbTlsSettings::parse("disabled", None).unwrap();
        let pool = build_mariadb_pool(&database_url, settings, &tls).unwrap();
        let _deadline = set_query_deadline(Instant::now() + Duration::from_millis(300));
        let started = Instant::now();
        let error = execute_mariadb_queries_on_pool(
            &pool,
            settings,
            &[Query {
                sql: "SELECT SLEEP(5)".into(),
                params: Vec::new(),
            }],
            false,
        )
        .expect_err("the request deadline should bound the server-side statement");
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "request deadline did not interrupt the MariaDB statement"
        );
        assert!(!error.message.contains(&database_url));
    }

    #[test]
    fn query_deadline_scopes_restore_nested_deadlines() {
        assert!(remaining_query_budget().unwrap().is_none());
        let outer_deadline = Instant::now() + Duration::from_secs(2);
        let outer = set_query_deadline(outer_deadline);
        assert!(remaining_query_budget().unwrap().unwrap() <= Duration::from_secs(2));
        {
            let _inner = set_query_deadline(Instant::now() + Duration::from_secs(4));
            assert!(remaining_query_budget().unwrap().unwrap() <= Duration::from_secs(2));
        }
        assert!(remaining_query_budget().unwrap().unwrap() <= Duration::from_secs(2));
        drop(outer);
        assert!(remaining_query_budget().unwrap().is_none());

        let _expired = set_query_deadline(Instant::now() - Duration::from_millis(1));
        assert!(remaining_query_budget().is_err());
    }

    #[test]
    fn mariadb_connection_pool_reuses_connections_and_enforces_its_limit() {
        let Ok(database_url) = env::var("ZELYRA_DB_TIMEOUT_TEST_URL") else {
            eprintln!("skipping MariaDB pool integration: test URL is not configured");
            return;
        };
        let settings = MariaDbTimeouts::parse(Some("5"), Some("5"), Some("1"), Some("1")).unwrap();
        let tls = MariaDbTlsSettings::parse("disabled", None).unwrap();
        let pool = build_mariadb_pool(&database_url, settings, &tls).unwrap();
        let query_connection_id = || {
            execute_mariadb_queries_on_pool(
                &pool,
                settings,
                &[Query {
                    sql: "SELECT CONNECTION_ID() AS connection_id".into(),
                    params: Vec::new(),
                }],
                false,
            )
            .unwrap()[0]
                .rows[0][0]
                .clone()
        };

        let first_connection = query_connection_id();
        let reused_connection = query_connection_id();
        assert_eq!(first_connection, reused_connection);

        let held = pool.get_timeout(Duration::from_secs(1)).unwrap();
        let started = std::time::Instant::now();
        let second_checkout = pool.get_timeout(Duration::from_millis(100));
        assert!(started.elapsed() < Duration::from_secs(1));
        assert!(second_checkout.is_err());
        drop(held);
    }

    #[test]
    fn live_inspector_selects_statement_timeout_from_server_family_not_url_scheme() {
        assert!(mysql_server_from_version("8.4.1"));
        assert!(mysql_server_from_version("5.7.44-log"));
        assert!(!mysql_server_from_version("10.11.8-MariaDB"));
        assert!(!mysql_server_from_version("11.4.2-MariaDB-ubu2404"));
    }

    #[test]
    fn mariadb_pool_uses_verified_tls_when_enabled_for_the_test_database() {
        let Ok(database_url) = env::var("ZELYRA_DB_TIMEOUT_TEST_URL") else {
            eprintln!("skipping MariaDB TLS integration: test URL is not configured");
            return;
        };
        let connection = parse_mariadb_url(&database_url).unwrap();
        let tls = MariaDbTlsSettings::from_env().unwrap();
        if !tls.tls_required_for_host(&connection.host) {
            eprintln!(
                "skipping MariaDB TLS integration: TLS mode does not require TLS for this host"
            );
            return;
        }
        let timeouts = MariaDbTimeouts::parse(Some("5"), Some("5"), Some("1"), Some("1")).unwrap();
        let pool = build_mariadb_pool(&database_url, timeouts, &tls).unwrap();
        let result = execute_mariadb_queries_on_pool(
            &pool,
            timeouts,
            &[Query {
                sql: "SHOW SESSION STATUS LIKE 'Ssl_version'".into(),
                params: Vec::new(),
            }],
            false,
        )
        .unwrap();
        let tls_version = result
            .first()
            .and_then(|result| result.rows.first())
            .and_then(|row| row.get(1))
            .expect("MariaDB TLS session should report its negotiated TLS version");
        assert!(
            tls_version.starts_with("TLSv"),
            "unexpected TLS status: {tls_version}"
        );
    }

    #[test]
    fn mariadb_tls_requires_explicit_mode_and_keeps_certificate_checks_enabled() {
        let disabled = MariaDbTlsSettings::parse("disabled", None).unwrap();
        assert!(disabled.ssl_opts_for_host("db.example.test").is_none());
        assert!(disabled
            .client_args_for_host("db.example.test")
            .unwrap()
            .is_empty());

        let required = MariaDbTlsSettings::parse("required", None).unwrap();
        let ssl_opts = required
            .ssl_opts_for_host("localhost")
            .expect("required mode must enable the TLS backend");
        assert!(!ssl_opts.accept_invalid_certs());
        assert!(!ssl_opts.skip_domain_validation());
        assert_eq!(
            required.client_args_for_host("localhost").unwrap(),
            vec!["--ssl", "--ssl-verify-server-cert"]
        );

        let auto = MariaDbTlsSettings::parse("auto", None).unwrap();
        assert!(auto.ssl_opts_for_host("localhost").is_none());
        assert!(auto.ssl_opts_for_host("127.0.0.1").is_none());
        assert!(auto.ssl_opts_for_host("::1").is_none());
        assert!(auto.ssl_opts_for_host("db.example.test").is_some());
        assert_eq!(
            auto.client_args_for_host("localhost").unwrap(),
            Vec::<String>::new()
        );
        assert_eq!(
            auto.client_args_for_host("db.example.test").unwrap(),
            vec!["--ssl", "--ssl-verify-server-cert"]
        );

        for mode in ["optional", "verify", "true", ""] {
            let error = MariaDbTlsSettings::parse(mode, None).unwrap_err();
            assert_eq!(
                error.message,
                "ZELYRA_DB_TLS_MODE must be `auto`, `disabled`, or `required`"
            );
        }
    }

    #[test]
    fn mariadb_tls_ca_file_must_be_absolute_readable_and_enables_auto_tls() {
        let relative =
            MariaDbTlsSettings::parse("required", Some(PathBuf::from("ca.pem"))).unwrap_err();
        assert_eq!(
            relative.message,
            "ZELYRA_DB_TLS_CA_CERT_FILE must be an absolute path to a readable certificate file"
        );

        let disabled =
            MariaDbTlsSettings::parse("disabled", Some(PathBuf::from("/tmp/zelyra-ca.pem")))
                .unwrap_err();
        assert_eq!(
            disabled.message,
            "ZELYRA_DB_TLS_CA_CERT_FILE cannot be used when ZELYRA_DB_TLS_MODE=disabled"
        );

        let custom_ca =
            std::env::temp_dir().join(format!("zelyra-test-ca-{}.pem", std::process::id()));
        std::fs::write(&custom_ca, "test-only CA placeholder").unwrap();
        let auto_with_ca = MariaDbTlsSettings::parse("auto", Some(custom_ca.clone())).unwrap();
        assert!(auto_with_ca.tls_required_for_host("localhost"));
        assert!(auto_with_ca.ssl_opts_for_host("localhost").is_some());
        std::fs::remove_file(custom_ca).unwrap();

        let missing = MariaDbTlsSettings::parse(
            "required",
            Some(
                std::env::temp_dir().join(format!("zelyra-missing-ca-{}.pem", std::process::id())),
            ),
        )
        .unwrap_err();
        assert_eq!(
            missing.message,
            "ZELYRA_DB_TLS_CA_CERT_FILE must be an absolute path to a readable certificate file"
        );
    }

    #[test]
    fn mariadb_pool_connection_failures_use_safe_actionable_diagnostics() {
        assert!(mariadb_pool_acquisition_message("invalid peer certificate")
            .contains("verified MariaDB/MySQL TLS"));
        assert!(mariadb_pool_acquisition_message("Access denied for user")
            .contains("rejected authentication"));
        assert!(mariadb_pool_acquisition_message("timed out").contains("pool saturation"));
        assert!(!mariadb_pool_acquisition_message("password=secret").contains("secret"));
    }

    #[test]
    fn mysql_deadline_timeout_uses_its_own_server_variable() {
        assert_eq!(
            mysql_timeout_statement(true, 0.300).unwrap(),
            "SET SESSION max_execution_time=300, innodb_lock_wait_timeout=1"
        );
        assert_eq!(
            mysql_timeout_statement(false, 0.300).unwrap(),
            "SET SESSION max_statement_time=0.300000"
        );
        assert!(mysql_timeout_statement(true, 0.0001).is_err());
    }

    #[test]
    fn mysql_and_mariadb_session_timeouts_use_their_server_variables() {
        assert_eq!(
            mysql_session_timeout_statement("mysql://user:pass@localhost/app", 12),
            "SET SESSION max_execution_time=12000, innodb_lock_wait_timeout=12"
        );
        assert_eq!(
            mysql_session_timeout_statement("mariadb://user:pass@localhost/app", 12),
            "SET SESSION max_statement_time=12"
        );
    }

    #[test]
    fn builds_postgres_schema_with_relation_and_indexes() {
        let schema = schema(
            r#"
            database main { engine: postgres database: "production" }
            table departments {
                id: Id primary auto
                name: String(100) required unique
            }
            table machines {
                id: Id primary auto
                number: String(30) required unique
                department: Department required
                active: Bool default true
                index { department }
                unique { number department }
            }
        "#,
        );
        let machines = &schema.tables[1];
        assert_eq!(machines.foreign_keys[0].column, "department_id");
        assert!(schema.create_sql().contains("REFERENCES \"departments\""));
        assert!(schema.create_sql().contains("VARCHAR(30)"));
        assert!(schema.create_sql().contains("DEFAULT TRUE"));
    }

    #[test]
    fn maps_explicit_decimal_precision_for_each_backend() {
        for (engine, expected) in [
            ("mariadb", "DECIMAL(12,2)"),
            ("postgres", "NUMERIC(12,2)"),
            ("sqlite", "NUMERIC(12,2)"),
        ] {
            let source = format!(
                "database main {{ engine: {engine} database: \"precision_test\" }} table invoices {{ id: Id primary auto amount: Decimal(12, 2) required }}"
            );
            let schema = schema(&source);
            assert_eq!(schema.tables[0].columns[1].sql_type, expected);
            assert!(schema.create_sql().contains(expected));
        }
    }

    #[test]
    fn maps_text_storage_capacity_per_backend_and_rejects_indexed_long_text() {
        for (engine, expected) in [
            ("mariadb", ["TEXT", "MEDIUMTEXT", "LONGTEXT"]),
            ("postgres", ["TEXT", "TEXT", "TEXT"]),
            ("sqlite", ["TEXT", "TEXT", "TEXT"]),
        ] {
            let source = format!(
                "database main {{ engine: {engine} database: \"text_capacity\" }} table notes {{ plain: String text_storage text summary: String text_storage medium body: String? text_storage long }}"
            );
            let schema = schema(&source);
            for (column, sql_type) in schema.tables[0].columns.iter().zip(expected) {
                assert_eq!(column.sql_type, sql_type);
            }
        }

        let program = parse(&lex(
            "database main { engine: mariadb database: \"text_capacity\" } table notes { id: Id primary auto body: String text_storage long unique }",
        ).unwrap()).unwrap();
        let errors = build_schema(&program).unwrap_err();
        assert!(errors
            .iter()
            .any(|error| error.message.contains("MEDIUMTEXT/LONGTEXT")));

        let program = parse(&lex(
            "database main { engine: mariadb database: \"text_capacity\" } table notes { body: String text_storage long index { body } }",
        ).unwrap()).unwrap();
        let errors = build_schema(&program).unwrap_err();
        assert!(errors.iter().any(|error| error
            .message
            .contains("cannot be indexed without a prefix length")));

        let program =
            parse(&lex("table notes { body: String(100) text_storage long }").unwrap()).unwrap();
        let errors = build_schema(&program).unwrap_err();
        assert!(errors
            .iter()
            .any(|error| error.message.contains("unbounded String")));
    }

    #[test]
    fn maps_explicit_unsigned_storage_widths_without_changing_uint_values() {
        let mariadb = schema(
            "database main { engine: mariadb database: \"unsigned_storage\" } table customers { id: Id primary auto unsigned_storage bigint } table values { id: Id primary auto unsigned_storage bigint tiny: UInt unsigned_storage tinyint small: UInt unsigned_storage smallint medium: UInt unsigned_storage mediumint normal: UInt unsigned_storage int large: UInt unsigned_storage bigint customer: Customer? unsigned_storage bigint }",
        );
        let ddl = mariadb.create_sql();
        for expected in [
            "BIGINT UNSIGNED",
            "TINYINT UNSIGNED",
            "SMALLINT UNSIGNED",
            "MEDIUMINT UNSIGNED",
            "INT UNSIGNED",
        ] {
            assert!(ddl.contains(expected), "missing {expected} in {ddl}");
        }
        assert!(ddl.contains("`customer_id` BIGINT UNSIGNED"), "{ddl}");
        assert!(
            ddl.contains("`id` BIGINT UNSIGNED PRIMARY KEY NOT NULL AUTO_INCREMENT"),
            "{ddl}"
        );

        for engine in ["postgres", "sqlite"] {
            let source = format!(
                "database main {{ engine: {engine} database: \"unsigned_storage\" }} table customers {{ id: Id primary auto unsigned_storage bigint }} table values {{ id: Id primary auto unsigned_storage bigint value: UInt unsigned_storage bigint customer: Customer? unsigned_storage bigint }}"
            );
            let schema = schema(&source);
            assert_eq!(
                schema.tables[0].columns[0].sql_type,
                if engine == "postgres" {
                    "BIGSERIAL"
                } else {
                    "INTEGER"
                }
            );
            assert!(schema.tables[0].columns[0].auto);
            assert_eq!(
                schema.tables[1].columns[0].sql_type,
                schema.tables[0].columns[0].sql_type
            );
            assert!(schema.tables[1].columns[0].auto);
            assert_eq!(schema.tables[1].columns[1].sql_type, "NUMERIC(20,0)");
            assert_eq!(
                schema.tables[1].columns[2].sql_type,
                if engine == "postgres" {
                    "BIGINT"
                } else {
                    "INTEGER"
                }
            );
        }

        let invalid = parse(&lex(
            "database main { engine: mariadb } table values { text: String unsigned_storage int }",
        ).unwrap()).unwrap();
        let errors = build_schema(&invalid).unwrap_err();
        assert!(errors.iter().any(|error| error
            .message
            .contains("`unsigned_storage` requires a UInt, Id, or table-relation column")));

        let invalid_relation = parse(&lex(
            "database main { engine: mariadb } table customers { id: Id primary auto } table invoices { customer: Customer? unsigned_storage int }",
        ).unwrap()).unwrap();
        let errors = build_schema(&invalid_relation).unwrap_err();
        assert!(errors.iter().any(|error| error
            .message
            .contains("table relations currently require `unsigned_storage bigint`")));
    }

    #[test]
    fn detects_destructive_schema_changes() {
        let desired = schema("table users { id: Id primary auto name: String(200) required }");
        let current =
            schema("table users { id: Id primary auto name: String(100) required old: Bool }");
        let plan = diff(&desired, &current);
        assert!(plan
            .changes
            .iter()
            .any(|change| change.description.contains("change type")));
        assert!(plan
            .changes
            .iter()
            .any(|change| change.description.contains("drop column")));
        assert!(plan.is_destructive());
    }

    #[test]
    fn plans_new_indexes_without_dropping_unmanaged_indexes() {
        let desired = schema("table users { id: Id primary auto name: String index { name } }");
        let current = schema("table users { id: Id primary auto name: String }");
        let plan = diff(&desired, &current);
        assert_eq!(plan.changes.len(), 1);
        assert_eq!(plan.changes[0].risk, Risk::Safe);
        assert!(plan.changes[0].sql.contains("CREATE INDEX"));
    }

    #[test]
    fn requires_review_for_required_column_without_default() {
        let desired = schema(
            "table users { id: Id primary auto name: String required active: Bool required }",
        );
        let current = schema("table users { id: Id primary auto name: String required }");
        let plan = diff(&desired, &current);
        assert_eq!(plan.changes.len(), 1);
        assert_eq!(plan.changes[0].risk, Risk::RequiresApproval);
        assert!(plan.requires_approval());
        assert!(!plan.has_unsupported());
    }

    #[test]
    fn detects_default_primary_key_and_mariadb_auto_increment_drift() {
        let desired = schema(
            "database main { engine: mariadb } table users { id: Id primary auto active: Bool default true name: String default \"new\" }",
        );
        let current = schema(
            "database main { engine: mariadb } table users { id: Id primary active: Bool name: String }",
        );
        let plan = diff(&desired, &current);
        assert!(plan.has_unsupported());
        assert!(plan
            .changes
            .iter()
            .any(|change| change.description == "change auto-increment status of users.id"));
        assert!(plan.changes.iter().any(|change| {
            change.description == "change default of users.active"
                && change.risk == Risk::RequiresApproval
                && change.sql.contains("SET DEFAULT TRUE")
        }));
        assert!(plan.changes.iter().any(|change| {
            change.description == "change default of users.name"
                && change.risk == Risk::RequiresApproval
                && change.sql.contains("SET DEFAULT 'new'")
        }));

        let current = schema(
            "database main { engine: mariadb } table users { id: Id primary auto active: Bool default true name: String default \"new\" }",
        );
        let desired = schema(
            "database main { engine: mariadb } table users { id: Id active: Bool default true name: String default \"new\" }",
        );
        let plan = diff(&desired, &current);
        assert!(plan.has_unsupported());
        assert!(plan
            .changes
            .iter()
            .any(|change| change.description == "change primary-key status of users.id"));
    }

    #[test]
    fn plans_reviewable_default_set_change_and_drop_for_mariadb_and_postgres() {
        for (engine, quote) in [("mariadb", '`'), ("postgres", '"')] {
            let source = |active_default: &str, name_default: &str| {
                format!(
                    "database main {{ engine: {engine} }} table users {{ id: Id primary auto active: Bool required{active_default} name: String(80) required{name_default} }}"
                )
            };
            let identifier = |name: &str| format!("{quote}{name}{quote}");
            let no_defaults = source("", "");
            let initial_defaults = source(" default true", " default \"first\"");
            let changed_defaults = source(" default false", " default \"O'Reilly\"");

            let add = diff(&schema(&initial_defaults), &schema(&no_defaults));
            assert_eq!(add.changes.len(), 2);
            assert!(add
                .changes
                .iter()
                .all(|change| change.risk == Risk::RequiresApproval));
            assert!(add.changes[0].sql.contains(&format!(
                "ALTER TABLE {} ALTER COLUMN {} SET DEFAULT TRUE;",
                identifier("users"),
                identifier("active")
            )));
            assert!(add.changes[1].sql.contains(&format!(
                "ALTER TABLE {} ALTER COLUMN {} SET DEFAULT 'first';",
                identifier("users"),
                identifier("name")
            )));

            let change = diff(&schema(&changed_defaults), &schema(&initial_defaults));
            assert_eq!(change.changes.len(), 2);
            assert!(change
                .changes
                .iter()
                .all(|change| change.risk == Risk::RequiresApproval));
            assert!(change.changes[0].sql.contains("SET DEFAULT FALSE"));
            assert!(change.changes[1].sql.contains("SET DEFAULT 'O''Reilly'"));

            let drop = diff(&schema(&no_defaults), &schema(&initial_defaults));
            assert_eq!(drop.changes.len(), 2);
            assert!(drop
                .changes
                .iter()
                .all(|change| change.risk == Risk::RequiresApproval));
            assert!(drop
                .changes
                .iter()
                .all(|change| change.sql.contains("DROP DEFAULT;")));
        }
    }

    #[test]
    fn detects_sqlite_default_primary_key_and_autoincrement_drift() {
        let desired = schema(
            "database main { engine: sqlite } table users { id: Id active: Bool default true }",
        );
        let mut current = schema(
            "database main { engine: sqlite } table users { id: Id primary auto active: Bool }",
        );
        current.tables[0].columns[1].default = None;
        let plan = diff(&desired, &current);
        assert!(plan.has_unsupported());
        assert!(plan
            .changes
            .iter()
            .any(|change| change.description == "change primary-key status of users.id"));
        assert!(plan
            .changes
            .iter()
            .any(|change| change.description == "change default of users.active"));
        current.tables[0].columns[0].auto = false;
        let plan = diff(
            &schema("database main { engine: sqlite } table users { id: Id primary auto }"),
            &current,
        );
        assert!(plan.has_unsupported());
        assert!(plan
            .changes
            .iter()
            .any(|change| { change.description == "change auto-increment status of users.id" }));
    }

    #[test]
    fn treats_equivalent_boolean_and_timestamp_defaults_as_equal() {
        assert!(defaults_equivalent(Some("1"), Some("TRUE")));
        assert!(defaults_equivalent(Some("0"), Some("FALSE")));
        assert!(defaults_equivalent(
            Some("current_timestamp()"),
            Some("CURRENT_TIMESTAMP")
        ));
        assert!(!defaults_equivalent(Some("'true'"), Some("TRUE")));
        assert!(!defaults_equivalent(None, Some("0")));
    }

    #[test]
    fn compares_postgres_defaults_after_removing_only_known_literal_casts() {
        assert!(postgres_defaults_equivalent(
            Some("'pending'::character varying"),
            Some("'pending'")
        ));
        assert!(postgres_defaults_equivalent(
            Some("'O''Reilly'::text"),
            Some("'O''Reilly'")
        ));
        assert!(postgres_defaults_equivalent(Some("true"), Some("TRUE")));
        assert!(!postgres_defaults_equivalent(
            Some("'first'::text"),
            Some("'second'")
        ));
        assert!(!postgres_defaults_equivalent(
            Some("'first'::custom_domain"),
            Some("'first'")
        ));
        assert!(!postgres_defaults_equivalent(
            Some("lower('first'::text)"),
            Some("'first'")
        ));
    }

    #[test]
    fn compares_postgres_serial_aliases_by_their_storage_types() {
        assert!(sql_types_equivalent(
            "BIGINT",
            "BIGSERIAL",
            Backend::Postgres
        ));
        assert!(sql_types_equivalent("INTEGER", "SERIAL", Backend::Postgres));
        assert!(sql_types_equivalent(
            "SMALLINT",
            "SMALLSERIAL",
            Backend::Postgres
        ));
        assert!(!sql_types_equivalent(
            "BIGINT",
            "INTEGER",
            Backend::Postgres
        ));
        assert!(!sql_types_equivalent(
            "BIGINT",
            "BIGSERIAL",
            Backend::MariaDb
        ));
    }

    #[test]
    fn compares_unqualified_mariadb_decimal_to_its_server_default_storage_type() {
        assert!(sql_types_equivalent(
            "DECIMAL(10,0)",
            "DECIMAL",
            Backend::MariaDb
        ));
        assert!(sql_types_equivalent(
            "NUMERIC(10)",
            "DECIMAL",
            Backend::MariaDb
        ));
        assert!(sql_types_equivalent(
            "DECIMAL(12,0)",
            "NUMERIC(12)",
            Backend::MariaDb
        ));
        assert!(!sql_types_equivalent(
            "DECIMAL(10,2)",
            "DECIMAL",
            Backend::MariaDb
        ));
        assert!(!sql_types_equivalent(
            "DECIMAL(12,0)",
            "DECIMAL(10,0)",
            Backend::MariaDb
        ));
    }

    #[test]
    fn keeps_timestamp_looking_string_defaults_as_literals() {
        assert_eq!(
            mariadb_default_value(
                "V2743555252454e545f54494d455354414d5027",
                "VARCHAR(40)",
                false,
            )
            .unwrap()
            .as_deref(),
            Some("'CURRENT_TIMESTAMP'")
        );
        assert_eq!(
            mariadb_default_value(
                "V63757272656e745f74696d657374616d702829",
                "TIMESTAMP",
                false,
            )
            .unwrap()
            .as_deref(),
            Some("CURRENT_TIMESTAMP")
        );
        assert_eq!(
            mariadb_default_value("V4E554C4C", "TIMESTAMP", true).unwrap(),
            None
        );
        assert!(mariadb_default_value("V0", "TEXT", false).is_err());
    }

    #[test]
    fn reviews_nullability_changes_and_only_preflights_tightening() {
        for (engine, quote) in [("mariadb", '`'), ("postgres", '"')] {
            let source = |required: bool| {
                format!(
                    "database main {{ engine: {engine} }} table users {{ id: Id primary auto email: Email{} }}",
                    if required { " required" } else { "" }
                )
            };
            let tighten = diff(&schema(&source(true)), &schema(&source(false)));
            assert_eq!(tighten.changes.len(), 1);
            assert_eq!(tighten.changes[0].risk, Risk::RequiresApproval);
            assert!(!tighten.has_unsupported());
            assert_eq!(
                tighten.nullability_preflights,
                [NullabilityPreflight {
                    table: "users".into(),
                    column: "email".into(),
                }]
            );
            if engine == "postgres" {
                assert_eq!(
                    tighten.changes[0].sql,
                    format!(
                        "ALTER TABLE {quote}users{quote} ALTER COLUMN {quote}email{quote} SET NOT NULL;"
                    )
                );
            } else {
                assert_eq!(
                    tighten.changes[0].sql,
                    format!(
                        "ALTER TABLE {quote}users{quote} MODIFY COLUMN {quote}email{quote} VARCHAR(255) NOT NULL;"
                    )
                );
            }

            let relax = diff(&schema(&source(false)), &schema(&source(true)));
            assert_eq!(relax.changes.len(), 1);
            assert_eq!(relax.changes[0].risk, Risk::RequiresApproval);
            assert!(relax.nullability_preflights.is_empty());
            assert!(
                relax.changes[0].sql.contains("DROP NOT NULL")
                    || relax.changes[0].sql.contains("VARCHAR(255) NULL")
            );
        }

        let sqlite = diff(
            &schema("database main { engine: sqlite } table users { id: Id primary auto email: Email required }"),
            &schema("database main { engine: sqlite } table users { id: Id primary auto email: Email? }"),
        );
        assert_eq!(sqlite.changes[0].risk, Risk::Unsupported);
        assert!(sqlite.has_unsupported());
        assert!(sqlite.nullability_preflights.is_empty());
    }

    #[test]
    fn nullability_preflight_queries_quote_backend_identifiers() {
        assert_eq!(
            nullability_count_sql("user`data", "e`mail", Backend::MariaDb),
            "SELECT COUNT(*) FROM `user``data` WHERE `e``mail` IS NULL"
        );
        assert_eq!(
            nullability_count_sql("user\"data", "e\"mail", Backend::Postgres),
            "SELECT COUNT(*) FROM \"user\"\"data\" WHERE \"e\"\"mail\" IS NULL"
        );
    }

    #[test]
    fn unique_and_foreign_key_preflight_queries_quote_backend_identifiers() {
        assert_eq!(
            duplicate_value_groups_sql(
                "user`data",
                &["first`name".into(), "last`name".into()],
                Backend::MariaDb,
            ),
            "SELECT COUNT(*) FROM (SELECT `first``name`, `last``name` FROM `user``data` WHERE `first``name` IS NOT NULL AND `last``name` IS NOT NULL GROUP BY `first``name`, `last``name` HAVING COUNT(*) > 1) AS zelyra_duplicate_groups"
        );
        assert_eq!(
            foreign_key_orphans_sql(
                &ForeignKeyPreflight {
                    table: "child\"data".into(),
                    column: "parent\"id".into(),
                    columns: Vec::new(),
                    referenced_table: "parent\"data".into(),
                    referenced_column: "id\"value".into(),
                    referenced_columns: Vec::new(),
                    referenced_table_exists: true,
                },
                Backend::Postgres,
            ),
            "SELECT COUNT(*) FROM \"child\"\"data\" AS zelyra_child LEFT JOIN \"parent\"\"data\" AS zelyra_parent ON zelyra_child.\"parent\"\"id\" = zelyra_parent.\"id\"\"value\" WHERE zelyra_child.\"parent\"\"id\" IS NOT NULL AND zelyra_parent.\"id\"\"value\" IS NULL"
        );
        assert_eq!(
            foreign_key_orphans_sql(
                &ForeignKeyPreflight {
                    table: "machines".into(),
                    column: "department_id".into(),
                    columns: Vec::new(),
                    referenced_table: "departments".into(),
                    referenced_column: "id".into(),
                    referenced_columns: Vec::new(),
                    referenced_table_exists: false,
                },
                Backend::MariaDb,
            ),
            "SELECT COUNT(*) FROM `machines` AS zelyra_child WHERE zelyra_child.`department_id` IS NOT NULL"
        );
    }

    #[test]
    fn new_unique_indexes_and_foreign_keys_receive_data_preflights() {
        let desired = schema(
            "database main { engine: mariadb } table users { id: Id primary auto email: Email required unique } table departments { id: Id primary auto } table machines { id: Id primary auto department: Department required }",
        );
        let current = schema(
            "database main { engine: mariadb } table users { id: Id primary auto email: Email required } table departments { id: Id primary auto } table machines { id: Id primary auto department_id: Id required }",
        );
        let plan = diff(&desired, &current);
        assert_eq!(
            plan.unique_index_preflights,
            [UniqueIndexPreflight {
                table: "users".into(),
                columns: vec!["email".into()],
            }]
        );
        assert_eq!(
            plan.foreign_key_preflights,
            [ForeignKeyPreflight {
                table: "machines".into(),
                column: "department_id".into(),
                columns: Vec::new(),
                referenced_table: "departments".into(),
                referenced_column: "id".into(),
                referenced_columns: Vec::new(),
                referenced_table_exists: true,
            }]
        );

        let missing_parent = schema(
            "database main { engine: mariadb } table departments { id: Id primary auto } table machines { id: Id primary auto department: Department required }",
        );
        let existing_child = schema(
            "database main { engine: mariadb } table machines { id: Id primary auto department_id: Id required }",
        );
        let plan = diff(&missing_parent, &existing_child);
        assert_eq!(plan.foreign_key_preflights.len(), 1);
        assert!(!plan.foreign_key_preflights[0].referenced_table_exists);
    }

    #[test]
    fn required_column_additions_to_existing_tables_require_an_empty_table_preflight() {
        for engine in ["mariadb", "postgres", "sqlite"] {
            let desired = schema(&format!(
                "database main {{ engine: {engine} }} table users {{ id: Id primary auto name: String(80) required }}"
            ));
            let current = schema(&format!(
                "database main {{ engine: {engine} }} table users {{ id: Id primary auto }}"
            ));
            let plan = diff(&desired, &current);
            assert_eq!(plan.changes.len(), 1, "{engine}");
            assert_eq!(plan.changes[0].risk, Risk::RequiresApproval, "{engine}");
            assert_eq!(
                plan.required_column_preflights,
                [RequiredColumnPreflight {
                    table: "users".into(),
                    column: "name".into(),
                }],
                "{engine}"
            );
        }
    }

    #[test]
    fn defaults_and_new_tables_do_not_require_required_column_preflights() {
        let desired = schema(
            "database main { engine: mariadb } table users { id: Id primary auto name: String(80) required default \"new\" }",
        );
        let current =
            schema("database main { engine: mariadb } table users { id: Id primary auto }");
        assert!(diff(&desired, &current)
            .required_column_preflights
            .is_empty());

        let new_table = schema(
            "database main { engine: mariadb } table users { id: Id primary auto name: String(80) required }",
        );
        let empty_schema = schema("database main { engine: mariadb }");
        assert!(diff(&new_table, &empty_schema)
            .required_column_preflights
            .is_empty());
    }

    #[test]
    fn table_presence_queries_quote_backend_identifiers() {
        assert_eq!(
            table_has_rows_sql("user`data", Backend::MariaDb),
            "SELECT CASE WHEN EXISTS (SELECT 1 FROM `user``data` LIMIT 1) THEN 1 ELSE 0 END"
        );
        assert_eq!(
            table_has_rows_sql("user\"data", Backend::Postgres),
            "SELECT CASE WHEN EXISTS (SELECT 1 FROM \"user\"\"data\" LIMIT 1) THEN 1 ELSE 0 END"
        );
        assert_eq!(
            table_has_rows_sql("user\"data", Backend::Sqlite),
            "SELECT CASE WHEN EXISTS (SELECT 1 FROM \"user\"\"data\" LIMIT 1) THEN 1 ELSE 0 END"
        );
    }

    #[test]
    fn type_widening_does_not_hide_reviewable_nullability_drift() {
        let desired = schema(
            "database main { engine: mariadb } table users { id: Id primary auto name: String(200) required }",
        );
        let mut current = schema(
            "database main { engine: mariadb } table users { id: Id primary auto name: String(100) required }",
        );
        current.tables[0].columns[1].nullable = true;
        let plan = diff(&desired, &current);
        assert!(!plan.has_unsupported());
        assert!(plan.changes.iter().any(|change| {
            change.description == "change type and nullability of users.name"
                && change.risk == Risk::RequiresApproval
        }));
        assert_eq!(plan.nullability_preflights.len(), 1);
    }

    #[test]
    fn detects_unique_index_addition_and_removal_by_semantics() {
        let desired = schema("table users { id: Id primary auto email: Email unique }");
        let current = schema("table users { id: Id primary auto email: Email }");
        let addition = diff(&desired, &current);
        assert_eq!(addition.changes.len(), 1);
        assert_eq!(addition.changes[0].risk, Risk::RequiresApproval);
        assert!(addition.changes[0].sql.contains("CREATE UNIQUE INDEX"));

        let removal = diff(&current, &desired);
        assert_eq!(removal.changes.len(), 1);
        assert_eq!(removal.changes[0].risk, Risk::RequiresApproval);
        assert!(removal.changes[0].sql.contains("DROP INDEX"));
    }

    #[test]
    fn replacement_index_is_installed_before_old_fk_supporting_index_is_dropped() {
        let current = schema(
            "database main { engine: mariadb }\ntable users { id: Id primary auto }\ntable tenants { id: Id primary auto }\ntable user_permissions {\n id: Id primary auto\n user: User required\n permission: String(100) required\n unique { user permission }\n}",
        );
        let desired = schema(
            "database main { engine: mariadb }\ntable users { id: Id primary auto }\ntable tenants { id: Id primary auto }\ntable user_permissions {\n id: Id primary auto\n user: User required\n tenant: Tenant?\n permission: String(100) required\n unique { user tenant permission }\n}",
        );
        let plan = diff(&desired, &current);
        let add_index = plan
            .changes
            .iter()
            .position(|change| change.description.starts_with("add unique index"))
            .expect("replacement unique index is planned");
        let add_foreign_key = plan
            .changes
            .iter()
            .position(|change| change.description.starts_with("add foreign key"))
            .expect("tenant foreign key is planned");
        let drop_index = plan
            .changes
            .iter()
            .position(|change| change.description.starts_with("drop unique index"))
            .expect("obsolete unique index is planned for removal");
        assert!(add_index < drop_index);
        assert!(add_foreign_key < drop_index);
    }

    #[test]
    fn detects_removed_indexes_and_keeps_output_deterministic() {
        let desired = schema("table users { id: Id primary auto name: String }");
        let current = schema("table users { id: Id primary auto name: String index { name } }");
        let plan = diff(&desired, &current);
        assert_eq!(plan.changes.len(), 1);
        assert_eq!(plan.changes[0].risk, Risk::RequiresApproval);
        assert!(plan.changes[0].sql.contains("DROP INDEX"));
        assert_eq!(plan, diff(&desired, &current));
    }

    #[test]
    fn preserves_indexes_not_owned_by_zelyra() {
        let desired = schema("table users { id: Id primary auto name: String }");
        let mut current = schema("table users { id: Id primary auto name: String index { name } }");
        current.tables[0].indexes[0].name = "externally_managed_name_idx".into();
        assert!(diff(&desired, &current).changes.is_empty());
    }

    #[test]
    fn refuses_sqlite_unique_constraint_removal_without_table_rebuild() {
        let desired = schema(
            "database main { engine: sqlite } table users { id: Id primary auto email: Email }",
        );
        let mut current = desired.clone();
        current.tables[0].uniques.push(Index {
            name: "sqlite_autoindex_users_1".into(),
            columns: vec!["email".into()],
            unique: true,
            constraint_owned: true,
        });
        let plan = diff(&desired, &current);
        assert_eq!(plan.changes.len(), 1);
        assert_eq!(plan.changes[0].risk, Risk::Unsupported);
        assert!(plan.has_unsupported());
    }

    #[test]
    fn detects_foreign_key_addition_and_removal() {
        let desired = schema(
            "table departments { id: Id primary auto } table machines { id: Id primary auto department: Department required }",
        );
        let current = schema(
            "table departments { id: Id primary auto } table machines { id: Id primary auto department_id: Id required }",
        );
        let addition = diff(&desired, &current);
        let foreign_key_add = addition
            .changes
            .iter()
            .find(|change| change.description.starts_with("add foreign key"))
            .unwrap();
        assert_eq!(foreign_key_add.risk, Risk::RequiresApproval);
        assert!(foreign_key_add
            .sql
            .contains("ADD CONSTRAINT `fk_machines_department_id`"));

        let mut current = Schema {
            tables: desired
                .tables
                .iter()
                .cloned()
                .map(|mut table| {
                    if table.name == "machines" {
                        table.foreign_keys[0].name = Some("fk_machines_department_id".into());
                    }
                    table
                })
                .collect(),
            database: desired.database.clone(),
        };
        let empty_fk_schema = schema(
            "table departments { id: Id primary auto } table machines { id: Id primary auto department_id: Id required }",
        );
        let removal = diff(&empty_fk_schema, &current);
        let foreign_key_drop = removal
            .changes
            .iter()
            .find(|change| change.description.starts_with("drop foreign key"))
            .unwrap();
        assert_eq!(foreign_key_drop.risk, Risk::RequiresApproval);
        assert!(foreign_key_drop
            .sql
            .contains("DROP FOREIGN KEY `fk_machines_department_id`"));

        current.tables[1].foreign_keys[0].name = Some("custom_department_fk".into());
        let untracked_removal = diff(&empty_fk_schema, &current);
        assert!(untracked_removal.has_unsupported());
        assert!(untracked_removal.changes[0]
            .description
            .starts_with("remove untracked foreign key"));
    }

    #[test]
    fn refuses_to_apply_unidentified_or_sqlite_foreign_key_changes() {
        let mut current = schema(
            "database main { engine: mariadb } table departments { id: Id primary auto } table machines { id: Id primary auto department: Department required }",
        );
        current.tables[1].foreign_keys[0].name = None;
        let desired = schema(
            "database main { engine: mariadb } table departments { id: Id primary auto } table machines { id: Id primary auto department_id: Id required }",
        );
        assert!(diff(&desired, &current).has_unsupported());

        let sqlite_current = schema(
            "database main { engine: sqlite } table departments { id: Id primary auto } table machines { id: Id primary auto department: Department required }",
        );
        let sqlite_desired = schema(
            "database main { engine: sqlite } table departments { id: Id primary auto } table machines { id: Id primary auto department_id: Id required }",
        );
        let plan = diff(&sqlite_desired, &sqlite_current);
        assert!(plan.has_unsupported());
    }

    #[test]
    fn sqlite_type_changes_are_explicitly_unsupported() {
        let desired = schema(
            "database main { engine: sqlite } table users { id: Id primary auto name: String(200) }",
        );
        let current = schema(
            "database main { engine: sqlite } table users { id: Id primary auto name: String(100) }",
        );
        let plan = diff(&desired, &current);
        assert_eq!(plan.changes.len(), 1);
        assert_eq!(plan.changes[0].risk, Risk::Unsupported);
        assert!(plan.has_unsupported());
    }

    #[test]
    fn generated_schema_identifiers_fit_each_backend_and_keep_distinct_suffixes() {
        let table_name = format!("orders_{}", "x".repeat(54));
        for (engine, limit) in [("mariadb", 64), ("postgres", 63)] {
            let source = format!(
                "database main {{ engine: {engine} }}\n\
                 table users {{ id: Id primary }}\n\
                 table {table_name} {{ id: Id primary owner: User required \
                 first_reference: String(100) second_reference: String(100) \
                 index {{ first_reference second_reference }} \
                 unique {{ first_reference second_reference }} }}"
            );
            let desired = schema(&source);
            assert_eq!(desired, schema(&source));
            let table = &desired.tables[1];
            let index = &table.indexes[0].name;
            let unique = &table.uniques[0].name;
            let foreign_key = table.foreign_keys[0].name.as_deref().unwrap();
            assert!(index.len() <= limit, "overlong {engine} index: {index}");
            assert!(unique.len() <= limit, "overlong {engine} unique: {unique}");
            assert!(
                foreign_key.len() <= limit,
                "overlong {engine} foreign key: {foreign_key}"
            );
            assert_ne!(index, unique);
            let mut current = desired.clone();
            current.tables[1].indexes.clear();
            current.tables[1].uniques.clear();
            let additions = diff(&desired, &current);
            assert!(additions
                .changes
                .iter()
                .any(|change| change.sql.contains(index)));
            assert!(additions
                .changes
                .iter()
                .any(|change| change.sql.contains(unique)));
            current.tables[1].foreign_keys.clear();
            let removals = diff(&current, &desired);
            assert!(!removals.has_unsupported());
            assert_eq!(removals.changes.len(), 3);
            assert!(removals
                .changes
                .iter()
                .any(|change| change.sql.contains(foreign_key)));
        }
    }

    #[test]
    fn declared_sql_identifiers_over_the_backend_limit_report_the_source() {
        for (engine, length) in [("mariadb", 65), ("postgres", 64)] {
            let name = "t".repeat(length);
            let source =
                format!("database main {{ engine: {engine} }}\ntable {name} {{ id: Id primary }}");
            let program = parse(&lex(&source).unwrap()).unwrap();
            let errors =
                build_schema(&program).expect_err("overlong table must fail before SQL execution");
            assert!(errors
                .iter()
                .any(|error| error.span.line == 2 && error.message.contains("identifier")));
        }
        let name = "c".repeat(62);
        let source =
            format!("table users {{ id: Id primary }}\ntable orders {{\n{name}: User required\n}}");
        let program = parse(&lex(&source).unwrap()).unwrap();
        let errors = build_schema(&program).expect_err("the generated _id column must also fit");
        assert!(errors
            .iter()
            .any(|error| error.span.line == 3 && error.message.contains("identifier")));
    }

    #[test]
    fn includes_declared_indexes_when_planning_a_new_table() {
        let desired = schema("table users { id: Id primary auto name: String index { name } }");
        let current = Schema {
            database: desired.database.clone(),
            tables: Vec::new(),
        };
        let plan = diff(&desired, &current);
        assert_eq!(plan.changes.len(), 1);
        assert!(plan.changes[0].sql.contains("CREATE INDEX IF NOT EXISTS"));
    }

    #[test]
    fn drops_postgres_constraint_owned_unique_indexes_as_constraints() {
        let table = Table {
            name: "users".into(),
            tenant_scope_column: None,
            columns: Vec::new(),
            foreign_keys: Vec::new(),
            indexes: Vec::new(),
            uniques: Vec::new(),
        };
        let index = Index {
            name: "users_email_key".into(),
            columns: vec!["email".into()],
            unique: true,
            constraint_owned: true,
        };
        let (sql, risk) = drop_index_sql(&table, &index, Backend::Postgres);
        assert_eq!(risk, Risk::RequiresApproval);
        assert!(sql.contains("ALTER TABLE \"users\" DROP CONSTRAINT \"users_email_key\""));
    }

    #[test]
    fn escapes_sql_strings() {
        let schema =
            schema("table users { id: Id primary auto name: String default \"O'Reilly\" }");
        assert!(schema.create_sql().contains("DEFAULT 'O''Reilly'"));
    }

    #[test]
    fn rejects_unknown_relation_targets() {
        let program = parse(
            &lex("table machines { id: Id primary auto department: MissingDepartment required }")
                .unwrap(),
        )
        .unwrap();
        let errors = build_schema(&program).unwrap_err();
        assert!(errors
            .iter()
            .any(|error| error.message.contains("MissingDepartment")));
    }

    #[test]
    fn rejects_function_values_from_database_columns_and_aliases() {
        for source in [
            "table callbacks { id: Id primary auto callback: Function<() -> Int> required }",
            "type Callback = Function<() -> Int> table callbacks { id: Id primary auto callback: Callback required }",
        ] {
            let program = parse(&lex(source).unwrap()).unwrap();
            let errors = build_schema(&program).expect_err("function values are not persistent data");
            assert!(errors.iter().any(|error| {
                error
                    .message
                    .contains("function values cannot be stored in database column callbacks.callback")
            }));
        }
    }

    #[test]
    fn rejects_generic_user_types_as_persistent_column_types() {
        let source = "struct Box<T> { value: T } enum Maybe<T> { Some(T) None } table payloads { id: Id primary auto boxed: Box<Int> required maybe: Maybe<String> required }";
        let program = parse(&lex(source).unwrap()).unwrap();
        let errors = build_schema(&program)
            .expect_err("generic user-defined values are not SQL column types");
        assert_eq!(errors.len(), 2, "both unsupported columns must be reported");
        assert!(errors.iter().all(|error| {
            error
                .message
                .contains("generic user-defined types cannot be stored in database column")
        }));
    }

    #[test]
    fn parses_postgres_inspection_rows_and_indexes() {
        let mut schema = parse_inspection_output(
            "machines\tid\tbigint\tint8\tNO\t\tt\tt\tN\nmachines\tname\tcharacter varying\tvarchar\tYES\t100\tf\tf\tN\n",
        )
        .unwrap();
        parse_index_output(
            &mut schema,
            "machines\tidx_machines_name\tCREATE INDEX idx_machines_name ON public.machines USING btree (name)\n",
        )
        .unwrap();
        assert!(schema.tables[0].columns[0].primary_key);
        assert!(schema.tables[0].columns[0].auto);
        assert!(!schema.tables[0].columns[1].primary_key);
        assert_eq!(schema.tables[0].columns[1].sql_type, "VARCHAR(100)");
        assert_eq!(schema.tables[0].indexes[0].columns, ["name"]);
    }

    #[test]
    fn postgres_inspection_decodes_defaults_and_redacts_malformed_metadata() {
        let schema = parse_inspection_output(
            "users\tactive\tboolean\tbool\tNO\t\tf\tf\tV74727565\nusers\tid\tbigint\tint8\tNO\t\tt\tt\tN\n",
        )
        .unwrap();
        assert_eq!(schema.tables[0].columns[0].default.as_deref(), Some("true"));
        assert_eq!(schema.tables[0].columns[1].default, None);

        let malformed = parse_inspection_output("sensitive-default-value").unwrap_err();
        assert!(!malformed.message.contains("sensitive-default-value"));
        let malformed_boolean =
            parse_inspection_output("users\tid\tbigint\tint8\tNO\t\tsecret\tf\tN\n").unwrap_err();
        assert!(!malformed_boolean.message.contains("secret"));
    }

    #[test]
    fn initial_schema_ddl_creates_referenced_tables_before_dependent_tables() {
        let schema = schema(
            "database main { engine: mariadb } table invoices { id: Id primary auto customer: Customer required } table customers { id: Id primary auto name: String(80) required }",
        );
        let ddl = schema.create_sql();
        let customer = ddl.find("CREATE TABLE IF NOT EXISTS `customers`").unwrap();
        let invoice = ddl.find("CREATE TABLE IF NOT EXISTS `invoices`").unwrap();
        assert!(customer < invoice);
        assert!(ddl.contains("REFERENCES `customers` (`id`)"));
    }

    #[test]
    fn renders_mariadb_and_sqlite_dialects() {
        let mariadb = schema(
            r#"
            database main { engine: mariadb database: "test" }
            table users { id: Id primary auto name: String(100) active: Bool default true }
            "#,
        );
        let mariadb_sql = mariadb.create_sql();
        assert!(mariadb_sql.contains("`id` BIGINT PRIMARY KEY NOT NULL AUTO_INCREMENT"));
        assert!(mariadb_sql.contains("`active` BOOLEAN NULL DEFAULT TRUE"));
        assert!(mariadb_sql
            .contains(") ENGINE=InnoDB DEFAULT CHARACTER SET=utf8mb4 COLLATE=utf8mb4_unicode_ci;"));

        let sqlite = schema(
            r#"
            database main { engine: sqlite database: "test.sqlite3" }
            table users { id: Id primary auto name: String(100) active: Bool default true }
            "#,
        );
        let sqlite_sql = sqlite.create_sql();
        assert!(sqlite_sql.contains("\"id\" INTEGER PRIMARY KEY AUTOINCREMENT"));
        assert!(sqlite_sql.contains("\"active\" INTEGER NULL DEFAULT TRUE"));
        assert!(!sqlite_sql.contains("ENGINE=InnoDB"));
    }

    #[test]
    fn maps_optional_timestamp_columns_to_timestamp_storage() {
        let schema = schema(
            r#"
            table users {
                id: Id primary auto
                deleted_at: Timestamp?
            }
            "#,
        );
        assert!(schema.create_sql().contains("`deleted_at` DATETIME(3)"));
    }

    #[test]
    fn defaults_new_schemas_to_mariadb() {
        let schema = schema("table users { id: Id primary auto name: String }");
        assert_eq!(schema.backend(), Backend::MariaDb);
        assert!(schema.create_sql().contains("`id` BIGINT"));
    }

    #[test]
    fn parses_sqlite_columns_foreign_keys_and_indexes() {
        let columns = parse_sqlite_columns(
            "0\tid\tINTEGER\t1\tN\t1\n1\tdepartment_id\tINTEGER\t1\tN\t0\n",
            true,
        )
        .unwrap();
        let mut table = Table {
            name: "machines".into(),
            tenant_scope_column: None,
            columns,
            foreign_keys: Vec::new(),
            indexes: Vec::new(),
            uniques: Vec::new(),
        };
        parse_sqlite_foreign_keys(
            &mut table,
            "0\t0\tdepartments\tdepartment_id\tid\tNO ACTION\tCASCADE\tNONE\n",
        )
        .unwrap();
        assert_eq!(table.foreign_keys[0].referenced_table, "departments");
        assert_eq!(table.foreign_keys[0].on_delete, ReferentialAction::Cascade);
        assert!(table.columns[0].auto);
    }

    #[test]
    fn parses_sqlite_default_metadata() {
        let columns = parse_sqlite_columns(
            "0\tid\tINTEGER\t1\tN\t1\n1\tname\tTEXT\t0\tV2768656c6c6f27\t0\n2\tactive\tINTEGER\t1\tV54525545\t0\n",
            false,
        )
        .unwrap();
        assert_eq!(columns[0].default, None);
        assert!(!columns[0].auto);
        assert_eq!(columns[1].default.as_deref(), Some("'hello'"));
        assert_eq!(columns[2].default.as_deref(), Some("TRUE"));
        assert_eq!(decode_hex_metadata("276109620a6327").unwrap(), "'a\tb\nc'");
        let error = parse_sqlite_columns("secret-default-metadata", false).unwrap_err();
        assert!(!error.message.contains("secret-default-metadata"));
    }

    #[test]
    fn recognizes_sqlite_autoincrement_as_a_sql_keyword_only() {
        assert!(sql_contains_keyword(
            "CREATE TABLE items (id INTEGER PRIMARY KEY AUTOINCREMENT)",
            "AUTOINCREMENT"
        ));
        assert!(sql_contains_keyword(
            "CREATE TABLE items (id INTEGER PRIMARY KEY /* marker */ AUTOINCREMENT)",
            "AUTOINCREMENT"
        ));
        for sql in [
            "CREATE TABLE items (id INTEGER PRIMARY KEY)",
            "CREATE TABLE items (id INTEGER PRIMARY KEY, note TEXT DEFAULT 'AUTOINCREMENT')",
            "CREATE TABLE items (id INTEGER PRIMARY KEY) -- AUTOINCREMENT\n",
            "CREATE TABLE items (id INTEGER PRIMARY KEY /* AUTOINCREMENT */)",
            "CREATE TABLE items (\"AUTOINCREMENT\" TEXT, id INTEGER PRIMARY KEY)",
            "CREATE TABLE items ([AUTOINCREMENT] TEXT, id INTEGER PRIMARY KEY)",
            "CREATE TABLE items (id INTEGER PRIMARY KEY, autoincrement_note TEXT)",
            "CREATE TABLE items (id INTEGER PRIMARY KEY, note TEXT DEFAULT 'xAUTOINCREMENT')",
        ] {
            assert!(
                !sql_contains_keyword(sql, "AUTOINCREMENT"),
                "unexpected keyword in {sql}"
            );
        }
    }

    #[test]
    fn parses_sqlite_autoincrement_metadata_without_exposing_table_sql() {
        assert!(sqlite_table_has_autoincrement("V435245415445205441424c45206974656d732028696420494e5445474552205052494d415259204b4559204155544f494e4352454d454e5429").unwrap());
        assert!(!sqlite_table_has_autoincrement("N").unwrap());
        let error = sqlite_table_has_autoincrement("private-table-definition").unwrap_err();
        assert!(!error.message.contains("private-table-definition"));
    }

    #[test]
    fn parses_mariadb_default_metadata_without_exposing_encoded_values() {
        let schema = parse_mariadb_columns(
            "users\tname\tvarchar(80)\tNO\t\t\t80\t\t\tV2768656c6c6f27\nusers\tactive\ttinyint(1)\tNO\t\t\t1\t\t\tV31\nusers\tempty\tvarchar(80)\tNO\t\t\t80\t\t\tV2727\nusers\tmissing\tvarchar(80)\tYES\t\t\t80\t\t\tN\nusers\tdeleted_at\ttimestamp\tYES\t\t\t\t\t\tV4E554C4C\nusers\tuser_id\tbigint(20) unsigned\tNO\t\t\t\t20\t0\tN\nusers\tpriority\tint(10) unsigned\tNO\t\t\t\t10\t0\tN\n",
        )
        .unwrap();
        let columns = &schema.tables[0].columns;
        assert_eq!(columns[0].default.as_deref(), Some("'hello'"));
        assert_eq!(columns[1].default.as_deref(), Some("TRUE"));
        assert_eq!(columns[2].default.as_deref(), Some("''"));
        assert_eq!(columns[3].default, None);
        assert_eq!(columns[4].default, None);
        assert!(!columns[1].primary_key);
        assert_eq!(columns[5].sql_type, "BIGINT UNSIGNED");
        assert_eq!(columns[6].sql_type, "INT UNSIGNED");
    }

    #[test]
    fn mariadb_primary_key_metadata_ignores_composite_unique_column_key_label() {
        // MariaDB may report COLUMN_KEY=PRI for non-null columns in a
        // composite UNIQUE key when the table has no explicit primary key.
        // The constraint-level flag is authoritative.
        let schema = parse_mariadb_columns(
            "_zelyra_number_sequences\tseries_key\tvarchar\tNO\tPRI\t\t128\t\t\tN\t0\n_zelyra_number_sequences\tscope_key\tvarchar\tNO\tPRI\t\t128\t\t\tN\t0\nitems\tid\tbigint\tNO\tPRI\tauto_increment\t\t\t\tN\t1\n",
        )
        .unwrap();
        assert!(schema.tables[0]
            .columns
            .iter()
            .all(|column| !column.primary_key));
        assert!(schema.tables[1].columns[0].primary_key);
    }

    #[test]
    fn malformed_mariadb_metadata_errors_do_not_echo_row_contents() {
        let error = parse_mariadb_columns("secret-default-metadata").unwrap_err();
        assert!(!error.message.contains("secret-default-metadata"));
    }

    #[test]
    fn recognizes_mariadb_json_only_when_a_json_valid_check_proves_it() {
        let mut schema = parse_mariadb_columns(
            "events\tpayload\tlongtext\tNO\t\t\t\t\t\tN\nevents\tcomment\tlongtext\tYES\t\t\t\t\t\tN\n",
        )
        .unwrap();
        let clause = "json_valid(`payload`)";
        let clause_hex = clause
            .as_bytes()
            .iter()
            .map(|byte| format!("{byte:02X}"))
            .collect::<String>();
        parse_mariadb_json_checks(&mut schema, &format!("events\t{clause_hex}\n")).unwrap();
        assert_eq!(schema.tables[0].columns[0].sql_type, "JSON");
        assert_eq!(schema.tables[0].columns[1].sql_type, "LONGTEXT");

        let mut schema =
            parse_mariadb_columns("events\tpayload\tlongtext\tNO\t\t\t\t\t\tN\n").unwrap();
        parse_mariadb_json_checks(&mut schema, "events\t6E6F745F686578\n").unwrap();
        assert_eq!(schema.tables[0].columns[0].sql_type, "LONGTEXT");
    }

    #[test]
    fn parses_mariadb_foreign_keys() {
        let mut schema =
            parse_mariadb_columns("machines\tid\tbigint\tNO\tPRI\tauto_increment\t\t\t\tN\n")
                .unwrap();
        parse_foreign_key_output(
            &mut schema,
            "machines\tdepartment_id\tdepartments\tid\tfk_machines_department_id\tSET NULL\n",
        )
        .unwrap();
        assert_eq!(schema.tables[0].foreign_keys[0].column, "department_id");
        assert_eq!(
            schema.tables[0].foreign_keys[0].on_delete,
            ReferentialAction::SetNull
        );
    }

    #[test]
    fn binds_named_parameters_outside_sql_literals() {
        let (sql, parameters) = bind_named_parameters(
            "SELECT ':literal', name FROM customers WHERE id = :id OR id = :id",
        )
        .unwrap();
        assert_eq!(
            sql,
            "SELECT ':literal', name FROM customers WHERE id = ? OR id = ?"
        );
        assert_eq!(parameters, ["id", "id"]);

        let (sql, parameters) =
            bind_named_parameters("SELECT 'Grüße', city FROM customers WHERE city = :city")
                .unwrap();
        assert_eq!(sql, "SELECT 'Grüße', city FROM customers WHERE city = ?");
        assert_eq!(parameters, ["city"]);
    }
}
