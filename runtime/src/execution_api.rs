//! Public execution entry points for the AST reference backend.
//!
//! This module owns interpreter construction, policy wiring, and bounded
//! runtime-thread dispatch while preserving the crate's existing public API.
use super::*;

pub fn execute(program: &Program) -> Result<Vec<String>, RuntimeError> {
    execute_internal(program, None, None, None)
}

pub fn execute_captured_with_capabilities_and_policies(
    program: &Program,
    grants: Option<&HashSet<String>>,
    policy: Option<&RuntimePolicy>,
) -> ExecutionOutcome {
    execute_internal_captured(program, None, grants.cloned(), policy.cloned())
}

/// Execute with an embedding-provided host-service implementation.
/// Capability checks, runtime policies, and step limits remain in force.
pub fn execute_with_host_services(
    program: &Program,
    host_services: Arc<dyn HostServices>,
    grants: Option<&HashSet<String>>,
    policy: Option<&RuntimePolicy>,
) -> Result<Vec<String>, RuntimeError> {
    execute_internal_with_host_services(
        program,
        None,
        grants.cloned(),
        policy.cloned(),
        host_services,
    )
}

/// Captured-output variant of [`execute_with_host_services`].
pub fn execute_captured_with_host_services(
    program: &Program,
    host_services: Arc<dyn HostServices>,
    grants: Option<&HashSet<String>>,
    policy: Option<&RuntimePolicy>,
) -> ExecutionOutcome {
    execute_internal_captured_with_host_services(
        program,
        None,
        grants.cloned(),
        policy.cloned(),
        host_services,
    )
}

/// Captured-output host-service execution with an explicit database runtime.
pub fn execute_captured_with_database_and_host_services(
    program: &Program,
    database_url: &str,
    host_services: Arc<dyn HostServices>,
    grants: Option<&HashSet<String>>,
    policy: Option<&RuntimePolicy>,
) -> ExecutionOutcome {
    execute_internal_captured_with_host_services(
        program,
        Some(database_url.to_owned()),
        grants.cloned(),
        policy.cloned(),
        host_services,
    )
}

/// Execute with host services and an explicit database runtime.
pub fn execute_with_database_and_host_services(
    program: &Program,
    database_url: &str,
    host_services: Arc<dyn HostServices>,
    grants: Option<&HashSet<String>>,
    policy: Option<&RuntimePolicy>,
) -> Result<Vec<String>, RuntimeError> {
    execute_internal_with_host_services(
        program,
        Some(database_url.to_owned()),
        grants.cloned(),
        policy.cloned(),
        host_services,
    )
}

pub fn execute_captured_with_database_and_capabilities_and_policies(
    program: &Program,
    database_url: &str,
    grants: Option<&HashSet<String>>,
    policy: Option<&RuntimePolicy>,
) -> ExecutionOutcome {
    execute_internal_captured(
        program,
        Some(database_url.to_owned()),
        grants.cloned(),
        policy.cloned(),
    )
}

pub fn execute_with_database(
    program: &Program,
    database_url: &str,
) -> Result<Vec<String>, RuntimeError> {
    execute_internal(program, Some(database_url.to_owned()), None, None)
}

pub fn execute_with_capabilities(
    program: &Program,
    grants: Option<&HashSet<String>>,
) -> Result<Vec<String>, RuntimeError> {
    execute_internal(program, None, grants.cloned(), None)
}

pub fn execute_with_database_and_capabilities(
    program: &Program,
    database_url: &str,
    grants: Option<&HashSet<String>>,
) -> Result<Vec<String>, RuntimeError> {
    execute_internal(
        program,
        Some(database_url.to_owned()),
        grants.cloned(),
        None,
    )
}

pub fn execute_with_capabilities_and_filesystem_policy(
    program: &Program,
    grants: Option<&HashSet<String>>,
    filesystem_policy: Option<&FileSystemPolicy>,
) -> Result<Vec<String>, RuntimeError> {
    execute_internal(
        program,
        None,
        grants.cloned(),
        Some(RuntimePolicy {
            filesystem: filesystem_policy.cloned(),
            network: None,
            process: None,
            mail: None,
            step_budget: None,
            max_stack_depth: None,
            package_settings: None,
        }),
    )
}

