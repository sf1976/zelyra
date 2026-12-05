//! Zelyra static type checking, type inference, and control-flow validation.
//!
//! The checker remains the single source of truth for AST execution, MIR
//! lowering, CLI checks, and source-mapped editor type information.
use super::*;
mod call_expressions;
mod enum_constructors;
mod expression_operators;
mod expressions;
mod flow;
mod patterns;
mod statements;
mod type_relations;
pub(crate) use enum_constructors::instantiated_enum_payload_types;
use flow::{flow_outcomes, FLOW_FALLTHROUGH};
pub use type_relations::substitute_generic_type;
pub(super) use type_relations::{
    compatible, expand_type_aliases, infer_generic_types, is_map_key_type, is_numeric,
    singular_table_type, validate_type,
};

/// Return whether a known actual type is accepted by the type checker's
/// expected-type relation. Unknown types are rejected so advisory editor
/// features cannot present an unresolved expression as a type-safe choice.
pub fn types_compatible(expected: &Type, actual: &Type) -> bool {
    !contains_unknown_type(expected)
        && !contains_unknown_type(actual)
        && compatible(expected, actual)
}

fn contains_unknown_type(ty: &Type) -> bool {
    match ty {
        Type::Unknown => true,
        Type::Option(inner) | Type::Array(inner) | Type::Set(inner) | Type::HttpResult(inner) => {
            contains_unknown_type(inner)
        }
        Type::Result(ok, error) | Type::Map(ok, error) => {
            contains_unknown_type(ok) || contains_unknown_type(error)
        }
        Type::Tuple(items) | Type::Applied { args: items, .. } => {
            items.iter().any(contains_unknown_type)
        }
        Type::Function {
            params,
            return_type,
            ..
        } => params.iter().any(contains_unknown_type) || contains_unknown_type(return_type),
        Type::Int
        | Type::UInt
        | Type::Float
        | Type::Decimal
        | Type::Bool
        | Type::String
        | Type::Char
        | Type::Bytes
        | Type::Json
        | Type::Timestamp
        | Type::Date
        | Type::Time
        | Type::Duration
        | Type::Unit
        | Type::Named(_) => false,
    }
}

#[derive(Clone)]
struct Variable {
    ty: Type,
    mutable: bool,
}

#[derive(Clone)]
struct FunctionSignature {
    type_params: Vec<String>,
    params: Vec<Type>,
    return_type: Type,
    capabilities: Vec<String>,
}

pub(super) struct Checker<'a> {
    type_aliases: HashMap<String, Type>,
    functions: HashMap<String, FunctionSignature>,
    known_types: std::collections::HashSet<String>,
    generic_arities: HashMap<String, usize>,
    active_type_parameters: HashSet<String>,
    errors: Vec<TypeError>,
    inferred_expression_types: Vec<InferredExpressionType>,
    capture_inferred_expression_types: bool,
    loop_depth: usize,
    parallel_depth: usize,
    transaction_depth: usize,
    current_return_type: Option<Type>,
    current_function_name: Option<String>,
    _program: &'a Program,
}

/// Lambdas capture outer values as snapshots. Treat those bindings as
/// immutable while checking the lambda so the checker cannot accept a write
/// that the runtime closure cannot propagate back to its creator.
fn lambda_capture_scopes(scopes: &[HashMap<String, Variable>]) -> Vec<HashMap<String, Variable>> {
    let mut captured = scopes.to_vec();
    for scope in &mut captured {
        for variable in scope.values_mut() {
            variable.mutable = false;
        }
    }
    captured
}

pub fn check(program: &Program) -> Result<(), Vec<TypeError>> {
    check_program(program, false).map(|_| ())
}

/// Type-check a program and return source-mapped expression types for
/// consumers such as the MIR builder, Studio, and language services.
///
/// Types are returned only when the whole program passes the existing type
/// checker. The returned list is ordered by source location and contains one
/// entry per expression span.
pub fn check_with_inferred_types(
    program: &Program,
) -> Result<Vec<InferredExpressionType>, Vec<TypeError>> {
    check_program(program, true)
}

/// Inspect source-mapped expression types even when the program contains
/// type errors. This is intended for non-authoritative editor features such
/// as completion; callers must still use `check` for acceptance decisions.
pub fn inspect_expression_types(
    program: &Program,
) -> (Vec<InferredExpressionType>, Vec<TypeError>) {
    inspect_program(program, true)
}

fn check_program(
    program: &Program,
    capture_inferred_expression_types: bool,
) -> Result<Vec<InferredExpressionType>, Vec<TypeError>> {
    let (inferred_types, errors) = inspect_program(program, capture_inferred_expression_types);
    if errors.is_empty() {
        Ok(inferred_types)
    } else {
        Err(errors)
    }
}

