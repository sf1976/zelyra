use super::*;

impl<'program, 'services> Interpreter<'program, 'services> {
    pub(crate) fn eval(
        &mut self,
        expr: &Expr,
        env: &mut Environment,
    ) -> Result<Value, RuntimeError> {
        self.consume_step(expr.span)?;
        match &expr.kind {
            ExprKind::Int(v) => Ok(Value::Int(*v)),
            ExprKind::UInt(v) => Ok(Value::UInt(*v)),
            ExprKind::Float(v) => Ok(Value::Float(*v)),
            ExprKind::Bool(v) => Ok(Value::Bool(*v)),
            ExprKind::String(v) => Ok(Value::String(v.clone())),
            ExprKind::Char(v) => Ok(Value::Char(*v)),
            ExprKind::FunctionValue(name) => {
                let function = self
                    .program_context
                    .functions
                    .get(name)
                    .copied()
                    .ok_or_else(|| {
                        self.runtime_error(expr.span, format!("unknown function value `{name}`"))
                    })?;
                if !function.type_params.is_empty() {
                    return Err(self.runtime_error(
                        expr.span,
                        format!(
                            "generic function `{name}` cannot be stored as a function value yet"
                        ),
                    ));
                }
                Ok(Value::Function(Box::new(FunctionValue {
                    name: name.clone(),
                    params: function
                        .params
                        .iter()
                        .map(|param| param.ty.clone())
                        .collect(),
                    return_type: function.return_type.clone().unwrap_or(Type::Unit),
                    capabilities: function.capabilities.clone(),
                    lambda_params: Vec::new(),
                    lambda_body: None,
                    captures: Vec::new(),
                    bytecode_target: None,
                    bytecode_captures: Vec::new(),
                })))
            }
            ExprKind::Lambda { params, body } => Ok(Value::Function(Box::new(FunctionValue {
                name: "<lambda>".into(),
                params: params
                    .iter()
                    .map(|parameter| parameter.ty.clone())
                    .collect(),
                return_type: Type::Unknown,
                capabilities: Vec::new(),
                lambda_params: params
                    .iter()
                    .map(|parameter| parameter.name.clone())
                    .collect(),
                lambda_body: Some(body.clone()),
                captures: env.visible_values(),
                bytecode_target: None,
                bytecode_captures: Vec::new(),
            }))),
            ExprKind::Array(values) => values
                .iter()
                .map(|value| self.eval(value, env))
                .collect::<Result<Vec<_>, _>>()
                .map(Value::Array),
            ExprKind::Map(entries) => {
                let mut values = Vec::with_capacity(entries.len());
                for (key, value) in entries {
                    let key = self.eval(key, env)?;
                    let value = self.eval(value, env)?;
                    values.push((key, value));
                }
                Ok(Value::Map(normalize_map_entries(values)))
            }
            ExprKind::Record {
                type_name,
                type_args,
                fields,
            } => self.eval_record_value(type_name, type_args, fields, expr.span, env),
            ExprKind::Variable(name) => {
                if let Some(value) = env.get(name) {
                    return Ok(value);
                }
                if name == "None" {
                    return Ok(Value::Option(None));
                }
                if let Some((type_name, variant)) = name.rsplit_once("::") {
                    if let Some(definition) = self.program_context.enum_definitions.get(type_name) {
                        let payload_types = definition
                            .variant_payloads
                            .iter()
                            .find(|(candidate, _)| candidate == variant)
                            .map(|(_, types)| types.as_slice())
                            .ok_or_else(|| {
                                self.runtime_error(
                                    expr.span,
                                    format!("unknown enum variant `{type_name}::{variant}`"),
                                )
                            })?;
                        if !payload_types.is_empty() {
                            return Err(self.runtime_error(
                                expr.span,
                                format!(
                                    "enum variant `{type_name}::{variant}` requires payload values"
                                ),
                            ));
                        }
                        return Ok(Value::Enum {
                            type_name: type_name.to_owned(),
                            type_args: Vec::new(),
                            variant: variant.to_owned(),
                            payloads: Vec::new(),
                        });
                    }
                }
                Err(self.runtime_error(expr.span, format!("unknown variable `{name}`")))
            }
            ExprKind::Call {
                name,
                type_args,
                args,
            } => self.eval_call_expr(name, type_args, args, env, expr.span),
            ExprKind::Unary { op, expr: inner } => {
                let value = self.eval(inner, env)?;
                evaluate_unary_value(*op, value, expr.span)
            }
            ExprKind::Index { target, index } => {
                let target = self.eval(target, env)?;
                let index = self.eval(index, env)?;
                index_collection_value(target, index, expr.span)
            }
            ExprKind::Field { target, field } => {
                let value = self.eval(target, env)?;
                match value {
                    Value::Object { fields, .. } => fields.get(field).cloned().ok_or_else(|| {
                        self.runtime_error(expr.span, format!("record field `{field}` is missing"))
                    }),
                    Value::ClassRef { reference, .. } => {
                        let object = reference.object.lock().map_err(|_| {
                            self.runtime_error(expr.span, "class object is unavailable")
                        })?;
                        object.fields.get(field).cloned().ok_or_else(|| {
                            self.runtime_error(
                                expr.span,
                                format!("class field `{field}` is missing"),
                            )
                        })
                    }
                    value => Err(self.runtime_error(
                        expr.span,
                        format!(
                            "field access requires a record or class, found {}",
                            value.ty()
                        ),
                    )),
                }
            }
            ExprKind::Binary { .. } => {
                let mut cursor = expr;
                let mut operations = Vec::new();
                while let ExprKind::Binary { left, op, right } = &cursor.kind {
                    operations.push((*op, right.as_ref(), cursor.span));
                    cursor = left;
                }
                let mut value = self.eval(cursor, env)?;
                for (op, right, span) in operations.into_iter().rev() {
                    if op == BinaryOp::And && matches!(&value, Value::Bool(false)) {
                        value = Value::Bool(false);
                        continue;
                    }
                    if op == BinaryOp::Or && matches!(&value, Value::Bool(true)) {
                        value = Value::Bool(true);
                        continue;
                    }
                    let right = self.eval(right, env)?;
                    value = self.binary(value, op, right, span)?;
                }
                Ok(value)
            }
            ExprKind::Sql { query, result_type } => {
                let database_query = self.prepare_checked_sql_query(query, env, expr.span)?;
                let database_url = self.database_url.clone().ok_or_else(|| {
                    self.runtime_error(expr.span, "SQL execution requires a database runtime")
                })?;
                self.ensure_database_storage(expr.span)?;
                let result = if let Some(query_executor) = &mut self.transactional_query {
                    query_executor(&database_query).map_err(|error| {
                        self.runtime_error(expr.span, format!("database query failed: {error}"))
                    })?
                } else if let Some(transaction) = &self.database_transaction {
                    transaction
                        .lock()
                        .map_err(|_| {
                            self.runtime_error(
                                expr.span,
                                "interactive database transaction is unavailable",
                            )
                        })?
                        .execute(&database_query)
                        .map_err(|error| {
                            self.runtime_error(expr.span, format!("database query failed: {error}"))
                        })?
                } else {
                    execute_database_query_with_host(
                        &database_url,
                        &database_query,
                        self.execution_context.host_services.as_ref(),
                        expr.span,
                    )?
                };
                Ok(Value::Rows {
                    columns: result.columns,
                    rows: result.rows,
                    metadata: Box::new(SqlRowsMetadata {
                        nulls: result.nulls,
                        column_types: result.column_types,
                    }),
                    result_type: Box::new(result_type.clone()),
                })
            }
            ExprKind::Await(inner) => self.eval(inner, env),
            ExprKind::Try(inner) => match self.eval(inner, env)? {
                Value::Result(Ok(value)) => Ok(*value),
                Value::Result(Err(error)) => {
                    self.early_return = Some(Value::Result(Err(error)));
                    Err(self.runtime_error(expr.span, "early return from `?`"))
                }
                Value::Option(Some(value)) => Ok(*value),
                Value::Option(None) => {
                    self.early_return = Some(Value::Option(None));
                    Err(self.runtime_error(expr.span, "early return from `?`"))
                }
                other => Err(self.runtime_error(
                    expr.span,
                    format!("`?` requires Result or Option, found {}", other.ty()),
                )),
            },
            ExprKind::Match { value, arms } => {
                let scrutinee = self.eval(value, env)?;
                for arm in arms {
                    if let Some(bindings) = match_pattern(&scrutinee, &arm.pattern) {
                        let arm_result = env.with_scope(|env| {
                            for (name, value) in bindings {
                                env.declare(name, value, false);
                            }
                            if let Some(guard) = &arm.guard {
                                let guard_value = self.eval(guard, env)?;
                                let accepted = self.expect_bool(guard_value, guard.span)?;
                                self.trace_rule(DecisionRule::MatchGuard, guard.span, accepted);
                                if !accepted {
                                    return Ok(None);
                                }
                            }
                            self.trace_rule(DecisionRule::MatchArm, arm.pattern.span, true);
                            self.eval(&arm.value, env).map(Some)
                        })?;
                        if let Some(value) = arm_result {
                            return Ok(value);
                        }
                    }
                }
                Err(self.runtime_error(expr.span, "non-exhaustive match at runtime"))
            }
        }
    }
    pub(crate) fn prepare_checked_sql_query(
        &self,
        query: &str,
        env: &Environment,
        span: Span,
    ) -> Result<zelyra_database::Query, RuntimeError> {
        let bound_tenant_param = check_scoped_sql_with_requirements(
            query,
            &self.program_context.tenant_requirements,
            None,
        )
        .map_err(|error| self.runtime_error(span, error))?;
        let capability = sql_required_capability(query);
        self.require_runtime_capability(capability, "SQL access", span)?;
        self.require_runtime_sql_table_scope(query, span)?;
        let Some(_database_url) = self.database_url.as_ref() else {
            return Err(self.runtime_error(span, "SQL execution requires a database runtime"));
        };
        let params = query_parameters(query, env, span)?;
        if let Some(tenant_param) = bound_tenant_param.as_deref() {
            let Some((_, zelyra_database::QueryValue::Int(tenant_id))) =
                params.iter().find(|(name, _)| name == tenant_param)
            else {
                return Err(self.runtime_error(
                    span,
                    format!(
                        "tenant-scoped SQL requires a non-null integer value for `:{tenant_param}`"
                    ),
                ));
            };
            if let SqlTenantContext::ApiSession(verified) = self.execution_context.sql_tenant {
                if verified != Some(*tenant_id) {
                    return Err(self.runtime_error(
                        span,
                        "tenant-scoped API SQL requires the verified session tenant",
                    ));
                }
            }
        }
        Ok(zelyra_database::Query {
            sql: query.to_owned(),
            params,
        })
    }

    pub(crate) fn binary(
        &self,
        left: Value,
        op: BinaryOp,
        right: Value,
        span: Span,
    ) -> Result<Value, RuntimeError> {
        evaluate_binary_value(left, op, right, span)
    }
}