pub fn execute_with_capabilities_and_policies(
    program: &Program,
    grants: Option<&HashSet<String>>,
    policy: Option<&RuntimePolicy>,
) -> Result<Vec<String>, RuntimeError> {
    execute_internal(program, None, grants.cloned(), policy.cloned())
}

pub fn execute_with_database_and_capabilities_and_filesystem_policy(
    program: &Program,
    database_url: &str,
    grants: Option<&HashSet<String>>,
    filesystem_policy: Option<&FileSystemPolicy>,
) -> Result<Vec<String>, RuntimeError> {
    execute_internal(
        program,
        Some(database_url.to_owned()),
        grants.cloned(),
        Some(RuntimePolicy {
            filesystem: filesystem_policy.cloned(),
            network: None,
            process: None,
            mail: None,
            step_budget: None,
            max_stack_depth: None,
            package_settings: None,
        }),
    )
}

pub fn execute_with_database_and_capabilities_and_policies(
    program: &Program,
    database_url: &str,
    grants: Option<&HashSet<String>>,
    policy: Option<&RuntimePolicy>,
) -> Result<Vec<String>, RuntimeError> {
    execute_internal(
        program,
        Some(database_url.to_owned()),
        grants.cloned(),
        policy.cloned(),
    )
}

pub fn execute_function(
    program: &Program,
    name: &str,
    args: Vec<Value>,
    database_url: Option<&str>,
) -> Result<Value, RuntimeError> {
    execute_function_with_capabilities_and_filesystem_policy(
        program,
        name,
        args,
        database_url,
        None,
        None,
    )
}

pub fn execute_function_with_capabilities_and_policies(
    program: &Program,
    name: &str,
    args: Vec<Value>,
    database_url: Option<&str>,
    grants: Option<&HashSet<String>>,
    policy: Option<&RuntimePolicy>,
) -> Result<Value, RuntimeError> {
    execute_function_with_host_services_and_capabilities_and_policies(
        program,
        name,
        args,
        database_url,
        grants,
        policy,
        Arc::new(SystemHostServices),
    )
}

/// Execute an API handler with the verified tenant supplied by the web host.
/// Tenant-scoped SQL requires this identity throughout the handler's call tree.
pub fn execute_api_function_with_capabilities_and_policies(
    program: &Program,
    name: &str,
    args: Vec<Value>,
    database_url: Option<&str>,
    grants: Option<&HashSet<String>>,
    policy: Option<&RuntimePolicy>,
    verified_tenant_id: Option<i64>,
) -> Result<Value, RuntimeError> {
    execute_function_with_services(
        program,
        name,
        args,
        database_url,
        grants,
        policy,
        RuntimeServices {
            host_services: Arc::new(SystemHostServices),
            stream_console_output: false,
            sql_tenant: SqlTenantContext::ApiSession(verified_tenant_id),
            database_transaction: None,
            transactional_query: None,
        },
    )
}

/// Execute a handler for a database outbox event carrying a tenant stamped by
/// `mail_queue`. This context is deliberately separate from an authenticated
/// API session: it supplies only the tenant binding needed to select the
/// server-owned mail account while the trusted outbox worker processes a row.
pub fn execute_outbox_function_with_capabilities_and_policies(
    program: &Program,
    name: &str,
    args: Vec<Value>,
    database_url: Option<&str>,
    grants: Option<&HashSet<String>>,
    policy: Option<&RuntimePolicy>,
    tenant_id: i64,
) -> Result<Value, RuntimeError> {
    execute_function_with_services(
        program,
        name,
        args,
        database_url,
        grants,
        policy,
        RuntimeServices {
            host_services: Arc::new(SystemHostServices),
            stream_console_output: false,
            sql_tenant: SqlTenantContext::OutboxWorker(tenant_id),
            database_transaction: None,
            transactional_query: None,
        },
    )
}

/// Execute a function using caller-supplied host services.
pub fn execute_function_with_host_services_and_capabilities_and_policies(
    program: &Program,
    name: &str,
    args: Vec<Value>,
    database_url: Option<&str>,
    grants: Option<&HashSet<String>>,
    policy: Option<&RuntimePolicy>,
    host_services: Arc<dyn HostServices>,
) -> Result<Value, RuntimeError> {
    execute_function_with_services(
        program,
        name,
        args,
        database_url,
        grants,
        policy,
        RuntimeServices {
            host_services,
            stream_console_output: false,
            sql_tenant: SqlTenantContext::Caller,
            database_transaction: None,
            transactional_query: None,
        },
    )
}