fn inspect_program(
    program: &Program,
    capture_inferred_expression_types: bool,
) -> (Vec<InferredExpressionType>, Vec<TypeError>) {
    let mut known_types = [
        "Id",
        "Int",
        "UInt",
        "Float",
        "Decimal",
        "Bool",
        "String",
        "Char",
        "Bytes",
        "Timestamp",
        "Date",
        "Time",
        "Duration",
        "Unit",
        "HttpResponse",
        "ApiResponse",
        "HttpError",
        "HttpResult",
        "ProcessResult",
    ]
    .into_iter()
    .map(String::from)
    .collect::<std::collections::HashSet<_>>();
    let mut errors = Vec::new();
    for definition in &program.types {
        if !known_types.insert(definition.name.clone()) {
            errors.push(TypeError {
                code: "E-TYPE-001",
                message: format!("duplicate type `{}`", definition.name),
                span: definition.span,
            });
        }
    }
    for record in &program.records {
        if !known_types.insert(record.name.clone()) {
            errors.push(TypeError {
                code: "E-TYPE-001",
                message: format!("duplicate type `{}`", record.name),
                span: record.span,
            });
        }
    }
    for definition in &program.enums {
        if !known_types.insert(definition.name.clone()) {
            errors.push(TypeError {
                code: "E-TYPE-001",
                message: format!("duplicate type `{}`", definition.name),
                span: definition.span,
            });
        }
    }
    // Schema scalar domains and ISO-4217 currency tags for `Money<C>` also work
    // in function/decoder annotations. Keep explicit definitions authoritative.
    known_types.extend(
        [
            "Money", "Email", "Url", "Uuid", "FileRef", "EUR", "USD", "CHF", "GBP", "JPY", "CAD",
            "AUD", "SEK", "NOK", "DKK", "PLN", "CZK",
        ]
        .map(String::from),
    );
    let mut generic_arities = program
        .records
        .iter()
        .map(|record| (record.name.clone(), record.type_params.len()))
        .chain(
            program
                .enums
                .iter()
                .map(|definition| (definition.name.clone(), definition.type_params.len())),
        )
        .collect::<HashMap<_, _>>();
    generic_arities.insert("ApiResponse".into(), 1);
    generic_arities.insert("Money".into(), 1);
    for table in &program.tables {
        known_types.insert(table.name.clone());
        if let Some(singular) = singular_table_type(&table.name) {
            known_types.insert(singular);
        }
    }
    let aliases: HashMap<_, _> = program
        .types
        .iter()
        .map(|definition| (definition.name.clone(), definition.target.clone()))
        .collect();
    validate_calendar_definitions(program, &aliases, &mut errors);
    for definition in &program.types {
        if let Err(message) = expand_type_aliases(&Type::Named(definition.name.clone()), &aliases) {
            errors.push(TypeError {
                code: "E-TYPE-ALIAS-001",
                message: message.into(),
                span: definition.span,
            });
        }
    }
    for definition in &program.types {
        validate_type(
            &definition.target,
            &known_types,
            &generic_arities,
            &mut errors,
            definition.span,
        );
    }
    for table in &program.tables {
        for column in &table.columns {
            let Some(target_name) = column.references.as_deref() else {
                continue;
            };
            let Some(target) = program
                .tables
                .iter()
                .find(|candidate| candidate.name == target_name)
            else {
                errors.push(TypeError {
                    code: "E-REF-001",
                    message: format!(
                        "column `{}.{}` references unknown table `{target_name}`",
                        table.name, column.name
                    ),
                    span: column.span,
                });
                continue;
            };
            let Some(target_id) = target
                .columns
                .iter()
                .find(|candidate| candidate.name == "id" && candidate.primary_key)
            else {
                errors.push(TypeError {
                    code: "E-REF-001",
                    message: format!(
                        "referenced table `{target_name}` must declare `id` as its primary key"
                    ),
                    span: column.span,
                });
                continue;
            };
            let source_type = expand_type_aliases(&column.ty, &aliases).ok();
            let source_type = match source_type {
                Some(Type::Option(inner)) => Some(*inner),
                other => other,
            };
            let target_type = expand_type_aliases(&target_id.ty, &aliases).ok();
            if source_type != Some(Type::Named("Id".into()))
                || target_type != Some(Type::Named("Id".into()))
            {
                errors.push(TypeError {
                    code: "E-REF-001",
                    message: format!(
                        "column `{}.{}` and `{target_name}.id` must use ID-compatible types to declare a database reference",
                        table.name, column.name
                    ),
                    span: column.span,
                });
            }
            if matches!(column.ty, Type::Named(ref name) if program.tables.iter().any(|candidate| candidate.name == *name))
            {
                errors.push(TypeError {
                    code: "E-REF-001",
                    message: format!(
                        "relation-typed column `{}.{}` cannot also declare `references`; use either a relation type or an ID-typed column with an explicit reference",
                        table.name, column.name
                    ),
                    span: column.span,
                });
            }
        }
    }
    for table in &program.tables {
        let Some(scope) = &table.tenant_scope else {
            continue;
        };
        validate_type(
            &scope.tenant_type,
            &known_types,
            &generic_arities,
            &mut errors,
            scope.span,
        );
        let Some(column) = table
            .columns
            .iter()
            .find(|column| column.name == scope.column)
        else {
            errors.push(TypeError {
                code: "E-TENANT-001",
                message: format!(
                    "tenant scope column `{}` does not exist in table `{}`",
                    scope.column, table.name
                ),
                span: scope.span,
            });
            continue;
        };
        if !column.required {
            errors.push(TypeError {
                code: "E-TENANT-001",
                message: format!(
                    "tenant scope column `{}.{}` must be required",
                    table.name, scope.column
                ),
                span: column.span,
            });
        }
        let scope_type = expand_type_aliases(&scope.tenant_type, &aliases).ok();
        let column_type = expand_type_aliases(&column.ty, &aliases).ok();
        if scope_type != Some(Type::Named("Id".into())) || column_type != scope_type {
            errors.push(TypeError {
                code: "E-TENANT-001",
                message: format!(
                    "tenant scope `{}: {}` must match a nominal Id column",
                    scope.column, scope.tenant_type
                ),
                span: scope.span,
            });
        }
    }
    for record in &program.records {
        let mut fields = HashSet::new();
        let mut record_types = known_types.clone();
        record_types.extend(record.type_params.iter().cloned());
        for parameter in &record.type_params {
            if known_types.contains(parameter) {
                errors.push(TypeError {
                    code: "E-TYPE-GENERIC-001",
                    message: format!(
                        "generic type parameter `{parameter}` shadows a declared type"
                    ),
                    span: record.span,
                });
            }
        }
        for field in &record.fields {
            if !fields.insert(field.name.clone()) {
                errors.push(TypeError {
                    code: "E-TYPE-001",
                    message: format!(
                        "duplicate field `{}` in record `{}`",
                        field.name, record.name
                    ),
                    span: field.span,
                });
            }
            validate_type(
                &field.ty,
                &record_types,
                &generic_arities,
                &mut errors,
                field.span,
            );
        }
    }
    for definition in &program.enums {
        let mut enum_types = known_types.clone();
        enum_types.extend(definition.type_params.iter().cloned());
        for parameter in &definition.type_params {
            if known_types.contains(parameter) {
                errors.push(TypeError {
                    code: "E-TYPE-GENERIC-001",
                    message: format!(
                        "generic type parameter `{parameter}` shadows a declared type"
                    ),
                    span: definition.span,
                });
            }
        }
        for (_, payload_types) in &definition.variant_payloads {
            for ty in payload_types {
                validate_type(
                    ty,
                    &enum_types,
                    &generic_arities,
                    &mut errors,
                    definition.span,
                );
            }
        }
    }
    let mut functions = HashMap::new();
    for function in &program.functions {
        if functions.contains_key(&function.name) {
            errors.push(TypeError {
                code: "E-TYPE-001",
                message: format!("duplicate function `{}`", function.name),
                span: function.span,
            });
        } else {
            functions.insert(
                function.name.clone(),
                FunctionSignature {
                    type_params: function.type_params.clone(),
                    params: function
                        .params
                        .iter()
                        .map(|param| param.ty.clone())
                        .collect(),
                    return_type: function.return_type.clone().unwrap_or(Type::Unknown),
                    capabilities: function.capabilities.clone(),
                },
            );
        }
    }
    let mut command_names = HashSet::new();
    for command in &program.commands {
        if !command_names.insert(command.name.clone()) {
            errors.push(TypeError {
                code: "E-TASK-001",
                message: format!("duplicate command `{}`", command.name),
                span: command.span,
            });
        }
        match program
            .functions
            .iter()
            .find(|function| function.name == command.handler)
        {
            None => errors.push(TypeError {
                code: "E-TASK-001",
                message: format!(
                    "command `{}` references unknown handler function `{}`",
                    command.name, command.handler
                ),
                span: command.span,
            }),
            Some(function) if !function.type_params.is_empty() => errors.push(TypeError {
                code: "E-TASK-001",
                message: format!("command handler `{}` must not be generic", command.handler),
                span: command.span,
            }),
            Some(_) => {}
        }
    }
    let mut schedule_names = HashSet::new();
    for schedule in &program.schedules {
        if !schedule_names.insert(schedule.name.clone()) {
            errors.push(TypeError {
                code: "E-TASK-001",
                message: format!("duplicate schedule `{}`", schedule.name),
                span: schedule.span,
            });
        }
        let scheduled_command = program
            .commands
            .iter()
            .find(|command| command.name == schedule.command);
        if scheduled_command.is_none() {
            errors.push(TypeError {
                code: "E-TASK-001",
                message: format!(
                    "schedule `{}` references unknown command `{}`",
                    schedule.name, schedule.command
                ),
                span: schedule.span,
            });
        } else if let Some(command) = scheduled_command {
            if let Some(handler) = program
                .functions
                .iter()
                .find(|function| function.name == command.handler)
            {
                if !handler.params.is_empty() {
                    errors.push(TypeError {
                        code: "E-TASK-001",
                        message: format!(
                            "scheduled command `{}` must have a zero-argument handler",
                            command.name
                        ),
                        span: schedule.span,
                    });
                }
            }
        }
        if !valid_five_field_cron(&schedule.cron) {
            errors.push(TypeError {
                code: "E-TASK-001",
                message: format!(
                    "schedule `{}` has an invalid cron expression; expected five numeric fields",
                    schedule.name
                ),
                span: schedule.span,
            });
        }
        if schedule
            .timezone
            .as_ref()
            .is_some_and(|timezone| !valid_timezone_name(timezone))
        {
            errors.push(TypeError {
                code: "E-TASK-001",
                message: format!("schedule `{}` has an invalid timezone name", schedule.name),
                span: schedule.span,
            });
        }
    }
    if !functions.contains_key("main") && program.tests.is_empty() {
        errors.push(TypeError {
            code: "E-TYPE-001",
            message: "program must define `fn main()`".into(),
            span: Span::default(),
        });
    }
    let mut test_names = HashSet::new();
    for test in &program.tests {
        if test.name.trim().is_empty() {
            errors.push(TypeError {
                code: "E-TEST-001",
                message: "test name must not be empty".into(),
                span: test.span,
            });
        } else if !test_names.insert(test.name.clone()) {
            errors.push(TypeError {
                code: "E-TEST-001",
                message: format!("duplicate test `{}`", test.name),
                span: test.span,
            });
        }
    }
    let mut workflow_names = HashSet::new();
    for workflow in &program.workflows {
        if !workflow_names.insert(workflow.name.clone()) {
            errors.push(TypeError {
                code: "E-WORKFLOW-001",
                message: format!("duplicate workflow `{}`", workflow.name),
                span: workflow.span,
            });
            continue;
        }
        let Some(table) = program
            .tables
            .iter()
            .find(|table| table.name == workflow.table)
        else {
            errors.push(TypeError {
                code: "E-WORKFLOW-001",
                message: format!(
                    "workflow `{}` references unknown table `{}`",
                    workflow.name, workflow.table
                ),
                span: workflow.span,
            });
            continue;
        };
        let Some(machine) = table
            .state_machines
            .iter()
            .find(|machine| machine.column == workflow.column)
        else {
            errors.push(TypeError {
                code: "E-WORKFLOW-001",
                message: format!(
                    "workflow `{}` targets `{}.{}`, which has no `states` declaration",
                    workflow.name, workflow.table, workflow.column
                ),
                span: workflow.span,
            });
            continue;
        };
        let finals = machine.final_states();
        for timer in &workflow.timers {
            if !machine.is_valid_state(&timer.state) {
                errors.push(TypeError {
                    code: "E-WORKFLOW-001",
                    message: format!(
                        "workflow `{}` timer references unknown state `{}` on `{}.{}`",
                        workflow.name, timer.state, workflow.table, workflow.column
                    ),
                    span: timer.span,
                });
            } else if finals.contains(&timer.state.as_str()) {
                errors.push(TypeError {
                    code: "E-WORKFLOW-001",
                    message: format!(
                        "workflow `{}` timer cannot trigger on final state `{}`",
                        workflow.name, timer.state
                    ),
                    span: timer.span,
                });
            }
            let target_is_state = machine.is_valid_state(&timer.target);
            let target_is_handler = functions.contains_key(&timer.target)
                || program
                    .commands
                    .iter()
                    .any(|command| command.name == timer.target);
            if !target_is_state && !target_is_handler {
                errors.push(TypeError {
                    code: "E-WORKFLOW-001",
                    message: format!(
                        "workflow `{}` timer target `{}` is neither a state in `{}.{}` nor a declared function/command",
                        workflow.name, timer.target, workflow.table, workflow.column
                    ),
                    span: timer.span,
                });
            } else if target_is_state && !machine.can_transition(&timer.state, &timer.target) {
                errors.push(TypeError {
                    code: "E-WORKFLOW-001",
                    message: format!(
                        "workflow `{}` timer transition `{} -> {}` is not permitted by `{}.{}`",
                        workflow.name, timer.state, timer.target, workflow.table, workflow.column
                    ),
                    span: timer.span,
                });
            }
        }
        for hook in &workflow.hooks {
            if let Some(state) = &hook.state {
                if !machine.is_valid_state(state) {
                    errors.push(TypeError {
                        code: "E-WORKFLOW-001",
                        message: format!(
                            "workflow `{}` hook references unknown state `{state}` on `{}.{}`",
                            workflow.name, workflow.table, workflow.column
                        ),
                        span: hook.span,
                    });
                }
            }
        }
    }
    let mut checker = Checker {
        type_aliases: program
            .types
            .iter()
            .map(|definition| (definition.name.clone(), definition.target.clone()))
            .collect(),
        functions,
        known_types,
        generic_arities,
        active_type_parameters: HashSet::new(),
        errors,
        inferred_expression_types: Vec::new(),
        capture_inferred_expression_types,
        loop_depth: 0,
        parallel_depth: 0,
        transaction_depth: 0,
        current_return_type: None,
        current_function_name: None,
        _program: program,
    };
    for function in &program.functions {
        checker.check_function(function);
    }
    let (validation_functions, _) = zelyra_ast::build_table_validation_functions(program);
    for function in &validation_functions {
        checker.check_function(function);
    }
    let (state_guard_functions, _) = zelyra_ast::build_state_transition_guard_functions(program);
    for function in &state_guard_functions {
        checker.check_function(function);
    }
    let (computed_functions, _) = zelyra_ast::build_computed_column_functions(program);
    for function in &computed_functions {
        checker.check_function(function);
    }
    let (test_functions, _) = zelyra_ast::build_test_functions(program);
    for function in &test_functions {
        checker.check_function(function);
    }
    let (workflow_functions, _) = zelyra_ast::build_workflow_functions(program);
    for function in &workflow_functions {
        checker.check_function(function);
    }
    for (span, cycle) in zelyra_ast::computed_column_dependency_cycles(program) {
        checker.errors.push(TypeError {
            code: "E-COMPUTE-001",
            message: format!("computed column dependency cycle: {cycle}"),
            span,
        });
    }
    for table in &program.tables {
        for column in &table.columns {
            if column.computed.is_some()
                && (column.auto
                    || column.auto_sequence.is_some()
                    || column.primary_key
                    || column.default.is_some()
                    || column.references.is_some())
            {
                checker.errors.push(TypeError {
                    code: "E-COMPUTE-002",
                    message: format!(
                        "computed column `{}.{}` cannot also declare auto, auto_sequence, primary, default, or references",
                        table.name, column.name
                    ),
                    span: column.span,
                });
            }
        }
    }
    let (crud_policy_functions, _) = zelyra_ast::build_crud_policy_functions(program);
    for function in &crud_policy_functions {
        checker.check_function(function);
    }
    checker.inferred_expression_types.sort_by_key(|inferred| {
        (
            inferred.span.source_id,
            inferred.span.start,
            inferred.span.end,
            inferred.span.line,
            inferred.span.column,
        )
    });
    checker
        .inferred_expression_types
        .dedup_by(|current, previous| current.span == previous.span && current.ty == previous.ty);
    (checker.inferred_expression_types, checker.errors)
}

