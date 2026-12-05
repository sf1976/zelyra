//! Runtime SQL generation for compiler-checked calendar bindings.

use super::*;

pub(crate) const MAX_CALENDAR_BUSY_INTERVALS: usize = 100_000;

#[derive(Clone, Copy)]
pub(crate) struct CalendarQueryDefinition<'a> {
    pub(crate) tables: &'a HashMap<String, &'a TableDef>,
    pub(crate) aliases: &'a HashMap<String, Type>,
    pub(crate) table: &'a TableDef,
    pub(crate) calendar: &'a CalendarDef,
    pub(crate) backend: zelyra_database::Backend,
}

pub(crate) struct CalendarQueryScope {
    pub(crate) tenant_id: zelyra_database::QueryValue,
    pub(crate) resource_id: zelyra_database::QueryValue,
    pub(crate) window_start: i64,
    pub(crate) window_end: i64,
}

pub(crate) fn build_occupied_intervals_query(
    definition: CalendarQueryDefinition<'_>,
    scope: CalendarQueryScope,
) -> Result<zelyra_database::Query, String> {
    let CalendarQueryDefinition {
        tables,
        aliases,
        table,
        calendar,
        backend,
    } = definition;
    let CalendarQueryScope {
        tenant_id,
        resource_id,
        window_start,
        window_end,
    } = scope;
    let Some((minimum, maximum)) = timestamp_bounds_millis() else {
        return Err("supported UTC timestamp bounds are unavailable".into());
    };
    if window_start < minimum
        || window_end > maximum
        || window_start >= window_end
        || window_end < minimum
        || window_start > maximum
    {
        return Err("calendar search window must be a non-empty, valid UTC interval".into());
    }
    let scope = table
        .tenant_scope
        .as_ref()
        .ok_or_else(|| "calendar event table must be tenant-scoped".to_owned())?;
    if calendar.occupying_states.is_empty() {
        return Err("calendar requires at least one occupying state".into());
    }
    let tenant = table
        .columns
        .iter()
        .find(|column| column.name == scope.column)
        .ok_or_else(|| "calendar tenant column is missing".to_owned())?;
    let resource = table
        .columns
        .iter()
        .find(|column| column.name == calendar.resource_field)
        .ok_or_else(|| "calendar resource column is missing".to_owned())?;
    let starts_at = table
        .columns
        .iter()
        .find(|column| column.name == calendar.starts_at_field)
        .ok_or_else(|| "calendar start column is missing".to_owned())?;
    let ends_at = table
        .columns
        .iter()
        .find(|column| column.name == calendar.ends_at_field)
        .ok_or_else(|| "calendar end column is missing".to_owned())?;
    let state = table
        .columns
        .iter()
        .find(|column| column.name == calendar.state_field)
        .ok_or_else(|| "calendar state column is missing".to_owned())?;

    let resource_type = expand_type_aliases(&resource.ty, aliases)
        .map_err(|_| "calendar resource relation type is invalid".to_owned())?;
    let Type::Named(resource_type) = resource_type else {
        return Err("calendar resource column must reference a declared table".into());
    };
    let resource_table = tables
        .values()
        .find(|candidate| {
            candidate.name == resource_type
                || crate::type_checker::singular_table_type(&candidate.name).as_deref()
                    == Some(resource_type.as_str())
        })
        .ok_or_else(|| "calendar resource relation target is unknown".to_owned())?;
    if !resource_table
        .columns
        .iter()
        .any(|column| column.name == "id" && column.primary_key)
    {
        return Err("calendar resource table requires an id primary key".into());
    }

    let storage_name = |column: &ColumnDef, infer_relation: bool| {
        if let Some(name) = column.storage_name.as_deref() {
            return name.to_owned();
        }
        let is_relation = infer_relation
            && expand_type_aliases(&column.ty, aliases)
                .ok()
                .is_some_and(|resolved| {
                    let resolved = match resolved {
                        Type::Option(inner) => *inner,
                        other => other,
                    };
                    matches!(resolved, Type::Named(ref name) if tables.values().any(|target| {
                        target.name == *name
                            || crate::type_checker::singular_table_type(&target.name).as_deref()
                                == Some(name.as_str())
                    }))
                });
        if is_relation {
            format!("{}_id", column.name)
        } else {
            column.name.clone()
        }
    };
    let tenant_storage = storage_name(tenant, false);
    let resource_storage = storage_name(resource, true);
    let start_storage = storage_name(starts_at, false);
    let end_storage = storage_name(ends_at, false);
    let state_storage = storage_name(state, false);
    let quote = |identifier: &str| match backend {
        zelyra_database::Backend::MariaDb => {
            format!("`{}`", identifier.replace('`', "``"))
        }
        zelyra_database::Backend::Postgres | zelyra_database::Backend::Sqlite => {
            format!("\"{}\"", identifier.replace('"', "\"\""))
        }
    };
    let states = calendar
        .occupying_states
        .iter()
        .enumerate()
        .map(|(index, _)| format!(":calendar_occupying_{index}"))
        .collect::<Vec<_>>();
    let params = std::iter::once(("calendar_tenant_id".into(), tenant_id))
        .chain(std::iter::once((
            "calendar_resource_id".into(),
            resource_id,
        )))
        .chain(std::iter::once((
            "calendar_window_end".into(),
            zelyra_database::QueryValue::Timestamp(window_end),
        )))
        .chain(std::iter::once((
            "calendar_window_start".into(),
            zelyra_database::QueryValue::Timestamp(window_start),
        )))
        .chain(
            calendar
                .occupying_states
                .iter()
                .enumerate()
                .map(|(index, (state, _))| {
                    (
                        format!("calendar_occupying_{index}"),
                        zelyra_database::QueryValue::String(state.clone()),
                    )
                }),
        )
        .collect();
    Ok(zelyra_database::Query {
        sql: format!(
            "SELECT {} AS {}, {} AS {} FROM {} WHERE {} = :calendar_tenant_id AND {} = :calendar_resource_id AND {} IN ({}) AND {} < :calendar_window_end AND {} > :calendar_window_start ORDER BY {}, {} LIMIT {}",
            quote(&start_storage),
            quote("calendar_start"),
            quote(&end_storage),
            quote("calendar_end"),
            quote(&table.name),
            quote(&tenant_storage),
            quote(&resource_storage),
            quote(&state_storage),
            states.join(", "),
            quote(&start_storage),
            quote(&end_storage),
            quote(&start_storage),
            quote(&end_storage),
            MAX_CALENDAR_BUSY_INTERVALS + 1,
        ),
        params,
    })
}

