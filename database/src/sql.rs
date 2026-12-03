use std::collections::{HashMap, HashSet};
use zelyra_ast::{Block, Expr, ExprKind, Span, Stmt, Type};

use super::{table_for_type, Schema};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SqlError {
    pub message: String,
    pub span: Span,
}

impl std::fmt::Display for SqlError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}", self.message)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum SqlToken {
    Word(String),
    Parameter(String),
    String(String),
    Number,
    Star,
    Comma,
    Dot,
    OpenParen,
    CloseParen,
    Operator(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SqlAccessMode {
    Read,
    Write,
    ReadWrite,
    Unknown,
}

impl SqlAccessMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Write => "write",
            Self::ReadWrite => "read_write",
            Self::Unknown => "unknown",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SqlTableAccess {
    pub table: String,
    pub mode: SqlAccessMode,
}

/// Re-check a compiled SQL expression against the project schema and its
/// runtime parameter types. Alternate execution backends use this boundary
/// when accepting decoded bytecode artifacts.
pub fn check_sql_query(
    query: &str,
    result_type: &Type,
    schema: &Schema,
    parameters: &HashMap<String, Type>,
    span: Span,
) -> Result<(), Vec<SqlError>> {
    let errors = check_query(query, result_type, schema, parameters, span);
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

/// Reports conservative table access modes for the SQL statement forms
/// accepted by the current checker. Complex joined UPDATE/DELETE statements
/// are marked unknown because their write targets are dialect-sensitive.
type SplitCteResult<'a> = (Vec<(String, Vec<SqlToken>)>, &'a [SqlToken]);

fn split_with_ctes(tokens: &[SqlToken]) -> Result<SplitCteResult<'_>, String> {
    let Some(SqlToken::Word(first)) = tokens.first() else {
        return Err("SQL query must not be empty".into());
    };
    if !first.eq_ignore_ascii_case("WITH") {
        return Ok((Vec::new(), tokens));
    }
    if matches!(tokens.get(1), Some(SqlToken::Word(w)) if w.eq_ignore_ascii_case("RECURSIVE")) {
        return Err("recursive CTEs (`WITH RECURSIVE`) are not supported".into());
    }
    let mut pos = 1usize;
    let mut ctes = Vec::new();
    loop {
        let Some(SqlToken::Word(cte_name)) = tokens.get(pos) else {
            return Err("expected CTE name after `WITH` or `,`".into());
        };
        let cte_name = cte_name.clone();
        pos += 1;
        // Skip optional CTE column list `(col1, col2, ...)`
        if matches!(tokens.get(pos), Some(SqlToken::OpenParen)) {
            let mut depth = 0isize;
            while pos < tokens.len() {
                match &tokens[pos] {
                    SqlToken::OpenParen => depth += 1,
                    SqlToken::CloseParen => {
                        depth -= 1;
                        if depth == 0 {
                            pos += 1;
                            break;
                        }
                    }
                    _ => {}
                }
                pos += 1;
            }
            if depth != 0 {
                return Err("unbalanced parentheses in CTE column list".into());
            }
        }
        if !matches!(tokens.get(pos), Some(SqlToken::Word(w)) if w.eq_ignore_ascii_case("AS")) {
            return Err(format!("expected `AS` after CTE `{cte_name}`"));
        }
        pos += 1;
        if !matches!(tokens.get(pos), Some(SqlToken::OpenParen)) {
            return Err(format!("expected `(` after `AS` for CTE `{cte_name}`"));
        }
        pos += 1;
        let body_start = pos;
        let mut depth = 1isize;
        let mut body_end = None;
        while pos < tokens.len() {
            match &tokens[pos] {
                SqlToken::OpenParen => depth += 1,
                SqlToken::CloseParen => {
                    depth -= 1;
                    if depth == 0 {
                        body_end = Some(pos);
                        pos += 1;
                        break;
                    }
                }
                _ => {}
            }
            pos += 1;
        }
        let Some(end) = body_end else {
            return Err(format!("unbalanced parentheses in CTE `{cte_name}`"));
        };
        ctes.push((cte_name, tokens[body_start..end].to_vec()));
        if matches!(tokens.get(pos), Some(SqlToken::Comma)) {
            pos += 1;
            continue;
        }
        break;
    }
    if pos >= tokens.len() {
        return Err("expected outer SQL statement after `WITH` CTEs".into());
    }
    Ok((ctes, &tokens[pos..]))
}

pub fn analyze_table_access(
    query: &str,
    known_tables: &[String],
) -> (Option<&'static str>, Vec<SqlTableAccess>) {
    let tokens = tokenize(query);
    let (ctes, main_tokens) = match split_with_ctes(&tokens) {
        Ok(split) => split,
        Err(_) => return (None, Vec::new()),
    };
    // A non-recursive CTE may read a physical table with its own name. Do
    // not erase that access when excluding virtual CTE names below: reject
    // the ambiguous name before capabilities or tenant checks can skip it.
    if ctes.iter().any(|(name, _)| {
        known_tables
            .iter()
            .any(|table| table.eq_ignore_ascii_case(name))
    }) {
        return (None, Vec::new());
    }
    let Some(SqlToken::Word(command)) = main_tokens.first() else {
        return (None, Vec::new());
    };
    let command = command.to_ascii_uppercase();
    if !matches!(command.as_str(), "SELECT" | "INSERT" | "UPDATE" | "DELETE") {
        return (None, Vec::new());
    }

    let cte_names = ctes
        .iter()
        .map(|(name, _)| name.to_ascii_lowercase())
        .collect::<HashSet<_>>();
    let known = known_tables
        .iter()
        .filter(|name| !cte_names.contains(&name.to_ascii_lowercase()))
        .map(|name| (name.to_ascii_lowercase(), name.as_str()))
        .collect::<HashMap<_, _>>();
    let mut modes = HashMap::<String, SqlAccessMode>::new();
    let collect_from_slice =
        |slice: &[SqlToken], cmd: &str, modes: &mut HashMap<String, SqlAccessMode>| {
            let has_join = slice.iter().any(
                |token| matches!(token, SqlToken::Word(word) if word.eq_ignore_ascii_case("JOIN")),
            );
            let add_at =
                |index: usize, mode: SqlAccessMode, modes: &mut HashMap<String, SqlAccessMode>| {
                    let candidate = match (
                        slice.get(index + 1),
                        slice.get(index + 2),
                        slice.get(index + 3),
                    ) {
                        (
                            Some(SqlToken::Word(_schema)),
                            Some(SqlToken::Dot),
                            Some(SqlToken::Word(name)),
                        ) => name,
                        (Some(SqlToken::Word(name)), _, _) => name,
                        (Some(SqlToken::String(_)), _, _) => {
                            modes
                                .entry(String::new())
                                .and_modify(|existing| {
                                    *existing = merge_access(*existing, SqlAccessMode::Unknown)
                                })
                                .or_insert(SqlAccessMode::Unknown);
                            return;
                        }
                        _ => return,
                    };
                    let normalized = candidate.to_ascii_lowercase();
                    let Some(canonical) = known.get(&normalized) else {
                        return;
                    };
                    modes
                        .entry((*canonical).to_owned())
                        .and_modify(|existing| *existing = merge_access(*existing, mode))
                        .or_insert(mode);
                };

            match cmd {
                "SELECT" => {
                    for (index, token) in
                        slice.iter().enumerate().take(slice.len().saturating_sub(1))
                    {
                        if matches!(token, SqlToken::Word(word) if word.eq_ignore_ascii_case("FROM") || word.eq_ignore_ascii_case("JOIN"))
                        {
                            add_at(index, SqlAccessMode::Read, modes);
                        }
                    }
                }
                "INSERT" => {
                    for (index, token) in
                        slice.iter().enumerate().take(slice.len().saturating_sub(1))
                    {
                        if let SqlToken::Word(word) = token {
                            if word.eq_ignore_ascii_case("INTO") {
                                add_at(index, SqlAccessMode::Write, modes);
                            } else if word.eq_ignore_ascii_case("FROM")
                                || word.eq_ignore_ascii_case("JOIN")
                            {
                                add_at(index, SqlAccessMode::Read, modes);
                            }
                        }
                    }
                }
                "UPDATE" => {
                    add_at(
                        0,
                        if has_join {
                            SqlAccessMode::Unknown
                        } else {
                            SqlAccessMode::Write
                        },
                        modes,
                    );
                    for (index, token) in slice
                        .iter()
                        .enumerate()
                        .take(slice.len().saturating_sub(1))
                        .skip(1)
                    {
                        if matches!(token, SqlToken::Word(word) if word.eq_ignore_ascii_case("FROM") || word.eq_ignore_ascii_case("JOIN"))
                        {
                            add_at(
                                index,
                                if has_join {
                                    SqlAccessMode::Unknown
                                } else {
                                    SqlAccessMode::Read
                                },
                                modes,
                            );
                        }
                    }
                }
                "DELETE" => {
                    let mut first_from = true;
                    for (index, token) in slice
                        .iter()
                        .enumerate()
                        .take(slice.len().saturating_sub(1))
                        .skip(1)
                    {
                        let SqlToken::Word(word) = token else {
                            continue;
                        };
                        if word.eq_ignore_ascii_case("FROM") {
                            let mode = if has_join {
                                SqlAccessMode::Unknown
                            } else if first_from {
                                SqlAccessMode::Write
                            } else {
                                SqlAccessMode::Read
                            };
                            add_at(index, mode, modes);
                            first_from = false;
                        } else if word.eq_ignore_ascii_case("JOIN") {
                            add_at(index, SqlAccessMode::Unknown, modes);
                        }
                    }
                }
                _ => {}
            }
        };

    for (_, cte_tokens) in &ctes {
        collect_from_slice(cte_tokens, "SELECT", &mut modes);
    }
    collect_from_slice(main_tokens, command.as_str(), &mut modes);

    let mut accesses = modes
        .into_iter()
        .map(|(table, mode)| SqlTableAccess { table, mode })
        .collect::<Vec<_>>();
    accesses.sort_by(|left, right| left.table.cmp(&right.table));
    (
        Some(match command.as_str() {
            "SELECT" => "SELECT",
            "INSERT" => "INSERT",
            "UPDATE" => "UPDATE",
            "DELETE" => "DELETE",
            _ => unreachable!(),
        }),
        accesses,
    )
}

fn merge_access(existing: SqlAccessMode, incoming: SqlAccessMode) -> SqlAccessMode {
    match (existing, incoming) {
        (SqlAccessMode::Unknown, _) | (_, SqlAccessMode::Unknown) => SqlAccessMode::Unknown,
        (SqlAccessMode::Read, SqlAccessMode::Write)
        | (SqlAccessMode::Write, SqlAccessMode::Read)
        | (SqlAccessMode::ReadWrite, _)
        | (_, SqlAccessMode::ReadWrite) => SqlAccessMode::ReadWrite,
        (mode, _) => mode,
    }
}

pub fn check_program(program: &zelyra_ast::Program, schema: &Schema) -> Result<(), Vec<SqlError>> {
    let mut errors = Vec::new();
    for function in &program.functions {
        let mut environment = function
            .params
            .iter()
            .map(|parameter| (parameter.name.clone(), parameter.ty.clone()))
            .collect::<HashMap<_, _>>();
        check_block(
            &function.body,
            schema,
            &mut environment,
            &program.types,
            &mut errors,
        );
    }
    for form in &program.forms {
        let source_table = form.table.as_ref().and_then(|table_name| {
            program
                .tables
                .iter()
                .find(|table| table.name == *table_name)
        });
        for action in &form.actions {
            let mut environment = HashMap::new();
            if let Some(route) = form.path.as_deref() {
                for name in route.split('/').filter_map(|segment| {
                    segment
                        .strip_prefix('{')
                        .and_then(|name| name.strip_suffix('}'))
                }) {
                    environment.insert(name.to_owned(), Type::String);
                }
            }
            for field in &form.fields {
                let field_type = field.ty.clone().or_else(|| {
                    source_table.and_then(|table| {
                        table
                            .columns
                            .iter()
                            .find(|column| column.name == field.name)
                            .map(|column| column.ty.clone())
                    })
                });
                environment.insert(
                    field.name.clone(),
                    form_parameter_type(
                        &field_type.unwrap_or(Type::Unknown),
                        &program.types,
                        &mut HashSet::new(),
                    ),
                );
            }
            if action.requires_auth {
                environment.insert("zelyra_user_id".into(), Type::Int);
            }
            if program.auth.iter().any(|a| a.membership_table.is_some()) {
                environment.insert("zelyra_tenant_id".into(), Type::Int);
            }
            let block = Block {
                statements: action.statements.clone(),
                span: action.span,
            };
            check_block(
                &block,
                schema,
                &mut environment,
                &program.types,
                &mut errors,
            );
        }
    }
    for crud in &program.cruds {
        let source_table = program.tables.iter().find(|table| table.name == crud.table);
        for action in &crud.actions {
            let mut environment = HashMap::new();
            if let Some(id_column) = source_table
                .and_then(|table| table.columns.iter().find(|column| column.name == "id"))
            {
                environment.insert("id".into(), id_column.ty.clone());
            }
            if crud.requires_auth || action.requires_auth {
                environment.insert("zelyra_user_id".into(), Type::Int);
            }
            if crud.tenant_column.is_some()
                || program.auth.iter().any(|a| a.membership_table.is_some())
            {
                environment.insert("zelyra_tenant_id".into(), Type::Int);
            }
            for field in &action.fields {
                let field_type = field.ty.clone().or_else(|| {
                    source_table.and_then(|table| {
                        table
                            .columns
                            .iter()
                            .find(|column| column.name == field.name)
                            .map(|column| column.ty.clone())
                    })
                });
                environment.insert(field.name.clone(), field_type.unwrap_or(Type::Unknown));
            }
            let block = Block {
                statements: action.statements.clone(),
                span: action.span,
            };
            check_block(
                &block,
                schema,
                &mut environment,
                &program.types,
                &mut errors,
            );
        }
    }
    for page in &program.pages {
        let mut environment = page
            .path
            .split('/')
            .filter_map(|segment| {
                segment
                    .strip_prefix('{')
                    .and_then(|segment| segment.strip_suffix('}'))
                    .map(|name| (name.to_owned(), Type::String))
            })
            .collect::<HashMap<_, _>>();
        for input in &page.inputs {
            environment.insert(input.name.clone(), input.ty.clone());
        }
        if page.session_user_id {
            environment.insert("user_id".into(), Type::Int);
        }
        if let Some(public_token) = &page.public_token {
            if let Some(target) = program
                .tables
                .iter()
                .find(|table| table.name.eq_ignore_ascii_case(&public_token.table))
            {
                if let Some(primary) = target.columns.iter().find(|column| column.primary_key) {
                    environment.insert("public_record_id".into(), primary.ty.clone());
                }
                if let Some(scope) = &target.tenant_scope {
                    environment.insert("public_tenant_id".into(), scope.tenant_type.clone());
                }
            }
        }
        for data in &page.data {
            if let Some(record_name) = result_record_name(&data.result_type) {
                if let Some(record) = program
                    .records
                    .iter()
                    .find(|record| record.name == record_name)
                {
                    errors.extend(check_tableview_query(
                        &data.query,
                        &data.result_type,
                        schema,
                        &environment,
                        &program.records,
                        TableViewProjection {
                            columns: &record
                                .fields
                                .iter()
                                .map(|field| field.name.clone())
                                .collect::<Vec<_>>(),
                            row_fields: &[],
                        },
                        data.span,
                    ));
                    continue;
                }
            }
            errors.extend(check_query(
                &data.query,
                &data.result_type,
                schema,
                &environment,
                data.span,
            ));
        }
    }
    for tableview in &program.tableviews {
        errors.extend(check_tableview_query(
            &tableview.source,
            &tableview.result_type,
            schema,
            &HashMap::new(),
            &program.records,
            TableViewProjection {
                columns: &tableview.columns,
                row_fields: &tableview.view.row_fields,
            },
            tableview.span,
        ));
    }
    check_computed_column_sql_writes(program, &mut errors);
    check_state_machine_sql_literals(program, &mut errors);
    check_ledger_immutability(program, &mut errors);
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors)
    }
}

fn check_ledger_immutability(program: &zelyra_ast::Program, errors: &mut Vec<SqlError>) {
    let ledger_tables = program
        .tables
        .iter()
        .filter(|table| table.is_ledger)
        .map(|table| table.name.clone())
        .collect::<HashSet<_>>();
    if ledger_tables.is_empty() {
        return;
    }
    let known_tables = program
        .tables
        .iter()
        .map(|table| table.name.clone())
        .collect::<Vec<_>>();

    fn check_query(
        query: &str,
        span: Span,
        known_tables: &[String],
        ledger_tables: &HashSet<String>,
        errors: &mut Vec<SqlError>,
    ) {
        let (command, accesses) = analyze_table_access(query, known_tables);
        if !matches!(command, Some("UPDATE" | "DELETE")) {
            return;
        }
        let op = command.unwrap_or("WRITE");
        for access in accesses {
            if matches!(
                access.mode,
                SqlAccessMode::Write | SqlAccessMode::ReadWrite | SqlAccessMode::Unknown
            ) && ledger_tables.contains(&access.table)
            {
                errors.push(sql_error(
                    span,
                    format!(
                        "E-LEDGER-001: {op} is forbidden on append-only ledger table `{}`; record a reversing entry instead",
                        access.table
                    ),
                ));
            }
        }
    }

    fn visit_expr(
        expr: &Expr,
        known_tables: &[String],
        ledger_tables: &HashSet<String>,
        errors: &mut Vec<SqlError>,
    ) {
        match &expr.kind {
            ExprKind::Sql { query, .. } => {
                check_query(query, expr.span, known_tables, ledger_tables, errors);
            }
            ExprKind::Array(items) => {
                for item in items {
                    visit_expr(item, known_tables, ledger_tables, errors);
                }
            }
            ExprKind::Map(entries) => {
                for (k, v) in entries {
                    visit_expr(k, known_tables, ledger_tables, errors);
                    visit_expr(v, known_tables, ledger_tables, errors);
                }
            }
            ExprKind::Record { fields, .. } => {
                for (_, value) in fields {
                    visit_expr(value, known_tables, ledger_tables, errors);
                }
            }
            ExprKind::Lambda { body, .. }
            | ExprKind::Unary { expr: body, .. }
            | ExprKind::Await(body)
            | ExprKind::Try(body) => visit_expr(body, known_tables, ledger_tables, errors),
            ExprKind::Index { target, index } => {
                visit_expr(target, known_tables, ledger_tables, errors);
                visit_expr(index, known_tables, ledger_tables, errors);
            }
            ExprKind::Field { target, .. } => {
                visit_expr(target, known_tables, ledger_tables, errors);
            }
            ExprKind::Call { args, .. } => {
                for arg in args {
                    visit_expr(arg, known_tables, ledger_tables, errors);
                }
            }
            ExprKind::Binary { left, right, .. } => {
                visit_expr(left, known_tables, ledger_tables, errors);
                visit_expr(right, known_tables, ledger_tables, errors);
            }
            ExprKind::Match { value, arms } => {
                visit_expr(value, known_tables, ledger_tables, errors);
                for arm in arms {
                    if let Some(guard) = &arm.guard {
                        visit_expr(guard, known_tables, ledger_tables, errors);
                    }
                    visit_expr(&arm.value, known_tables, ledger_tables, errors);
                }
            }
            ExprKind::Int(_)
            | ExprKind::UInt(_)
            | ExprKind::Float(_)
            | ExprKind::Bool(_)
            | ExprKind::String(_)
            | ExprKind::Char(_)
            | ExprKind::FunctionValue(_)
            | ExprKind::Variable(_) => {}
        }
    }

    fn visit_block(
        block: &Block,
        known_tables: &[String],
        ledger_tables: &HashSet<String>,
        errors: &mut Vec<SqlError>,
    ) {
        for stmt in &block.statements {
            match stmt {
                Stmt::Let { value, .. }
                | Stmt::BindOrAssign { value, .. }
                | Stmt::TupleBindOrAssign { value, .. }
                | Stmt::Expr(value) => visit_expr(value, known_tables, ledger_tables, errors),
                Stmt::ArrayIndexAssign { index, value, .. } => {
                    visit_expr(index, known_tables, ledger_tables, errors);
                    visit_expr(value, known_tables, ledger_tables, errors);
                }
                Stmt::Return { value: Some(v), .. } => {
                    visit_expr(v, known_tables, ledger_tables, errors);
                }
                Stmt::Return { value: None, .. } | Stmt::Break { .. } | Stmt::Continue { .. } => {}
                Stmt::If {
                    condition,
                    then_block,
                    else_block,
                    ..
                } => {
                    visit_expr(condition, known_tables, ledger_tables, errors);
                    visit_block(then_block, known_tables, ledger_tables, errors);
                    if let Some(branch) = else_block {
                        visit_block(branch, known_tables, ledger_tables, errors);
                    }
                }
                Stmt::While {
                    condition, body, ..
                } => {
                    visit_expr(condition, known_tables, ledger_tables, errors);
                    visit_block(body, known_tables, ledger_tables, errors);
                }
                Stmt::For { iterable, body, .. } => {
                    visit_expr(iterable, known_tables, ledger_tables, errors);
                    visit_block(body, known_tables, ledger_tables, errors);
                }
                Stmt::Loop { body, .. }
                | Stmt::Transaction { body, .. }
                | Stmt::Parallel { body, .. } => {
                    visit_block(body, known_tables, ledger_tables, errors);
                }
                Stmt::Match { value, arms, .. } => {
                    visit_expr(value, known_tables, ledger_tables, errors);
                    for arm in arms {
                        if let Some(guard) = &arm.guard {
                            visit_expr(guard, known_tables, ledger_tables, errors);
                        }
                        visit_block(&arm.body, known_tables, ledger_tables, errors);
                    }
                }
            }
        }
    }

    for function in &program.functions {
        visit_block(&function.body, &known_tables, &ledger_tables, errors);
    }
    for test in &program.tests {
        visit_block(&test.body, &known_tables, &ledger_tables, errors);
    }
    for workflow in &program.workflows {
        for hook in &workflow.hooks {
            visit_block(&hook.body, &known_tables, &ledger_tables, errors);
        }
    }
    for form in &program.forms {
        for action in &form.actions {
            let block = Block {
                statements: action.statements.clone(),
                span: action.span,
            };
            visit_block(&block, &known_tables, &ledger_tables, errors);
            if let Some(body) = &action.execute_body {
                visit_block(body, &known_tables, &ledger_tables, errors);
            }
        }
    }
    for crud in &program.cruds {
        for action in &crud.actions {
            let block = Block {
                statements: action.statements.clone(),
                span: action.span,
            };
            visit_block(&block, &known_tables, &ledger_tables, errors);
            if let Some(body) = &action.execute_body {
                visit_block(body, &known_tables, &ledger_tables, errors);
            }
        }
    }
}