fn execute_function_with_services(
    program: &Program,
    name: &str,
    args: Vec<Value>,
    database_url: Option<&str>,
    grants: Option<&HashSet<String>>,
    policy: Option<&RuntimePolicy>,
    services: RuntimeServices<'_>,
) -> Result<Value, RuntimeError> {
    let depth = effective_function_call_depth(policy.and_then(|policy| policy.max_stack_depth));
    run_on_runtime_stack(runtime_stack_size_for_depth(depth), || {
        let (result, _) = execute_function_on_runtime_stack(
            program,
            name,
            args,
            database_url,
            grants,
            policy,
            services,
        );
        result
    })
}

/// Execute a named function while preserving output produced before a runtime
/// failure. This is intended for command/task entry points that need the same
/// runtime policy and capability checks as `main`.
pub fn execute_function_captured_with_capabilities_and_policies(
    program: &Program,
    name: &str,
    args: Vec<Value>,
    database_url: Option<&str>,
    grants: Option<&HashSet<String>>,
    policy: Option<&RuntimePolicy>,
) -> FunctionExecutionOutcome {
    execute_function_captured_with_host_services_and_capabilities_and_policies(
        program,
        name,
        args,
        database_url,
        grants,
        policy,
        Arc::new(SystemHostServices),
    )
}

/// Captured-output variant of [`execute_function_with_host_services_and_capabilities_and_policies`].
pub fn execute_function_captured_with_host_services_and_capabilities_and_policies(
    program: &Program,
    name: &str,
    args: Vec<Value>,
    database_url: Option<&str>,
    grants: Option<&HashSet<String>>,
    policy: Option<&RuntimePolicy>,
    host_services: Arc<dyn HostServices>,
) -> FunctionExecutionOutcome {
    execute_function_captured_with_host_services_and_capabilities_and_policies_output_mode(
        program,
        name,
        args,
        database_url,
        grants,
        policy,
        RuntimeServices {
            host_services,
            stream_console_output: false,
            sql_tenant: SqlTenantContext::Caller,
            database_transaction: None,
            transactional_query: None,
        },
    )
}

/// Execute a named function with immediate host output while preserving the
/// normal runtime policies and capability checks. Output is not also retained
/// in the captured result.
pub fn execute_function_streaming_captured_with_host_services_and_capabilities_and_policies(
    program: &Program,
    name: &str,
    args: Vec<Value>,
    database_url: Option<&str>,
    grants: Option<&HashSet<String>>,
    policy: Option<&RuntimePolicy>,
    host_services: Arc<dyn HostServices>,
) -> FunctionExecutionOutcome {
    execute_function_captured_with_host_services_and_capabilities_and_policies_output_mode(
        program,
        name,
        args,
        database_url,
        grants,
        policy,
        RuntimeServices {
            host_services,
            stream_console_output: true,
            sql_tenant: SqlTenantContext::Caller,
            database_transaction: None,
            transactional_query: None,
        },
    )
}

fn execute_function_captured_with_host_services_and_capabilities_and_policies_output_mode(
    program: &Program,
    name: &str,
    args: Vec<Value>,
    database_url: Option<&str>,
    grants: Option<&HashSet<String>>,
    policy: Option<&RuntimePolicy>,
    services: RuntimeServices<'_>,
) -> FunctionExecutionOutcome {
    let depth = effective_function_call_depth(policy.and_then(|policy| policy.max_stack_depth));
    match run_on_runtime_stack(runtime_stack_size_for_depth(depth), || {
        Ok(execute_function_on_runtime_stack(
            program,
            name,
            args,
            database_url,
            grants,
            policy,
            services,
        ))
    }) {
        Ok((Ok(value), output)) => FunctionExecutionOutcome {
            output,
            value: Some(value),
            error: None,
        },
        Ok((Err(error), output)) => FunctionExecutionOutcome {
            output,
            value: None,
            error: Some(error),
        },
        Err(error) => FunctionExecutionOutcome {
            output: Vec::new(),
            value: None,
            error: Some(error),
        },
    }
}