pub(crate) fn build_resource_lock_query(
    definition: CalendarQueryDefinition<'_>,
    tenant_id: zelyra_database::QueryValue,
    resource_id: zelyra_database::QueryValue,
) -> Result<(zelyra_database::Query, String), String> {
    let CalendarQueryDefinition {
        tables,
        aliases,
        table,
        calendar,
        backend,
    } = definition;
    let scope = table
        .tenant_scope
        .as_ref()
        .ok_or_else(|| "calendar event table must be tenant-scoped".to_owned())?;
    let event_tenant = table
        .columns
        .iter()
        .find(|column| column.name == scope.column)
        .ok_or_else(|| "calendar tenant column is missing".to_owned())?;
    let resource = table
        .columns
        .iter()
        .find(|column| column.name == calendar.resource_field)
        .ok_or_else(|| "calendar resource column is missing".to_owned())?;
    let resource_type = expand_type_aliases(&resource.ty, aliases)
        .map_err(|_| "calendar resource relation type is invalid".to_owned())?;
    let Type::Named(resource_type) = resource_type else {
        return Err("calendar resource column must reference a declared table".into());
    };
    let resource_table = tables
        .values()
        .find(|candidate| {
            candidate.name == resource_type
                || crate::type_checker::singular_table_type(&candidate.name).as_deref()
                    == Some(resource_type.as_str())
        })
        .ok_or_else(|| "calendar resource relation target is unknown".to_owned())?;
    let resource_scope = resource_table
        .tenant_scope
        .as_ref()
        .ok_or_else(|| "calendar resource table must be tenant-scoped".to_owned())?;
    let resource_tenant = resource_table
        .columns
        .iter()
        .find(|column| column.name == resource_scope.column)
        .ok_or_else(|| "calendar resource tenant column is missing".to_owned())?;
    let event_tenant_type = expand_type_aliases(&event_tenant.ty, aliases)
        .map_err(|_| "calendar tenant type is invalid".to_owned())?;
    let resource_tenant_type = expand_type_aliases(&resource_tenant.ty, aliases)
        .map_err(|_| "calendar resource tenant type is invalid".to_owned())?;
    if event_tenant_type != resource_tenant_type {
        return Err("calendar event and resource tenant types must match".into());
    }
    let id = resource_table
        .columns
        .iter()
        .find(|column| column.name == "id" && column.primary_key)
        .ok_or_else(|| "calendar resource table requires an id primary key".to_owned())?;
    let storage_name = |column: &ColumnDef| {
        column
            .storage_name
            .clone()
            .unwrap_or_else(|| column.name.clone())
    };
    let quote = |identifier: &str| match backend {
        zelyra_database::Backend::MariaDb => {
            format!("`{}`", identifier.replace('`', "``"))
        }
        zelyra_database::Backend::Postgres | zelyra_database::Backend::Sqlite => {
            format!("\"{}\"", identifier.replace('"', "\"\""))
        }
    };
    let tenant_storage = storage_name(resource_tenant);
    let id_storage = storage_name(id);
    let query = zelyra_database::Query {
        sql: format!(
            "SELECT {} AS {} FROM {} WHERE {} = :calendar_resource_tenant_id AND {} = :calendar_resource_id LIMIT 1 FOR UPDATE",
            quote(&id_storage),
            quote("calendar_resource_id"),
            quote(&resource_table.name),
            quote(&tenant_storage),
            quote(&id_storage),
        ),
        params: vec![
            ("calendar_resource_tenant_id".into(), tenant_id),
            ("calendar_resource_id".into(), resource_id),
        ],
    };
    Ok((query, resource_table.name.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = r#"
type TenantId = Id
table rooms scoped by tenant_id: TenantId {
    id: Id primary auto
    tenant_id: TenantId required
}
table appointments scoped by tenant_id: TenantId {
    id: Id primary auto
    tenant_id: TenantId required
    room: Room required
    begins_at: Timestamp required
    finishes_at: Timestamp required
    status: String(24) required default "Requested"
    states status {
        Requested -> Confirmed, Cancelled
        Confirmed -> Cancelled
        Cancelled -> final
    }
    calendar Appointments {
        resource: room
        starts_at: begins_at
        ends_at: finishes_at
        state: status
        occupying_states: [Requested, Confirmed]
    }
}
"#;

    fn calendar_program() -> Program {
        let tokens = zelyra_lexer::lex(SOURCE).unwrap();
        zelyra_parser::parse(&tokens).unwrap()
    }

    fn query_context(program: &Program) -> (HashMap<String, &TableDef>, HashMap<String, Type>) {
        (
            program
                .tables
                .iter()
                .map(|table| (table.name.clone(), table))
                .collect(),
            program
                .types
                .iter()
                .map(|definition| (definition.name.clone(), definition.target.clone()))
                .collect(),
        )
    }

    #[test]
    fn occupied_query_binds_tenant_resource_states_and_half_open_range() {
        let program = calendar_program();
        let table = program
            .tables
            .iter()
            .find(|table| table.name == "appointments")
            .unwrap();
        let (tables, aliases) = query_context(&program);
        let query = build_occupied_intervals_query(
            CalendarQueryDefinition {
                tables: &tables,
                aliases: &aliases,
                table,
                calendar: &table.calendars[0],
                backend: zelyra_database::Backend::MariaDb,
            },
            CalendarQueryScope {
                tenant_id: zelyra_database::QueryValue::Int(7),
                resource_id: zelyra_database::QueryValue::Int(9),
                window_start: 1_000,
                window_end: 2_000,
            },
        )
        .unwrap();
        assert_eq!(
            query.sql,
            "SELECT `begins_at` AS `calendar_start`, `finishes_at` AS `calendar_end` FROM `appointments` WHERE `tenant_id` = :calendar_tenant_id AND `room_id` = :calendar_resource_id AND `status` IN (:calendar_occupying_0, :calendar_occupying_1) AND `begins_at` < :calendar_window_end AND `finishes_at` > :calendar_window_start ORDER BY `begins_at`, `finishes_at` LIMIT 100001"
        );
        assert!(matches!(
            query.params[0].1,
            zelyra_database::QueryValue::Int(7)
        ));
        assert!(matches!(
            query.params[1].1,
            zelyra_database::QueryValue::Int(9)
        ));
        assert!(matches!(
            query.params[2].1,
            zelyra_database::QueryValue::Timestamp(2_000)
        ));
        assert!(matches!(
            query.params[3].1,
            zelyra_database::QueryValue::Timestamp(1_000)
        ));
        assert!(matches!(
            query.params[4].1,
            zelyra_database::QueryValue::String(ref state) if state == "Requested"
        ));
    }

    #[test]
    fn occupied_query_uses_postgres_quoting_and_rejects_empty_windows() {
        let program = calendar_program();
        let table = &program.tables[1];
        let (tables, aliases) = query_context(&program);
        let query = build_occupied_intervals_query(
            CalendarQueryDefinition {
                tables: &tables,
                aliases: &aliases,
                table,
                calendar: &table.calendars[0],
                backend: zelyra_database::Backend::Postgres,
            },
            CalendarQueryScope {
                tenant_id: zelyra_database::QueryValue::Int(7),
                resource_id: zelyra_database::QueryValue::Int(9),
                window_start: 1_000,
                window_end: 2_000,
            },
        )
        .unwrap();
        assert!(query.sql.contains("FROM \"appointments\""));
        assert!(query.sql.contains("\"room_id\" = :calendar_resource_id"));
        assert!(build_occupied_intervals_query(
            CalendarQueryDefinition {
                tables: &tables,
                aliases: &aliases,
                table,
                calendar: &table.calendars[0],
                backend: zelyra_database::Backend::Postgres,
            },
            CalendarQueryScope {
                tenant_id: zelyra_database::QueryValue::Int(7),
                resource_id: zelyra_database::QueryValue::Int(9),
                window_start: 2_000,
                window_end: 2_000,
            },
        )
        .is_err());
    }

    #[test]
    fn resource_lock_query_is_tenant_scoped_and_locks_one_row() {
        let program = calendar_program();
        let table = program
            .tables
            .iter()
            .find(|table| table.name == "appointments")
            .unwrap();
        let (tables, aliases) = query_context(&program);
        let (query, resource_table) = build_resource_lock_query(
            CalendarQueryDefinition {
                tables: &tables,
                aliases: &aliases,
                table,
                calendar: &table.calendars[0],
                backend: zelyra_database::Backend::MariaDb,
            },
            zelyra_database::QueryValue::Int(7),
            zelyra_database::QueryValue::Int(9),
        )
        .unwrap();
        assert_eq!(resource_table, "rooms");
        assert_eq!(
            query.sql,
            "SELECT `id` AS `calendar_resource_id` FROM `rooms` WHERE `tenant_id` = :calendar_resource_tenant_id AND `id` = :calendar_resource_id LIMIT 1 FOR UPDATE"
        );
        assert!(matches!(
            query.params[0].1,
            zelyra_database::QueryValue::Int(7)
        ));
        assert!(matches!(
            query.params[1].1,
            zelyra_database::QueryValue::Int(9)
        ));
    }
}
