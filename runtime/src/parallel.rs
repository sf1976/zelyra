//! Parallel execution kept outside the recursive statement dispatch frame.
use super::*;

impl Interpreter<'_, '_> {
    pub(super) fn exec_parallel(
        &mut self,
        body: &Block,
        span: Span,
        env: &mut Environment,
    ) -> Result<Flow, RuntimeError> {
        let mut branches = Vec::new();
        let mut names = HashSet::new();
        for statement in &body.statements {
            let Stmt::BindOrAssign { name, value, .. } = statement else {
                return Err(self.runtime_error(
                    span,
                    "parallel blocks may contain only `name = await expression` bindings",
                ));
            };
            let ExprKind::Await(inner) = &value.kind else {
                return Err(
                    self.runtime_error(value.span, "parallel bindings must await their expression")
                );
            };
            if !names.insert(name.clone()) {
                return Err(self.runtime_error(
                    value.span,
                    format!("parallel binding `{name}` is declared twice"),
                ));
            }
            branches.push((name.as_str(), inner.as_ref(), value.span));
        }
        if branches.len() > MAX_PARALLEL_BRANCHES {
            return Err(self.runtime_error(
                span,
                format!("parallel block exceeds the maximum of {MAX_PARALLEL_BRANCHES} branches"),
            ));
        }
        let mut results = Vec::new();
        let mut branch_outputs = Vec::with_capacity(branches.len());
        let mut first_error = None;
        let interactive = self.execution_context.stream_console_output
            && self
                .active_capabilities
                .last()
                .is_some_and(|caps| caps.contains("Console"));
        std::thread::scope(|scope| {
            let handles = branches
                .iter()
                .map(|(name, expression, branch_span)| {
                    let mut child = Interpreter {
                        program_context: Arc::clone(&self.program_context),
                        output: Vec::new(),
                        decision_trace: None,
                        next_class_object_id: Arc::clone(&self.next_class_object_id),
                        parallel_worker: true,
                        step_budget: self.step_budget.clone(),
                        call_depth_limit: self.call_depth_limit,
                        call_depth: 0,
                        database_url: self.database_url.clone(),
                        database_transaction: self.database_transaction.clone(),
                        transactional_query: None,
                        storage_checked: self.storage_checked,
                        execution_context: self.execution_context.clone(),
                        active_capabilities: self.active_capabilities.clone(),
                        active_type_substitutions: self.active_type_substitutions.clone(),
                        early_return: None,
                    };
                    child.execution_context.stream_console_output = interactive;
                    let mut child_env = env.clone();
                    let stack_size = runtime_stack_size_for_depth(child.call_depth_limit);
                    let worker = std::thread::Builder::new()
                        .name("zelyra-parallel".into())
                        .stack_size(stack_size)
                        .spawn_scoped(scope, move || {
                            let result = child
                                .eval(expression, &mut child_env)
                                .map_err(|error| (*branch_span, error));
                            ((*name).to_owned(), result, child.output)
                        });
                    parallel_worker_result(worker, interactive)
                })
                .collect::<Vec<_>>();
            for handle in handles {
                match handle() {
                    Ok(joined) => match joined {
                        Ok((name, Ok(value), output)) => {
                            branch_outputs.push(output);
                            results.push((name, value));
                        }
                        Ok((_, Err((_, error)), output)) => {
                            branch_outputs.push(output);
                            if first_error.is_none() {
                                first_error = Some(
                                    if error.message.starts_with("execution step budget exceeded") {
                                        // Branch scheduling is concurrent, so report a shared-budget
                                        // failure at the stable parallel statement span.
                                        self.runtime_error(span, error.message)
                                    } else {
                                        error
                                    },
                                );
                            }
                        }
                        Err(_) => {
                            if first_error.is_none() {
                                first_error =
                                    Some(self.runtime_error(span, "parallel task panicked"));
                            }
                        }
                    },
                    Err(_) => {
                        if first_error.is_none() {
                            first_error =
                                Some(self.runtime_error(
                                    span,
                                    "parallel task thread could not be started",
                                ));
                        }
                    }
                }
            }
        });
        for output in branch_outputs {
            if self.execution_context.stream_console_output {
                for line in output {
                    self.execution_context
                        .host_services
                        .write_console_output(&line)
                        .map_err(|error| {
                            self.runtime_error(span, format!("console output failed: {error}"))
                        })?;
                }
            } else {
                self.output.extend(output);
            }
        }
        if let Some(error) = first_error {
            return Err(error);
        }
        for (name, value) in results {
            if env.contains(&name) {
                env.assign(&name, value).map_err(|reason| {
                    self.runtime_error(
                        span,
                        if reason == "immutable" {
                            format!("cannot assign to immutable variable `{name}`")
                        } else {
                            format!("unknown variable `{name}`")
                        },
                    )
                })?;
            } else {
                env.declare(name, value, false);
            }
        }
        Ok(Flow::Continue)
    }
}