/// Execute a function with each SQL query routed through a caller-owned active
/// request transaction. The query bridge is borrowed for the duration of this
/// bounded execution and cannot escape it.
pub fn execute_function_captured_with_transactional_query<'services>(
    program: &Program,
    name: &str,
    args: Vec<Value>,
    database_url: &str,
    grants: Option<&HashSet<String>>,
    policy: Option<&RuntimePolicy>,
    query: &'services mut (dyn FnMut(
        &zelyra_database::Query,
    ) -> Result<zelyra_database::QueryResult, String>
                        + Send
                        + 'services),
) -> FunctionExecutionOutcome {
    execute_function_captured_with_transactional_query_context(
        program,
        name,
        args,
        TransactionalExecutionContext {
            database_url,
            grants,
            policy,
            sql_tenant: SqlTenantContext::Caller,
        },
        query,
    )
}

/// A tenant identity authenticated by the embedding host, together with the
/// policies applied while executing on its existing transaction.
pub struct VerifiedApiTransactionContext<'a> {
    pub database_url: &'a str,
    pub grants: Option<&'a HashSet<String>>,
    pub policy: Option<&'a RuntimePolicy>,
    pub tenant_id: i64,
}

struct TransactionalExecutionContext<'a> {
    database_url: &'a str,
    grants: Option<&'a HashSet<String>>,
    policy: Option<&'a RuntimePolicy>,
    sql_tenant: SqlTenantContext,
}

/// Execute inside an existing transaction using a tenant identity independently
/// verified by the embedding host. The host must authenticate that identity;
/// this function does not validate tokens or sessions itself.
pub fn execute_api_function_captured_with_transactional_query<'services>(
    program: &Program,
    name: &str,
    args: Vec<Value>,
    context: VerifiedApiTransactionContext<'_>,
    query: &'services mut (dyn FnMut(
        &zelyra_database::Query,
    ) -> Result<zelyra_database::QueryResult, String>
                        + Send
                        + 'services),
) -> FunctionExecutionOutcome {
    if context.tenant_id <= 0 {
        return FunctionExecutionOutcome {
            output: Vec::new(),
            value: None,
            error: Some(RuntimeError {
                message: "verified tenant must be positive".into(),
                span: Span::default(),
            }),
        };
    }
    execute_function_captured_with_transactional_query_context(
        program,
        name,
        args,
        TransactionalExecutionContext {
            database_url: context.database_url,
            grants: context.grants,
            policy: context.policy,
            sql_tenant: SqlTenantContext::ApiSession(Some(context.tenant_id)),
        },
        query,
    )
}

fn execute_function_captured_with_transactional_query_context<'services>(
    program: &Program,
    name: &str,
    args: Vec<Value>,
    context: TransactionalExecutionContext<'_>,
    query: &'services mut (dyn FnMut(
        &zelyra_database::Query,
    ) -> Result<zelyra_database::QueryResult, String>
                        + Send
                        + 'services),
) -> FunctionExecutionOutcome {
    let depth =
        effective_function_call_depth(context.policy.and_then(|policy| policy.max_stack_depth));
    match run_on_runtime_stack(runtime_stack_size_for_depth(depth), move || {
        Ok(execute_function_on_runtime_stack(
            program,
            name,
            args,
            Some(context.database_url),
            context.grants,
            context.policy,
            RuntimeServices {
                host_services: Arc::new(SystemHostServices),
                stream_console_output: false,
                sql_tenant: context.sql_tenant,
                database_transaction: None,
                transactional_query: Some(query),
            },
        ))
    }) {
        Ok((Ok(value), output)) => FunctionExecutionOutcome {
            output,
            value: Some(value),
            error: None,
        },
        Ok((Err(error), output)) => FunctionExecutionOutcome {
            output,
            value: None,
            error: Some(error),
        },
        Err(error) => FunctionExecutionOutcome {
            output: Vec::new(),
            value: None,
            error: Some(error),
        },
    }
}