fn check_computed_column_sql_writes(program: &zelyra_ast::Program, errors: &mut Vec<SqlError>) {
    let known_tables = program
        .tables
        .iter()
        .map(|table| table.name.clone())
        .collect::<Vec<_>>();
    let computed_mappings = zelyra_ast::build_computed_column_functions(program).1;
    let dependencies = program
        .tables
        .iter()
        .filter_map(|table| {
            let mut affected = table
                .columns
                .iter()
                .filter(|column| column.computed.is_some())
                .map(|column| column.name.to_ascii_lowercase())
                .collect::<HashSet<_>>();
            for mapping in computed_mappings.iter().filter(|mapping| {
                program
                    .tables
                    .get(mapping.table_index)
                    .is_some_and(|item| item.name == table.name)
            }) {
                affected.extend(
                    mapping
                        .input_columns
                        .iter()
                        .map(|name| name.to_ascii_lowercase()),
                );
            }
            (!affected.is_empty()).then(|| (table.name.clone(), affected))
        })
        .collect::<HashMap<_, _>>();
    let computed_fields = program
        .tables
        .iter()
        .filter_map(|table| {
            let fields = table
                .columns
                .iter()
                .filter(|column| column.computed.is_some())
                .map(|column| column.name.to_ascii_lowercase())
                .collect::<HashSet<_>>();
            (!fields.is_empty()).then(|| (table.name.clone(), fields))
        })
        .collect::<HashMap<_, _>>();

    fn check_query_writes(
        query: &str,
        span: Span,
        known_tables: &[String],
        dependencies: &HashMap<String, HashSet<String>>,
        computed_fields: &HashMap<String, HashSet<String>>,
        api_insert_table: Option<&str>,
        errors: &mut Vec<SqlError>,
    ) {
        let (command, accesses) = analyze_table_access(query, known_tables);
        if !matches!(command, Some("INSERT" | "UPDATE")) {
            return;
        }
        let tokens = tokenize(query);
        for access in accesses.iter().filter(|access| {
            matches!(
                access.mode,
                SqlAccessMode::Write | SqlAccessMode::ReadWrite | SqlAccessMode::Unknown
            ) && dependencies.contains_key(&access.table)
        }) {
            let affected = dependencies.get(&access.table).expect("filtered above");
            let writes = if command == Some("INSERT") {
                None
            } else {
                update_assignment_columns(&tokens)
            };
            let safe_api_insert = command == Some("INSERT")
                && api_insert_table == Some(access.table.as_str())
                && computed_fields
                    .get(&access.table)
                    .is_some_and(|fields| insert_binds_computed_fields(&tokens, fields));
            let safe_api_update = command == Some("UPDATE")
                && api_insert_table == Some(access.table.as_str())
                && update_binds_computed_dependencies(&tokens, &access.table, affected);
            let reason = match writes {
                None if command == Some("INSERT") && safe_api_insert => None,
                None if command == Some("INSERT") => Some(
                    "INSERT cannot derive computed columns outside the checked CRUD recomputation path",
                ),
                None => Some("SQL update target is ambiguous for computed-column safety"),
                Some(columns)
                    if columns.iter().any(|column| affected.contains(column))
                        && safe_api_update =>
                {
                    None
                }
                Some(columns) if columns.iter().any(|column| affected.contains(column)) => Some(
                    "SQL cannot modify a computed column or one of its inputs; use the checked CRUD recomputation path",
                ),
                Some(_) => None,
            };
            if let Some(reason) = reason {
                errors.push(sql_error(
                    span,
                    format!("{reason} on table `{}`", access.table),
                ));
            }
        }
    }

    fn visit_expr(
        expression: &Expr,
        known_tables: &[String],
        dependencies: &HashMap<String, HashSet<String>>,
        computed_fields: &HashMap<String, HashSet<String>>,
        api_insert_table: Option<&str>,
        errors: &mut Vec<SqlError>,
    ) {
        match &expression.kind {
            ExprKind::Sql { query, .. } => check_query_writes(
                query,
                expression.span,
                known_tables,
                dependencies,
                computed_fields,
                api_insert_table,
                errors,
            ),
            ExprKind::Array(values) => {
                for value in values {
                    visit_expr(
                        value,
                        known_tables,
                        dependencies,
                        computed_fields,
                        api_insert_table,
                        errors,
                    );
                }
            }
            ExprKind::Map(entries) => {
                for (key, value) in entries {
                    visit_expr(
                        key,
                        known_tables,
                        dependencies,
                        computed_fields,
                        api_insert_table,
                        errors,
                    );
                    visit_expr(
                        value,
                        known_tables,
                        dependencies,
                        computed_fields,
                        api_insert_table,
                        errors,
                    );
                }
            }
            ExprKind::Record { fields, .. } => {
                for (_, value) in fields {
                    visit_expr(
                        value,
                        known_tables,
                        dependencies,
                        computed_fields,
                        api_insert_table,
                        errors,
                    );
                }
            }
            ExprKind::Lambda { body, .. } => visit_expr(
                body,
                known_tables,
                dependencies,
                computed_fields,
                api_insert_table,
                errors,
            ),
            ExprKind::Index { target, index } => {
                visit_expr(
                    target,
                    known_tables,
                    dependencies,
                    computed_fields,
                    api_insert_table,
                    errors,
                );
                visit_expr(
                    index,
                    known_tables,
                    dependencies,
                    computed_fields,
                    api_insert_table,
                    errors,
                );
            }
            ExprKind::Field { target, .. }
            | ExprKind::Unary { expr: target, .. }
            | ExprKind::Await(target)
            | ExprKind::Try(target) => visit_expr(
                target,
                known_tables,
                dependencies,
                computed_fields,
                api_insert_table,
                errors,
            ),
            ExprKind::Call { args, .. } => {
                for argument in args {
                    visit_expr(
                        argument,
                        known_tables,
                        dependencies,
                        computed_fields,
                        api_insert_table,
                        errors,
                    );
                }
            }
            ExprKind::Binary { left, right, .. } => {
                visit_expr(
                    left,
                    known_tables,
                    dependencies,
                    computed_fields,
                    api_insert_table,
                    errors,
                );
                visit_expr(
                    right,
                    known_tables,
                    dependencies,
                    computed_fields,
                    api_insert_table,
                    errors,
                );
            }
            ExprKind::Match { value, arms } => {
                visit_expr(
                    value,
                    known_tables,
                    dependencies,
                    computed_fields,
                    api_insert_table,
                    errors,
                );
                for arm in arms {
                    if let Some(guard) = &arm.guard {
                        visit_expr(
                            guard,
                            known_tables,
                            dependencies,
                            computed_fields,
                            api_insert_table,
                            errors,
                        );
                    }
                    visit_expr(
                        &arm.value,
                        known_tables,
                        dependencies,
                        computed_fields,
                        api_insert_table,
                        errors,
                    );
                }
            }
            ExprKind::Int(_)
            | ExprKind::UInt(_)
            | ExprKind::Float(_)
            | ExprKind::Bool(_)
            | ExprKind::String(_)
            | ExprKind::Char(_)
            | ExprKind::FunctionValue(_)
            | ExprKind::Variable(_) => {}
        }
    }

    fn visit_block(
        block: &Block,
        known_tables: &[String],
        dependencies: &HashMap<String, HashSet<String>>,
        computed_fields: &HashMap<String, HashSet<String>>,
        api_insert_table: Option<&str>,
        errors: &mut Vec<SqlError>,
    ) {
        for statement in &block.statements {
            match statement {
                Stmt::Let { value, .. }
                | Stmt::BindOrAssign { value, .. }
                | Stmt::TupleBindOrAssign { value, .. } => visit_expr(
                    value,
                    known_tables,
                    dependencies,
                    computed_fields,
                    api_insert_table,
                    errors,
                ),
                Stmt::ArrayIndexAssign { index, value, .. } => {
                    visit_expr(
                        index,
                        known_tables,
                        dependencies,
                        computed_fields,
                        api_insert_table,
                        errors,
                    );
                    visit_expr(
                        value,
                        known_tables,
                        dependencies,
                        computed_fields,
                        api_insert_table,
                        errors,
                    );
                }
                Stmt::Expr(expression) => visit_expr(
                    expression,
                    known_tables,
                    dependencies,
                    computed_fields,
                    api_insert_table,
                    errors,
                ),
                Stmt::Return {
                    value: Some(value), ..
                } => visit_expr(
                    value,
                    known_tables,
                    dependencies,
                    computed_fields,
                    api_insert_table,
                    errors,
                ),
                Stmt::If {
                    condition,
                    then_block,
                    else_block,
                    ..
                } => {
                    visit_expr(
                        condition,
                        known_tables,
                        dependencies,
                        computed_fields,
                        api_insert_table,
                        errors,
                    );
                    visit_block(
                        then_block,
                        known_tables,
                        dependencies,
                        computed_fields,
                        api_insert_table,
                        errors,
                    );
                    if let Some(block) = else_block {
                        visit_block(
                            block,
                            known_tables,
                            dependencies,
                            computed_fields,
                            api_insert_table,
                            errors,
                        );
                    }
                }
                Stmt::While {
                    condition,
                    invariants,
                    body,
                    ..
                } => {
                    visit_expr(
                        condition,
                        known_tables,
                        dependencies,
                        computed_fields,
                        api_insert_table,
                        errors,
                    );
                    for invariant in invariants {
                        visit_expr(
                            invariant,
                            known_tables,
                            dependencies,
                            computed_fields,
                            api_insert_table,
                            errors,
                        );
                    }
                    visit_block(
                        body,
                        known_tables,
                        dependencies,
                        computed_fields,
                        api_insert_table,
                        errors,
                    );
                }
                Stmt::For { iterable, body, .. } => {
                    visit_expr(
                        iterable,
                        known_tables,
                        dependencies,
                        computed_fields,
                        api_insert_table,
                        errors,
                    );
                    visit_block(
                        body,
                        known_tables,
                        dependencies,
                        computed_fields,
                        api_insert_table,
                        errors,
                    );
                }
                Stmt::Loop {
                    invariants, body, ..
                } => {
                    for invariant in invariants {
                        visit_expr(
                            invariant,
                            known_tables,
                            dependencies,
                            computed_fields,
                            api_insert_table,
                            errors,
                        );
                    }
                    visit_block(
                        body,
                        known_tables,
                        dependencies,
                        computed_fields,
                        api_insert_table,
                        errors,
                    );
                }
                Stmt::Match { value, arms, .. } => {
                    visit_expr(
                        value,
                        known_tables,
                        dependencies,
                        computed_fields,
                        api_insert_table,
                        errors,
                    );
                    for arm in arms {
                        visit_block(
                            &arm.body,
                            known_tables,
                            dependencies,
                            computed_fields,
                            api_insert_table,
                            errors,
                        );
                    }
                }
                Stmt::Transaction { body, .. } | Stmt::Parallel { body, .. } => visit_block(
                    body,
                    known_tables,
                    dependencies,
                    computed_fields,
                    api_insert_table,
                    errors,
                ),
                Stmt::Return { value: None, .. } | Stmt::Break { .. } | Stmt::Continue { .. } => {}
            }
        }
    }

    for function in &program.functions {
        let api_insert_table = program.apis.iter().find_map(|api| {
            (api.handler.as_deref() == Some(function.name.as_str()))
                .then_some(api.validates_table.as_deref())
                .flatten()
        });
        visit_block(
            &function.body,
            &known_tables,
            &dependencies,
            &computed_fields,
            api_insert_table,
            errors,
        );
    }
    for form in &program.forms {
        for action in &form.actions {
            visit_block(
                &Block {
                    statements: action.statements.clone(),
                    span: action.span,
                },
                &known_tables,
                &dependencies,
                &computed_fields,
                None,
                errors,
            );
        }
    }
    for crud in &program.cruds {
        for action in &crud.actions {
            visit_block(
                &Block {
                    statements: action.statements.clone(),
                    span: action.span,
                },
                &known_tables,
                &dependencies,
                &computed_fields,
                None,
                errors,
            );
        }
    }
    for page in &program.pages {
        for data in &page.data {
            check_query_writes(
                &data.query,
                data.span,
                &known_tables,
                &dependencies,
                &computed_fields,
                None,
                errors,
            );
        }
    }
}

fn check_state_machine_sql_literals(program: &zelyra_ast::Program, errors: &mut Vec<SqlError>) {
    let machines_by_table = program
        .tables
        .iter()
        .filter(|table| !table.state_machines.is_empty())
        .map(|table| {
            let by_column = table
                .state_machines
                .iter()
                .map(|machine| (machine.column.to_ascii_lowercase(), machine))
                .collect::<HashMap<_, _>>();
            (table.name.to_ascii_lowercase(), by_column)
        })
        .collect::<HashMap<_, _>>();
    if machines_by_table.is_empty() {
        return;
    }

    fn validate_literal(
        table: &str,
        machine: &zelyra_ast::TableStateMachineDef,
        literal: &str,
        span: Span,
        errors: &mut Vec<SqlError>,
    ) {
        if !machine.is_valid_state(literal) {
            let valid = machine.states();
            let hint = format_suggestion(suggest_closest_name(literal, valid.iter().copied()));
            errors.push(sql_error(
                span,
                format!(
                    "SQL literal `{literal}` is not a declared state for `{table}.{}` (valid states: {}){hint}",
                    machine.column,
                    valid.join(", ")
                ),
            ));
        }
    }

    fn check_query_states(
        query: &str,
        span: Span,
        machines_by_table: &HashMap<String, HashMap<String, &zelyra_ast::TableStateMachineDef>>,
        errors: &mut Vec<SqlError>,
    ) {
        let tokens = tokenize(query);
        let Some(SqlToken::Word(command)) = tokens.first() else {
            return;
        };
        let command = command.to_ascii_uppercase();
        if command == "INSERT" {
            let Some(into_idx) = tokens.iter().position(
                |token| matches!(token, SqlToken::Word(word) if word.eq_ignore_ascii_case("INTO")),
            ) else {
                return;
            };
            let Some(SqlToken::Word(table_name)) = tokens.get(into_idx + 1) else {
                return;
            };
            let table_key = table_name.to_ascii_lowercase();
            let Some(machines) = machines_by_table.get(&table_key) else {
                return;
            };
            let Some(open_cols) = tokens[into_idx + 1..]
                .iter()
                .position(|token| matches!(token, SqlToken::OpenParen))
                .map(|rel| into_idx + 1 + rel)
            else {
                return;
            };
            let Some(close_cols) = tokens[open_cols + 1..]
                .iter()
                .position(|token| matches!(token, SqlToken::CloseParen))
                .map(|rel| open_cols + 1 + rel)
            else {
                return;
            };
            let columns = tokens[open_cols + 1..close_cols]
                .iter()
                .filter_map(|token| match token {
                    SqlToken::Word(name) => Some(name.to_ascii_lowercase()),
                    _ => None,
                })
                .collect::<Vec<_>>();
            if let Some(values_idx) = tokens[close_cols + 1..]
                .iter()
                .position(
                    |token| matches!(token, SqlToken::Word(word) if word.eq_ignore_ascii_case("VALUES")),
                )
                .map(|rel| close_cols + 1 + rel)
            {
                if matches!(tokens.get(values_idx + 1), Some(SqlToken::OpenParen)) {
                    let mut values = Vec::<Vec<SqlToken>>::new();
                    let mut current = Vec::new();
                    let mut depth = 0_i32;
                    for token in &tokens[values_idx + 2..] {
                        match token {
                            SqlToken::OpenParen => {
                                depth += 1;
                                current.push(token.clone());
                            }
                            SqlToken::CloseParen if depth == 0 => {
                                values.push(std::mem::take(&mut current));
                                break;
                            }
                            SqlToken::CloseParen => {
                                depth -= 1;
                                current.push(token.clone());
                            }
                            SqlToken::Comma if depth == 0 => {
                                values.push(std::mem::take(&mut current));
                            }
                            _ => current.push(token.clone()),
                        }
                    }
                    if values.len() == columns.len() {
                        for (col, val) in columns.iter().zip(&values) {
                            if let (Some(machine), [SqlToken::String(literal)]) =
                                (machines.get(col), val.as_slice())
                            {
                                validate_literal(&table_key, machine, literal, span, errors);
                            }
                        }
                    }
                }
            }
            // Also check `ON DUPLICATE KEY UPDATE col = 'lit'` / `ON CONFLICT ... DO UPDATE SET col = 'lit'`
            let upsert_start = tokens
                .windows(4)
                .position(|window| {
                    matches!(
                        window,
                        [
                            SqlToken::Word(on),
                            SqlToken::Word(dup),
                            SqlToken::Word(key),
                            SqlToken::Word(upd)
                        ] if on.eq_ignore_ascii_case("ON")
                            && dup.eq_ignore_ascii_case("DUPLICATE")
                            && key.eq_ignore_ascii_case("KEY")
                            && upd.eq_ignore_ascii_case("UPDATE")
                    )
                })
                .map(|pos| pos + 4)
                .or_else(|| {
                    tokens
                        .windows(3)
                        .position(|window| {
                            matches!(
                                window,
                                [
                                    SqlToken::Word(do_kw),
                                    SqlToken::Word(upd),
                                    SqlToken::Word(set)
                                ] if do_kw.eq_ignore_ascii_case("DO")
                                    && upd.eq_ignore_ascii_case("UPDATE")
                                    && set.eq_ignore_ascii_case("SET")
                            )
                        })
                        .map(|pos| pos + 3)
                });
            if let Some(start) = upsert_start {
                check_assignment_literals(&tokens[start..], &table_key, machines, span, errors);
            }
        } else if command == "UPDATE" {
            let Some(SqlToken::Word(table_name)) = tokens.get(1) else {
                return;
            };
            let table_key = table_name.to_ascii_lowercase();
            let Some(machines) = machines_by_table.get(&table_key) else {
                return;
            };
            let Some(set_idx) = tokens.iter().position(
                |token| matches!(token, SqlToken::Word(word) if word.eq_ignore_ascii_case("SET")),
            ) else {
                return;
            };
            check_assignment_literals(&tokens[set_idx + 1..], &table_key, machines, span, errors);
        }
    }

    fn check_assignment_literals(
        tokens: &[SqlToken],
        table_key: &str,
        machines: &HashMap<String, &zelyra_ast::TableStateMachineDef>,
        span: Span,
        errors: &mut Vec<SqlError>,
    ) {
        let mut segments = Vec::new();
        let mut current = Vec::new();
        let mut depth = 0_i32;
        for token in tokens {
            match token {
                SqlToken::OpenParen => depth += 1,
                SqlToken::CloseParen => depth -= 1,
                SqlToken::Comma if depth == 0 => {
                    segments.push(std::mem::take(&mut current));
                    continue;
                }
                SqlToken::Word(word)
                    if depth == 0
                        && ["WHERE", "RETURNING", "ORDER", "LIMIT"]
                            .iter()
                            .any(|term| word.eq_ignore_ascii_case(term)) =>
                {
                    break;
                }
                _ => {}
            }
            current.push(token.clone());
        }
        if !current.is_empty() {
            segments.push(current);
        }
        for segment in segments {
            let Some(equal) = segment
                .iter()
                .position(|token| matches!(token, SqlToken::Operator(_)))
            else {
                continue;
            };
            let column_name = match &segment[..equal] {
                [SqlToken::Word(col)] => col.to_ascii_lowercase(),
                [SqlToken::Word(_), SqlToken::Dot, SqlToken::Word(col)] => col.to_ascii_lowercase(),
                _ => continue,
            };
            if let (Some(machine), [SqlToken::String(literal)]) =
                (machines.get(&column_name), &segment[equal + 1..])
            {
                validate_literal(table_key, machine, literal, span, errors);
            }
        }
    }

    fn visit_expr(
        expr: &Expr,
        machines: &HashMap<String, HashMap<String, &zelyra_ast::TableStateMachineDef>>,
        errors: &mut Vec<SqlError>,
    ) {
        match &expr.kind {
            ExprKind::Sql { query, .. } => check_query_states(query, expr.span, machines, errors),
            ExprKind::Array(values) => {
                for value in values {
                    visit_expr(value, machines, errors);
                }
            }
            ExprKind::Map(entries) => {
                for (key, value) in entries {
                    visit_expr(key, machines, errors);
                    visit_expr(value, machines, errors);
                }
            }
            ExprKind::Record { fields, .. } => {
                for (_, value) in fields {
                    visit_expr(value, machines, errors);
                }
            }
            ExprKind::Lambda { body, .. } | ExprKind::Await(body) | ExprKind::Try(body) => {
                visit_expr(body, machines, errors)
            }
            ExprKind::Index { target, index } => {
                visit_expr(target, machines, errors);
                visit_expr(index, machines, errors);
            }
            ExprKind::Field { target, .. } | ExprKind::Unary { expr: target, .. } => {
                visit_expr(target, machines, errors);
            }
            ExprKind::Call { args, .. } => {
                for arg in args {
                    visit_expr(arg, machines, errors);
                }
            }
            ExprKind::Binary { left, right, .. } => {
                visit_expr(left, machines, errors);
                visit_expr(right, machines, errors);
            }
            ExprKind::Match { value, arms } => {
                visit_expr(value, machines, errors);
                for arm in arms {
                    if let Some(guard) = &arm.guard {
                        visit_expr(guard, machines, errors);
                    }
                    visit_expr(&arm.value, machines, errors);
                }
            }
            _ => {}
        }
    }

    fn visit_block(
        block: &Block,
        machines: &HashMap<String, HashMap<String, &zelyra_ast::TableStateMachineDef>>,
        errors: &mut Vec<SqlError>,
    ) {
        for statement in &block.statements {
            match statement {
                Stmt::Let { value, .. }
                | Stmt::BindOrAssign { value, .. }
                | Stmt::TupleBindOrAssign { value, .. }
                | Stmt::Expr(value) => visit_expr(value, machines, errors),
                Stmt::ArrayIndexAssign { index, value, .. } => {
                    visit_expr(index, machines, errors);
                    visit_expr(value, machines, errors);
                }
                Stmt::Return {
                    value: Some(value), ..
                } => visit_expr(value, machines, errors),
                Stmt::If {
                    condition,
                    then_block,
                    else_block,
                    ..
                } => {
                    visit_expr(condition, machines, errors);
                    visit_block(then_block, machines, errors);
                    if let Some(block) = else_block {
                        visit_block(block, machines, errors);
                    }
                }
                Stmt::While {
                    condition, body, ..
                } => {
                    visit_expr(condition, machines, errors);
                    visit_block(body, machines, errors);
                }
                Stmt::For { iterable, body, .. } => {
                    visit_expr(iterable, machines, errors);
                    visit_block(body, machines, errors);
                }
                Stmt::Loop { body, .. }
                | Stmt::Transaction { body, .. }
                | Stmt::Parallel { body, .. } => visit_block(body, machines, errors),
                Stmt::Match { value, arms, .. } => {
                    visit_expr(value, machines, errors);
                    for arm in arms {
                        visit_block(&arm.body, machines, errors);
                    }
                }
                Stmt::Return { value: None, .. } | Stmt::Break { .. } | Stmt::Continue { .. } => {}
            }
        }
    }

    for function in &program.functions {
        visit_block(&function.body, &machines_by_table, errors);
    }
    for form in &program.forms {
        for action in &form.actions {
            visit_block(
                &Block {
                    statements: action.statements.clone(),
                    span: action.span,
                },
                &machines_by_table,
                errors,
            );
            if let Some(body) = &action.execute_body {
                visit_block(body, &machines_by_table, errors);
            }
        }
    }
    for crud in &program.cruds {
        for action in &crud.actions {
            visit_block(
                &Block {
                    statements: action.statements.clone(),
                    span: action.span,
                },
                &machines_by_table,
                errors,
            );
            if let Some(body) = &action.execute_body {
                visit_block(body, &machines_by_table, errors);
            }
        }
    }
}

fn insert_binds_computed_fields(tokens: &[SqlToken], computed_fields: &HashSet<String>) -> bool {
    if !matches!(tokens.first(), Some(SqlToken::Word(word)) if word.eq_ignore_ascii_case("INSERT"))
        || computed_fields.is_empty()
    {
        return false;
    }
    // Upserts can mutate existing rows without flowing through the checked
    // computed-column update path; fail closed for tables with `compute(...)`.
    if has_upsert_clause(tokens) {
        return false;
    }
    let Some(into_index) = tokens.iter().position(
        |token| matches!(token, SqlToken::Word(word) if word.eq_ignore_ascii_case("INTO")),
    ) else {
        return false;
    };
    let Some(open_columns) = tokens[into_index + 1..]
        .iter()
        .position(|token| matches!(token, SqlToken::OpenParen))
        .map(|relative| into_index + 1 + relative)
    else {
        return false;
    };
    let Some(close_columns) = tokens[open_columns + 1..]
        .iter()
        .position(|token| matches!(token, SqlToken::CloseParen))
        .map(|relative| open_columns + 1 + relative)
    else {
        return false;
    };
    let columns = tokens[open_columns + 1..close_columns]
        .iter()
        .filter_map(|token| match token {
            SqlToken::Word(name) => Some(name.to_ascii_lowercase()),
            _ => None,
        })
        .collect::<Vec<_>>();
    if computed_fields
        .iter()
        .any(|field| !columns.iter().any(|column| column == field))
    {
        return false;
    }
    let Some(values_index) = tokens[close_columns + 1..]
        .iter()
        .position(
            |token| matches!(token, SqlToken::Word(word) if word.eq_ignore_ascii_case("VALUES")),
        )
        .map(|relative| close_columns + 1 + relative)
    else {
        return false;
    };
    let Some(SqlToken::OpenParen) = tokens.get(values_index + 1) else {
        return false;
    };
    let mut values = Vec::<Vec<SqlToken>>::new();
    let mut current = Vec::new();
    let mut depth = 0_i32;
    let mut closed = false;
    for token in &tokens[values_index + 2..] {
        match token {
            SqlToken::OpenParen => {
                depth += 1;
                current.push(token.clone());
            }
            SqlToken::CloseParen if depth == 0 => {
                values.push(std::mem::take(&mut current));
                closed = true;
                break;
            }
            SqlToken::CloseParen => {
                depth -= 1;
                current.push(token.clone());
            }
            SqlToken::Comma if depth == 0 => values.push(std::mem::take(&mut current)),
            _ => current.push(token.clone()),
        }
    }
    if !closed || values.len() != columns.len() {
        return false;
    }
    computed_fields.iter().all(|field| {
        let Some(index) = columns.iter().position(|column| column == field) else {
            return false;
        };
        matches!(values.get(index).map(Vec::as_slice), Some([SqlToken::Parameter(name)]) if name.eq_ignore_ascii_case(field))
    })
}

