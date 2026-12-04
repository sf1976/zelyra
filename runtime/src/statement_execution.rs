use super::*;

impl<'program, 'services> Interpreter<'program, 'services> {
    fn check_loop_invariants(
        &mut self,
        invariants: &[Expr],
        env: &mut Environment,
        span: Span,
        phase: &str,
    ) -> Result<(), RuntimeError> {
        for invariant in invariants {
            let value = self.eval(invariant, env)?;
            let accepted = self.expect_bool(value, invariant.span)?;
            let kind = if phase == "before" {
                DecisionRule::InvariantBefore
            } else {
                DecisionRule::InvariantAfter
            };
            self.trace_rule(kind, invariant.span, accepted);
            if !accepted {
                return Err(self.runtime_error(
                    span,
                    format!("loop invariant failed {phase} loop iteration"),
                ));
            }
        }
        Ok(())
    }
    pub(super) fn exec_block(
        &mut self,
        block: &Block,
        env: &mut Environment,
    ) -> Result<Flow, RuntimeError> {
        env.with_scope(|env| {
            for statement in &block.statements {
                match self.exec_statement(statement, env) {
                    Ok(Flow::Continue) => {}
                    Ok(flow) => return Ok(flow),
                    Err(error) => {
                        if let Some(value) = self.early_return.take() {
                            return Ok(Flow::Return(value));
                        }
                        return Err(error);
                    }
                }
            }
            Ok(Flow::Continue)
        })
    }
    fn exec_statement(
        &mut self,
        statement: &Stmt,
        env: &mut Environment,
    ) -> Result<Flow, RuntimeError> {
        self.consume_step(statement_span(statement))?;
        match statement {
            Stmt::Let {
                name,
                value,
                mutable,
                ..
            } => {
                let value = self.eval(value, env)?;
                env.declare(name.clone(), value, *mutable);
                Ok(Flow::Continue)
            }
            Stmt::BindOrAssign { name, value, span } => {
                let value = self.eval(value, env)?;
                if env.contains(name) {
                    env.assign(name, value).map_err(|reason| {
                        self.runtime_error(
                            *span,
                            if reason == "immutable" {
                                format!("cannot assign to immutable variable `{name}`")
                            } else {
                                format!("unknown variable `{name}`")
                            },
                        )
                    })?;
                } else {
                    env.declare(name.clone(), value, false);
                }
                Ok(Flow::Continue)
            }
            Stmt::ArrayIndexAssign {
                name,
                index,
                value,
                operation,
                span,
            } => {
                let index_value = self.eval(index, env)?;
                let Value::Int(index_value) = index_value else {
                    return Err(self.runtime_error(*span, "mutable array index must be Int"));
                };
                let index = usize::try_from(index_value).map_err(|_| {
                    self.runtime_error(index.span, "array index cannot be negative")
                })?;
                let current = if *operation == ArrayIndexAssignOp::Add {
                    Some(
                        env.mutable_array_element(name, index)
                            .map_err(|reason| self.runtime_error(*span, reason))?,
                    )
                } else {
                    None
                };
                let value = self.eval(value, env)?;
                let updated = if let Some(current) = current {
                    self.binary(current, BinaryOp::Add, value, *span)?
                } else {
                    value
                };
                env.assign_mutable_array_element(name, index, updated)
                    .map_err(|reason| self.runtime_error(*span, reason))?;
                Ok(Flow::Continue)
            }
            Stmt::TupleBindOrAssign { names, value, span } => {
                let value = self.eval(value, env)?;
                let Value::Tuple(values) = value else {
                    return Err(self.runtime_error(
                        *span,
                        format!("tuple assignment expects a tuple, found `{}`", value.ty()),
                    ));
                };
                if values.len() != names.len() {
                    return Err(self.runtime_error(
                        *span,
                        format!(
                            "tuple assignment has {} variables but the value has {} items",
                            names.len(),
                            values.len()
                        ),
                    ));
                }
                for name in names {
                    if env.is_mutable(name) == Some(false) {
                        return Err(self.runtime_error(
                            *span,
                            format!("cannot assign to immutable variable `{name}`"),
                        ));
                    }
                }
                for (name, value) in names.iter().zip(values) {
                    if env.contains(name) {
                        env.assign(name, value).map_err(|_| {
                            self.runtime_error(
                                *span,
                                format!("cannot assign to immutable variable `{name}`"),
                            )
                        })?;
                    } else {
                        env.declare(name.clone(), value, false);
                    }
                }
                Ok(Flow::Continue)
            }
            Stmt::Expr(expr) => {
                self.eval(expr, env)?;
                Ok(Flow::Continue)
            }
            Stmt::Return { value, .. } => Ok(Flow::Return(
                value
                    .as_ref()
                    .map(|expr| self.eval(expr, env))
                    .transpose()?
                    .unwrap_or(Value::Unit),
            )),
            Stmt::If {
                condition,
                then_block,
                else_block,
                span,
            } => {
                let condition_value = self.eval(condition, env)?;
                let accepted = self.expect_bool(condition_value, *span)?;
                self.trace_rule(DecisionRule::If, condition.span, accepted);
                if accepted {
                    self.exec_block(then_block, env)
                } else if let Some(block) = else_block {
                    self.exec_block(block, env)
                } else {
                    Ok(Flow::Continue)
                }
            }
            Stmt::While {
                condition,
                invariants,
                body,
                span,
            } => {
                loop {
                    self.consume_step(*span)?;
                    self.check_loop_invariants(invariants, env, *span, "before")?;
                    let condition_value = self.eval(condition, env)?;
                    let accepted = self.expect_bool(condition_value, *span)?;
                    self.trace_rule(DecisionRule::While, condition.span, accepted);
                    if !accepted {
                        break;
                    }
                    let flow = self.exec_block(body, env)?;
                    self.check_loop_invariants(invariants, env, *span, "after")?;
                    match flow {
                        Flow::Continue => {}
                        Flow::LoopContinue => continue,
                        Flow::Break => break,
                        flow @ Flow::Return(_) => return Ok(flow),
                    }
                }
                Ok(Flow::Continue)
            }
            Stmt::For {
                name,
                additional_names,
                iterable,
                body,
                span,
            } => {
                let values: Box<dyn Iterator<Item = Value>> = match &iterable.kind {
                    ExprKind::Call {
                        name: call,
                        type_args,
                        args,
                    } if call == "range" => {
                        if !type_args.is_empty() || !(2..=3).contains(&args.len()) {
                            return Err(self.runtime_error(
                                *span,
                                "range expects two Int bounds and an optional Int step",
                            ));
                        }
                        let start = self.eval(&args[0], env)?;
                        let end = self.eval(&args[1], env)?;
                        let (Value::Int(start), Value::Int(end)) = (start, end) else {
                            return Err(self.runtime_error(
                                *span,
                                "range expects two Int bounds and an optional Int step",
                            ));
                        };
                        let step = match args.get(2) {
                            Some(expression) => match self.eval(expression, env)? {
                                Value::Int(step) => step,
                                _ => {
                                    return Err(self.runtime_error(
                                        expression.span,
                                        "range step must be an Int",
                                    ));
                                }
                            },
                            None => 1,
                        };
                        if step == 0 {
                            return Err(self.runtime_error(
                                args.get(2).map_or(*span, |step| step.span),
                                "range step must not be zero",
                            ));
                        }
                        Box::new(integer_range(start, end, step).map(Value::Int))
                    }
                    _ => {
                        let iterable_value = self.eval(iterable, env)?;
                        match iterable_value {
                            Value::Array(values) | Value::Set(values) => {
                                Box::new(values.into_iter())
                            }
                            value => {
                                return Err(self.runtime_error(
                                    *span,
                                    format!(
                                        "`for ... in` expects an array or Set, found {}",
                                        value.ty()
                                    ),
                                ));
                            }
                        }
                    }
                };
                for value in values {
                    self.consume_step(*span)?;
                    let flow = env.with_scope(|env| {
                        if additional_names.is_empty() {
                            env.declare(name.clone(), value, false);
                        } else {
                            let Value::Tuple(values) = value else {
                                return Err(self.runtime_error(
                                    *span,
                                    "tuple loop pattern received a non-tuple value",
                                ));
                            };
                            if values.len() != additional_names.len() + 1 {
                                return Err(self.runtime_error(
                                    *span,
                                    format!(
                                        "tuple loop pattern expects {} values, found {}",
                                        additional_names.len() + 1,
                                        values.len()
                                    ),
                                ));
                            }
                            let mut values = values.into_iter();
                            env.declare(
                                name.clone(),
                                values.next().expect("tuple arity checked"),
                                false,
                            );
                            for name in additional_names {
                                env.declare(
                                    name.clone(),
                                    values.next().expect("tuple arity checked"),
                                    false,
                                );
                            }
                        }
                        self.exec_block(body, env)
                    })?;
                    match flow {
                        Flow::Continue | Flow::LoopContinue => {}
                        Flow::Break => break,
                        flow @ Flow::Return(_) => return Ok(flow),
                    }
                }
                Ok(Flow::Continue)
            }
            Stmt::Loop {
                invariants,
                body,
                span,
            } => {
                loop {
                    self.consume_step(*span)?;
                    self.check_loop_invariants(invariants, env, *span, "before")?;
                    let flow = self.exec_block(body, env)?;
                    self.check_loop_invariants(invariants, env, *span, "after")?;
                    match flow {
                        Flow::Continue => {}
                        Flow::LoopContinue => continue,
                        Flow::Break => break,
                        flow @ Flow::Return(_) => return Ok(flow),
                    }
                }
                Ok(Flow::Continue)
            }
            Stmt::Break { .. } => Ok(Flow::Break),
            Stmt::Continue { .. } => Ok(Flow::LoopContinue),
            Stmt::Match { value, arms, span } => {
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
                            self.exec_block(&arm.body, env).map(Some)
                        })?;
                        if let Some(flow) = arm_result {
                            return Ok(flow);
                        }
                    }
                }
                Err(self.runtime_error(*span, "non-exhaustive match at runtime"))
            }
            Stmt::Transaction { body, span } => {
                if body.statements.is_empty() {
                    return Err(self
                        .runtime_error(*span, "transaction must contain at least one statement"));
                }
                let simple_batch = body.statements.iter().all(|statement| match statement {
                    Stmt::Expr(Expr {
                        kind: ExprKind::Sql { .. },
                        ..
                    }) => true,
                    Stmt::Let {
                        value:
                            Expr {
                                kind:
                                    ExprKind::Sql {
                                        result_type: Type::Unit,
                                        ..
                                    },
                                ..
                            },
                        ..
                    } => true,
                    Stmt::Expr(Expr {
                        kind: ExprKind::Call { name, .. },
                        ..
                    }) => matches!(
                        name.as_str(),
                        "mail_queue" | "mail_queue_template" | "mail_queue_account"
                    ),
                    _ => false,
                });
                if simple_batch {
                    if self.transactional_query.is_some() {
                        // A transaction block inside a caller-owned transaction is
                        // a logical batch, not a second transaction. The outer
                        // request owns commit/rollback and every queued query uses
                        // its borrowed executor.
                        let queries = transaction_queries(self, body, env, *span)?;
                        self.ensure_database_storage(*span)?;
                        for query in queries {
                            let result = match self.transactional_query.as_deref_mut() {
                                Some(query_executor) => query_executor(&query),
                                None => {
                                    return Err(RuntimeError {
                                        message: "borrowed database transaction is unavailable"
                                            .into(),
                                        span: *span,
                                    });
                                }
                            };
                            if let Err(error) = result {
                                return Err(RuntimeError {
                                    message: format!("database transaction failed: {error}"),
                                    span: *span,
                                });
                            }
                        }
                        return Ok(Flow::Continue);
                    }
                    let Some(database_url) = self.database_url.clone() else {
                        return Err(self.runtime_error(
                            *span,
                            "transaction execution requires a database runtime",
                        ));
                    };
                    let queries = transaction_queries(self, body, env, *span)?;
                    self.ensure_database_storage(*span)?;
                    if let Some(transaction) = &self.database_transaction {
                        transaction
                            .lock()
                            .map_err(|_| {
                                self.runtime_error(
                                    *span,
                                    "interactive database transaction is unavailable",
                                )
                            })?
                            .execute_batch(&queries)
                            .map_err(|error| {
                                self.runtime_error(
                                    *span,
                                    format!("database transaction failed: {error}"),
                                )
                            })?;
                    } else {
                        self.execution_context
                            .host_services
                            .execute_database_batch(&database_url, &queries, true)
                            .map_err(|error| {
                                self.runtime_error(
                                    *span,
                                    format!("database transaction failed: {error}"),
                                )
                            })?;
                    }
                    return Ok(Flow::Continue);
                }

                // Decision transaction: allows control flow (`let`, `if`, loops,
                // `match`, `sql_decode`, helper calls, `mail_queue`, and early
                // `return`) on a single database transaction. Returning `Err(...)`
                // or raising a runtime error rolls back automatically.
                if self.transactional_query.is_some() || self.database_transaction.is_some() {
                    self.ensure_database_storage(*span)?;
                    return self.exec_block(body, env);
                }
                let Some(database_url) = self.database_url.clone() else {
                    return Err(self.runtime_error(
                        *span,
                        "transaction execution requires a database runtime",
                    ));
                };
                self.ensure_database_storage(*span)?;
                let host_services = Arc::clone(&self.execution_context.host_services);
                let mut outcome: Option<Result<Flow, RuntimeError>> = None;
                let mut rolled_back_for_err_return = false;
                let tx_result = host_services.run_database_transaction(&database_url, &mut |tx| {
                    let mut child = AstInterpreter {
                        program_context: Arc::clone(&self.program_context),
                        output: std::mem::take(&mut self.output),
                        next_class_object_id: Arc::clone(&self.next_class_object_id),
                        parallel_worker: self.parallel_worker,
                        step_budget: std::mem::replace(
                            &mut self.step_budget,
                            StepBudget::new(None),
                        ),
                        call_depth_limit: self.call_depth_limit,
                        call_depth: self.call_depth,
                        database_url: self.database_url.clone(),
                        database_transaction: None,
                        transactional_query: Some(tx),
                        storage_checked: self.storage_checked,
                        execution_context: self.execution_context.clone(),
                        active_capabilities: std::mem::take(&mut self.active_capabilities),
                        active_type_substitutions: std::mem::take(
                            &mut self.active_type_substitutions,
                        ),
                        early_return: None,
                        decision_trace: None,
                    };
                    let flow = child.exec_block(body, env);
                    self.output = child.output;
                    self.step_budget = child.step_budget;
                    self.call_depth = child.call_depth;
                    self.storage_checked = child.storage_checked;
                    self.active_capabilities = child.active_capabilities;
                    self.active_type_substitutions = child.active_type_substitutions;
                    let should_rollback = match &flow {
                        Err(_) => true,
                        Ok(Flow::Return(Value::Result(Err(_)))) => {
                            rolled_back_for_err_return = true;
                            true
                        }
                        Ok(_) => false,
                    };
                    outcome = Some(flow);
                    if should_rollback {
                        Err("transaction rolled back".into())
                    } else {
                        Ok(())
                    }
                });
                match outcome {
                    Some(Err(error)) => Err(error),
                    Some(Ok(flow)) if rolled_back_for_err_return => Ok(flow),
                    Some(Ok(flow)) => {
                        if let Err(error) = tx_result {
                            return Err(self.runtime_error(
                                *span,
                                format!("database transaction failed: {error}"),
                            ));
                        }
                        Ok(flow)
                    }
                    None => Err(self.runtime_error(
                        *span,
                        format!(
                            "database transaction failed: {}",
                            tx_result
                                .err()
                                .unwrap_or_else(|| "transaction did not execute".into())
                        ),
                    )),
                }
            }
            Stmt::Parallel { body, span } => {
                if self.decision_trace.is_some() {
                    return Err(self.runtime_error(
                        *span,
                        "parallel execution is unavailable in decision tracing",
                    ));
                }
                if self.transactional_query.is_some() {
                    return Err(self.runtime_error(
                        *span,
                        "parallel execution is unavailable inside a borrowed database transaction",
                    ));
                }
                self.exec_parallel(body, *span, env)
            }
        }
    }
    pub(crate) fn expect_bool(&self, value: Value, span: Span) -> Result<bool, RuntimeError> {
        match value {
            Value::Bool(v) => Ok(v),
            other => Err(self.runtime_error(span, format!("expected Bool, found {}", other.ty()))),
        }
    }
}