fn validate_calendar_definitions(
    program: &Program,
    aliases: &HashMap<String, Type>,
    errors: &mut Vec<TypeError>,
) {
    let mut names = HashSet::new();
    for table in &program.tables {
        for calendar in &table.calendars {
            if !names.insert(calendar.name.as_str()) {
                errors.push(TypeError {
                    code: "E-CALENDAR-001",
                    message: format!("duplicate calendar `{}`", calendar.name),
                    span: calendar.span,
                });
            }
            let Some(scope) = &table.tenant_scope else {
                errors.push(TypeError {
                    code: "E-CALENDAR-002",
                    message: format!(
                        "calendar `{}` requires a tenant-scoped event table",
                        calendar.name
                    ),
                    span: calendar.span,
                });
                continue;
            };
            if !table
                .columns
                .iter()
                .any(|column| column.name == "id" && column.primary_key)
            {
                errors.push(TypeError {
                    code: "E-CALENDAR-002",
                    message: format!(
                        "calendar event table `{}` must declare `id` as its primary key",
                        table.name
                    ),
                    span: calendar.span,
                });
            }

            let Some(resource) = table
                .columns
                .iter()
                .find(|column| column.name == calendar.resource_field)
            else {
                errors.push(TypeError {
                    code: "E-CALENDAR-002",
                    message: format!(
                        "calendar `{}` references missing resource field `{}.{}`",
                        calendar.name, table.name, calendar.resource_field
                    ),
                    span: calendar.resource_span,
                });
                continue;
            };
            if !resource.required {
                errors.push(TypeError {
                    code: "E-CALENDAR-002",
                    message: format!(
                        "calendar resource field `{}.{}` must be required",
                        table.name, resource.name
                    ),
                    span: calendar.resource_span,
                });
            }
            let resource_type = expand_type_aliases(&resource.ty, aliases).ok();
            let resource_table_name = match resource_type {
                Some(Type::Named(name)) => Some(name),
                _ => None,
            };
            let resource_table = resource_table_name.as_deref().and_then(|resource_name| {
                program.tables.iter().find(|candidate| {
                    candidate.name == resource_name
                        || singular_table_type(&candidate.name).as_deref() == Some(resource_name)
                })
            });
            let Some(resource_table) = resource_table else {
                errors.push(TypeError {
                    code: "E-CALENDAR-002",
                    message: format!(
                        "calendar resource field `{}.{}` must reference a declared resource table",
                        table.name, resource.name
                    ),
                    span: calendar.resource_span,
                });
                continue;
            };
            if !resource_table
                .columns
                .iter()
                .any(|column| column.name == "id" && column.primary_key)
            {
                errors.push(TypeError {
                    code: "E-CALENDAR-002",
                    message: format!(
                        "calendar resource table `{}` must declare `id` as its primary key",
                        resource_table.name
                    ),
                    span: calendar.resource_span,
                });
            }
            let matching_tenant_scope =
                resource_table.tenant_scope.as_ref().is_some_and(|target| {
                    expand_type_aliases(&scope.tenant_type, aliases).ok()
                        == expand_type_aliases(&target.tenant_type, aliases).ok()
                });
            if !matching_tenant_scope {
                errors.push(TypeError {
                    code: "E-CALENDAR-002",
                    message: format!(
                        "calendar resource table `{}` must use the same tenant ID type as `{}`",
                        resource_table.name, table.name
                    ),
                    span: calendar.resource_span,
                });
            }

            for (field_name, field_span, role) in [
                (
                    calendar.starts_at_field.as_str(),
                    calendar.starts_at_span,
                    "start",
                ),
                (
                    calendar.ends_at_field.as_str(),
                    calendar.ends_at_span,
                    "end",
                ),
            ] {
                let Some(column) = table
                    .columns
                    .iter()
                    .find(|column| column.name == field_name)
                else {
                    errors.push(TypeError {
                        code: "E-CALENDAR-003",
                        message: format!(
                            "calendar `{}` references missing {role} field `{}.{field_name}`",
                            calendar.name, table.name
                        ),
                        span: field_span,
                    });
                    continue;
                };
                if !column.required
                    || expand_type_aliases(&column.ty, aliases).ok() != Some(Type::Timestamp)
                {
                    errors.push(TypeError {
                        code: "E-CALENDAR-003",
                        message: format!(
                            "calendar {role} field `{}.{}` must be a required Timestamp",
                            table.name, column.name
                        ),
                        span: field_span,
                    });
                }
            }

            let Some(state_column) = table
                .columns
                .iter()
                .find(|column| column.name == calendar.state_field)
            else {
                errors.push(TypeError {
                    code: "E-CALENDAR-004",
                    message: format!(
                        "calendar `{}` references missing state field `{}.{}`",
                        calendar.name, table.name, calendar.state_field
                    ),
                    span: calendar.state_span,
                });
                continue;
            };
            let state_machine = table
                .state_machines
                .iter()
                .find(|machine| machine.column == calendar.state_field);
            if !state_column.required
                || expand_type_aliases(&state_column.ty, aliases).ok() != Some(Type::String)
            {
                errors.push(TypeError {
                    code: "E-CALENDAR-004",
                    message: format!(
                        "calendar state field `{}.{}` must be a required String",
                        table.name, state_column.name
                    ),
                    span: calendar.state_span,
                });
                continue;
            }
            let Some(state_machine) = state_machine else {
                errors.push(TypeError {
                    code: "E-CALENDAR-004",
                    message: format!(
                        "calendar state field `{}.{}` must have a states machine",
                        table.name, state_column.name
                    ),
                    span: calendar.state_span,
                });
                continue;
            };
            if calendar.occupying_states.is_empty() {
                errors.push(TypeError {
                    code: "E-CALENDAR-004",
                    message: format!(
                        "calendar `{}` must declare at least one occupying state",
                        calendar.name
                    ),
                    span: calendar.occupying_states_span,
                });
                continue;
            }
            let mut occupying_states = HashSet::new();
            for (state, span) in &calendar.occupying_states {
                if !occupying_states.insert(state.as_str()) {
                    errors.push(TypeError {
                        code: "E-CALENDAR-004",
                        message: format!(
                            "calendar `{}` repeats occupying state `{state}`",
                            calendar.name
                        ),
                        span: *span,
                    });
                } else if !state_machine.is_valid_state(state) {
                    errors.push(TypeError {
                        code: "E-CALENDAR-004",
                        message: format!(
                            "calendar `{}` uses unknown state `{state}` for state field `{}.{}`",
                            calendar.name, table.name, state_column.name
                        ),
                        span: *span,
                    });
                }
            }
        }
    }
}