fn update_binds_computed_dependencies(
    tokens: &[SqlToken],
    expected_table: &str,
    affected_columns: &HashSet<String>,
) -> bool {
    if !matches!(tokens.first(), Some(SqlToken::Word(word)) if word.eq_ignore_ascii_case("UPDATE"))
        || !matches!(tokens.get(1), Some(SqlToken::Word(table)) if table.eq_ignore_ascii_case(expected_table))
        || affected_columns.is_empty()
    {
        return false;
    }
    let Some(set_index) = tokens.iter().position(
        |token| matches!(token, SqlToken::Word(word) if word.eq_ignore_ascii_case("SET")),
    ) else {
        return false;
    };
    let mut assignments = HashMap::<String, Vec<SqlToken>>::new();
    let mut segment = Vec::new();
    let mut depth = 0_i32;
    let mut segments = Vec::new();
    for token in &tokens[set_index + 1..] {
        match token {
            SqlToken::OpenParen => depth += 1,
            SqlToken::CloseParen => depth -= 1,
            SqlToken::Comma if depth == 0 => {
                segments.push(std::mem::take(&mut segment));
                continue;
            }
            SqlToken::Word(word)
                if depth == 0
                    && ["WHERE", "RETURNING", "ORDER", "LIMIT"]
                        .iter()
                        .any(|term| word.eq_ignore_ascii_case(term)) =>
            {
                break
            }
            _ => {}
        }
        segment.push(token.clone());
    }
    if !segment.is_empty() {
        segments.push(segment);
    }
    for segment in segments {
        let Some(equal) = segment
            .iter()
            .position(|token| matches!(token, SqlToken::Operator(_)))
        else {
            return false;
        };
        let Some(SqlToken::Word(column)) = segment.get(equal.wrapping_sub(1)) else {
            return false;
        };
        let column = column.to_ascii_lowercase();
        if assignments
            .insert(column, segment[equal + 1..].to_vec())
            .is_some()
        {
            return false;
        }
    }
    affected_columns.iter().all(|column| {
        matches!(assignments.get(column).map(Vec::as_slice), Some([SqlToken::Parameter(name)]) if name.eq_ignore_ascii_case(column))
    })
}

fn update_assignment_columns(tokens: &[SqlToken]) -> Option<HashSet<String>> {
    tokens.first().and_then(|token| match token {
        SqlToken::Word(command) if command.eq_ignore_ascii_case("UPDATE") => Some(()),
        _ => None,
    })?;
    let set_index = tokens.iter().position(
        |token| matches!(token, SqlToken::Word(word) if word.eq_ignore_ascii_case("SET")),
    )?;
    let mut columns = HashSet::new();
    let mut assignment = Vec::new();
    let mut depth = 0_i32;
    let mut segments = Vec::new();
    for token in &tokens[set_index + 1..] {
        match token {
            SqlToken::OpenParen => depth += 1,
            SqlToken::CloseParen => depth -= 1,
            SqlToken::Comma if depth == 0 => {
                segments.push(std::mem::take(&mut assignment));
                continue;
            }
            SqlToken::Word(word)
                if depth == 0
                    && ["WHERE", "RETURNING", "ORDER", "LIMIT"]
                        .iter()
                        .any(|term| word.eq_ignore_ascii_case(term)) =>
            {
                break
            }
            _ => {}
        }
        assignment.push(token.clone());
    }
    if !assignment.is_empty() {
        segments.push(assignment);
    }
    for segment in segments {
        let equal = segment
            .iter()
            .position(|token| matches!(token, SqlToken::Operator(_)))?;
        let target = &segment[..equal];
        let name = match target {
            [SqlToken::Word(column)] => column,
            [SqlToken::Word(_table), SqlToken::Dot, SqlToken::Word(column)] => column,
            _ => return None,
        };
        columns.insert(name.to_ascii_lowercase());
    }
    Some(columns)
}

fn check_block(
    block: &Block,
    schema: &Schema,
    environment: &mut HashMap<String, Type>,
    aliases: &[zelyra_ast::TypeDef],
    errors: &mut Vec<SqlError>,
) {
    for statement in &block.statements {
        for ty in environment.values_mut() {
            *ty = super::resolve_type(ty, aliases);
        }
        match statement {
            Stmt::Let {
                name, ty, value, ..
            } => {
                check_expr(value, schema, environment, aliases, errors);
                environment.insert(name.clone(), ty.clone().unwrap_or_else(|| expr_type(value)));
            }
            Stmt::BindOrAssign { name, value, .. } => {
                check_expr(value, schema, environment, aliases, errors);
                environment.insert(name.clone(), expr_type(value));
            }
            Stmt::ArrayIndexAssign { index, value, .. } => {
                check_expr(index, schema, environment, aliases, errors);
                check_expr(value, schema, environment, aliases, errors);
            }
            Stmt::TupleBindOrAssign { names, value, .. } => {
                check_expr(value, schema, environment, aliases, errors);
                if let Type::Tuple(types) = expr_type(value) {
                    for (name, ty) in names.iter().zip(types) {
                        environment.insert(name.clone(), ty);
                    }
                }
            }
            Stmt::Expr(expression) => check_expr(expression, schema, environment, aliases, errors),
            Stmt::Return { value, .. } => {
                if let Some(value) = value {
                    check_expr(value, schema, environment, aliases, errors);
                }
            }
            Stmt::If {
                condition,
                then_block,
                else_block,
                ..
            } => {
                check_expr(condition, schema, environment, aliases, errors);
                check_block(then_block, schema, environment, aliases, errors);
                if let Some(else_block) = else_block {
                    check_block(else_block, schema, environment, aliases, errors);
                }
            }
            Stmt::While {
                condition,
                invariants,
                body,
                ..
            } => {
                check_expr(condition, schema, environment, aliases, errors);
                for invariant in invariants {
                    check_expr(invariant, schema, environment, aliases, errors);
                }
                check_block(body, schema, environment, aliases, errors);
            }
            Stmt::For { iterable, body, .. } => {
                check_expr(iterable, schema, environment, aliases, errors);
                check_block(body, schema, environment, aliases, errors);
            }
            Stmt::Loop {
                invariants, body, ..
            } => {
                for invariant in invariants {
                    check_expr(invariant, schema, environment, aliases, errors);
                }
                check_block(body, schema, environment, aliases, errors);
            }
            Stmt::Break { .. } | Stmt::Continue { .. } => {}
            Stmt::Match { value, arms, .. } => {
                check_expr(value, schema, environment, aliases, errors);
                for arm in arms {
                    check_block(&arm.body, schema, environment, aliases, errors);
                }
            }
            Stmt::Transaction { body, .. } => {
                check_block(body, schema, environment, aliases, errors);
            }
            Stmt::Parallel { body, .. } => {
                check_block(body, schema, environment, aliases, errors);
            }
        }
    }
}

fn check_expr(
    expression: &Expr,
    schema: &Schema,
    environment: &HashMap<String, Type>,
    aliases: &[zelyra_ast::TypeDef],
    errors: &mut Vec<SqlError>,
) {
    match &expression.kind {
        ExprKind::Sql {
            result_type, query, ..
        } => errors.extend(check_query(
            query,
            &super::resolve_type(result_type, aliases),
            schema,
            environment,
            expression.span,
        )),
        ExprKind::Call { args, .. } => {
            for argument in args {
                check_expr(argument, schema, environment, aliases, errors);
            }
        }
        ExprKind::Unary { expr, .. } => check_expr(expr, schema, environment, aliases, errors),
        ExprKind::Binary { left, right, .. } => {
            check_expr(left, schema, environment, aliases, errors);
            check_expr(right, schema, environment, aliases, errors);
        }
        ExprKind::Array(values) => {
            for value in values {
                check_expr(value, schema, environment, aliases, errors);
            }
        }
        ExprKind::Map(entries) => {
            for (key, value) in entries {
                check_expr(key, schema, environment, aliases, errors);
                check_expr(value, schema, environment, aliases, errors);
            }
        }
        ExprKind::Record { fields, .. } => {
            for (_, value) in fields {
                check_expr(value, schema, environment, aliases, errors);
            }
        }
        ExprKind::Index { target, index } => {
            check_expr(target, schema, environment, aliases, errors);
            check_expr(index, schema, environment, aliases, errors);
        }
        ExprKind::Field { target, .. } => check_expr(target, schema, environment, aliases, errors),
        ExprKind::Lambda { body, .. } => check_expr(body, schema, environment, aliases, errors),
        ExprKind::Await(inner) | ExprKind::Try(inner) => {
            check_expr(inner, schema, environment, aliases, errors)
        }
        ExprKind::Match { value, arms } => {
            check_expr(value, schema, environment, aliases, errors);
            for arm in arms {
                check_expr(&arm.value, schema, environment, aliases, errors);
            }
        }
        ExprKind::Int(_)
        | ExprKind::UInt(_)
        | ExprKind::Float(_)
        | ExprKind::Bool(_)
        | ExprKind::String(_)
        | ExprKind::Char(_)
        | ExprKind::Variable(_)
        | ExprKind::FunctionValue(_) => {}
    }
}

fn expr_type(expression: &Expr) -> Type {
    match &expression.kind {
        ExprKind::Int(_) => Type::Int,
        ExprKind::UInt(_) => Type::UInt,
        ExprKind::Float(_) => Type::Float,
        ExprKind::Bool(_) => Type::Bool,
        ExprKind::String(_) => Type::String,
        ExprKind::Char(_) => Type::Char,
        ExprKind::Array(values) => Type::Array(Box::new(
            values.first().map(expr_type).unwrap_or(Type::Unknown),
        )),
        ExprKind::Map(entries) => Type::Map(
            Box::new(
                entries
                    .first()
                    .map(|(key, _)| expr_type(key))
                    .unwrap_or(Type::Unknown),
            ),
            Box::new(
                entries
                    .first()
                    .map(|(_, value)| expr_type(value))
                    .unwrap_or(Type::Unknown),
            ),
        ),
        ExprKind::Index { .. } => Type::Unknown,
        ExprKind::Record { type_name, .. } => Type::Named(type_name.clone()),
        ExprKind::Lambda { params, body } => Type::Function {
            params: params.iter().map(|param| param.ty.clone()).collect(),
            return_type: Box::new(expr_type(body)),
            capabilities: Vec::new(),
        },
        ExprKind::Field { .. } => Type::Unknown,
        ExprKind::Sql { result_type, .. } => result_type.clone(),
        ExprKind::Variable(_)
        | ExprKind::FunctionValue(_)
        | ExprKind::Call { .. }
        | ExprKind::Unary { .. }
        | ExprKind::Binary { .. } => Type::Unknown,
        ExprKind::Await(inner) => expr_type(inner),
        ExprKind::Try(inner) => match expr_type(inner) {
            Type::Result(ok, _) | Type::Option(ok) => *ok,
            _ => Type::Unknown,
        },
        ExprKind::Match { arms, .. } => arms
            .first()
            .map(|arm| expr_type(&arm.value))
            .unwrap_or(Type::Unknown),
    }
}

fn check_query(
    query: &str,
    result_type: &Type,
    schema: &Schema,
    environment: &HashMap<String, Type>,
    span: Span,
) -> Vec<SqlError> {
    check_query_tokens(&tokenize(query), result_type, schema, environment, span)
}

fn check_query_tokens(
    tokens: &[SqlToken],
    result_type: &Type,
    schema: &Schema,
    environment: &HashMap<String, Type>,
    span: Span,
) -> Vec<SqlError> {
    let mut errors = Vec::new();
    let Some(SqlToken::Word(first_cmd)) = tokens.first() else {
        return vec![sql_error(span, "SQL query must not be empty")];
    };
    let (ctes, main_tokens) = if first_cmd.eq_ignore_ascii_case("WITH") {
        match split_with_ctes(tokens) {
            Ok(split) => split,
            Err(message) => {
                errors.push(sql_error(span, message));
                return errors;
            }
        }
    } else {
        (Vec::new(), tokens)
    };
    let Some(SqlToken::Word(command)) = main_tokens.first() else {
        return vec![sql_error(span, "SQL query must not be empty")];
    };
    let command = command.to_ascii_uppercase();
    if !matches!(command.as_str(), "SELECT" | "INSERT" | "UPDATE" | "DELETE") {
        errors.push(sql_error(
            span,
            format!("unsupported SQL statement `{command}`"),
        ));
        return errors;
    }

    let mut extended_schema = schema.clone();
    let real_table_names = schema
        .tables
        .iter()
        .map(|table| table.name.clone())
        .collect::<HashSet<_>>();
    let mut active_table_names = real_table_names.clone();

    let mut cte_table_maps = Vec::with_capacity(ctes.len());
    for (cte_name, cte_tokens) in &ctes {
        if real_table_names
            .iter()
            .any(|name| name.eq_ignore_ascii_case(cte_name))
        {
            return vec![sql_error(
                span,
                format!("CTE `{cte_name}` shadows a declared table; use a distinct CTE name"),
            )];
        }
        let branches = match split_top_level_union(cte_tokens) {
            Ok(branches) => branches,
            Err(message) => return vec![sql_error(span, message)],
        };
        let mut branch_maps = Vec::new();
        for branch in &branches {
            let tables = query_tables(
                branch,
                &extended_schema,
                &active_table_names,
                span,
                &mut errors,
            );
            check_select_columns(branch, &tables, &extended_schema, span, &mut errors);
            branch_maps.push(tables);
        }
        // A UNION exposes the first SELECT's column names, never a merged
        // namespace from unrelated branches or aliases.
        let cte_tables = branch_maps[0].clone();
        cte_table_maps.extend(branches.iter().copied().zip(branch_maps));
        let raw_projections = select_projections(branches[0]).unwrap_or_default();
        let has_star = raw_projections.iter().any(|proj| {
            matches!(proj.as_slice(), [SqlToken::Star])
                || matches!(
                    proj.as_slice(),
                    [SqlToken::Word(_), SqlToken::Dot, SqlToken::Star]
                )
        });
        let virtual_cols = if has_star {
            cte_tables
                .values()
                .filter_map(|tname| extended_schema.tables.iter().find(|t| &t.name == tname))
                .flat_map(|t| t.columns.iter().cloned())
                .collect::<Vec<_>>()
        } else {
            raw_projections
                .into_iter()
                .filter_map(|proj| projection_name(&proj))
                .map(|col_name| crate::Column {
                    name: col_name.to_ascii_lowercase(),
                    sql_type: "TEXT".into(),
                    nullable: true,
                    primary_key: false,
                    auto: false,
                    unique: false,
                    default: None,
                })
                .collect::<Vec<_>>()
        };
        let cte_lower = cte_name.to_ascii_lowercase();
        active_table_names.insert(cte_lower.clone());
        extended_schema.tables.push(crate::Table {
            name: cte_lower,
            tenant_scope_column: None,
            columns: virtual_cols,
            foreign_keys: Vec::new(),
            indexes: Vec::new(),
            uniques: Vec::new(),
        });
    }

    if command == "SELECT" {
        let branches = match split_top_level_union(main_tokens) {
            Ok(branches) => branches,
            Err(message) => return vec![sql_error(span, message)],
        };
        if branches.len() > 1 {
            for branch in branches {
                errors.extend(check_query_tokens(
                    branch,
                    result_type,
                    &extended_schema,
                    environment,
                    span,
                ));
            }
            // Validate CTE parameters too; main SELECT recursion sees only the
            // already checked virtual CTE schema.
            for (branch, tables) in &cte_table_maps {
                check_parameter_types(
                    branch,
                    tables,
                    &extended_schema,
                    environment,
                    span,
                    &mut errors,
                );
            }
            for token in tokens {
                if let SqlToken::Parameter(name) = token {
                    if !environment.contains_key(name) {
                        errors.push(sql_error(
                            span,
                            format!("SQL parameter `:{name}` is not available in this scope"),
                        ));
                    }
                }
            }
            return errors;
        }
    }
    let tables = query_tables(
        main_tokens,
        &extended_schema,
        &active_table_names,
        span,
        &mut errors,
    );
    for token in tokens {
        let SqlToken::Parameter(name) = token else {
            continue;
        };
        if !environment.contains_key(name) {
            errors.push(sql_error(
                span,
                format!("SQL parameter `:{name}` is not available in this scope"),
            ));
        }
    }
    check_parameter_types(
        main_tokens,
        &tables,
        &extended_schema,
        environment,
        span,
        &mut errors,
    );
    for (branch, tables) in &cte_table_maps {
        check_parameter_types(
            branch,
            tables,
            &extended_schema,
            environment,
            span,
            &mut errors,
        );
    }

    if command == "SELECT" {
        check_select_columns(main_tokens, &tables, &extended_schema, span, &mut errors);
        check_result_mapping(result_type, &real_table_names, span, &mut errors);
    } else {
        if command == "INSERT" {
            check_upsert_clauses(main_tokens, &tables, &extended_schema, span, &mut errors);
        }
        if !matches!(result_type, Type::Unit) {
            errors.push(sql_error(
                span,
                "non-SELECT SQL blocks must use the result type `Unit`",
            ));
        }
    }
    errors
}

fn check_parameter_types(
    tokens: &[SqlToken],
    tables: &HashMap<String, String>,
    schema: &Schema,
    environment: &HashMap<String, Type>,
    span: Span,
    errors: &mut Vec<SqlError>,
) {
    for (index, token) in tokens.iter().enumerate() {
        let SqlToken::Parameter(name) = token else {
            continue;
        };
        let Some(actual) = environment.get(name) else {
            continue;
        };
        let Some((column_name, expected)) = parameter_column_type(tokens, index, tables, schema)
        else {
            continue;
        };
        if !sql_types_compatible(&expected, actual) {
            errors.push(sql_error(span, format!(
                "SQL parameter `:{name}` has type `{actual}`, but column `{column_name}` expects `{expected}`"
            )));
        }
    }
}

struct TableViewProjection<'a> {
    columns: &'a [String],
    row_fields: &'a [String],
}

fn check_tableview_query(
    query: &str,
    result_type: &Type,
    schema: &Schema,
    environment: &HashMap<String, Type>,
    records: &[zelyra_ast::RecordDef],
    projection: TableViewProjection<'_>,
    span: Span,
) -> Vec<SqlError> {
    let mut errors = check_query(query, result_type, schema, environment, span);
    if let Some(record_name) = result_record_name(result_type) {
        if records.iter().any(|record| record.name == record_name) {
            errors.retain(|error| {
                !error.message.contains(&format!(
                    "SQL result type `{record_name}` does not map to a table"
                ))
            });
            if let Some(record) = records.iter().find(|record| record.name == record_name) {
                errors.extend(check_record_projection(
                    query,
                    record,
                    projection.columns,
                    projection.row_fields,
                    schema,
                    span,
                ));
            }
        }
    }
    errors
}

fn result_record_name(result_type: &Type) -> Option<&str> {
    let result_type = match result_type {
        Type::Array(inner) | Type::Option(inner) => inner,
        _ => result_type,
    };
    match result_type {
        Type::Named(name) => Some(name),
        _ => None,
    }
}

fn check_record_projection(
    query: &str,
    record: &zelyra_ast::RecordDef,
    columns: &[String],
    row_fields: &[String],
    schema: &Schema,
    span: Span,
) -> Vec<SqlError> {
    check_record_projection_tokens(&tokenize(query), record, columns, row_fields, schema, span)
}

fn check_record_projection_tokens(
    tokens: &[SqlToken],
    record: &zelyra_ast::RecordDef,
    columns: &[String],
    row_fields: &[String],
    schema: &Schema,
    span: Span,
) -> Vec<SqlError> {
    let mut errors = Vec::new();
    let branches = match split_top_level_union(tokens) {
        Ok(branches) => branches,
        Err(message) => return vec![sql_error(span, message)],
    };
    if branches.len() > 1 {
        for branch in branches {
            errors.extend(check_record_projection_tokens(
                branch, record, columns, row_fields, schema, span,
            ));
        }
        return errors;
    }
    let Some(projections) = select_projections(tokens) else {
        errors.push(sql_error(
            span,
            "tableview struct results require an explicit SELECT projection",
        ));
        return errors;
    };
    let table_names = schema
        .tables
        .iter()
        .map(|table| table.name.clone())
        .collect::<HashSet<_>>();
    let mut table_errors = Vec::new();
    let tables = query_tables(tokens, schema, &table_names, span, &mut table_errors);
    let mut names = HashSet::new();
    for projection in projections {
        let Some(name) = projection_name(&projection) else {
            errors.push(sql_error(
                span,
                "computed tableview result expressions require an explicit AS alias",
            ));
            continue;
        };
        let normalized = name.to_ascii_lowercase();
        if !names.insert(normalized.clone()) {
            errors.push(sql_error(
                span,
                format!("tableview result alias `{name}` is specified more than once"),
            ));
            continue;
        }
        let Some(field) = record
            .fields
            .iter()
            .find(|field| field.name.eq_ignore_ascii_case(&normalized))
        else {
            errors.push(sql_error(
                span,
                format!(
                    "tableview result alias `{name}` is not a field of `{}`",
                    record.name
                ),
            ));
            continue;
        };
        if !columns
            .iter()
            .chain(row_fields.iter())
            .any(|column| column.eq_ignore_ascii_case(&normalized))
        {
            errors.push(sql_error(
                span,
                format!("tableview result alias `{name}` is not declared as a view or row field"),
            ));
            continue;
        }
        let (actual_type, nullable) = projection_type(&projection, &tables, schema);
        if !matches!(actual_type, Type::Unknown)
            && !result_types_compatible(&field.ty, &actual_type)
        {
            errors.push(sql_error(
                span,
                format!(
                    "tableview result field `{name}` expects `{}`, but SQL produces `{actual_type}`",
                    field.ty
                ),
            ));
        }
        if nullable && !matches!(field.ty, Type::Option(_)) {
            errors.push(sql_error(
                span,
                format!("tableview result field `{name}` may be NULL but is not optional"),
            ));
        }
    }
    for column in columns {
        if !names.contains(&column.to_ascii_lowercase()) {
            errors.push(sql_error(
                span,
                format!("tableview column `{column}` is missing from the SQL projection"),
            ));
        }
    }
    for field in row_fields {
        if !names.contains(&field.to_ascii_lowercase()) {
            errors.push(sql_error(
                span,
                format!("tableview row field `{field}` is missing from the SQL projection"),
            ));
        }
    }
    errors
}

fn select_projections(tokens: &[SqlToken]) -> Option<Vec<Vec<SqlToken>>> {
    if !matches!(tokens.first(), Some(SqlToken::Word(word)) if word.eq_ignore_ascii_case("SELECT"))
    {
        return None;
    }
    let mut depth = 0_u32;
    let mut current = Vec::new();
    let mut projections = Vec::new();
    for token in tokens.iter().skip(1) {
        match token {
            SqlToken::OpenParen => depth += 1,
            SqlToken::CloseParen => depth = depth.saturating_sub(1),
            SqlToken::Word(word) if depth == 0 && word.eq_ignore_ascii_case("FROM") => {
                if !current.is_empty() {
                    projections.push(current);
                }
                return (!projections.is_empty()).then_some(projections);
            }
            SqlToken::Comma if depth == 0 => {
                if current.is_empty() {
                    return None;
                }
                projections.push(current);
                current = Vec::new();
                continue;
            }
            _ => {}
        }
        current.push(token.clone());
    }
    None
}

fn projection_name(projection: &[SqlToken]) -> Option<String> {
    let mut depth = 0_u32;
    for index in 0..projection.len() {
        match &projection[index] {
            SqlToken::OpenParen => depth += 1,
            SqlToken::CloseParen => depth = depth.saturating_sub(1),
            SqlToken::Word(word)
                if depth == 0
                    && word.eq_ignore_ascii_case("AS")
                    && matches!(projection.get(index + 1), Some(SqlToken::Word(_))) =>
            {
                if let Some(SqlToken::Word(alias)) = projection.get(index + 1) {
                    return Some(alias.clone());
                }
            }
            _ => {}
        }
    }
    match projection {
        [SqlToken::Word(name)] => Some(name.clone()),
        [SqlToken::Word(_), SqlToken::Dot, SqlToken::Word(name)] => Some(name.clone()),
        _ => None,
    }
}