/// Evaluate a CRUD action guard and, when it allows the operation, its handler
/// using one interpreter. The guard runs under its declared capability set;
/// the handler's SQL uses the caller-owned request transaction.
#[allow(clippy::too_many_arguments)]
pub fn execute_guarded_function_captured_with_transactional_query<'services>(
    program: &Program,
    guard_name: &str,
    function_name: &str,
    args: Vec<Value>,
    database_url: &str,
    grants: Option<&HashSet<String>>,
    policy: Option<&RuntimePolicy>,
    query: &'services mut (dyn FnMut(
        &zelyra_database::Query,
    ) -> Result<zelyra_database::QueryResult, String>
                        + Send
                        + 'services),
) -> GuardedFunctionExecutionOutcome {
    let depth = effective_function_call_depth(policy.and_then(|policy| policy.max_stack_depth));
    let result = run_on_runtime_stack(runtime_stack_size_for_depth(depth), move || {
        let mut interpreter = Interpreter::new(
            program,
            Some(database_url.to_owned()),
            grants.cloned(),
            policy.cloned(),
            RuntimeServices {
                host_services: Arc::new(SystemHostServices),
                stream_console_output: false,
                sql_tenant: SqlTenantContext::Caller,
                database_transaction: None,
                transactional_query: None,
            },
        );
        let mut guard_rejected = false;
        let mut value = None;
        let mut error = None;
        let mut failed_in_guard = false;
        match interpreter.call(guard_name, args.clone(), Span::default()) {
            Ok(Value::Bool(true)) => guard_rejected = true,
            Ok(_) => {}
            Err(runtime_error) => {
                error = Some(runtime_error);
                failed_in_guard = true;
            }
        }
        if !guard_rejected && error.is_none() {
            interpreter.transactional_query = Some(query);
            match interpreter.call(function_name, args, Span::default()) {
                Ok(result) => value = Some(result),
                Err(runtime_error) => error = Some(runtime_error),
            }
        }
        Ok((
            interpreter.output,
            value,
            error,
            guard_rejected,
            failed_in_guard,
        ))
    });
    match result {
        Ok((output, value, error, guard_rejected, failed_in_guard)) => {
            GuardedFunctionExecutionOutcome {
                output,
                value,
                error,
                guard_rejected,
                failed_in_guard,
            }
        }
        Err(error) => GuardedFunctionExecutionOutcome {
            output: Vec::new(),
            value: None,
            error: Some(error),
            guard_rejected: false,
            failed_in_guard: false,
        },
    }
}

/// Execute one function with an interactive MariaDB transaction shared by all
/// database operations in that function. The caller owns transaction lifetime.
pub fn execute_function_captured_with_mariadb_transaction(
    program: &Program,
    name: &str,
    args: Vec<Value>,
    database_url: &str,
    grants: Option<&HashSet<String>>,
    policy: Option<&RuntimePolicy>,
    transaction: Arc<Mutex<zelyra_database::MariaDbInteractiveTransaction>>,
) -> FunctionExecutionOutcome {
    let depth = effective_function_call_depth(policy.and_then(|policy| policy.max_stack_depth));
    match run_on_runtime_stack(runtime_stack_size_for_depth(depth), || {
        Ok(execute_function_on_runtime_stack(
            program,
            name,
            args,
            Some(database_url),
            grants,
            policy,
            RuntimeServices {
                host_services: Arc::new(SystemHostServices),
                stream_console_output: false,
                sql_tenant: SqlTenantContext::Caller,
                database_transaction: Some(transaction),
                transactional_query: None,
            },
        ))
    }) {
        Ok((Ok(value), output)) => FunctionExecutionOutcome {
            output,
            value: Some(value),
            error: None,
        },
        Ok((Err(error), output)) => FunctionExecutionOutcome {
            output,
            value: None,
            error: Some(error),
        },
        Err(error) => FunctionExecutionOutcome {
            output: Vec::new(),
            value: None,
            error: Some(error),
        },
    }
}

fn execute_function_on_runtime_stack<'services>(
    program: &Program,
    name: &str,
    args: Vec<Value>,
    database_url: Option<&str>,
    grants: Option<&HashSet<String>>,
    policy: Option<&RuntimePolicy>,
    services: RuntimeServices<'services>,
) -> (Result<Value, RuntimeError>, Vec<String>) {
    let mut interpreter = Interpreter::new(
        program,
        database_url.map(str::to_owned),
        grants.cloned(),
        policy.cloned(),
        services,
    );
    let result = interpreter.call(name, args, Span::default());
    (result, interpreter.output)
}