fn valid_five_field_cron(expression: &str) -> bool {
    let fields = expression.split_ascii_whitespace().collect::<Vec<_>>();
    if fields.len() != 5 {
        return false;
    }
    let bounds = [(0, 59), (0, 23), (1, 31), (1, 12), (0, 7)];
    fields
        .iter()
        .zip(bounds)
        .all(|(field, (minimum, maximum))| valid_cron_field(field, minimum, maximum))
}

fn valid_cron_field(field: &str, minimum: u32, maximum: u32) -> bool {
    !field.is_empty()
        && field.split(',').all(|part| {
            let mut step_parts = part.split('/');
            let base = step_parts.next().unwrap_or_default();
            let step = step_parts.next();
            if step_parts.next().is_some()
                || step.is_some_and(|value| match value.parse::<u32>() {
                    Ok(value) => value == 0 || value > maximum.saturating_add(1),
                    Err(_) => true,
                })
            {
                return false;
            }
            if base == "*" {
                return true;
            }
            let mut range = base.split('-');
            let start = range.next().and_then(|value| value.parse::<u32>().ok());
            let end = range
                .next()
                .map(|value| value.parse::<u32>().ok())
                .unwrap_or(start);
            if range.next().is_some() {
                return false;
            }
            matches!((start, end), (Some(start), Some(end))
                if start >= minimum && end <= maximum && start <= end)
        })
}