fn projection_type(
    projection: &[SqlToken],
    tables: &HashMap<String, String>,
    schema: &Schema,
) -> (Type, bool) {
    let expression_end = projection
        .iter()
        .position(|token| matches!(token, SqlToken::Word(word) if word.eq_ignore_ascii_case("AS")))
        .unwrap_or(projection.len());
    let expression = &projection[..expression_end];
    if let Some(SqlToken::Word(function)) = expression.first() {
        if matches!(expression.get(1), Some(SqlToken::OpenParen)) {
            return match function.to_ascii_uppercase().as_str() {
                "COUNT" => (Type::Int, false),
                "ROUND" => {
                    let inner = expression.get(2..expression.len().saturating_sub(1));
                    let (_, nullable) = inner
                        .and_then(|inner| {
                            inner.split(|token| matches!(token, SqlToken::Comma)).next()
                        })
                        .map(|amount| projection_type(amount, tables, schema))
                        .unwrap_or((Type::Unknown, true));
                    (Type::Decimal, nullable)
                }
                "SUM" | "AVG" | "MIN" | "MAX" => {
                    let inner = expression.get(2..expression.len().saturating_sub(1));
                    let (ty, _) = inner
                        .map(|inner| projection_type(inner, tables, schema))
                        .unwrap_or((Type::Unknown, true));
                    (ty, true)
                }
                "COALESCE" | "IFNULL" => {
                    let inner = expression.get(2..expression.len().saturating_sub(1));
                    let (ty, _) = inner
                        .and_then(|inner| {
                            inner
                                .split(|token| matches!(token, SqlToken::Comma))
                                .next()
                                .map(|part| projection_type(part, tables, schema))
                        })
                        .unwrap_or((Type::Unknown, false));
                    (ty, false)
                }
                _ => (Type::Unknown, true),
            };
        }
    }
    if let Some(column) = projection_source_column(expression, tables, schema) {
        return (sql_type_to_type(&column.sql_type), column.nullable);
    }
    if expression
        .iter()
        .any(|token| matches!(token, SqlToken::Operator(_) | SqlToken::Star))
    {
        let mut inferred = Type::Unknown;
        for pair in expression.windows(3) {
            let [SqlToken::Word(table), SqlToken::Dot, SqlToken::Word(_)] = pair else {
                continue;
            };
            let Some(table_name) = tables.get(&table.to_ascii_lowercase()) else {
                continue;
            };
            let Some(SqlToken::Word(column_name)) = pair.get(2) else {
                continue;
            };
            if let Some(column) = schema
                .tables
                .iter()
                .find(|candidate| candidate.name == *table_name)
                .and_then(|candidate| {
                    candidate
                        .columns
                        .iter()
                        .find(|candidate| candidate.name.eq_ignore_ascii_case(column_name))
                })
            {
                let column_type = sql_type_to_type(&column.sql_type);
                if matches!(column_type, Type::Decimal | Type::Float) {
                    inferred = column_type;
                    if matches!(inferred, Type::Decimal) {
                        break;
                    }
                } else if matches!(column_type, Type::Int) && matches!(inferred, Type::Unknown) {
                    inferred = Type::Int;
                }
            }
        }
        if !matches!(inferred, Type::Unknown) {
            return (inferred, false);
        }
    }
    match expression.first() {
        Some(SqlToken::Number) => (Type::Int, false),
        Some(SqlToken::String(_)) => (Type::String, false),
        _ => (Type::Unknown, true),
    }
}

fn projection_source_column<'a>(
    expression: &[SqlToken],
    tables: &HashMap<String, String>,
    schema: &'a Schema,
) -> Option<&'a super::Column> {
    let (table_name, column_name) = match expression {
        [SqlToken::Word(table), SqlToken::Dot, SqlToken::Word(column)] => {
            (tables.get(&table.to_ascii_lowercase())?, column)
        }
        [SqlToken::Word(column)] => (tables.values().next()?, column),
        _ => return None,
    };
    schema
        .tables
        .iter()
        .find(|table| table.name == *table_name)
        .and_then(|table| {
            table
                .columns
                .iter()
                .find(|column| column.name.eq_ignore_ascii_case(column_name))
        })
}

fn result_types_compatible(expected: &Type, actual: &Type) -> bool {
    if matches!(actual, Type::Unknown) || expected == actual {
        return true;
    }
    match expected {
        Type::Named(name) if actual == &Type::Int => name.to_ascii_lowercase().ends_with("id"),
        Type::Named(name) if actual == &Type::String => {
            matches!(name.as_str(), "Email" | "Url" | "Uuid" | "FileRef")
        }
        Type::Option(inner) => result_types_compatible(inner, actual),
        _ => false,
    }
}

fn is_non_table_update_keyword(tokens: &[SqlToken], index: usize) -> bool {
    let prev = index.checked_sub(1).and_then(|pos| tokens.get(pos));
    let prev2 = index.checked_sub(2).and_then(|pos| tokens.get(pos));
    // `SELECT ... FOR UPDATE`, `FOR NO KEY UPDATE`, `ON DUPLICATE KEY UPDATE`,
    // `ON CONFLICT (...) DO UPDATE SET ...`.
    match (prev2, prev) {
        (_, Some(SqlToken::Word(word)))
            if word.eq_ignore_ascii_case("FOR") || word.eq_ignore_ascii_case("DO") =>
        {
            true
        }
        (Some(SqlToken::Word(first)), Some(SqlToken::Word(second)))
            if (first.eq_ignore_ascii_case("DUPLICATE") && second.eq_ignore_ascii_case("KEY"))
                || (first.eq_ignore_ascii_case("NO") && second.eq_ignore_ascii_case("KEY")) =>
        {
            true
        }
        _ => false,
    }
}

fn has_upsert_clause(tokens: &[SqlToken]) -> bool {
    tokens.windows(2).any(|window| match window {
        [SqlToken::Word(first), SqlToken::Word(second)] => {
            (first.eq_ignore_ascii_case("ON") && second.eq_ignore_ascii_case("DUPLICATE"))
                || (first.eq_ignore_ascii_case("ON") && second.eq_ignore_ascii_case("CONFLICT"))
        }
        _ => false,
    })
}

fn suggest_closest_name<'a>(
    input: &str,
    candidates: impl IntoIterator<Item = &'a str>,
) -> Option<&'a str> {
    let needle = input.to_ascii_lowercase();
    let max_distance = if needle.len() <= 3 { 1 } else { 2 };
    let mut best: Option<(usize, &'a str)> = None;
    for candidate in candidates {
        let lower = candidate.to_ascii_lowercase();
        if lower == needle {
            continue;
        }
        let distance = levenshtein_distance(&needle, &lower);
        if distance <= max_distance {
            let replace = match best {
                None => true,
                Some((best_distance, best_name)) => {
                    distance < best_distance || (distance == best_distance && candidate < best_name)
                }
            };
            if replace {
                best = Some((distance, candidate));
            }
        }
    }
    best.map(|(_, name)| name)
}

fn levenshtein_distance(left: &str, right: &str) -> usize {
    let left_chars = left.chars().collect::<Vec<_>>();
    let right_chars = right.chars().collect::<Vec<_>>();
    if left_chars.is_empty() {
        return right_chars.len();
    }
    if right_chars.is_empty() {
        return left_chars.len();
    }
    let mut previous = (0..=right_chars.len()).collect::<Vec<_>>();
    let mut current = vec![0; right_chars.len() + 1];
    for (i, left_char) in left_chars.iter().enumerate() {
        current[0] = i + 1;
        for (j, right_char) in right_chars.iter().enumerate() {
            let cost = usize::from(left_char != right_char);
            current[j + 1] = (previous[j + 1] + 1)
                .min(current[j] + 1)
                .min(previous[j] + cost);
        }
        std::mem::swap(&mut previous, &mut current);
    }
    previous[right_chars.len()]
}

fn format_suggestion(suggestion: Option<&str>) -> String {
    match suggestion {
        Some(name) => format!(" (did you mean `{name}`?)"),
        None => String::new(),
    }
}

fn query_tables(
    tokens: &[SqlToken],
    schema: &Schema,
    table_names: &HashSet<String>,
    span: Span,
    errors: &mut Vec<SqlError>,
) -> HashMap<String, String> {
    let mut tables = HashMap::new();
    for index in 0..tokens.len() {
        let SqlToken::Word(keyword) = &tokens[index] else {
            continue;
        };
        let upper = keyword.to_ascii_uppercase();
        if !matches!(upper.as_str(), "FROM" | "JOIN" | "INTO" | "UPDATE") {
            continue;
        }
        if upper == "UPDATE" && is_non_table_update_keyword(tokens, index) {
            continue;
        }
        let Some(SqlToken::Word(table_name)) = tokens.get(index + 1) else {
            continue;
        };
        let normalized = table_name.to_ascii_lowercase();
        if !table_names.contains(&normalized) {
            let hint = format_suggestion(suggest_closest_name(
                table_name,
                table_names.iter().map(String::as_str),
            ));
            errors.push(sql_error(
                span,
                format!("table `{table_name}` does not exist in the Zelyra schema{hint}"),
            ));
            continue;
        }
        tables.insert(normalized.clone(), normalized.clone());
        if let Some(SqlToken::Word(alias)) = tokens.get(index + 2) {
            if !sql_keyword(alias) {
                tables.insert(alias.to_ascii_lowercase(), normalized);
            }
        }
    }
    if tables.is_empty() && !schema.tables.is_empty() {
        errors.push(sql_error(span, "SQL query does not reference a table"));
    }
    tables
}

fn check_upsert_clauses(
    tokens: &[SqlToken],
    tables: &HashMap<String, String>,
    schema: &Schema,
    span: Span,
    errors: &mut Vec<SqlError>,
) {
    let target_table_name =
        tokens
            .iter()
            .enumerate()
            .find_map(|(index, token)| match (token, tokens.get(index + 1)) {
                (SqlToken::Word(word), Some(SqlToken::Word(name)))
                    if word.eq_ignore_ascii_case("INTO") =>
                {
                    let lower = name.to_ascii_lowercase();
                    tables.get(&lower).cloned()
                }
                _ => None,
            });
    let Some(target_table_name) = target_table_name else {
        return;
    };
    let Some(target_table) = schema
        .tables
        .iter()
        .find(|table| table.name == target_table_name)
    else {
        return;
    };
    let known_columns = target_table
        .columns
        .iter()
        .map(|column| column.name.as_str())
        .collect::<Vec<_>>();
    let check_column = |name: &str, context: &str, errors: &mut Vec<SqlError>| {
        let lower = name.to_ascii_lowercase();
        if !target_table
            .columns
            .iter()
            .any(|column| column.name == lower)
        {
            let hint = format_suggestion(suggest_closest_name(name, known_columns.iter().copied()));
            errors.push(sql_error(
                span,
                format!(
                    "{context} column `{name}` does not exist on table `{}`{hint}",
                    target_table.name
                ),
            ));
        }
    };

    // MariaDB / MySQL: `ON DUPLICATE KEY UPDATE col = expr, ...`
    if let Some(dup_start) = tokens.windows(4).position(|window| {
        matches!(
            window,
            [
                SqlToken::Word(on),
                SqlToken::Word(duplicate),
                SqlToken::Word(key),
                SqlToken::Word(update),
            ] if on.eq_ignore_ascii_case("ON")
                && duplicate.eq_ignore_ascii_case("DUPLICATE")
                && key.eq_ignore_ascii_case("KEY")
                && update.eq_ignore_ascii_case("UPDATE")
        )
    }) {
        check_upsert_assignments(&tokens[dup_start + 4..], &check_column, errors);
        return;
    }

    // PostgreSQL / SQLite: `ON CONFLICT [(col, ...)] DO UPDATE SET col = expr, ...` or `DO NOTHING`
    if let Some(conflict_start) = tokens.windows(2).position(|window| {
        matches!(
            window,
            [SqlToken::Word(on), SqlToken::Word(conflict)]
                if on.eq_ignore_ascii_case("ON") && conflict.eq_ignore_ascii_case("CONFLICT")
        )
    }) {
        let mut cursor = conflict_start + 2;
        if matches!(tokens.get(cursor), Some(SqlToken::OpenParen)) {
            cursor += 1;
            let mut depth = 1_u32;
            while cursor < tokens.len() && depth > 0 {
                match &tokens[cursor] {
                    SqlToken::OpenParen => depth += 1,
                    SqlToken::CloseParen => depth -= 1,
                    SqlToken::Word(column)
                        if depth == 1
                            && !sql_keyword(column)
                            && !matches!(tokens.get(cursor + 1), Some(SqlToken::OpenParen)) =>
                    {
                        check_column(column, "ON CONFLICT target", errors);
                    }
                    _ => {}
                }
                cursor += 1;
            }
        }
        if let Some(set_rel) = tokens[cursor..].windows(3).position(|window| {
            matches!(
                window,
                [
                    SqlToken::Word(do_kw),
                    SqlToken::Word(update_kw),
                    SqlToken::Word(set_kw),
                ] if do_kw.eq_ignore_ascii_case("DO")
                    && update_kw.eq_ignore_ascii_case("UPDATE")
                    && set_kw.eq_ignore_ascii_case("SET")
            )
        }) {
            check_upsert_assignments(&tokens[cursor + set_rel + 3..], &check_column, errors);
        }
    }
}

fn check_upsert_assignments(
    tokens: &[SqlToken],
    check_column: &dyn Fn(&str, &str, &mut Vec<SqlError>),
    errors: &mut Vec<SqlError>,
) {
    let mut segments = Vec::new();
    let mut current = Vec::new();
    let mut depth = 0_u32;
    for token in tokens {
        match token {
            SqlToken::OpenParen => depth += 1,
            SqlToken::CloseParen => depth = depth.saturating_sub(1),
            SqlToken::Comma if depth == 0 => {
                segments.push(std::mem::take(&mut current));
                continue;
            }
            SqlToken::Word(word)
                if depth == 0
                    && (word.eq_ignore_ascii_case("WHERE")
                        || word.eq_ignore_ascii_case("RETURNING")) =>
            {
                break;
            }
            _ => {}
        }
        current.push(token.clone());
    }
    if !current.is_empty() {
        segments.push(current);
    }

    for segment in segments {
        let Some(equal) = segment
            .iter()
            .position(|token| matches!(token, SqlToken::Operator(_)))
        else {
            continue;
        };
        let target = &segment[..equal];
        match target {
            [SqlToken::Word(column)] => check_column(column, "upsert assignment", errors),
            [SqlToken::Word(_table), SqlToken::Dot, SqlToken::Word(column)] => {
                check_column(column, "upsert assignment", errors)
            }
            _ => {}
        }
        let rhs = &segment[equal + 1..];
        // Validate `VALUES(col)` and `EXCLUDED.col` references on the RHS.
        for index in 0..rhs.len() {
            if let (
                Some(SqlToken::Word(func)),
                Some(SqlToken::OpenParen),
                Some(SqlToken::Word(col)),
                Some(SqlToken::CloseParen),
            ) = (
                rhs.get(index),
                rhs.get(index + 1),
                rhs.get(index + 2),
                rhs.get(index + 3),
            ) {
                if func.eq_ignore_ascii_case("VALUES") {
                    check_column(col, "VALUES()", errors);
                }
            }
            if let (
                Some(SqlToken::Word(qualifier)),
                Some(SqlToken::Dot),
                Some(SqlToken::Word(col)),
            ) = (rhs.get(index), rhs.get(index + 1), rhs.get(index + 2))
            {
                if qualifier.eq_ignore_ascii_case("EXCLUDED") {
                    check_column(col, "EXCLUDED", errors);
                }
            }
        }
    }
}