pub fn execute_function_with_capabilities(
    program: &Program,
    name: &str,
    args: Vec<Value>,
    database_url: Option<&str>,
    grants: Option<&HashSet<String>>,
) -> Result<Value, RuntimeError> {
    execute_function_with_capabilities_and_filesystem_policy(
        program,
        name,
        args,
        database_url,
        grants,
        None,
    )
}

pub fn execute_function_with_capabilities_and_filesystem_policy(
    program: &Program,
    name: &str,
    args: Vec<Value>,
    database_url: Option<&str>,
    grants: Option<&HashSet<String>>,
    filesystem_policy: Option<&FileSystemPolicy>,
) -> Result<Value, RuntimeError> {
    execute_function_with_capabilities_and_policies(
        program,
        name,
        args,
        database_url,
        grants,
        Some(&RuntimePolicy {
            filesystem: filesystem_policy.cloned(),
            network: None,
            process: None,
            mail: None,
            step_budget: None,
            max_stack_depth: None,
            package_settings: None,
        }),
    )
}

fn execute_internal(
    program: &Program,
    database_url: Option<String>,
    granted_capabilities: Option<HashSet<String>>,
    policy: Option<RuntimePolicy>,
) -> Result<Vec<String>, RuntimeError> {
    execute_internal_with_host_services(
        program,
        database_url,
        granted_capabilities,
        policy,
        Arc::new(SystemHostServices),
    )
}

fn execute_internal_with_host_services(
    program: &Program,
    database_url: Option<String>,
    granted_capabilities: Option<HashSet<String>>,
    policy: Option<RuntimePolicy>,
    host_services: Arc<dyn HostServices>,
) -> Result<Vec<String>, RuntimeError> {
    execute_internal_captured_with_host_services(
        program,
        database_url,
        granted_capabilities,
        policy,
        host_services,
    )
    .into_result()
}

fn execute_internal_captured(
    program: &Program,
    database_url: Option<String>,
    granted_capabilities: Option<HashSet<String>>,
    policy: Option<RuntimePolicy>,
) -> ExecutionOutcome {
    execute_internal_captured_with_host_services(
        program,
        database_url,
        granted_capabilities,
        policy,
        Arc::new(SystemHostServices),
    )
}

fn execute_internal_captured_with_host_services(
    program: &Program,
    database_url: Option<String>,
    granted_capabilities: Option<HashSet<String>>,
    policy: Option<RuntimePolicy>,
    host_services: Arc<dyn HostServices>,
) -> ExecutionOutcome {
    let depth =
        effective_function_call_depth(policy.as_ref().and_then(|policy| policy.max_stack_depth));
    match run_on_runtime_stack(runtime_stack_size_for_depth(depth), || {
        Ok(execute_internal_on_runtime_stack(
            program,
            database_url,
            granted_capabilities,
            policy,
            host_services,
        ))
    }) {
        Ok(outcome) => outcome,
        Err(error) => ExecutionOutcome {
            output: Vec::new(),
            error: Some(error),
        },
    }
}

fn execute_internal_on_runtime_stack(
    program: &Program,
    database_url: Option<String>,
    granted_capabilities: Option<HashSet<String>>,
    policy: Option<RuntimePolicy>,
    host_services: Arc<dyn HostServices>,
) -> ExecutionOutcome {
    let mut interpreter = Interpreter::new(
        program,
        database_url,
        granted_capabilities,
        policy,
        RuntimeServices {
            host_services,
            stream_console_output: false,
            sql_tenant: SqlTenantContext::Caller,
            database_transaction: None,
            transactional_query: None,
        },
    );
    let error = interpreter.call("main", Vec::new(), Span::default()).err();
    ExecutionOutcome {
        output: interpreter.output,
        error,
    }
}

pub(crate) fn run_on_runtime_stack<T: Send>(
    stack_size: usize,
    action: impl FnOnce() -> Result<T, RuntimeError> + Send,
) -> Result<T, RuntimeError> {
    std::thread::scope(|scope| {
        let handle = std::thread::Builder::new()
            .name("zelyra-runtime".into())
            .stack_size(stack_size)
            .spawn_scoped(scope, action)
            .map_err(|_| RuntimeError {
                message: "runtime execution thread could not be started".into(),
                span: Span::default(),
            })?;
        handle.join().unwrap_or_else(|_| {
            Err(RuntimeError {
                message: "runtime execution thread panicked".into(),
                span: Span::default(),
            })
        })
    })
}