fn valid_timezone_name(timezone: &str) -> bool {
    timezone == "UTC"
        || (!timezone.is_empty()
            && timezone.len() <= 128
            && timezone.split('/').all(|part| {
                !part.is_empty()
                    && part.bytes().all(|byte| {
                        byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'+')
                    })
            }))
}

impl<'a> Checker<'a> {
    fn error(&mut self, span: Span, message: impl Into<String>) {
        self.error_with_code("E-TYPE-001", span, message);
    }
    fn error_with_code(&mut self, code: &'static str, span: Span, message: impl Into<String>) {
        self.errors.push(TypeError {
            code,
            message: message.into(),
            span,
        });
    }

    fn lookup<'b>(
        &self,
        scopes: &'b [HashMap<String, Variable>],
        name: &str,
    ) -> Option<&'b Variable> {
        scopes.iter().rev().find_map(|scope| scope.get(name))
    }
    fn check_function(&mut self, function: &Function) {
        let previous_function_name = self.current_function_name.replace(function.name.clone());
        let previous_type_parameters = std::mem::replace(
            &mut self.active_type_parameters,
            function.type_params.iter().cloned().collect(),
        );
        for parameter in &function.type_params {
            if self.known_types.contains(parameter) {
                self.error_with_code(
                    "E-TYPE-GENERIC-001",
                    function.span,
                    format!("generic type parameter `{parameter}` shadows a declared type"),
                );
            }
        }
        for parameter in &function.params {
            self.check_type(&parameter.ty, parameter.span);
        }
        if let Some(return_type) = &function.return_type {
            self.check_type(return_type, function.span);
        }
        let mut scopes = vec![HashMap::new()];
        for parameter in &function.params {
            if scopes[0]
                .insert(
                    parameter.name.clone(),
                    Variable {
                        ty: parameter.ty.clone(),
                        mutable: false,
                    },
                )
                .is_some()
            {
                self.error(
                    parameter.span,
                    format!("duplicate parameter `{}`", parameter.name),
                );
            }
        }
        let expected = function.return_type.clone().unwrap_or(Type::Unknown);
        let previous_return_type = self.current_return_type.take();
        for contract in &function.requires {
            let actual = self.check_expr(contract, &scopes);
            self.expect_type(&Type::Bool, &actual, contract.span);
        }
        self.current_return_type = Some(function.return_type.clone().unwrap_or(Type::Unit));
        self.check_block(&function.body, &mut scopes, &expected);
        self.current_return_type = None;
        if !function.ensures.is_empty() {
            scopes[0].insert(
                "result".into(),
                Variable {
                    ty: function.return_type.clone().unwrap_or(Type::Unit),
                    mutable: false,
                },
            );
            for contract in &function.ensures {
                let actual = self.check_expr(contract, &scopes);
                self.expect_type(&Type::Bool, &actual, contract.span);
            }
        }
        self.current_return_type = previous_return_type;
        if function
            .return_type
            .as_ref()
            .is_some_and(|return_type| *return_type != Type::Unit)
            && flow_outcomes(&function.body, self._program) & FLOW_FALLTHROUGH != 0
        {
            let return_type = function.return_type.as_ref().expect("checked above");
            self.error_with_code(
                "E-TYPE-RETURN-001",
                function.body.span,
                format!(
                    "function `{}` can reach its end without returning `{return_type}`",
                    function.name
                ),
            );
        }
        self.active_type_parameters = previous_type_parameters;
        self.current_function_name = previous_function_name;
    }
    fn check_block(
        &mut self,
        block: &Block,
        scopes: &mut Vec<HashMap<String, Variable>>,
        expected: &Type,
    ) {
        scopes.push(HashMap::new());
        for statement in &block.statements {
            self.check_statement(statement, scopes, expected);
        }
        scopes.pop();
    }
    fn check_type(&mut self, ty: &Type, span: Span) {
        match ty {
            Type::Named(name)
                if !self.known_types.contains(name)
                    && !self.active_type_parameters.contains(name) =>
            {
                self.error(span, format!("unknown type `{name}`"));
            }
            Type::Named(name)
                if name != "Money"
                    && self
                        .generic_arities
                        .get(name)
                        .is_some_and(|arity| *arity > 0) =>
            {
                let arity = self.generic_arities[name];
                self.error_with_code(
                    "E-TYPE-GENERIC-001",
                    span,
                    format!("generic type `{name}` requires {arity} type argument(s)"),
                );
            }
            Type::Applied { name, args } => {
                if !self.known_types.contains(name) {
                    self.error(span, format!("unknown type `{name}`"));
                }
                if let Some(arity) = self.generic_arities.get(name) {
                    if *arity != args.len() {
                        self.error_with_code(
                            "E-TYPE-GENERIC-001",
                            span,
                            format!(
                                "generic type `{name}` expects {arity} type argument(s), found {}",
                                args.len()
                            ),
                        );
                    }
                } else {
                    self.error_with_code(
                        "E-TYPE-GENERIC-001",
                        span,
                        format!("type `{name}` is not generic and does not accept type arguments"),
                    );
                }
                for argument in args {
                    self.check_type(argument, span);
                }
            }
            Type::Option(inner) => self.check_type(inner, span),
            Type::Result(ok, error) => {
                self.check_type(ok, span);
                self.check_type(error, span);
            }
            Type::Array(inner) => self.check_type(inner, span),
            Type::Set(inner) => {
                self.check_type(inner, span);
                if !matches!(inner.as_ref(), Type::Unknown) && !is_map_key_type(inner) {
                    self.error(
                        span,
                        format!("Set elements must be scalar comparable types; found `{inner}`"),
                    );
                }
            }
            Type::Tuple(items) => {
                for item in items {
                    self.check_type(item, span);
                }
            }
            Type::Map(key, value) => {
                self.check_type(key, span);
                self.check_type(value, span);
                if !matches!(key.as_ref(), Type::Unknown) && !is_map_key_type(key) {
                    self.error(
                        span,
                        format!(
                            "Map keys must be Int, UInt, String, Bool, Char, or Timestamp; found `{key}`"
                        ),
                    );
                }
            }
            Type::HttpResult(inner) => self.check_type(inner, span),
            Type::Function {
                params,
                return_type,
                capabilities,
            } => {
                for parameter in params {
                    self.check_type(parameter, span);
                }
                self.check_type(return_type, span);
                for capability in capabilities {
                    if !KNOWN_CAPABILITIES.contains(&capability.as_str()) {
                        self.error_with_code(
                            "E-TYPE-FUNCTION-001",
                            span,
                            format!("unknown capability `{capability}` in function type"),
                        );
                    }
                }
            }
            _ => {}
        }
    }
    fn normalize_alias(&mut self, ty: &Type, span: Span) -> Type {
        match expand_type_aliases(ty, &self.type_aliases) {
            Ok(ty) => ty,
            Err(message) => {
                self.error_with_code("E-TYPE-ALIAS-001", span, message);
                Type::Unknown
            }
        }
    }

    fn expect_type(&mut self, expected: &Type, actual: &Type, span: Span) {
        let resolved_expected = self.normalize_alias(expected, span);
        let resolved_actual = self.normalize_alias(actual, span);
        if !compatible(&resolved_expected, &resolved_actual) {
            self.error(
                span,
                format!("type mismatch: expected `{expected}`, found `{actual}`"),
            );
        }
    }
}