fn check_select_columns(
    tokens: &[SqlToken],
    tables: &HashMap<String, String>,
    schema: &Schema,
    span: Span,
    errors: &mut Vec<SqlError>,
) {
    for index in 0..tokens.len() {
        let SqlToken::Word(word) = &tokens[index] else {
            continue;
        };
        let lower = word.to_ascii_lowercase();
        if sql_keyword(word)
            || is_group_concat_separator(tokens, index)
            || is_timestampdiff_unit(tokens, index)
            || tables.contains_key(&lower)
        {
            continue;
        }
        if matches!(tokens.get(index + 1), Some(SqlToken::OpenParen)) {
            continue;
        }
        if matches!(tokens.get(index + 1), Some(SqlToken::Dot)) {
            continue;
        }
        let qualified_table = if index >= 2 && matches!(tokens.get(index - 1), Some(SqlToken::Dot))
        {
            match tokens.get(index - 2) {
                Some(SqlToken::Word(alias)) => tables.get(&alias.to_ascii_lowercase()),
                _ => None,
            }
        } else {
            None
        };
        if matches!(tokens.get(index - 1), Some(SqlToken::Dot)) && qualified_table.is_none() {
            errors.push(sql_error(
                span,
                format!("table alias for column `{word}` does not exist"),
            ));
            continue;
        }
        let exists = if let Some(table_name) = qualified_table {
            schema
                .tables
                .iter()
                .find(|table| table.name == *table_name)
                .is_some_and(|table| table.columns.iter().any(|column| column.name == lower))
        } else {
            tables.values().any(|table_name| {
                schema
                    .tables
                    .iter()
                    .find(|table| table.name == *table_name)
                    .is_some_and(|table| table.columns.iter().any(|column| column.name == lower))
            })
        };
        if !exists && !is_sql_alias(tokens, index) {
            let candidate_columns = if let Some(table_name) = qualified_table {
                schema
                    .tables
                    .iter()
                    .find(|table| table.name == *table_name)
                    .map(|table| {
                        table
                            .columns
                            .iter()
                            .map(|column| column.name.as_str())
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default()
            } else {
                tables
                    .values()
                    .flat_map(|table_name| {
                        schema
                            .tables
                            .iter()
                            .find(|table| table.name == *table_name)
                            .into_iter()
                            .flat_map(|table| {
                                table.columns.iter().map(|column| column.name.as_str())
                            })
                    })
                    .collect::<Vec<_>>()
            };
            let hint = format_suggestion(suggest_closest_name(word, candidate_columns));
            errors.push(sql_error(
                span,
                format!("column `{word}` does not exist in the referenced tables{hint}"),
            ));
        }
    }
}

/// MariaDB/MySQL TIMESTAMPDIFF takes its first argument from a fixed set of
/// unit keywords. They are syntax only in this exact function-argument
/// position; elsewhere they remain ordinary identifiers subject to checks.
fn is_timestampdiff_unit(tokens: &[SqlToken], index: usize) -> bool {
    let Some(SqlToken::Word(unit)) = tokens.get(index) else {
        return false;
    };
    if !matches!(
        unit.to_ascii_uppercase().as_str(),
        "MICROSECOND"
            | "SECOND"
            | "MINUTE"
            | "HOUR"
            | "DAY"
            | "WEEK"
            | "MONTH"
            | "QUARTER"
            | "YEAR"
    ) {
        return false;
    }
    matches!(tokens.get(index.wrapping_sub(1)), Some(SqlToken::OpenParen))
        && matches!(tokens.get(index.wrapping_sub(2)), Some(SqlToken::Word(name)) if name.eq_ignore_ascii_case("TIMESTAMPDIFF"))
}

/// `SEPARATOR` is a clause keyword in MariaDB/MySQL's GROUP_CONCAT syntax,
/// rather than a column reference. Keep it contextual so a real column named
/// `separator` elsewhere in a query is still checked against the schema.
fn is_group_concat_separator(tokens: &[SqlToken], index: usize) -> bool {
    if !matches!(tokens.get(index), Some(SqlToken::Word(word)) if word.eq_ignore_ascii_case("SEPARATOR"))
        || !matches!(tokens.get(index + 1), Some(SqlToken::String(_)))
    {
        return false;
    }

    for (start, token) in tokens.iter().enumerate().take(index) {
        if !matches!(token, SqlToken::Word(word) if word.eq_ignore_ascii_case("GROUP_CONCAT"))
            || !matches!(tokens.get(start + 1), Some(SqlToken::OpenParen))
        {
            continue;
        }

        let mut depth = 1_u32;
        for nested in start + 2..=index {
            match tokens.get(nested) {
                Some(SqlToken::OpenParen) => depth += 1,
                Some(SqlToken::CloseParen) => depth = depth.saturating_sub(1),
                _ => {}
            }
            if depth == 0 {
                break;
            }
            if nested == index {
                return true;
            }
        }
    }
    false
}

fn check_result_mapping(
    result_type: &Type,
    table_names: &HashSet<String>,
    span: Span,
    errors: &mut Vec<SqlError>,
) {
    match result_type {
        Type::Array(inner) | Type::Option(inner) => {
            check_result_mapping(inner, table_names, span, errors)
        }
        Type::Named(name) => {
            if table_for_type(name, table_names).is_none() {
                errors.push(sql_error(
                    span,
                    format!("SQL result type `{name}` does not map to a table"),
                ));
            }
        }
        Type::Unit => errors.push(sql_error(span, "SELECT SQL blocks require a result type")),
        _ => {}
    }
}

fn parameter_column_type(
    tokens: &[SqlToken],
    parameter_index: usize,
    tables: &HashMap<String, String>,
    schema: &Schema,
) -> Option<(String, Type)> {
    if parameter_index < 2
        || !matches!(tokens.get(parameter_index - 1), Some(SqlToken::Operator(_)))
    {
        return None;
    }
    let column_index = parameter_index - 2;
    let SqlToken::Word(column_name) = tokens.get(column_index)? else {
        return None;
    };
    let lower_column = column_name.to_ascii_lowercase();
    let table = if column_index >= 2 && matches!(tokens.get(column_index - 1), Some(SqlToken::Dot))
    {
        match tokens.get(column_index - 2) {
            Some(SqlToken::Word(alias)) => tables.get(&alias.to_ascii_lowercase()),
            _ => None,
        }
    } else {
        None
    };
    let column = if let Some(table_name) = table {
        schema
            .tables
            .iter()
            .find(|table| table.name == *table_name)
            .and_then(|table| {
                table
                    .columns
                    .iter()
                    .find(|column| column.name == lower_column)
            })
    } else {
        tables.values().find_map(|table_name| {
            schema
                .tables
                .iter()
                .find(|table| table.name == *table_name)
                .and_then(|table| {
                    table
                        .columns
                        .iter()
                        .find(|column| column.name == lower_column)
                })
        })
    }?;
    Some((column.name.clone(), sql_type_to_type(&column.sql_type)))
}

fn sql_type_to_type(sql_type: &str) -> Type {
    let upper = sql_type.to_ascii_uppercase();
    if matches!(upper.as_str(), "JSON" | "JSONB") {
        Type::Json
    } else if upper.contains("CHAR") || upper.contains("TEXT") || upper.contains("CLOB") {
        Type::String
    } else if upper.contains("BOOL") {
        Type::Bool
    } else if upper.contains("REAL") || upper.contains("DOUBLE") || upper.contains("FLOAT") {
        Type::Float
    } else if matches!(upper.as_str(), "DECIMAL(20,0)" | "NUMERIC(20,0)") {
        Type::UInt
    } else if upper.contains("DECIMAL") || upper.contains("NUMERIC") {
        Type::Decimal
    } else if upper == "DATE" {
        Type::Date
    } else if upper == "TIME" || upper.starts_with("TIME(") {
        Type::Time
    } else if upper.contains("TIMESTAMP") || upper.contains("DATETIME") {
        Type::Timestamp
    } else {
        Type::Int
    }
}

fn form_parameter_type(
    ty: &Type,
    definitions: &[zelyra_ast::TypeDef],
    visiting: &mut HashSet<String>,
) -> Type {
    match ty {
        Type::Named(name) if name == "Money" => Type::Decimal,
        Type::Named(name) if visiting.insert(name.clone()) => {
            let resolved = definitions
                .iter()
                .find(|definition| definition.name == *name)
                .map(|definition| form_parameter_type(&definition.target, definitions, visiting))
                .unwrap_or_else(|| ty.clone());
            visiting.remove(name);
            resolved
        }
        Type::Option(inner) => {
            Type::Option(Box::new(form_parameter_type(inner, definitions, visiting)))
        }
        _ => ty.clone(),
    }
}

fn sql_types_compatible(expected: &Type, actual: &Type) -> bool {
    if matches!(actual, Type::Unknown) || expected == actual {
        return true;
    }
    match actual {
        Type::Named(name) if expected == &Type::Int => {
            name.to_ascii_lowercase().ends_with("id")
                || !matches!(
                    name.as_str(),
                    "Email" | "Url" | "Uuid" | "Money" | "FileRef"
                )
        }
        Type::Named(name) if expected == &Type::String => {
            matches!(name.as_str(), "Email" | "Url" | "Uuid" | "FileRef")
        }
        Type::Option(inner) => sql_types_compatible(expected, inner),
        _ => false,
    }
}

fn is_sql_alias(tokens: &[SqlToken], index: usize) -> bool {
    index > 0
        && matches!(tokens.get(index - 1), Some(SqlToken::Word(word)) if word.eq_ignore_ascii_case("AS"))
}

fn sql_keyword(value: &str) -> bool {
    matches!(
        value.to_ascii_uppercase().as_str(),
        "SELECT"
            | "FROM"
            | "WHERE"
            | "ORDER"
            | "BY"
            | "GROUP"
            | "HAVING"
            | "LIMIT"
            | "OFFSET"
            | "ASC"
            | "DESC"
            | "AS"
            | "AND"
            | "OR"
            | "NOT"
            | "NULL"
            | "IS"
            | "IN"
            | "LIKE"
            | "BETWEEN"
            | "JOIN"
            | "LEFT"
            | "RIGHT"
            | "INNER"
            | "OUTER"
            | "CROSS"
            | "ON"
            | "INSERT"
            | "INTO"
            | "VALUES"
            | "UPDATE"
            | "SET"
            | "DELETE"
            | "RETURNING"
            | "DISTINCT"
            | "TRUE"
            | "FALSE"
            | "CASE"
            | "WHEN"
            | "THEN"
            | "ELSE"
            | "END"
            | "FOR"
            | "NOWAIT"
            | "SKIP"
            | "LOCKED"
            | "SHARE"
            | "LOCK"
            | "MODE"
            | "OF"
            | "NO"
            | "KEY"
            | "DUPLICATE"
            | "CONFLICT"
            | "DO"
            | "NOTHING"
            | "EXCLUDED"
            | "USING"
            | "UNION"
            | "ALL"
            | "EXCEPT"
            | "INTERSECT"
            | "EXISTS"
            | "ANY"
            | "SOME"
            | "NULLS"
            | "WITH"
            | "RECURSIVE"
            | "FIRST"
            | "LAST"
            | "ILIKE"
            | "COLLATE"
            | "OVER"
            | "PARTITION"
    )
}

fn tokenize(query: &str) -> Vec<SqlToken> {
    let bytes = query.as_bytes();
    let mut tokens = Vec::new();
    let mut index = 0;
    while index < bytes.len() {
        let byte = bytes[index];
        if byte.is_ascii_whitespace() {
            index += 1;
            continue;
        }
        if byte == b'-' && bytes.get(index + 1) == Some(&b'-') {
            index += 2;
            while index < bytes.len() && bytes[index] != b'\n' {
                index += 1;
            }
            continue;
        }
        if byte.is_ascii_alphabetic() || byte == b'_' {
            let start = index;
            index += 1;
            while index < bytes.len()
                && (bytes[index].is_ascii_alphanumeric() || bytes[index] == b'_')
            {
                index += 1;
            }
            tokens.push(SqlToken::Word(query[start..index].into()));
            continue;
        }
        if byte == b':' {
            index += 1;
            let start = index;
            while index < bytes.len()
                && (bytes[index].is_ascii_alphanumeric() || bytes[index] == b'_')
            {
                index += 1;
            }
            if start < index {
                tokens.push(SqlToken::Parameter(query[start..index].into()));
            }
            continue;
        }
        if byte == b'`' || byte == b'[' {
            let closing_quote = if byte == b'`' { b'`' } else { b']' };
            let content_start = index + 1;
            index += 1;
            while index < bytes.len() && bytes[index] != closing_quote {
                index += 1;
            }
            let content_end = index;
            if index < bytes.len() {
                index += 1;
            }
            tokens.push(SqlToken::Word(query[content_start..content_end].to_owned()));
            continue;
        }
        if byte.is_ascii_digit() {
            index += 1;
            while index < bytes.len() && (bytes[index].is_ascii_digit() || bytes[index] == b'.') {
                index += 1;
            }
            tokens.push(SqlToken::Number);
            continue;
        }
        if byte == b'\'' || byte == b'"' {
            let quote = byte;
            index += 1;
            let mut literal = String::new();
            while index < bytes.len() {
                if bytes[index] == quote {
                    if bytes.get(index + 1) == Some(&quote) {
                        literal.push(quote as char);
                        index += 2;
                    } else {
                        index += 1;
                        break;
                    }
                } else {
                    let ch = query[index..].chars().next().unwrap();
                    literal.push(ch);
                    index += ch.len_utf8();
                }
            }
            tokens.push(SqlToken::String(literal));
            continue;
        }
        if matches!(byte, b'!' | b'<' | b'>' | b'|') {
            if byte == b'<'
                && bytes.get(index + 1) == Some(&b'=')
                && bytes.get(index + 2) == Some(&b'>')
            {
                tokens.push(SqlToken::Operator("<=>".into()));
                index += 3;
                continue;
            }
            if let Some(&next) = bytes.get(index + 1) {
                let two = match (byte, next) {
                    (b'!', b'=') => Some("!="),
                    (b'<', b'>') => Some("<>"),
                    (b'<', b'=') => Some("<="),
                    (b'>', b'=') => Some(">="),
                    (b'|', b'|') => Some("||"),
                    _ => None,
                };
                if let Some(op) = two {
                    tokens.push(SqlToken::Operator(op.into()));
                    index += 2;
                    continue;
                }
            }
        }
        let token = match byte {
            b'*' => SqlToken::Star,
            b',' => SqlToken::Comma,
            b'.' => SqlToken::Dot,
            b'(' => SqlToken::OpenParen,
            b')' => SqlToken::CloseParen,
            _ => SqlToken::Operator((byte as char).to_string()),
        };
        tokens.push(token);
        index += 1;
    }
    tokens
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TenantScopeRequirement {
    pub table: String,
    pub column: String,
    pub tenant_type: Type,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TenantJoinKind {
    From,
    Inner,
    Left,
}

struct TenantTableRef {
    table: String,
    qualifier: String,
    join_kind: TenantJoinKind,
    on_tokens: Vec<SqlToken>,
}

/// Verifies that a read-only SQL `SELECT` touching one or more `tenant_scope`
/// tables enforces conjunctive (top-level `AND`, never `OR`/`NOT`) equality
/// filters `<qualifier>.<tenant_col> = :<param>` on EVERY referenced
/// tenant-scoped table occurrence, bound to one shared parameter whose nominal
/// type matches every table's declared `tenant_scope` type.
///
/// Returns:
/// - `Ok(None)` if the query does not reference any table in `tenant_tables`.
/// - `Ok(Some(param_name))` if the query is a verified tenant-isolated `SELECT`.
/// - `Err(reason)` fail-closed on any write, subquery, recursive CTE,
///   parenthesized set operation, `INTERSECT`/`EXCEPT`,
///   quoted/schema-qualified table, unsupported join, missing/`OR`-weakened
///   predicate, multi-tenant parameter mismatch, or wrong nominal type.
pub fn verify_tenant_scoped_select(
    query: &str,
    tenant_tables: &[TenantScopeRequirement],
    param_types: Option<&HashMap<String, Type>>,
) -> Result<Option<String>, String> {
    verify_tenant_scoped_inner(query, tenant_tables, param_types, false)
}

/// Verify a read-only public-token page query. Every scoped table must use the
/// token-resolved tenant parameter, and the token target table's primary key
/// must be directly constrained by the token-resolved record parameter.
pub fn verify_public_token_page_select(
    query: &str,
    tenant_tables: &[TenantScopeRequirement],
    target_table: &str,
    target_id_column: &str,
    param_types: &HashMap<String, Type>,
) -> Result<(), String> {
    if tokenize(query).iter().any(|token| {
        matches!(token, SqlToken::Word(word)
        if matches!(word.to_ascii_uppercase().as_str(), "UNION" | "INTERSECT" | "EXCEPT"))
    }) {
        return Err("set operations are not supported in public token page queries".into());
    }
    let bound_tenant = verify_tenant_scoped_select(query, tenant_tables, Some(param_types))?;
    if bound_tenant.as_deref() != Some("public_tenant_id") {
        return Err(
            "public token page query must bind tenant isolation to `:public_tenant_id`".into(),
        );
    }
    let known_tables = tenant_tables
        .iter()
        .map(|requirement| requirement.table.clone())
        .collect::<Vec<_>>();
    let (operation, accesses) = analyze_table_access(query, &known_tables);
    if !operation.is_some_and(|operation| operation.eq_ignore_ascii_case("SELECT"))
        || !accesses.iter().any(|access| {
            access.table.eq_ignore_ascii_case(target_table) && access.mode == SqlAccessMode::Read
        })
    {
        return Err(
            "public token page query must SELECT from its configured token target table".into(),
        );
    }
    if accesses.iter().any(|access| {
        !tenant_tables
            .iter()
            .any(|requirement| requirement.table.eq_ignore_ascii_case(&access.table))
    }) {
        return Err("public token page queries may read only declared tenant-scoped tables".into());
    }
    let tokens = tokenize(query);
    let Some(where_index) = tokens.iter().position(
        |token| matches!(token, SqlToken::Word(word) if word.eq_ignore_ascii_case("WHERE")),
    ) else {
        return Err(
            "public token page query must constrain the token target record in WHERE".into(),
        );
    };
    let where_tokens = &tokens[where_index + 1..];
    let where_end = where_tokens
        .iter()
        .position(|token| {
            matches!(token, SqlToken::Word(word) if matches!(word.to_ascii_uppercase().as_str(), "GROUP" | "HAVING" | "ORDER" | "LIMIT" | "OFFSET" | "FOR" | "LOCK"))
        })
        .unwrap_or(where_tokens.len());
    let equalities = extract_conjunctive_tenant_equalities(&where_tokens[..where_end], None);
    if !equalities.iter().any(|(qualifier, column, parameter)| {
        qualifier.eq_ignore_ascii_case(target_table)
            && column.eq_ignore_ascii_case(target_id_column)
            && parameter == "public_record_id"
    }) {
        return Err(format!(
            "public token page query must include the conjunctive predicate `{}.{} = :public_record_id`",
            target_table, target_id_column
        ));
    }
    Ok(())
}

/// Extended fail-closed tenant SQL algebra verifier (`1.7.0`).
///
/// Accepts:
/// - `SELECT` and non-recursive `WITH` CTEs with `INNER`/`LEFT [OUTER] JOIN`,
///   `GROUP BY`, `HAVING`, and top-level `UNION`/`UNION ALL` with a separate
///   isolation proof for each branch (rejects `WITH RECURSIVE`, subqueries,
///   `RIGHT`/`FULL`/`CROSS` joins, quoted/schema-qualified identifiers).
/// - Single-table tenant-safe `UPDATE`, `DELETE`, and single- or multi-row
///   `VALUES` `INSERT` in `program.functions` bound to a matching nominal
///   `TenantId` parameter.
pub fn verify_tenant_scoped_sql(
    query: &str,
    tenant_tables: &[TenantScopeRequirement],
    param_types: Option<&HashMap<String, Type>>,
) -> Result<Option<String>, String> {
    verify_tenant_scoped_inner(query, tenant_tables, param_types, true)
}

/// Verify the narrow page query used to list a signed-in user's active tenant
/// memberships. It must join the configured membership table directly to its
/// tenant table, bind the membership `user_id` to the server-injected
/// `:user_id`, and require `active = true`. Aliases, extra tables, subqueries,
/// and additional predicates are intentionally unsupported here.
pub fn verify_session_membership_page_select(
    query: &str,
    membership_table: &str,
    tenant_table: &str,
) -> Result<(), String> {
    let known_tables = vec![membership_table.to_owned(), tenant_table.to_owned()];
    let (operation, accesses) = analyze_table_access(query, &known_tables);
    if !operation.is_some_and(|operation| operation.eq_ignore_ascii_case("SELECT")) {
        return Err("session membership page data must be a read-only SELECT".into());
    }
    if accesses.len() != 2
        || accesses.iter().any(|access| {
            access.mode != SqlAccessMode::Read
                || access.table.is_empty()
                || !known_tables
                    .iter()
                    .any(|table| table.eq_ignore_ascii_case(&access.table))
        })
        || !accesses
            .iter()
            .any(|access| access.table.eq_ignore_ascii_case(membership_table))
        || !accesses
            .iter()
            .any(|access| access.table.eq_ignore_ascii_case(tenant_table))
    {
        return Err(
            "session membership page data may read only the membership and tenant tables".into(),
        );
    }
    if has_quoted_identifier_outside_strings(query) {
        return Err("quoted identifiers are not supported in session membership page data".into());
    }

    let tokens = tokenize(query);
    reject_nested_subqueries_or_set_ops(&tokens, false)?;
    let direct_inner_join = [
        vec![
            SqlToken::Word("FROM".into()),
            SqlToken::Word(membership_table.into()),
            SqlToken::Word("INNER".into()),
            SqlToken::Word("JOIN".into()),
            SqlToken::Word(tenant_table.into()),
            SqlToken::Word("ON".into()),
            SqlToken::Word(tenant_table.into()),
            SqlToken::Dot,
            SqlToken::Word("id".into()),
            SqlToken::Operator("=".into()),
            SqlToken::Word(membership_table.into()),
            SqlToken::Dot,
            SqlToken::Word("tenant_id".into()),
        ],
        vec![
            SqlToken::Word("FROM".into()),
            SqlToken::Word(membership_table.into()),
            SqlToken::Word("JOIN".into()),
            SqlToken::Word(tenant_table.into()),
            SqlToken::Word("ON".into()),
            SqlToken::Word(tenant_table.into()),
            SqlToken::Dot,
            SqlToken::Word("id".into()),
            SqlToken::Operator("=".into()),
            SqlToken::Word(membership_table.into()),
            SqlToken::Dot,
            SqlToken::Word("tenant_id".into()),
        ],
    ]
    .iter()
    .any(|sequence| {
        tokens.windows(sequence.len()).any(|window| {
            window
                .iter()
                .zip(sequence)
                .all(|(found, expected)| match (found, expected) {
                    (SqlToken::Word(found), SqlToken::Word(expected)) => {
                        found.eq_ignore_ascii_case(expected)
                    }
                    _ => found == expected,
                })
        })
    });
    let reverse_join = [
        vec![
            SqlToken::Word("FROM".into()),
            SqlToken::Word(membership_table.into()),
            SqlToken::Word("INNER".into()),
            SqlToken::Word("JOIN".into()),
            SqlToken::Word(tenant_table.into()),
            SqlToken::Word("ON".into()),
            SqlToken::Word(membership_table.into()),
            SqlToken::Dot,
            SqlToken::Word("tenant_id".into()),
            SqlToken::Operator("=".into()),
            SqlToken::Word(tenant_table.into()),
            SqlToken::Dot,
            SqlToken::Word("id".into()),
        ],
        vec![
            SqlToken::Word("FROM".into()),
            SqlToken::Word(membership_table.into()),
            SqlToken::Word("JOIN".into()),
            SqlToken::Word(tenant_table.into()),
            SqlToken::Word("ON".into()),
            SqlToken::Word(membership_table.into()),
            SqlToken::Dot,
            SqlToken::Word("tenant_id".into()),
            SqlToken::Operator("=".into()),
            SqlToken::Word(tenant_table.into()),
            SqlToken::Dot,
            SqlToken::Word("id".into()),
        ],
    ]
    .iter()
    .any(|sequence| {
        tokens.windows(sequence.len()).any(|window| {
            window
                .iter()
                .zip(sequence)
                .all(|(found, expected)| match (found, expected) {
                    (SqlToken::Word(found), SqlToken::Word(expected)) => {
                        found.eq_ignore_ascii_case(expected)
                    }
                    _ => found == expected,
                })
        })
    });
    if !direct_inner_join && !reverse_join {
        return Err(format!(
            "session membership query must join `{membership_table}.tenant_id` to `{tenant_table}.id`"
        ));
    }

    let where_index = tokens
        .iter()
        .position(
            |token| matches!(token, SqlToken::Word(word) if word.eq_ignore_ascii_case("WHERE")),
        )
        .ok_or_else(|| "session membership query requires a WHERE clause".to_owned())?;
    let where_end = tokens[where_index + 1..]
        .iter()
        .position(|token| {
            matches!(token, SqlToken::Word(word) if ["GROUP", "ORDER", "LIMIT", "OFFSET", "FOR", "LOCK"].iter().any(|clause| word.eq_ignore_ascii_case(clause)))
        })
        .map_or(tokens.len(), |offset| where_index + 1 + offset);
    let predicate = &tokens[where_index + 1..where_end];
    let mut conjuncts = Vec::new();
    let mut start = 0;
    for (index, token) in predicate.iter().enumerate() {
        if matches!(token, SqlToken::Word(word) if word.eq_ignore_ascii_case("AND")) {
            conjuncts.push(&predicate[start..index]);
            start = index + 1;
        }
        if matches!(token, SqlToken::Word(word) if word.eq_ignore_ascii_case("OR") || word.eq_ignore_ascii_case("NOT"))
            || matches!(token, SqlToken::OpenParen | SqlToken::CloseParen)
        {
            return Err("session membership filters must use simple conjunctive predicates".into());
        }
    }
    conjuncts.push(&predicate[start..]);
    let user_filter = |term: &[SqlToken]| {
        matches!(term,
            [SqlToken::Word(table), SqlToken::Dot, SqlToken::Word(column), SqlToken::Operator(op), SqlToken::Parameter(param)]
                if table.eq_ignore_ascii_case(membership_table)
                    && column.eq_ignore_ascii_case("user_id")
                    && op == "="
                    && param == "user_id")
            || matches!(term,
                [SqlToken::Parameter(param), SqlToken::Operator(op), SqlToken::Word(table), SqlToken::Dot, SqlToken::Word(column)]
                    if table.eq_ignore_ascii_case(membership_table)
                        && column.eq_ignore_ascii_case("user_id")
                        && op == "="
                        && param == "user_id")
    };
    let active_filter = |term: &[SqlToken]| {
        matches!(term,
            [SqlToken::Word(table), SqlToken::Dot, SqlToken::Word(column), SqlToken::Operator(op), SqlToken::Word(value)]
                if table.eq_ignore_ascii_case(membership_table)
                    && column.eq_ignore_ascii_case("active")
                    && op == "="
                    && value.eq_ignore_ascii_case("true"))
            || matches!(term,
                [SqlToken::Word(value), SqlToken::Operator(op), SqlToken::Word(table), SqlToken::Dot, SqlToken::Word(column)]
                    if table.eq_ignore_ascii_case(membership_table)
                        && column.eq_ignore_ascii_case("active")
                        && op == "="
                        && value.eq_ignore_ascii_case("true"))
    };
    if conjuncts.len() != 2
        || !conjuncts.iter().any(|term| user_filter(term))
        || !conjuncts.iter().any(|term| active_filter(term))
    {
        return Err(
            "session membership query must require `user_id = :user_id` and `active = true`".into(),
        );
    }
    let param_types = HashMap::from([("user_id".into(), Type::Int)]);
    verify_tenant_scoped_select(
        query,
        &[TenantScopeRequirement {
            table: membership_table.into(),
            column: "user_id".into(),
            tenant_type: Type::Int,
        }],
        Some(&param_types),
    )?;
    Ok(())
}

fn verify_tenant_scoped_inner(
    query: &str,
    tenant_tables: &[TenantScopeRequirement],
    param_types: Option<&HashMap<String, Type>>,
    allow_writes: bool,
) -> Result<Option<String>, String> {
    if tenant_tables.is_empty() {
        return Ok(None);
    }
    let known = tenant_tables
        .iter()
        .map(|req| req.table.clone())
        .collect::<Vec<_>>();
    let (operation, accesses) = analyze_table_access(query, &known);
    if operation.is_none() {
        return Err("SQL form cannot be verified against declared tenant scopes".into());
    }
    if accesses.iter().any(|access| access.table.is_empty()) {
        return Err("quoted SQL table references cannot be verified against tenant scopes".into());
    }
    let touches_scoped = accesses.iter().any(|access| {
        tenant_tables
            .iter()
            .any(|req| req.table.eq_ignore_ascii_case(&access.table))
    });
    if !touches_scoped {
        return Ok(None);
    }
    if has_quoted_identifier_outside_strings(query) {
        return Err("quoted SQL identifiers cannot be verified in tenant-scoped queries".into());
    }
    let tokens = tokenize(query);
    let (ctes, main_tokens) = split_with_ctes(&tokens)?;
    let Some(SqlToken::Word(first)) = main_tokens.first() else {
        return Err("only `SELECT` queries may access tenant-scoped tables in custom SQL".into());
    };
    let upper = first.to_ascii_uppercase();
    if upper == "SELECT" {
        let mut allowed_ctes = HashSet::new();
        let mut bound_param: Option<String> = None;
        for (cte_name, cte_tokens) in &ctes {
            let cte_bound =
                verify_tenant_select_tokens(cte_tokens, tenant_tables, param_types, &allowed_ctes)?;
            merge_bound_tenant_param(&mut bound_param, cte_bound)?;
            allowed_ctes.insert(cte_name.to_ascii_lowercase());
        }
        let main_bound =
            verify_tenant_select_tokens(main_tokens, tenant_tables, param_types, &allowed_ctes)?;
        merge_bound_tenant_param(&mut bound_param, main_bound)?;
        return Ok(bound_param);
    }
    if !allow_writes || !ctes.is_empty() {
        return Err(
            "only read-only `SELECT` (or non-recursive `WITH ... SELECT`) queries are allowed in this tenant SQL context".into(),
        );
    }
    match upper.as_str() {
        "UPDATE" => verify_tenant_update_tokens(main_tokens, tenant_tables, param_types),
        "DELETE" => verify_tenant_delete_tokens(main_tokens, tenant_tables, param_types),
        "INSERT" => verify_tenant_insert_tokens(main_tokens, tenant_tables, param_types),
        _ => Err("unsupported SQL command in verified tenant-scoped SQL".into()),
    }
}

fn merge_bound_tenant_param(
    bound_param: &mut Option<String>,
    incoming: Option<String>,
) -> Result<(), String> {
    let Some(chosen) = incoming else {
        return Ok(());
    };
    if let Some(previous) = bound_param {
        if previous != &chosen {
            return Err(format!(
                "all tenant-scoped tables in one SQL query must bind the same tenant parameter (found `:{previous}` and `:{chosen}`)"
            ));
        }
    } else {
        *bound_param = Some(chosen);
    }
    Ok(())
}

fn verify_nominal_tenant_param(
    table_name: &str,
    chosen: &str,
    requirement: &TenantScopeRequirement,
    param_types: Option<&HashMap<String, Type>>,
) -> Result<(), String> {
    if let Some(params) = param_types {
        let Some(actual_ty) = params.get(chosen) else {
            return Err(format!(
                "tenant parameter `:{chosen}` used for `{table_name}` must be a function parameter of nominal type `{}`",
                requirement.tenant_type
            ));
        };
        if actual_ty != &requirement.tenant_type {
            return Err(format!(
                "tenant parameter `:{chosen}` for `{table_name}` must have nominal type `{}`, found `{actual_ty}`",
                requirement.tenant_type
            ));
        }
    }
    Ok(())
}

fn reject_nested_subqueries_or_set_ops(
    tokens: &[SqlToken],
    allow_leading_into: bool,
) -> Result<(), String> {
    let mut depth = 0isize;
    for (idx, token) in tokens.iter().enumerate() {
        match token {
            SqlToken::OpenParen => depth += 1,
            SqlToken::CloseParen => {
                depth -= 1;
                if depth < 0 {
                    return Err("unbalanced parentheses in tenant-scoped SQL query".into());
                }
            }
            SqlToken::Operator(op) if op == ";" => {
                return Err("multi-statement SQL is not allowed in tenant-scoped queries".into());
            }
            SqlToken::Word(word) => {
                let upper = word.to_ascii_uppercase();
                if idx > 0 && upper == "SELECT" {
                    return Err("subqueries are not allowed in verified tenant-scoped SQL".into());
                }
                if allow_leading_into && idx == 1 && upper == "INTO" {
                    continue;
                }
                if matches!(
                    upper.as_str(),
                    "UNION" | "INTERSECT" | "EXCEPT" | "WITH" | "INTO" | "NATURAL" | "USING"
                ) {
                    return Err(format!(
                        "`{upper}` is not supported in verified tenant-scoped SQL"
                    ));
                }
            }
            _ => {}
        }
    }
    if depth != 0 {
        return Err("unbalanced parentheses in tenant-scoped SQL query".into());
    }
    Ok(())
}

/// Split only the set algebra whose isolation proof we support. Never strip
/// parentheses: that would erase subquery/precedence boundaries. Individual
/// branches still pass through the existing fail-closed SELECT verifier.
fn split_top_level_union(tokens: &[SqlToken]) -> Result<Vec<&[SqlToken]>, String> {
    let mut branches = Vec::new();
    let mut depth = 0usize;
    let mut start = 0usize;
    let mut index = 0usize;
    while index < tokens.len() {
        match &tokens[index] {
            SqlToken::OpenParen => depth += 1,
            SqlToken::CloseParen => {
                depth = depth
                    .checked_sub(1)
                    .ok_or("unbalanced parentheses in SQL")?;
            }
            SqlToken::Word(word) if word.eq_ignore_ascii_case("UNION") => {
                if depth != 0 {
                    return Err(
                        "parenthesized set operations are not supported in checked SQL".into(),
                    );
                }
                branches.push(&tokens[start..index]);
                index += 1;
                if matches!(tokens.get(index), Some(SqlToken::Word(word)) if word.eq_ignore_ascii_case("ALL"))
                {
                    index += 1;
                }
                start = index;
                continue;
            }
            SqlToken::Word(word)
                if word.eq_ignore_ascii_case("INTERSECT")
                    || word.eq_ignore_ascii_case("EXCEPT") =>
            {
                return Err(format!(
                    "`{word}` is not supported in checked SQL set operations"
                ));
            }
            _ => {}
        }
        index += 1;
    }
    if depth != 0 {
        return Err("unbalanced parentheses in SQL".into());
    }
    branches.push(&tokens[start..]);
    if branches.len() > 1 && branches.iter().any(|branch|
        !matches!(branch.first(), Some(SqlToken::Word(word)) if word.eq_ignore_ascii_case("SELECT"))) {
        return Err("each UNION branch must be an unparenthesized SELECT; only UNION and UNION ALL are supported".into());
    }
    Ok(branches)
}

fn verify_tenant_select_tokens(
    tokens: &[SqlToken],
    tenant_tables: &[TenantScopeRequirement],
    param_types: Option<&HashMap<String, Type>>,
    allowed_ctes: &HashSet<String>,
) -> Result<Option<String>, String> {
    let mut bound = None;
    for branch in split_top_level_union(tokens)? {
        let incoming =
            verify_tenant_single_select_tokens(branch, tenant_tables, param_types, allowed_ctes)?;
        merge_bound_tenant_param(&mut bound, incoming)?;
    }
    Ok(bound)
}

fn verify_tenant_single_select_tokens(
    tokens: &[SqlToken],
    tenant_tables: &[TenantScopeRequirement],
    param_types: Option<&HashMap<String, Type>>,
    allowed_ctes: &HashSet<String>,
) -> Result<Option<String>, String> {
    let Some(SqlToken::Word(first)) = tokens.first() else {
        return Err("only `SELECT` queries may access tenant-scoped tables in custom SQL".into());
    };
    if !first.eq_ignore_ascii_case("SELECT") {
        return Err(
            "only read-only `SELECT` queries may access tenant-scoped tables in custom SQL".into(),
        );
    }
    reject_nested_subqueries_or_set_ops(tokens, false)?;

    // Locate top-level FROM clause.
    let mut from_pos = None;
    let mut depth = 0isize;
    for (idx, token) in tokens.iter().enumerate() {
        match token {
            SqlToken::OpenParen => depth += 1,
            SqlToken::CloseParen => depth -= 1,
            SqlToken::Word(word) if depth == 0 && word.eq_ignore_ascii_case("FROM") => {
                from_pos = Some(idx);
                break;
            }
            _ => {}
        }
    }
    let Some(from_idx) = from_pos else {
        return Err("tenant-scoped `SELECT` must contain a top-level `FROM` clause".into());
    };

    let is_post_from_clause = |word: &str| {
        matches!(
            word.to_ascii_uppercase().as_str(),
            "WHERE" | "GROUP" | "HAVING" | "ORDER" | "LIMIT" | "OFFSET" | "FOR" | "LOCK"
        )
    };
    let is_join_starter = |word: &str| {
        matches!(
            word.to_ascii_uppercase().as_str(),
            "JOIN" | "INNER" | "LEFT" | "RIGHT" | "FULL" | "CROSS" | "OUTER" | "STRAIGHT_JOIN"
        )
    };
    let is_non_alias_keyword = |word: &str| {
        is_post_from_clause(word)
            || is_join_starter(word)
            || word.eq_ignore_ascii_case("ON")
            || word.eq_ignore_ascii_case("SET")
    };

    let parse_table_and_alias = |pos: &mut usize| -> Result<(String, String), String> {
        let Some(SqlToken::Word(table_name)) = tokens.get(*pos) else {
            return Err("expected table name in tenant-scoped `FROM`/`JOIN` clause".into());
        };
        *pos += 1;
        if matches!(tokens.get(*pos), Some(SqlToken::Dot)) {
            return Err(
                "schema-qualified table names are not allowed in verified tenant-scoped SQL".into(),
            );
        }
        let mut qualifier = table_name.clone();
        if let Some(SqlToken::Word(next)) = tokens.get(*pos) {
            if next.eq_ignore_ascii_case("AS") {
                *pos += 1;
                let Some(SqlToken::Word(alias)) = tokens.get(*pos) else {
                    return Err("expected table alias after `AS`".into());
                };
                qualifier = alias.clone();
                *pos += 1;
            } else if !is_non_alias_keyword(next.as_str()) {
                qualifier = next.clone();
                *pos += 1;
            }
        }
        Ok((table_name.clone(), qualifier))
    };

    let mut pos = from_idx + 1;
    let mut table_refs = Vec::new();
    let (first_table, first_qualifier) = parse_table_and_alias(&mut pos)?;
    table_refs.push(TenantTableRef {
        table: first_table,
        qualifier: first_qualifier,
        join_kind: TenantJoinKind::From,
        on_tokens: Vec::new(),
    });

    while pos < tokens.len() {
        match &tokens[pos] {
            SqlToken::Comma => {
                return Err(
                    "implicit comma joins are not allowed in verified tenant-scoped SQL; use explicit `INNER JOIN ... ON` or `LEFT JOIN ... ON`".into(),
                );
            }
            SqlToken::Word(word) if is_post_from_clause(word.as_str()) => break,
            SqlToken::Word(word) if is_join_starter(word.as_str()) => {
                let upper = word.to_ascii_uppercase();
                let join_kind = match upper.as_str() {
                    "JOIN" => {
                        pos += 1;
                        TenantJoinKind::Inner
                    }
                    "INNER" => {
                        pos += 1;
                        if !matches!(tokens.get(pos), Some(SqlToken::Word(w)) if w.eq_ignore_ascii_case("JOIN"))
                        {
                            return Err("expected `JOIN` after `INNER`".into());
                        }
                        pos += 1;
                        TenantJoinKind::Inner
                    }
                    "LEFT" => {
                        pos += 1;
                        if matches!(tokens.get(pos), Some(SqlToken::Word(w)) if w.eq_ignore_ascii_case("OUTER"))
                        {
                            pos += 1;
                        }
                        if !matches!(tokens.get(pos), Some(SqlToken::Word(w)) if w.eq_ignore_ascii_case("JOIN"))
                        {
                            return Err("expected `JOIN` after `LEFT`".into());
                        }
                        pos += 1;
                        TenantJoinKind::Left
                    }
                    other => {
                        return Err(format!(
                            "`{other}` joins are not allowed in verified tenant-scoped SQL; use `INNER JOIN` or `LEFT JOIN`"
                        ));
                    }
                };
                let (table_name, qualifier) = parse_table_and_alias(&mut pos)?;
                if !matches!(tokens.get(pos), Some(SqlToken::Word(w)) if w.eq_ignore_ascii_case("ON"))
                {
                    return Err(format!(
                        "`JOIN {table_name}` must specify an explicit `ON` predicate in verified tenant-scoped SQL"
                    ));
                }
                pos += 1;
                let on_start = pos;
                let mut on_depth = 0isize;
                while pos < tokens.len() {
                    match &tokens[pos] {
                        SqlToken::OpenParen => on_depth += 1,
                        SqlToken::CloseParen => on_depth -= 1,
                        SqlToken::Word(w)
                            if on_depth == 0
                                && (is_join_starter(w.as_str())
                                    || is_post_from_clause(w.as_str())) =>
                        {
                            break;
                        }
                        _ => {}
                    }
                    pos += 1;
                }
                table_refs.push(TenantTableRef {
                    table: table_name,
                    qualifier,
                    join_kind,
                    on_tokens: tokens[on_start..pos].to_vec(),
                });
            }
            _ => {
                return Err(
                    "unexpected token in `FROM`/`JOIN` clause of tenant-scoped SQL query".into(),
                );
            }
        }
    }

    // Collect top-level WHERE clause tokens if present.
    let mut where_tokens = Vec::new();
    if matches!(tokens.get(pos), Some(SqlToken::Word(w)) if w.eq_ignore_ascii_case("WHERE")) {
        pos += 1;
        let where_start = pos;
        let mut w_depth = 0isize;
        while pos < tokens.len() {
            match &tokens[pos] {
                SqlToken::OpenParen => w_depth += 1,
                SqlToken::CloseParen => w_depth -= 1,
                SqlToken::Word(w)
                    if w_depth == 0
                        && matches!(
                            w.to_ascii_uppercase().as_str(),
                            "GROUP" | "HAVING" | "ORDER" | "LIMIT" | "OFFSET" | "FOR" | "LOCK"
                        ) =>
                {
                    break;
                }
                _ => {}
            }
            pos += 1;
        }
        where_tokens = tokens[where_start..pos].to_vec();
    }

    // Ensure every table qualifier is unique to avoid ambiguous column resolution.
    let mut seen_qualifiers = HashSet::new();
    for table_ref in &table_refs {
        if !seen_qualifiers.insert(table_ref.qualifier.to_ascii_lowercase()) {
            return Err(format!(
                "duplicate table qualifier `{}` in tenant-scoped SQL query; assign distinct aliases",
                table_ref.qualifier
            ));
        }
    }

    let single_table_qualifier =
        (table_refs.len() == 1).then_some(table_refs[0].qualifier.as_str());
    let where_equalities =
        extract_conjunctive_tenant_equalities(&where_tokens, single_table_qualifier);

    let mut bound_param: Option<String> = None;
    for table_ref in &table_refs {
        if allowed_ctes.contains(&table_ref.table.to_ascii_lowercase()) {
            continue;
        }
        let Some(requirement) = tenant_tables
            .iter()
            .find(|req| req.table.eq_ignore_ascii_case(&table_ref.table))
        else {
            continue;
        };
        let on_equalities = extract_conjunctive_tenant_equalities(&table_ref.on_tokens, None);
        let candidate_equalities: Vec<&(String, String, String)> = match table_ref.join_kind {
            TenantJoinKind::Left => on_equalities.iter().collect(),
            TenantJoinKind::From | TenantJoinKind::Inner => where_equalities
                .iter()
                .chain(on_equalities.iter())
                .collect(),
        };
        let matching_params: Vec<&str> = candidate_equalities
            .into_iter()
            .filter(|(qualifier, column, _)| {
                qualifier.eq_ignore_ascii_case(&table_ref.qualifier)
                    && column.eq_ignore_ascii_case(&requirement.column)
            })
            .map(|(_, _, param)| param.as_str())
            .collect();
        if matching_params.is_empty() {
            let location = match table_ref.join_kind {
                TenantJoinKind::Left => "in its `LEFT JOIN ... ON` clause",
                TenantJoinKind::From | TenantJoinKind::Inner => {
                    "in a top-level conjunctive `WHERE` or `INNER JOIN ... ON` clause"
                }
            };
            return Err(format!(
                "tenant-scoped table `{}` (as `{}`) is missing required conjunctive `{}.{} = :<tenant_param>` filter {location}",
                table_ref.table, table_ref.qualifier, table_ref.qualifier, requirement.column
            ));
        }
        let chosen = matching_params[0];
        verify_nominal_tenant_param(&table_ref.table, chosen, requirement, param_types)?;
        merge_bound_tenant_param(&mut bound_param, Some(chosen.to_owned()))?;
    }

    Ok(bound_param)
}

fn verify_tenant_update_tokens(
    tokens: &[SqlToken],
    tenant_tables: &[TenantScopeRequirement],
    param_types: Option<&HashMap<String, Type>>,
) -> Result<Option<String>, String> {
    reject_nested_subqueries_or_set_ops(tokens, false)?;
    if tokens
        .iter()
        .any(|t| matches!(t, SqlToken::Word(w) if w.eq_ignore_ascii_case("JOIN")))
    {
        return Err("joined `UPDATE` statements cannot be verified against tenant scopes".into());
    }
    let Some(SqlToken::Word(table_name)) = tokens.get(1) else {
        return Err("expected table name in tenant-scoped `UPDATE`".into());
    };
    if matches!(tokens.get(2), Some(SqlToken::Dot)) {
        return Err("schema-qualified table names are not allowed in tenant-scoped SQL".into());
    }
    let Some(requirement) = tenant_tables
        .iter()
        .find(|req| req.table.eq_ignore_ascii_case(table_name))
    else {
        return Ok(None);
    };
    let mut pos = 2usize;
    let mut qualifier = table_name.clone();
    if let Some(SqlToken::Word(next)) = tokens.get(pos) {
        if next.eq_ignore_ascii_case("AS") {
            pos += 1;
            let Some(SqlToken::Word(alias)) = tokens.get(pos) else {
                return Err("expected alias after `AS` in tenant-scoped `UPDATE`".into());
            };
            qualifier = alias.clone();
            pos += 1;
        } else if !next.eq_ignore_ascii_case("SET") {
            qualifier = next.clone();
            pos += 1;
        }
    }
    if !matches!(tokens.get(pos), Some(SqlToken::Word(w)) if w.eq_ignore_ascii_case("SET")) {
        return Err("expected `SET` in tenant-scoped `UPDATE`".into());
    }
    pos += 1;
    let set_start = pos;
    let mut where_pos = None;
    let mut depth = 0isize;
    while pos < tokens.len() {
        match &tokens[pos] {
            SqlToken::OpenParen => depth += 1,
            SqlToken::CloseParen => depth -= 1,
            SqlToken::Word(w) if depth == 0 && w.eq_ignore_ascii_case("WHERE") => {
                where_pos = Some(pos);
                break;
            }
            _ => {}
        }
        pos += 1;
    }
    let Some(where_idx) = where_pos else {
        return Err(format!(
            "tenant-scoped `UPDATE` on `{}` requires a conjunctive `WHERE {} = :<tenant_param>` filter",
            requirement.table, requirement.column
        ));
    };
    // Ensure SET does not modify the tenant column itself.
    let set_tokens = &tokens[set_start..where_idx];
    let mut s_depth = 0isize;
    let mut stmt_start = 0usize;
    for idx in 0..=set_tokens.len() {
        let is_sep = idx == set_tokens.len()
            || (s_depth == 0 && matches!(set_tokens.get(idx), Some(SqlToken::Comma)));
        if let Some(SqlToken::OpenParen) = set_tokens.get(idx) {
            s_depth += 1;
        } else if let Some(SqlToken::CloseParen) = set_tokens.get(idx) {
            s_depth -= 1;
        }
        if is_sep {
            let assign = &set_tokens[stmt_start..idx];
            let lhs_col = match assign {
                [SqlToken::Word(_), SqlToken::Dot, SqlToken::Word(col), SqlToken::Operator(op), ..]
                    if op == "=" =>
                {
                    Some(col.as_str())
                }
                [SqlToken::Word(col), SqlToken::Operator(op), ..] if op == "=" => {
                    Some(col.as_str())
                }
                _ => None,
            };
            if lhs_col.is_some_and(|col| col.eq_ignore_ascii_case(&requirement.column)) {
                return Err(format!(
                    "tenant-scoped `UPDATE` on `{}` cannot modify tenant column `{}`",
                    requirement.table, requirement.column
                ));
            }
            stmt_start = idx + 1;
        }
    }

    let where_slice = &tokens[where_idx + 1..];
    let equalities = extract_conjunctive_tenant_equalities(where_slice, Some(&qualifier));
    let Some((_, _, chosen)) = equalities.iter().find(|(q, col, _)| {
        q.eq_ignore_ascii_case(&qualifier) && col.eq_ignore_ascii_case(&requirement.column)
    }) else {
        return Err(format!(
            "tenant-scoped `UPDATE` on `{}` is missing required conjunctive `{}.{} = :<tenant_param>` filter in `WHERE`",
            requirement.table, qualifier, requirement.column
        ));
    };
    verify_nominal_tenant_param(&requirement.table, chosen, requirement, param_types)?;
    Ok(Some(chosen.clone()))
}

fn verify_tenant_delete_tokens(
    tokens: &[SqlToken],
    tenant_tables: &[TenantScopeRequirement],
    param_types: Option<&HashMap<String, Type>>,
) -> Result<Option<String>, String> {
    reject_nested_subqueries_or_set_ops(tokens, false)?;
    if tokens
        .iter()
        .any(|t| matches!(t, SqlToken::Word(w) if w.eq_ignore_ascii_case("JOIN")))
    {
        return Err("joined `DELETE` statements cannot be verified against tenant scopes".into());
    }
    if !matches!(tokens.get(1), Some(SqlToken::Word(w)) if w.eq_ignore_ascii_case("FROM")) {
        return Err("expected `FROM` in tenant-scoped `DELETE`".into());
    }
    let Some(SqlToken::Word(table_name)) = tokens.get(2) else {
        return Err("expected table name in tenant-scoped `DELETE`".into());
    };
    if matches!(tokens.get(3), Some(SqlToken::Dot)) {
        return Err("schema-qualified table names are not allowed in tenant-scoped SQL".into());
    }
    let Some(requirement) = tenant_tables
        .iter()
        .find(|req| req.table.eq_ignore_ascii_case(table_name))
    else {
        return Ok(None);
    };
    let mut pos = 3usize;
    let mut qualifier = table_name.clone();
    if let Some(SqlToken::Word(next)) = tokens.get(pos) {
        if next.eq_ignore_ascii_case("AS") {
            pos += 1;
            let Some(SqlToken::Word(alias)) = tokens.get(pos) else {
                return Err("expected alias after `AS` in tenant-scoped `DELETE`".into());
            };
            qualifier = alias.clone();
            pos += 1;
        } else if !next.eq_ignore_ascii_case("WHERE") {
            qualifier = next.clone();
            pos += 1;
        }
    }
    if !matches!(tokens.get(pos), Some(SqlToken::Word(w)) if w.eq_ignore_ascii_case("WHERE")) {
        return Err(format!(
            "tenant-scoped `DELETE` on `{}` requires a conjunctive `WHERE {} = :<tenant_param>` filter",
            requirement.table, requirement.column
        ));
    }
    let where_slice = &tokens[pos + 1..];
    let equalities = extract_conjunctive_tenant_equalities(where_slice, Some(&qualifier));
    let Some((_, _, chosen)) = equalities.iter().find(|(q, col, _)| {
        q.eq_ignore_ascii_case(&qualifier) && col.eq_ignore_ascii_case(&requirement.column)
    }) else {
        return Err(format!(
            "tenant-scoped `DELETE` on `{}` is missing required conjunctive `{}.{} = :<tenant_param>` filter in `WHERE`",
            requirement.table, qualifier, requirement.column
        ));
    };
    verify_nominal_tenant_param(&requirement.table, chosen, requirement, param_types)?;
    Ok(Some(chosen.clone()))
}

fn verify_tenant_insert_tokens(
    tokens: &[SqlToken],
    tenant_tables: &[TenantScopeRequirement],
    param_types: Option<&HashMap<String, Type>>,
) -> Result<Option<String>, String> {
    reject_nested_subqueries_or_set_ops(tokens, true)?;
    if tokens
        .iter()
        .any(|t| matches!(t, SqlToken::Word(w) if w.eq_ignore_ascii_case("SELECT")))
    {
        return Err("`INSERT ... SELECT` is not supported in verified tenant-scoped SQL".into());
    }
    if !matches!(tokens.get(1), Some(SqlToken::Word(w)) if w.eq_ignore_ascii_case("INTO")) {
        return Err("expected `INTO` in tenant-scoped `INSERT`".into());
    }
    let Some(SqlToken::Word(table_name)) = tokens.get(2) else {
        return Err("expected table name in tenant-scoped `INSERT`".into());
    };
    if matches!(tokens.get(3), Some(SqlToken::Dot)) {
        return Err("schema-qualified table names are not allowed in tenant-scoped SQL".into());
    }
    let Some(requirement) = tenant_tables
        .iter()
        .find(|req| req.table.eq_ignore_ascii_case(table_name))
    else {
        return Ok(None);
    };
    let mut pos = 3usize;
    if !matches!(tokens.get(pos), Some(SqlToken::OpenParen)) {
        return Err(format!(
            "tenant-scoped `INSERT` into `{}` must explicitly list columns including `{}`",
            requirement.table, requirement.column
        ));
    }
    pos += 1;
    let mut columns = Vec::new();
    while pos < tokens.len() && !matches!(tokens.get(pos), Some(SqlToken::CloseParen)) {
        match &tokens[pos] {
            SqlToken::Word(col) => {
                columns.push(col.clone());
                pos += 1;
            }
            SqlToken::Comma => pos += 1,
            _ => {
                return Err("expected column name in tenant-scoped `INSERT` column list".into());
            }
        }
    }
    if !matches!(tokens.get(pos), Some(SqlToken::CloseParen)) {
        return Err("unclosed column list in tenant-scoped `INSERT`".into());
    }
    pos += 1;
    let Some(tenant_col_idx) = columns
        .iter()
        .position(|c| c.eq_ignore_ascii_case(&requirement.column))
    else {
        return Err(format!(
            "tenant-scoped `INSERT` into `{}` must include tenant column `{}`",
            requirement.table, requirement.column
        ));
    };
    if !matches!(tokens.get(pos), Some(SqlToken::Word(w)) if w.eq_ignore_ascii_case("VALUES")) {
        return Err("tenant-scoped `INSERT` must use explicit `VALUES (...)` rows".into());
    }
    pos += 1;

    let mut bound_param: Option<String> = None;
    let mut row_count = 0usize;
    while pos < tokens.len() {
        if matches!(tokens.get(pos), Some(SqlToken::Comma)) {
            pos += 1;
            continue;
        }
        if !matches!(tokens.get(pos), Some(SqlToken::OpenParen)) {
            break;
        }
        pos += 1;
        let tuple_start = pos;
        let mut depth = 1isize;
        let mut tuple_end = None;
        while pos < tokens.len() {
            match &tokens[pos] {
                SqlToken::OpenParen => depth += 1,
                SqlToken::CloseParen => {
                    depth -= 1;
                    if depth == 0 {
                        tuple_end = Some(pos);
                        pos += 1;
                        break;
                    }
                }
                _ => {}
            }
            pos += 1;
        }
        let Some(end) = tuple_end else {
            return Err("unclosed `VALUES` tuple in tenant-scoped `INSERT`".into());
        };
        let tuple_tokens = &tokens[tuple_start..end];
        let mut items: Vec<&[SqlToken]> = Vec::new();
        let mut item_start = 0usize;
        let mut i_depth = 0isize;
        for i in 0..=tuple_tokens.len() {
            let at_end = i == tuple_tokens.len();
            if !at_end {
                match tuple_tokens[i] {
                    SqlToken::OpenParen => i_depth += 1,
                    SqlToken::CloseParen => i_depth -= 1,
                    _ => {}
                }
            }
            if at_end || (i_depth == 0 && matches!(tuple_tokens[i], SqlToken::Comma)) {
                items.push(&tuple_tokens[item_start..i]);
                item_start = i + 1;
            }
        }
        if items.len() != columns.len() {
            return Err("`INSERT` column count and `VALUES` tuple length do not match".into());
        }
        let [SqlToken::Parameter(param)] = items[tenant_col_idx] else {
            return Err(format!(
                "tenant column `{}` in `INSERT` into `{}` must bind directly to a `:<tenant_param>` parameter",
                requirement.column, requirement.table
            ));
        };
        verify_nominal_tenant_param(&requirement.table, param, requirement, param_types)?;
        merge_bound_tenant_param(&mut bound_param, Some(param.clone()))?;
        row_count += 1;
    }

    if row_count == 0 {
        return Err("tenant-scoped `INSERT` must contain at least one `VALUES (...)` tuple".into());
    }
    // Reject trailing ON CONFLICT / ON DUPLICATE KEY UPDATE mutating tenant_id or containing subqueries.
    if pos < tokens.len() {
        let tail = &tokens[pos..];
        let modifies_tenant = tail.windows(3).any(|w| {
            matches!(&w[0], SqlToken::Word(c) if c.eq_ignore_ascii_case(&requirement.column))
                && matches!(&w[1], SqlToken::Operator(op) if op == "=")
        });
        if modifies_tenant {
            return Err(format!(
                "upsert tail on `{}` cannot modify tenant column `{}`",
                requirement.table, requirement.column
            ));
        }
    }

    Ok(bound_param)
}

fn has_quoted_identifier_outside_strings(query: &str) -> bool {
    let bytes = query.as_bytes();
    let mut i = 0usize;
    let mut in_single = false;
    while i < bytes.len() {
        if !in_single && bytes[i] == b'-' && bytes.get(i + 1) == Some(&b'-') {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if !in_single && bytes[i] == b'/' && bytes.get(i + 1) == Some(&b'*') {
            i += 2;
            while i + 1 < bytes.len() && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(bytes.len());
            continue;
        }
        if bytes[i] == b'\'' {
            if in_single && bytes.get(i + 1) == Some(&b'\'') {
                i += 2;
                continue;
            }
            in_single = !in_single;
            i += 1;
            continue;
        }
        if !in_single && matches!(bytes[i], b'"' | b'`') {
            return true;
        }
        i += 1;
    }
    false
}

fn peel_outer_parens(mut tokens: &[SqlToken]) -> &[SqlToken] {
    while tokens.len() >= 2
        && matches!(tokens.first(), Some(SqlToken::OpenParen))
        && matches!(tokens.last(), Some(SqlToken::CloseParen))
    {
        let mut depth = 0isize;
        let mut wraps_entire = true;
        for (idx, token) in tokens.iter().enumerate() {
            match token {
                SqlToken::OpenParen => depth += 1,
                SqlToken::CloseParen => {
                    depth -= 1;
                    if depth == 0 && idx + 1 < tokens.len() {
                        wraps_entire = false;
                        break;
                    }
                }
                _ => {}
            }
        }
        if wraps_entire && depth == 0 {
            tokens = &tokens[1..tokens.len() - 1];
        } else {
            break;
        }
    }
    tokens
}

fn extract_conjunctive_tenant_equalities(
    tokens: &[SqlToken],
    single_table_qualifier: Option<&str>,
) -> Vec<(String, String, String)> {
    let tokens = peel_outer_parens(tokens);
    if tokens.is_empty() {
        return Vec::new();
    }
    // Fail closed if any top-level OR exists in this condition slice.
    let mut depth = 0isize;
    let mut and_splits = Vec::new();
    for (idx, token) in tokens.iter().enumerate() {
        match token {
            SqlToken::OpenParen => depth += 1,
            SqlToken::CloseParen => depth -= 1,
            SqlToken::Word(word) if depth == 0 && word.eq_ignore_ascii_case("OR") => {
                return Vec::new();
            }
            SqlToken::Word(word) if depth == 0 && word.eq_ignore_ascii_case("AND") => {
                and_splits.push(idx);
            }
            _ => {}
        }
    }
    let mut results = Vec::new();
    let mut start = 0usize;
    for split in and_splits.into_iter().chain(std::iter::once(tokens.len())) {
        let conjunct = peel_outer_parens(&tokens[start..split]);
        start = split + 1;
        if conjunct.is_empty() {
            continue;
        }
        // Reject negated predicates (`NOT ...`).
        if matches!(conjunct.first(), Some(SqlToken::Word(w)) if w.eq_ignore_ascii_case("NOT")) {
            continue;
        }
        // Recurse if a parenthesized conjunct itself contains top-level ANDs.
        let mut inner_depth = 0isize;
        let mut has_nested_and = false;
        let mut has_nested_or = false;
        for token in conjunct {
            match token {
                SqlToken::OpenParen => inner_depth += 1,
                SqlToken::CloseParen => inner_depth -= 1,
                SqlToken::Word(w) if inner_depth == 0 && w.eq_ignore_ascii_case("AND") => {
                    has_nested_and = true;
                }
                SqlToken::Word(w) if inner_depth == 0 && w.eq_ignore_ascii_case("OR") => {
                    has_nested_or = true;
                }
                _ => {}
            }
        }
        if has_nested_or {
            continue;
        }
        if has_nested_and {
            results.extend(extract_conjunctive_tenant_equalities(
                conjunct,
                single_table_qualifier,
            ));
            continue;
        }
        match conjunct {
            [SqlToken::Word(q), SqlToken::Dot, SqlToken::Word(col), SqlToken::Operator(op), SqlToken::Parameter(param)]
            | [SqlToken::Parameter(param), SqlToken::Operator(op), SqlToken::Word(q), SqlToken::Dot, SqlToken::Word(col)]
                if op == "=" =>
            {
                results.push((q.clone(), col.clone(), param.clone()));
            }
            [SqlToken::Word(col), SqlToken::Operator(op), SqlToken::Parameter(param)]
            | [SqlToken::Parameter(param), SqlToken::Operator(op), SqlToken::Word(col)]
                if op == "=" =>
            {
                if let Some(q) = single_table_qualifier {
                    results.push((q.to_owned(), col.clone(), param.clone()));
                }
            }
            _ => {}
        }
    }
    results
}

fn sql_error(span: Span, message: impl Into<String>) -> SqlError {
    SqlError {
        message: message.into(),
        span,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::build_schema;
    use zelyra_lexer::lex;
    use zelyra_parser::parse;

    fn source_schema() -> Schema {
        let program = parse(&lex(
            "database main { engine: mariadb } table customers { id: Id primary auto name: String(100) email: Email } fn main() {}",
        )
        .unwrap())
        .unwrap();
        build_schema(&program).unwrap()
    }

    #[test]
    fn mariadb_group_concat_separator_is_not_checked_as_a_column() {
        let program = parse(&lex(
            "database main { engine: mariadb } table documents { id: Id primary auto reference: String? } fn main() {}",
        )
        .unwrap())
        .unwrap();
        let schema = build_schema(&program).unwrap();
        let query = "SELECT GROUP_CONCAT(DISTINCT NULLIF(reference, '') ORDER BY reference SEPARATOR ', ') AS invoice_references FROM documents";
        let errors = check_query(
            query,
            &Type::String,
            &schema,
            &HashMap::new(),
            Span::default(),
        );
        assert!(
            errors.is_empty(),
            "valid GROUP_CONCAT syntax produced SQL diagnostics: {errors:?}"
        );

        let unknown_column = check_query(
            "SELECT separator FROM documents",
            &Type::String,
            &schema,
            &HashMap::new(),
            Span::default(),
        );
        assert!(unknown_column
            .iter()
            .any(|error| error.message.contains("column `separator` does not exist")));
    }

    #[test]
    fn mariadb_timestampdiff_unit_is_not_checked_as_a_column() {
        let program = parse(&lex(
            "database main { engine: mariadb } table documents { id: Id primary auto } fn main() {}",
        )
        .unwrap())
        .unwrap();
        let schema = build_schema(&program).unwrap();
        let valid_unit = check_query(
            "SELECT TIMESTAMPDIFF(DAY, '2026-01-01', '2026-01-02') AS day_count FROM documents",
            &Type::Int,
            &schema,
            &HashMap::new(),
            Span::default(),
        );
        assert!(
            valid_unit.is_empty(),
            "valid TIMESTAMPDIFF syntax produced SQL diagnostics: {valid_unit:?}"
        );

        let unknown_column = check_query(
            "SELECT day FROM documents",
            &Type::Int,
            &schema,
            &HashMap::new(),
            Span::default(),
        );
        assert!(unknown_column
            .iter()
            .any(|error| error.message.contains("column `day` does not exist")));
    }

    #[test]
    fn computed_columns_reject_raw_inserts_and_updates_to_inputs_or_outputs() {
        let source = r#"
            table invoice_items {
                id: Id primary auto
                quantity: Int required
                unit_price: Int required
                total: Int required compute(quantity * unit_price)
                memo: String?
            }
            fn raw_insert() uses Database(write) {
                transaction { sql { INSERT INTO invoice_items (quantity, unit_price, total) VALUES (1, 20, 20) } }
            }
            fn raw_input_update() uses Database(write) {
                transaction { sql { UPDATE invoice_items SET quantity = 2 WHERE id = 1 } }
            }
            fn raw_output_update() uses Database(write) {
                transaction { sql { UPDATE `invoice_items` SET `total` = 20 WHERE id = 1 } }
            }
            fn safe_memo_update() uses Database(write) {
                transaction { sql { UPDATE invoice_items SET memo = 'ok' WHERE id = 1 } }
            }
            fn main() {}
        "#;
        let program = parse(&lex(source).unwrap()).unwrap();
        let schema = build_schema(&program).unwrap();
        let errors = check_program(&program, &schema)
            .expect_err("ordinary SQL must not bypass computed-field recalculation");
        assert_eq!(errors.len(), 3, "unexpected SQL diagnostics: {errors:?}");
        assert!(errors
            .iter()
            .all(|error| error.message.contains("computed")));
    }

    #[test]
    fn computed_columns_allow_only_validated_api_inserts_bound_to_server_fields() {
        let source = r#"
            table invoice_items {
                id: Id primary auto
                quantity: Int required
                unit_price: Int required
                total: Int required compute(quantity * unit_price)
                validate { total >= 0: "Total must be nonnegative" }
            }
            api POST "/invoice-items" {
                handler create_item
                input { quantity: Int unit_price: Int }
                validates invoice_items
                output Result<Int, String>
                errors { 422 ValidationError: String }
            }
            fn create_item(quantity: Int, unit_price: Int, total: Int) -> Result<Int, String> uses Database(write) {
                transaction {
                    sql { INSERT INTO invoice_items (quantity, unit_price, total) VALUES (:quantity, :unit_price, :total) }
                }
                return Ok(total)
            }
            fn main() {}
        "#;
        let program = parse(&lex(source).unwrap()).unwrap();
        let schema = build_schema(&program).unwrap();
        check_program(&program, &schema)
            .expect("API-validated SQL may persist its server-computed output parameter");

        let forged = source.replace(":total)", ":quantity)");
        let program = parse(&lex(&forged).unwrap()).unwrap();
        let schema = build_schema(&program).unwrap();
        let errors = check_program(&program, &schema)
            .expect_err("computed output must bind the matching server-computed parameter");
        assert!(errors
            .iter()
            .any(|error| error.message.contains("computed")));
    }

    #[test]
    fn computed_columns_allow_only_api_updates_with_all_inputs_and_server_output() {
        let source = r#"
            table invoice_items {
                id: Id primary auto
                quantity: Int required
                unit_price: Int required
                total: Int required compute(quantity * unit_price)
            }
            api PUT "/invoice-items/{id}" {
                handler update_item
                input { id: Id quantity: Int unit_price: Int }
                validates invoice_items
                output Result<Int, String>
            }
            fn update_item(id: Id, quantity: Int, unit_price: Int, total: Int) -> Result<Int, String> uses Database(write) {
                transaction {
                    sql { UPDATE invoice_items SET quantity = :quantity, unit_price = :unit_price, total = :total WHERE id = :id }
                }
                return Ok(total)
            }
            fn main() {}
        "#;
        let program = parse(&lex(source).unwrap()).unwrap();
        let schema = build_schema(&program).unwrap();
        check_program(&program, &schema)
            .expect("validated API updates may persist recomputed inputs and outputs");

        for unsafe_update in [
            "UPDATE invoice_items SET quantity = :quantity, unit_price = :unit_price, total = 999 WHERE id = :id",
            "UPDATE invoice_items SET quantity = :quantity, total = :total WHERE id = :id",
        ] {
            let unsafe_source = source.replace(
                "UPDATE invoice_items SET quantity = :quantity, unit_price = :unit_price, total = :total WHERE id = :id",
                unsafe_update,
            );
            let program = parse(&lex(&unsafe_source).unwrap()).unwrap();
            let schema = build_schema(&program).unwrap();
            let errors = check_program(&program, &schema)
                .expect_err("updates must bind every computed dependency and result");
            assert!(errors.iter().any(|error| error.message.contains("computed")));
        }
    }

    #[test]
    fn calendar_date_and_time_sql_parameters_use_their_declared_types() {
        let program = parse(
            &lex(
                r#"table dates { id: Id primary day: Date required clock: Time required }
            fn load(day: Date, clock: Time) uses Database {
                rows = sql<Date[]> { SELECT day FROM dates WHERE day = :day AND clock = :clock }
            } fn main() {}"#,
            )
            .unwrap(),
        )
        .unwrap();
        let schema = build_schema(&program).unwrap();
        assert!(check_program(&program, &schema).is_ok());
        for wrong_type in ["String", "Int", "Timestamp", "Time"] {
            let source = format!("table dates {{ id: Id primary day: Date required }} fn load(day: {wrong_type}) uses Database {{ rows = sql<Date[]> {{ SELECT day FROM dates WHERE day = :day }} }} fn main() {{}}");
            let program = parse(&lex(&source).unwrap()).unwrap();
            let schema = build_schema(&program).unwrap();
            assert!(
                check_program(&program, &schema).is_err(),
                "accepted {wrong_type} as Date SQL parameter"
            );
        }
    }

    #[test]
    fn decimal_alias_sql_parameters_keep_their_underlying_numeric_type() {
        let program = parse(&lex(r#"type Amount = Decimal table charges { id: Id primary amount: Decimal required }
            fn load(amount: Amount) uses Database {
                rows = sql<Amount[]> { SELECT amount FROM charges WHERE amount = :amount }
                nested: Amount = amount
                if true { rows2 = sql<Decimal[]> { SELECT amount FROM charges WHERE amount = :nested } }
            } fn main() {}"#).unwrap()).unwrap();
        let schema = build_schema(&program).unwrap();
        assert!(check_program(&program, &schema).is_ok());
    }

    #[test]
    fn form_money_and_decimal_alias_parameters_match_exact_storage() {
        let program = parse(&lex(r#"type Amount = Decimal
            table charges { id: Id primary auto price: Money required precise: Amount required }
            form Charge -> charges { fields { price precise }
                action save { sql { UPDATE charges SET price = :price, precise = :precise WHERE price = :price } } }
            fn main() {}"#).unwrap()).unwrap();
        let schema = build_schema(&program).unwrap();
        assert!(check_program(&program, &schema).is_ok());
    }

    #[test]
    fn analyzes_sql_table_reads_and_writes_conservatively() {
        let tables = ["customers", "orders", "audit_events"]
            .into_iter()
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let (operation, accesses) = analyze_table_access(
            "-- UPDATE orders SET status = 'x'\nSELECT id FROM customers WHERE email = 'UPDATE orders'",
            &tables,
        );
        assert_eq!(operation, Some("SELECT"));
        assert_eq!(
            accesses,
            vec![SqlTableAccess {
                table: "customers".into(),
                mode: SqlAccessMode::Read
            }]
        );

        let (operation, accesses) = analyze_table_access(
            "INSERT INTO audit_events (id) SELECT id FROM customers",
            &tables,
        );
        assert_eq!(operation, Some("INSERT"));
        assert_eq!(
            accesses,
            vec![
                SqlTableAccess {
                    table: "audit_events".into(),
                    mode: SqlAccessMode::Write
                },
                SqlTableAccess {
                    table: "customers".into(),
                    mode: SqlAccessMode::Read
                }
            ]
        );

        let (operation, accesses) = analyze_table_access(
            "UPDATE customers SET email = 'x' WHERE id IN (SELECT id FROM orders)",
            &tables,
        );
        assert_eq!(operation, Some("UPDATE"));
        assert_eq!(accesses[0].mode, SqlAccessMode::Write);
        assert_eq!(accesses[1].mode, SqlAccessMode::Read);

        let (operation, accesses) = analyze_table_access(
            "DELETE FROM customers WHERE id IN (SELECT id FROM orders)",
            &tables,
        );
        assert_eq!(operation, Some("DELETE"));
        assert_eq!(
            accesses,
            vec![
                SqlTableAccess {
                    table: "customers".into(),
                    mode: SqlAccessMode::Write
                },
                SqlTableAccess {
                    table: "orders".into(),
                    mode: SqlAccessMode::Read
                }
            ]
        );

        let (_, accesses) = analyze_table_access(
            "UPDATE customers SET email = (SELECT email FROM customers)",
            &tables,
        );
        assert_eq!(accesses[0].mode, SqlAccessMode::ReadWrite);

        let (_, accesses) = analyze_table_access(
            "UPDATE customers JOIN orders ON customers.id = orders.id SET customers.email = 'x'",
            &tables,
        );
        assert!(accesses
            .iter()
            .all(|access| access.mode == SqlAccessMode::Unknown));

        let (_, accesses) = analyze_table_access(
            "DELETE customers FROM customers JOIN orders ON customers.id = orders.id",
            &tables,
        );
        assert!(accesses
            .iter()
            .all(|access| access.mode == SqlAccessMode::Unknown));

        let (_, accesses) =
            analyze_table_access("SELECT id FROM billing.invoices", &["invoices".to_owned()]);
        assert_eq!(
            accesses,
            vec![SqlTableAccess {
                table: "invoices".into(),
                mode: SqlAccessMode::Read
            }]
        );

        for (query, table, mode) in [
            ("SELECT id FROM \"invoices\"", "", SqlAccessMode::Unknown),
            ("SELECT id FROM `invoices`", "invoices", SqlAccessMode::Read),
            ("SELECT id FROM [invoices]", "invoices", SqlAccessMode::Read),
        ] {
            let (_, accesses) = analyze_table_access(query, &["invoices".to_owned()]);
            assert_eq!(
                accesses,
                vec![SqlTableAccess {
                    table: table.into(),
                    mode
                }],
                "query: {query}"
            );
        }
    }

    #[test]
    fn accepts_typed_select_and_parameters() {
        let program = parse(&lex(
            "fn load(id: Int) { customer = sql<Customer[]> { SELECT id, name, email FROM customers WHERE id = :id } }",
        )
        .unwrap())
        .unwrap();
        assert!(check_program(&program, &source_schema()).is_ok());
    }

    #[test]
    fn rejects_unknown_column_and_parameter() {
        let program = parse(&lex(
            "fn load() { customer = sql<Customer[]> { SELECT username FROM customers WHERE id = :id } }",
        )
        .unwrap())
        .unwrap();
        let errors = check_program(&program, &source_schema()).unwrap_err();
        assert!(errors
            .iter()
            .any(|error| error.message.contains("username")));
        assert!(errors.iter().any(|error| error.message.contains(":id")));
    }

    #[test]
    fn checks_form_action_sql_against_form_fields() {
        let program = parse(&lex(
            "table customers { id: Id primary auto name: String(100) } form CustomerCreate -> customers { fields { name } action save { sql { INSERT INTO customers (username) VALUES (:username) } } }",
        )
        .unwrap())
        .unwrap();
        let errors = check_program(&program, &source_schema()).unwrap_err();
        assert!(errors
            .iter()
            .any(|error| error.message.contains("username")));
        assert!(errors
            .iter()
            .any(|error| error.message.contains("not available in this scope")));
    }

    #[test]
    fn checks_crud_action_sql_against_typed_fields_and_route_id() {
        let program = parse(
            &lex("table customers { id: Id primary auto name: String(100) } crud Customer -> customers { action rename { field name: String { required } sql { UPDATE customers SET name = :name WHERE id = :id } } }")
                .unwrap(),
        )
        .unwrap();
        assert!(check_program(&program, &source_schema()).is_ok());

        let invalid_program = parse(
            &lex("table customers { id: Id primary auto name: String(100) } crud Customer -> customers { action rename { field name: String { required } sql { UPDATE customers SET name = :unknown WHERE id = :id } } }")
                .unwrap(),
        )
        .unwrap();
        let errors = check_program(&invalid_program, &source_schema()).unwrap_err();
        assert!(errors
            .iter()
            .any(|error| error.message.contains(":unknown")));
    }

    #[test]
    fn checks_tableview_source_sql_against_schema() {
        let program = parse(&lex(
            "table customers { id: Id primary auto name: String(100) } tableview Customers { source sql<Customer[]> { SELECT id, name FROM customers } columns { id name } }",
        )
        .unwrap())
        .unwrap();
        assert!(check_program(&program, &source_schema()).is_ok());
    }

    #[test]
    fn checks_page_data_sql_against_schema_and_route_parameters() {
        let program = parse(&lex(
            "table customers { id: Id primary auto name: String(100) } page \"/customers/{name}\" { load customer = sql<Customer> { SELECT id, name FROM customers WHERE name = :name } html { <h1>{customer.name}</h1> } }",
        )
        .unwrap())
        .unwrap();
        assert!(check_program(&program, &source_schema()).is_ok());
    }

    #[test]
    fn public_token_page_requires_tenant_and_record_identity_predicates() {
        let requirements = vec![TenantScopeRequirement {
            table: "quotes".into(),
            column: "tenant_id".into(),
            tenant_type: Type::Named("TenantId".into()),
        }];
        let params = HashMap::from([
            ("public_record_id".into(), Type::Named("Id".into())),
            ("public_tenant_id".into(), Type::Named("TenantId".into())),
        ]);
        let valid = "SELECT quotes.id FROM quotes WHERE quotes.id = :public_record_id AND quotes.tenant_id = :public_tenant_id";
        assert!(
            verify_public_token_page_select(valid, &requirements, "quotes", "id", &params,).is_ok()
        );

        let union_escape = format!("{valid} UNION ALL SELECT quotes.id FROM quotes WHERE quotes.tenant_id = :public_tenant_id");
        assert!(verify_public_token_page_select(
            &union_escape,
            &requirements,
            "quotes",
            "id",
            &params
        )
        .is_err());

        let missing_record_scope =
            "SELECT quotes.id FROM quotes WHERE quotes.tenant_id = :public_tenant_id";
        assert!(verify_public_token_page_select(
            missing_record_scope,
            &requirements,
            "quotes",
            "id",
            &params,
        )
        .is_err());
        let weakened_tenant_scope = "SELECT quotes.id FROM quotes WHERE quotes.id = :public_record_id OR quotes.tenant_id = :public_tenant_id";
        assert!(verify_public_token_page_select(
            weakened_tenant_scope,
            &requirements,
            "quotes",
            "id",
            &params,
        )
        .is_err());
    }

    #[test]
    fn checks_page_collection_sql_against_schema() {
        let program = parse(&lex(
            "table customers { id: Id primary auto name: String(100) } page \"/customers\" { load customers = sql<Customer[]> { SELECT id, name FROM customers } html { <h1>Customers</h1> } }",
        )
        .unwrap())
        .unwrap();
        assert!(check_program(&program, &source_schema()).is_ok());
    }

    #[test]
    fn checks_page_query_input_parameters_against_schema() {
        let program = parse(&lex(
            "table customers { id: Id primary auto name: String(100) } page \"/customers\" { input { search: String? } load customers = sql<Customer[]> { SELECT id, name FROM customers WHERE name LIKE :search } html { <h1>Customers</h1> } }",
        )
        .unwrap())
        .unwrap();
        assert!(check_program(&program, &source_schema()).is_ok());
    }

    #[test]
    fn checks_authenticated_page_identity_as_a_typed_sql_parameter() {
        let source = r#"
            table tenants { id: Id primary auto name: String(100) required }
            table tenant_memberships {
                id: Id primary auto
                user_id: Id required
                tenant_id: Id required
                active: Bool required
            }
            struct TenantOption { id: Id name: String }
            page "/" {
                requires auth
                session { user_id }
                load tenants = sql<TenantOption[]> {
                    SELECT tenants.id, tenants.name
                    FROM tenant_memberships
                    INNER JOIN tenants ON tenants.id = tenant_memberships.tenant_id
                    WHERE tenant_memberships.user_id = :user_id
                      AND tenant_memberships.active = true
                }
                html { <h1>Tenants</h1> }
            }
        "#;
        let program = parse(&lex(source).unwrap()).unwrap();
        let schema = build_schema(&program).unwrap();
        assert!(program.pages[0].session_user_id);
        assert!(check_program(&program, &schema).is_ok());
    }

    #[test]
    fn verifies_only_direct_active_membership_session_page_queries() {
        let query = "SELECT tenants.id, tenants.name FROM tenant_memberships INNER JOIN tenants ON tenants.id = tenant_memberships.tenant_id WHERE tenant_memberships.user_id = :user_id AND tenant_memberships.active = true ORDER BY tenants.name";
        assert!(
            verify_session_membership_page_select(query, "tenant_memberships", "tenants").is_ok()
        );

        let unscoped = query.replace(
            "tenant_memberships.user_id = :user_id AND ",
            "tenant_memberships.user_id = 7 AND ",
        );
        assert!(
            verify_session_membership_page_select(&unscoped, "tenant_memberships", "tenants")
                .is_err()
        );

        let permissive = query.replace(
            "AND tenant_memberships.active = true",
            "OR tenant_memberships.active = true",
        );
        assert!(verify_session_membership_page_select(
            &permissive,
            "tenant_memberships",
            "tenants"
        )
        .is_err());
    }

    #[test]
    fn rejects_unknown_page_data_column() {
        let program = parse(&lex(
            "table customers { id: Id primary auto name: String(100) } page \"/customers/{name}\" { load customer = sql<Customer> { SELECT username FROM customers WHERE name = :name } html { <h1>{customer.name}</h1> } }",
        )
        .unwrap())
        .unwrap();
        let errors = check_program(&program, &source_schema()).unwrap_err();
        assert!(errors
            .iter()
            .any(|error| error.message.contains("username")));
    }

    #[test]
    fn rejects_unknown_tableview_source_column() {
        let program = parse(&lex(
            "table customers { id: Id primary auto name: String(100) } tableview Customers { source sql<Customer[]> { SELECT username FROM customers } columns { id } }",
        )
        .unwrap())
        .unwrap();
        let errors = check_program(&program, &source_schema()).unwrap_err();
        assert!(errors
            .iter()
            .any(|error| error.message.contains("username")));
    }

    #[test]
    fn accepts_record_tableview_results() {
        let program = parse(&lex(
            "struct CustomerOverview { id: Id name: String? orders: Int turnover: Int? } tableview Customers { source sql<CustomerOverview[]> { SELECT id, name, COUNT(id) AS orders, SUM(id) AS turnover FROM customers GROUP BY id, name } columns { id name orders turnover } }",
        )
        .unwrap())
        .unwrap();
        let result = check_program(&program, &source_schema());
        assert!(result.is_ok(), "{result:?}");
    }

    #[test]
    fn accepts_explicit_hidden_tableview_row_fields_and_requires_them_in_sql() {
        let program = parse(&lex(
            "struct CustomerOverview { id: Id name: String? email: Email? } tableview Customers { source sql<CustomerOverview[]> { SELECT id, name, email FROM customers } columns { name } view { row_fields { id email } } }",
        )
        .unwrap())
        .unwrap();
        let result = check_program(&program, &source_schema());
        assert!(result.is_ok(), "{result:?}");

        let missing = parse(&lex(
            "struct CustomerOverview { id: Id name: String? email: Email? } tableview Customers { source sql<CustomerOverview[]> { SELECT id, name FROM customers } columns { name } view { row_fields { id email } } }",
        )
        .unwrap())
        .unwrap();
        let errors = check_program(&missing, &source_schema()).unwrap_err();
        assert!(errors.iter().any(|error| {
            error.message.contains("row field `email`")
                && error.message.contains("missing from the SQL projection")
        }));
    }

    #[test]
    fn rejects_missing_record_tableview_projection_field() {
        let program = parse(&lex(
            "struct CustomerOverview { id: Id name: String? orders: Int } tableview Customers { source sql<CustomerOverview[]> { SELECT id, name FROM customers } columns { id name orders } }",
        )
        .unwrap())
        .unwrap();
        let errors = check_program(&program, &source_schema()).unwrap_err();
        assert!(errors
            .iter()
            .any(|error| error.message.contains("orders") && error.message.contains("missing")));
    }

    #[test]
    fn rejects_incompatible_record_tableview_projection_type() {
        let program = parse(&lex(
            "struct CustomerOverview { id: Id name: String? orders: String } tableview Customers { source sql<CustomerOverview[]> { SELECT id, name, COUNT(id) AS orders FROM customers } columns { id name orders } }",
        )
        .unwrap())
        .unwrap();
        let errors = check_program(&program, &source_schema()).unwrap_err();
        assert!(errors.iter().any(|error| error
            .message
            .contains("tableview result field `orders` expects `String`, but SQL produces `Int`")));
    }

    #[test]
    fn accepts_schema_checked_mariadb_and_postgres_upserts() {
        let source = r#"
            table stock_levels {
                id: Id primary auto
                item_id: Int required
                warehouse_id: Int required
                on_hand: Decimal(12, 3) required
            }
            fn upsert_mariadb(item_id: Int, warehouse_id: Int, qty: Decimal) uses Database {
                sql {
                    INSERT INTO stock_levels (item_id, warehouse_id, on_hand)
                    VALUES (:item_id, :warehouse_id, :qty)
                    ON DUPLICATE KEY UPDATE on_hand = on_hand + VALUES(on_hand)
                }
            }
            fn upsert_postgres(item_id: Int, warehouse_id: Int, qty: Decimal) uses Database {
                sql {
                    INSERT INTO stock_levels (item_id, warehouse_id, on_hand)
                    VALUES (:item_id, :warehouse_id, :qty)
                    ON CONFLICT (item_id, warehouse_id) DO UPDATE SET on_hand = stock_levels.on_hand + EXCLUDED.on_hand
                }
            }
            fn upsert_ignore(item_id: Int, warehouse_id: Int, qty: Decimal) uses Database {
                sql {
                    INSERT INTO stock_levels (item_id, warehouse_id, on_hand)
                    VALUES (:item_id, :warehouse_id, :qty)
                    ON CONFLICT (item_id, warehouse_id) DO NOTHING
                }
            }
            fn main() {}
        "#;
        let program = parse(&lex(source).unwrap()).unwrap();
        let schema = build_schema(&program).unwrap();
        let result = check_program(&program, &schema);
        assert!(result.is_ok(), "unexpected upsert errors: {result:?}");
    }

    #[test]
    fn rejects_invalid_upsert_columns_with_suggestions_and_blocks_computed_upserts() {
        let source = r#"
            table stock_levels {
                id: Id primary auto
                item_id: Int required
                warehouse_id: Int required
                on_hand: Decimal(12, 3) required
            }
            fn bad_mariadb(item_id: Int, warehouse_id: Int, qty: Decimal) uses Database {
                sql {
                    INSERT INTO stock_levels (item_id, warehouse_id, on_hand)
                    VALUES (:item_id, :warehouse_id, :qty)
                    ON DUPLICATE KEY UPDATE on_hnd = on_hand + VALUES(on_hnd)
                }
            }
            fn bad_postgres(item_id: Int, warehouse_id: Int, qty: Decimal) uses Database {
                sql {
                    INSERT INTO stock_levels (item_id, warehouse_id, on_hand)
                    VALUES (:item_id, :warehouse_id, :qty)
                    ON CONFLICT (item_id, warehuse_id) DO UPDATE SET on_hand = EXCLUDED.on_hnd
                }
            }
            fn main() {}
        "#;
        let program = parse(&lex(source).unwrap()).unwrap();
        let schema = build_schema(&program).unwrap();
        let errors = check_program(&program, &schema).unwrap_err();
        assert!(
            errors.iter().any(|error| {
                error.message.contains("upsert assignment column `on_hnd`")
                    && error.message.contains("did you mean `on_hand`?")
            }),
            "errors: {errors:?}"
        );
        assert!(
            errors.iter().any(|error| {
                error.message.contains("VALUES() column `on_hnd`")
                    && error.message.contains("did you mean `on_hand`?")
            }),
            "errors: {errors:?}"
        );
        assert!(
            errors.iter().any(|error| {
                error
                    .message
                    .contains("ON CONFLICT target column `warehuse_id`")
                    && error.message.contains("did you mean `warehouse_id`?")
            }),
            "errors: {errors:?}"
        );
        assert!(
            errors.iter().any(|error| {
                error.message.contains("EXCLUDED column `on_hnd`")
                    && error.message.contains("did you mean `on_hand`?")
            }),
            "errors: {errors:?}"
        );

        let computed = r#"
            table invoice_items {
                id: Id primary auto
                quantity: Int required
                unit_price: Int required
                total: Int required compute(quantity * unit_price)
            }
            api POST "/invoice-items" {
                handler create_item
                input { quantity: Int unit_price: Int }
                validates invoice_items
                output Result<Int, String>
            }
            fn create_item(quantity: Int, unit_price: Int, total: Int) -> Result<Int, String> uses Database(write) {
                sql {
                    INSERT INTO invoice_items (quantity, unit_price, total)
                    VALUES (:quantity, :unit_price, :total)
                    ON DUPLICATE KEY UPDATE quantity = :quantity
                }
                return Ok(total)
            }
            fn main() {}
        "#;
        let program = parse(&lex(computed).unwrap()).unwrap();
        let schema = build_schema(&program).unwrap();
        let errors = check_program(&program, &schema)
            .expect_err("upserts must not bypass computed-column protection");
        assert!(errors
            .iter()
            .any(|error| error.message.contains("computed")));
    }

    #[test]
    fn accepts_row_locking_select_clauses_and_suggests_close_table_and_column_typos() {
        let source = r#"
            table stock_levels {
                id: Id primary auto
                item_id: Int required
                on_hand: Decimal(12, 3) required
            }
            fn lock_reads(item_id: Int) uses Database {
                a = sql<StockLevel[]> { SELECT id, on_hand FROM stock_levels WHERE item_id = :item_id FOR UPDATE }
                b = sql<StockLevel[]> { SELECT id, on_hand FROM stock_levels WHERE item_id = :item_id FOR UPDATE NOWAIT }
                c = sql<StockLevel[]> { SELECT id, on_hand FROM stock_levels WHERE item_id = :item_id FOR UPDATE SKIP LOCKED }
                d = sql<StockLevel[]> { SELECT id, on_hand FROM stock_levels WHERE item_id = :item_id FOR SHARE }
                e = sql<StockLevel[]> { SELECT id, on_hand FROM stock_levels WHERE item_id = :item_id LOCK IN SHARE MODE }
            }
            fn main() {}
        "#;
        let program = parse(&lex(source).unwrap()).unwrap();
        let schema = build_schema(&program).unwrap();
        let result = check_program(&program, &schema);
        assert!(result.is_ok(), "unexpected locking-read errors: {result:?}");

        let typo_source = r#"
            table stock_levels {
                id: Id primary auto
                on_hand: Decimal(12, 3) required
            }
            fn typos() uses Database {
                a = sql<StockLevel[]> { SELECT id, on_hnd FROM stock_levels }
                b = sql<StockLevel[]> { SELECT id FROM stock_leves }
            }
            fn main() {}
        "#;
        let program = parse(&lex(typo_source).unwrap()).unwrap();
        let schema = build_schema(&program).unwrap();
        let errors = check_program(&program, &schema).unwrap_err();
        assert!(
            errors
                .iter()
                .any(|error| error.message.contains("did you mean `on_hand`?")),
            "errors: {errors:?}"
        );
        assert!(
            errors
                .iter()
                .any(|error| error.message.contains("did you mean `stock_levels`?")),
            "errors: {errors:?}"
        );
    }

    #[test]
    fn checks_table_state_machines_and_rejects_invalid_sql_state_literals() {
        let source = r#"
            table sales_orders {
                id: Id primary auto
                status: String(24) default "draft"
                states status {
                    draft -> confirmed, cancelled
                    confirmed -> invoiced, cancelled
                    invoiced -> paid
                    paid -> final
                    cancelled -> final
                }
            }
            fn valid_transitions(id: Int) uses Database {
                sql { INSERT INTO sales_orders (status) VALUES ('draft') }
                sql { UPDATE sales_orders SET status = 'confirmed' WHERE id = :id }
                sql {
                    INSERT INTO sales_orders (id, status) VALUES (:id, 'draft')
                    ON DUPLICATE KEY UPDATE status = 'confirmed'
                }
            }
            fn main() {}
        "#;
        let program = parse(&lex(source).unwrap()).unwrap();
        let schema = build_schema(&program).unwrap();
        assert!(check_program(&program, &schema).is_ok());

        let invalid_sql = source.replace("'confirmed'", "'confrmed'");
        let program = parse(&lex(&invalid_sql).unwrap()).unwrap();
        let schema = build_schema(&program).unwrap();
        let errors = check_program(&program, &schema).unwrap_err();
        assert!(
            errors.iter().any(|error| {
                error
                    .message
                    .contains("not a declared state for `sales_orders.status`")
                    && error.message.contains("did you mean `confirmed`?")
            }),
            "errors: {errors:?}"
        );

        let invalid_schema = r#"
            table sales_orders {
                id: Id primary auto
                status: String(24) default "unknown"
                states status {
                    draft -> ghost
                }
            }
            fn main() {}
        "#;
        let program = parse(&lex(invalid_schema).unwrap()).unwrap();
        let errors = build_schema(&program).unwrap_err();
        assert!(
            errors.iter().any(|error| error
                .message
                .contains("transition target `ghost` is not declared")
                || error.message.contains("transition target `ghost`")),
            "errors: {errors:?}"
        );
        assert!(
            errors
                .iter()
                .any(|error| error.message.contains("default value `unknown`")),
            "errors: {errors:?}"
        );
    }

    #[test]
    fn union_tableview_projection_checks_every_branch_type_and_nullability() {
        let source = r#"
            table customers { id: Id primary auto name: String(100)? }
            struct IdRow { id: Id }
            tableview Ids {
                source sql<IdRow[]> {
                    SELECT id FROM customers
                    UNION ALL SELECT id FROM customers
                }
                columns { id }
            }
        "#;
        let program = parse(&lex(source).unwrap()).unwrap();
        let schema = build_schema(&program).unwrap();
        assert!(check_program(&program, &schema).is_ok());
        let invalid = source.replace("UNION ALL SELECT id", "UNION ALL SELECT name AS id");
        let program = parse(&lex(&invalid).unwrap()).unwrap();
        let errors = check_program(&program, &schema).unwrap_err();
        assert!(
            errors
                .iter()
                .any(|e| e.message.contains("SQL produces `String`")),
            "{errors:?}"
        );
        assert!(
            errors.iter().any(|e| e.message.contains("may be NULL")),
            "{errors:?}"
        );
    }

    #[test]
    fn cte_names_cannot_hide_declared_table_access_or_tenant_requirements() {
        let requirement = TenantScopeRequirement {
            table: "customers".into(),
            column: "tenant_id".into(),
            tenant_type: Type::Named("TenantId".into()),
        };
        let query =
            "WITH customers AS (SELECT id, tenant_id FROM customers) SELECT id FROM customers";
        assert!(verify_tenant_scoped_select(query, &[requirement], None).is_err());
        assert_eq!(analyze_table_access(query, &["customers".into()]).0, None);
        let errors = check_query(
            query,
            &Type::Int,
            &source_schema(),
            &HashMap::new(),
            Span::default(),
        );
        assert!(
            errors
                .iter()
                .any(|e| e.message.contains("shadows a declared table")),
            "{errors:?}"
        );
    }

    #[test]
    fn unions_verify_each_branch_and_share_one_nominal_tenant_parameter() {
        let ty = Type::Named("TenantId".into());
        let requirements = ["customers", "visits"].map(|table| TenantScopeRequirement {
            table: table.into(),
            column: "tenant_id".into(),
            tenant_type: ty.clone(),
        });
        let params = HashMap::from([
            ("tid".into(), ty.clone()),
            ("other".into(), ty),
            ("raw".into(), Type::Int),
        ]);
        let left = "SELECT id FROM customers WHERE tenant_id = :tid";
        let right = "SELECT id FROM visits WHERE tenant_id = :tid";
        for query in [
            format!("{left} UNION {right}"),
            format!("{left} UNION ALL {right} UNION {left}"),
            format!("WITH items AS ({left} UNION ALL {right}) SELECT id FROM items"),
            format!("WITH items AS ({left}) SELECT id FROM items UNION ALL {right}"),
            format!("{left} AND 'UNION SELECT' = 'UNION SELECT' UNION ALL {right}"),
        ] {
            assert_eq!(
                verify_tenant_scoped_sql(&query, &requirements, Some(&params)),
                Ok(Some("tid".into())),
                "{query}"
            );
            assert_eq!(
                verify_tenant_scoped_select(&query, &requirements, Some(&params)),
                Ok(Some("tid".into())),
                "{query}"
            );
        }
        for branch in [
            "SELECT id FROM visits",
            "SELECT id FROM visits WHERE tenant_id = :other",
            "SELECT id FROM visits WHERE tenant_id = :raw",
            "SELECT id FROM visits WHERE tenant_id = :tid OR 1 = 1",
            "SELECT v.id FROM visits v LEFT JOIN customers c ON c.id = v.id WHERE v.tenant_id = :tid",
            "SELECT id FROM visits WHERE tenant_id = :tid AND id IN (SELECT id FROM customers)",
        ] {
            for query in [format!("{left} UNION ALL {branch}"), format!("WITH items AS ({left} UNION {branch}) SELECT id FROM items")] {
                assert!(verify_tenant_scoped_sql(&query, &requirements, Some(&params)).is_err(), "{query}");
            }
        }
        for query in [
            format!("{left} INTERSECT {right}"),
            format!("{left} EXCEPT {right}"),
            format!("{left} UNION ({right})"),
            format!("({left}) UNION {right}"),
            format!("{left} UNION ALL"),
            format!("{left} UNION DISTINCT {right}"),
            format!("{left} UNION ALL DELETE FROM visits WHERE tenant_id = :tid"),
            format!("{left}; {right}"),
        ] {
            assert!(
                verify_tenant_scoped_sql(&query, &requirements, Some(&params)).is_err(),
                "{query}"
            );
        }
    }

    #[test]
    fn union_schema_and_parameter_checks_keep_branch_aliases_separate() {
        let program = parse(&lex(r#"
            table customers { id: Id primary auto tenant_id: Int required email: String(100) required }
            table visits { id: Id primary auto tenant_id: Int required started: Timestamp required }
            fn main() {}
        "#).unwrap()).unwrap();
        let schema = build_schema(&program).unwrap();
        let params = HashMap::from([("tid".into(), Type::Int), ("wrong".into(), Type::String)]);
        let check = |sql: &str| check_query(sql, &Type::Int, &schema, &params, Span::default());
        for sql in [
            "SELECT r.id FROM customers r WHERE r.tenant_id = :tid UNION ALL SELECT r.id FROM visits r WHERE r.tenant_id = :tid",
            "WITH items AS (SELECT r.id FROM customers r WHERE r.tenant_id = :tid UNION ALL SELECT r.id FROM visits r WHERE r.tenant_id = :tid) SELECT id FROM items",
        ] {
            assert!(check(sql).is_empty(), "{sql}: {:?}", check(sql));
        }
        for sql in [
            "SELECT r.email FROM customers r WHERE r.tenant_id = :tid UNION ALL SELECT r.email FROM visits r WHERE r.tenant_id = :tid",
            "SELECT r.started FROM customers r WHERE r.tenant_id = :tid UNION ALL SELECT r.started FROM visits r WHERE r.tenant_id = :tid",
            "WITH items AS (SELECT r.id FROM customers r WHERE r.tenant_id = :tid UNION ALL SELECT r.missing FROM visits r WHERE r.tenant_id = :tid) SELECT id FROM items",
        ] {
            assert!(check(sql).iter().any(|e| e.message.contains("does not exist")), "{sql}: {:?}", check(sql));
        }
        for sql in [
            "SELECT r.id FROM customers r WHERE r.tenant_id = :wrong UNION ALL SELECT r.id FROM visits r WHERE r.tenant_id = :tid",
            "WITH items AS (SELECT r.id FROM customers r WHERE r.tenant_id = :tid UNION ALL SELECT r.id FROM visits r WHERE r.tenant_id = :wrong) SELECT id FROM items UNION SELECT id FROM customers WHERE tenant_id = :tid",
        ] {
            assert!(check(sql).iter().any(|e| e.message.contains("expects `Int`")), "{sql}: {:?}", check(sql));
        }
    }

    #[test]
    fn verifies_multi_table_tenant_scoped_selects_and_fails_closed_on_bypasses() {
        let tenant_type = Type::Named("TenantId".into());
        let requirements = vec![
            TenantScopeRequirement {
                table: "customers".into(),
                column: "tenant_id".into(),
                tenant_type: tenant_type.clone(),
            },
            TenantScopeRequirement {
                table: "unsubscriptions".into(),
                column: "tenant_id".into(),
                tenant_type: tenant_type.clone(),
            },
            TenantScopeRequirement {
                table: "campaign_exclusions".into(),
                column: "tenant_id".into(),
                tenant_type: tenant_type.clone(),
            },
        ];
        let params = HashMap::from([
            ("tenant_id".into(), tenant_type.clone()),
            ("other_tenant".into(), tenant_type.clone()),
            ("raw_tenant".into(), Type::Int),
            ("campaign_id".into(), Type::Int),
        ]);

        // Positive: campaign recipients with LEFT JOIN exclusions (exact roadmap workflow).
        let campaign_sql = r#"
            SELECT c.id, c.email
            FROM customers c
            LEFT JOIN unsubscriptions u
                ON u.customer_id = c.id AND u.tenant_id = :tenant_id
            LEFT JOIN campaign_exclusions e
                ON e.customer_id = c.id AND e.campaign_id = :campaign_id AND e.tenant_id = :tenant_id
            WHERE c.tenant_id = :tenant_id
              AND (c.active = 1 OR c.vip = 1)
              AND u.id IS NULL
              AND e.id IS NULL
        "#;
        assert_eq!(
            verify_tenant_scoped_select(campaign_sql, &requirements, Some(&params)),
            Ok(Some("tenant_id".into()))
        );

        // Positive: single-table unqualified filter.
        assert_eq!(
            verify_tenant_scoped_select(
                "SELECT id FROM customers WHERE tenant_id = :tenant_id",
                &requirements,
                Some(&params),
            ),
            Ok(Some("tenant_id".into()))
        );

        // Negative: every bypass vector fails closed.
        for (label, sql) in [
            (
                "missing left join tenant filter",
                "SELECT c.id FROM customers c LEFT JOIN unsubscriptions u ON u.customer_id = c.id WHERE c.tenant_id = :tenant_id AND u.id IS NULL",
            ),
            (
                "left join filter placed only in WHERE",
                "SELECT c.id FROM customers c LEFT JOIN unsubscriptions u ON u.customer_id = c.id WHERE c.tenant_id = :tenant_id AND u.tenant_id = :tenant_id",
            ),
            (
                "top-level OR bypass",
                "SELECT c.id FROM customers c WHERE c.tenant_id = :tenant_id OR 1 = 1",
            ),
            (
                "not-equal operator instead of equality",
                "SELECT c.id FROM customers c WHERE c.tenant_id != :tenant_id",
            ),
            (
                "negated tenant filter",
                "SELECT c.id FROM customers c WHERE NOT c.tenant_id = :tenant_id",
            ),
            (
                "raw Int instead of nominal TenantId",
                "SELECT c.id FROM customers c WHERE c.tenant_id = :raw_tenant",
            ),
            (
                "mismatched tenant parameters across joined tables",
                "SELECT c.id FROM customers c INNER JOIN unsubscriptions u ON u.customer_id = c.id AND u.tenant_id = :other_tenant WHERE c.tenant_id = :tenant_id",
            ),
            (
                "subquery bypass",
                "SELECT c.id FROM customers c WHERE c.tenant_id = :tenant_id AND c.id IN (SELECT customer_id FROM unsubscriptions)",
            ),
            (
                "UNION bypass",
                "SELECT id FROM customers WHERE tenant_id = :tenant_id UNION SELECT id FROM customers",
            ),
            (
                "write query",
                "UPDATE customers SET email = 'x@example.com' WHERE tenant_id = :tenant_id",
            ),
            (
                "RIGHT JOIN rejected",
                "SELECT c.id FROM customers c RIGHT JOIN unsubscriptions u ON u.customer_id = c.id AND u.tenant_id = :tenant_id WHERE c.tenant_id = :tenant_id",
            ),
            (
                "quoted identifier rejected",
                "SELECT c.id FROM `customers` c WHERE c.tenant_id = :tenant_id",
            ),
        ] {
            assert!(
                verify_tenant_scoped_select(sql, &requirements, Some(&params)).is_err(),
                "expected fail-closed rejection for case `{label}`: {sql}"
            );
        }

        // 1.7.0 Expanded Tenant SQL Algebra: non-recursive WITH CTEs, GROUP BY / HAVING, and safe batch writes.
        let cte_sql = r#"
            WITH active_customers AS (
                SELECT id, email FROM customers WHERE tenant_id = :tenant_id AND active = 1
            ),
            unsub AS (
                SELECT customer_id FROM unsubscriptions WHERE tenant_id = :tenant_id
            )
            SELECT ac.id, COUNT(u.customer_id) AS unsub_count
            FROM active_customers ac
            LEFT JOIN unsub u ON u.customer_id = ac.id
            GROUP BY ac.id
            HAVING COUNT(u.customer_id) = 0
        "#;
        assert_eq!(
            verify_tenant_scoped_sql(cte_sql, &requirements, Some(&params)),
            Ok(Some("tenant_id".into()))
        );
        assert_eq!(
            verify_tenant_scoped_sql(
                "UPDATE customers SET active = 0 WHERE tenant_id = :tenant_id AND id = :cid",
                &requirements,
                Some(&params),
            ),
            Ok(Some("tenant_id".into()))
        );
        assert_eq!(
            verify_tenant_scoped_sql(
                "DELETE FROM customers WHERE tenant_id = :tenant_id AND id = :cid",
                &requirements,
                Some(&params),
            ),
            Ok(Some("tenant_id".into()))
        );
        assert_eq!(
            verify_tenant_scoped_sql(
                "INSERT INTO customers (tenant_id, email) VALUES (:tenant_id, :email1), (:tenant_id, :email2)",
                &requirements,
                Some(&params),
            ),
            Ok(Some("tenant_id".into()))
        );

        for (label, bad_sql) in [
            (
                "WITH RECURSIVE rejected",
                "WITH RECURSIVE r AS (SELECT id FROM customers WHERE tenant_id = :tenant_id) SELECT id FROM r",
            ),
            (
                "CTE missing tenant filter",
                "WITH ac AS (SELECT id FROM customers) SELECT id FROM ac",
            ),
            (
                "CTE mismatched tenant parameter",
                "WITH ac AS (SELECT id FROM customers WHERE tenant_id = :other_tenant) SELECT ac.id FROM ac INNER JOIN unsubscriptions u ON u.customer_id = ac.id AND u.tenant_id = :tenant_id",
            ),
            (
                "UPDATE modifying tenant_id",
                "UPDATE customers SET tenant_id = :other_tenant WHERE tenant_id = :tenant_id",
            ),
            (
                "UPDATE missing WHERE",
                "UPDATE customers SET active = 0",
            ),
            (
                "DELETE with OR bypass",
                "DELETE FROM customers WHERE tenant_id = :tenant_id OR 1 = 1",
            ),
            (
                "INSERT missing tenant column",
                "INSERT INTO customers (email) VALUES (:email)",
            ),
            (
                "INSERT literal tenant_id rejected",
                "INSERT INTO customers (tenant_id, email) VALUES (1, :email)",
            ),
            (
                "INSERT SELECT rejected",
                "INSERT INTO customers (tenant_id, email) SELECT tenant_id, email FROM customers WHERE tenant_id = :tenant_id",
            ),
            (
                "batch INSERT mismatched tenant params",
                "INSERT INTO customers (tenant_id, email) VALUES (:tenant_id, :e1), (:other_tenant, :e2)",
            ),
        ] {
            assert!(
                verify_tenant_scoped_sql(bad_sql, &requirements, Some(&params)).is_err(),
                "expected fail-closed rejection in 1.7.0 algebra for `{label}`: {bad_sql}"
            );
        }
    }
}
