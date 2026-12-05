use super::*;

impl<'program, 'services> Interpreter<'program, 'services> {
    pub(crate) fn eval_calendar_occupied_intervals(
        &mut self,
        args: &[Expr],
        env: &mut Environment,
        span: Span,
    ) -> Result<Value, RuntimeError> {
        let [calendar_expr, tenant_expr, resource_expr, window_start_expr, window_end_expr] = args
        else {
            return Err(self.runtime_error(
                span,
                "calendar_occupied_intervals expects a literal calendar name, tenant ID, resource ID, and start/end Timestamps",
            ));
        };
        let ExprKind::String(calendar_name) = &calendar_expr.kind else {
            return Err(self.runtime_error(
                calendar_expr.span,
                "calendar_occupied_intervals requires a literal calendar name",
            ));
        };
        let matched = self.program_context.tables.values().find_map(|table| {
            table
                .calendars
                .iter()
                .find(|calendar| calendar.name == *calendar_name)
                .map(|calendar| ((*table).clone(), calendar.clone()))
        });
        let (table, calendar) = matched.ok_or_else(|| {
            self.runtime_error(
                calendar_expr.span,
                "calendar name is not declared in this project",
            )
        })?;
        self.require_runtime_capability(
            &format!("Database(read: [{}])", table.name),
            "calendar occupied-interval query",
            span,
        )?;
        let database_url = self.database_url.clone().ok_or_else(|| {
            self.runtime_error(span, "calendar queries require a database runtime")
        })?;
        let credentials = zelyra_database::ParsedDatabaseCredentials::parse(&database_url)
            .map_err(|error| self.runtime_error(span, error.to_string()))?;
        if credentials.backend == zelyra_database::Backend::Sqlite {
            return Err(self.runtime_error(
                span,
                "calendar queries currently require MariaDB/MySQL or PostgreSQL",
            ));
        }

        let tenant = self.eval(tenant_expr, env)?;
        if let SqlTenantContext::ApiSession(verified) = self.execution_context.sql_tenant {
            let Value::Int(tenant_id) = &tenant else {
                return Err(self.runtime_error(
                    tenant_expr.span,
                    "verified API calendar scope requires an integer tenant ID",
                ));
            };
            if verified != Some(*tenant_id) {
                return Err(self.runtime_error(
                    tenant_expr.span,
                    "calendar tenant must match the verified API session",
                ));
            }
        }
        let resource = self.eval(resource_expr, env)?;
        let Value::Timestamp(window_start) = self.eval(window_start_expr, env)? else {
            return Err(
                self.runtime_error(window_start_expr.span, "calendar start must be a Timestamp")
            );
        };
        let Value::Timestamp(window_end) = self.eval(window_end_expr, env)? else {
            return Err(
                self.runtime_error(window_end_expr.span, "calendar end must be a Timestamp")
            );
        };
        let tenant = value_to_query_value(&tenant, tenant_expr.span)?;
        let resource = value_to_query_value(&resource, resource_expr.span)?;
        let query = crate::calendar::build_occupied_intervals_query(
            crate::calendar::CalendarQueryDefinition {
                tables: &self.program_context.tables,
                aliases: &self.program_context.type_aliases,
                table: &table,
                calendar: &calendar,
                backend: credentials.backend,
            },
            crate::calendar::CalendarQueryScope {
                tenant_id: tenant,
                resource_id: resource,
                window_start,
                window_end,
            },
        )
        .map_err(|message| self.runtime_error(span, message))?;
        self.ensure_database_storage(span)?;
        let result = if let Some(query_executor) = &mut self.transactional_query {
            query_executor(&query).map_err(|error| {
                self.runtime_error(span, format!("calendar query failed: {error}"))
            })?
        } else if let Some(transaction) = &self.database_transaction {
            transaction
                .lock()
                .map_err(|_| self.runtime_error(span, "database transaction is unavailable"))?
                .execute(&query)
                .map_err(|error| {
                    self.runtime_error(span, format!("calendar query failed: {error}"))
                })?
        } else {
            execute_database_query_with_host(
                &database_url,
                &query,
                self.execution_context.host_services.as_ref(),
                span,
            )?
        };
        let intervals = sql_results::decode_calendar_timestamp_pairs(result, span)?;
        Ok(Value::Array(
            intervals
                .into_iter()
                .map(|(start, end)| {
                    Value::Tuple(vec![Value::Timestamp(start), Value::Timestamp(end)])
                })
                .collect(),
        ))
    }

    pub(crate) fn eval_calendar_reserve_lock_intervals(
        &mut self,
        args: &[Expr],
        env: &mut Environment,
        span: Span,
    ) -> Result<Value, RuntimeError> {
        if self.transactional_query.is_none() && self.database_transaction.is_none() {
            return Err(self.runtime_error(
                span,
                "calendar_reserve_lock_intervals requires an active database transaction",
            ));
        }
        let [calendar_expr, tenant_expr, resource_expr, window_start_expr, window_end_expr] = args
        else {
            return Err(self.runtime_error(
                span,
                "calendar_reserve_lock_intervals expects a literal calendar name, tenant ID, resource ID, and start/end Timestamps",
            ));
        };
        let ExprKind::String(calendar_name) = &calendar_expr.kind else {
            return Err(self.runtime_error(
                calendar_expr.span,
                "calendar_reserve_lock_intervals requires a literal calendar name",
            ));
        };
        let matched = self.program_context.tables.values().find_map(|table| {
            table
                .calendars
                .iter()
                .find(|calendar| calendar.name == *calendar_name)
                .map(|calendar| ((*table).clone(), calendar.clone()))
        });
        let (table, calendar) = matched.ok_or_else(|| {
            self.runtime_error(
                calendar_expr.span,
                "calendar name is not declared in this project",
            )
        })?;
        let resource = table
            .columns
            .iter()
            .find(|column| column.name == calendar.resource_field)
            .ok_or_else(|| self.runtime_error(span, "calendar resource column is missing"))?;
        let resource_type = self.runtime_alias_type(&resource.ty, resource.span)?;
        let Type::Named(resource_type) = resource_type else {
            return Err(self.runtime_error(
                resource.span,
                "calendar resource column must reference a declared table",
            ));
        };
        let resource_table = self
            .program_context
            .tables
            .values()
            .find(|candidate| {
                candidate.name == resource_type
                    || crate::type_checker::singular_table_type(&candidate.name).as_deref()
                        == Some(resource_type.as_str())
            })
            .ok_or_else(|| {
                self.runtime_error(
                    resource.span,
                    "calendar resource relation target is unknown",
                )
            })?;
        let resource_table_name = resource_table.name.clone();
        self.require_runtime_capability(
            &format!("Database(read: [{}])", table.name),
            "calendar occupied-interval query",
            span,
        )?;
        self.require_runtime_capability(
            &format!("Database(read: [{}])", resource_table_name),
            "calendar resource lock",
            span,
        )?;
        self.require_runtime_capability(
            &format!("Database(write: [{}])", table.name),
            "calendar reservation lock",
            span,
        )?;
        let database_url = self.database_url.clone().ok_or_else(|| {
            self.runtime_error(span, "calendar queries require a database runtime")
        })?;
        let credentials = zelyra_database::ParsedDatabaseCredentials::parse(&database_url)
            .map_err(|error| self.runtime_error(span, error.to_string()))?;
        if credentials.backend == zelyra_database::Backend::Sqlite {
            return Err(self.runtime_error(
                span,
                "calendar queries currently require MariaDB/MySQL or PostgreSQL",
            ));
        }

        let tenant = self.eval(tenant_expr, env)?;
        if let SqlTenantContext::ApiSession(verified) = self.execution_context.sql_tenant {
            let Value::Int(tenant_id) = &tenant else {
                return Err(self.runtime_error(
                    tenant_expr.span,
                    "verified API calendar scope requires an integer tenant ID",
                ));
            };
            if verified != Some(*tenant_id) {
                return Err(self.runtime_error(
                    tenant_expr.span,
                    "calendar tenant must match the verified API session",
                ));
            }
        }
        let resource_id = self.eval(resource_expr, env)?;
        let Value::Timestamp(window_start) = self.eval(window_start_expr, env)? else {
            return Err(
                self.runtime_error(window_start_expr.span, "calendar start must be a Timestamp")
            );
        };
        let Value::Timestamp(window_end) = self.eval(window_end_expr, env)? else {
            return Err(
                self.runtime_error(window_end_expr.span, "calendar end must be a Timestamp")
            );
        };
        let tenant_query_value = value_to_query_value(&tenant, tenant_expr.span)?;
        let resource_query_value = value_to_query_value(&resource_id, resource_expr.span)?;
        let definition = crate::calendar::CalendarQueryDefinition {
            tables: &self.program_context.tables,
            aliases: &self.program_context.type_aliases,
            table: &table,
            calendar: &calendar,
            backend: credentials.backend,
        };
        let (resource_lock, locked_resource_table) = crate::calendar::build_resource_lock_query(
            definition,
            tenant_query_value.clone(),
            resource_query_value.clone(),
        )
        .map_err(|message| self.runtime_error(span, message))?;
        if locked_resource_table != resource_table_name {
            return Err(self.runtime_error(span, "calendar resource binding is inconsistent"));
        }
        let mut occupied_query = crate::calendar::build_occupied_intervals_query(
            definition,
            crate::calendar::CalendarQueryScope {
                tenant_id: tenant_query_value,
                resource_id: resource_query_value,
                window_start,
                window_end,
            },
        )
        .map_err(|message| self.runtime_error(span, message))?;
        occupied_query.sql.push_str(" FOR UPDATE");

        self.ensure_database_storage(span)?;
        if credentials.backend == zelyra_database::Backend::Postgres {
            // PostgreSQL repeatable-read keeps a transaction snapshot that can
            // hide bookings committed while this call waited on the resource
            // row. READ COMMITTED gives the following locking read a fresh view.
            let isolation_query = zelyra_database::Query {
                sql: "SELECT current_setting('transaction_isolation')".into(),
                params: Vec::new(),
            };
            let isolation_result = self.execute_calendar_transaction_query(
                &isolation_query,
                span,
                "calendar transaction isolation check",
            )?;
            let isolation = isolation_result
                .rows
                .first()
                .filter(|row| row.len() == 1)
                .map(|row| row[0].trim().replace(['-', '_'], " "));
            if isolation_result.rows.len() != 1
                || !isolation
                    .as_deref()
                    .is_some_and(|value| value.eq_ignore_ascii_case("read committed"))
            {
                return Err(self.runtime_error(
                    span,
                    "PostgreSQL calendar reservation requires READ COMMITTED transaction isolation",
                ));
            }
        }
        let resource_result = self.execute_calendar_transaction_query(
            &resource_lock,
            span,
            "calendar resource lock",
        )?;
        if resource_result.rows.len() != 1 {
            return Err(self.runtime_error(span, "calendar resource could not be locked"));
        }
        let occupied_result = self.execute_calendar_transaction_query(
            &occupied_query,
            span,
            "calendar occupied-interval query",
        )?;
        let intervals = sql_results::decode_calendar_timestamp_pairs(occupied_result, span)?;
        Ok(Value::Array(
            intervals
                .into_iter()
                .map(|(start, end)| {
                    Value::Tuple(vec![Value::Timestamp(start), Value::Timestamp(end)])
                })
                .collect(),
        ))
    }

    fn execute_calendar_transaction_query(
        &mut self,
        query: &zelyra_database::Query,
        span: Span,
        operation: &str,
    ) -> Result<zelyra_database::QueryResult, RuntimeError> {
        let result = if let Some(query_executor) = &mut self.transactional_query {
            query_executor(query)
        } else if let Some(transaction) = &self.database_transaction {
            transaction
                .lock()
                .map_err(|_| self.runtime_error(span, "database transaction is unavailable"))?
                .execute(query)
                .map_err(|error| error.to_string())
        } else {
            return Err(self.runtime_error(
                span,
                "calendar_reserve_lock_intervals requires an active database transaction",
            ));
        };
        result.map_err(|error| self.runtime_error(span, format!("{operation} failed: {error}")))
    }

    pub(crate) fn prepare_template_mail(
        &mut self,
        args: &[Expr],
        env: &mut Environment,
        span: Span,
    ) -> Result<zelyra_database::Query, RuntimeError> {
        let [template, recipient, subject, data] = args else {
            return Err(self.runtime_error(
                span,
                "mail_queue_template expects a view name, recipient, subject, and record",
            ));
        };
        let ExprKind::String(template_name) = &template.kind else {
            return Err(self.runtime_error(
                template.span,
                "mail_queue_template requires a literal view name",
            ));
        };
        let view = self
            .program_context
            .view_definitions
            .get(template_name)
            .copied()
            .ok_or_else(|| {
                self.runtime_error(template.span, "mail_queue_template names an unknown view")
            })?;
        self.require_runtime_capability(
            &format!("Email(templates: [{template_name}])"),
            "mail template",
            template.span,
        )?;
        self.require_runtime_capability(
            "Database(write: [_zelyra_outbox])",
            "transactional mail queue write",
            span,
        )?;
        if !self
            .database_url
            .as_deref()
            .is_some_and(supports_mail_outbox_database)
        {
            return Err(self.runtime_error(
                span,
                "mail_queue_template requires a MariaDB, MySQL, or PostgreSQL outbox",
            ));
        }
        if ![recipient, subject, data]
            .into_iter()
            .all(is_pure_mail_expression)
        {
            return Err(self.runtime_error(
                span,
                "mail_queue_template arguments must be values or pure expressions",
            ));
        }
        let recipient_value = self.eval(recipient, env)?;
        let subject_value = self.eval(subject, env)?;
        let data_value = self.eval(data, env)?;
        if !matches!(&data_value, Value::Object { .. }) {
            return Err(self.runtime_error(
                data.span,
                "mail_queue_template expects a record for the view",
            ));
        }
        // A declared view has one default content slot for page composition.
        // A mail template has no child view to render into that slot, so keep
        // its markup and data interpolation while removing the empty slot.
        let template_html = view.html.replace("<slot />", "").replace("<slot/>", "");
        let html = interpolate_pdf_data(&template_html, &data_value)
            .map_err(|_| self.runtime_error(template.span, "could not render the mail template"))?;
        prepare_mail_queue_query_for_tenant(
            &[
                recipient_value,
                subject_value.clone(),
                subject_value,
                Value::String(html),
            ],
            &[recipient.span, subject.span, subject.span, template.span],
            span,
            self.execution_context.host_services.as_ref(),
            self.execution_context.sql_tenant.trusted_mail_tenant_id(),
        )
    }

    pub(crate) fn require_runtime_capability(
        &self,
        capability: &str,
        operation: &str,
        span: Span,
    ) -> Result<(), RuntimeError> {
        let declared = self.active_capabilities.last().is_some_and(|capabilities| {
            crate::capabilities::capability_set_satisfies_primitive(
                capabilities.iter().map(String::as_str),
                capability,
            )
        });
        if !declared {
            return Err(self.runtime_error(
                span,
                format!(
                    "runtime capability denied: {operation} requires `{capability}` in the current function"
                ),
            ));
        }
        if self
            .execution_context
            .granted_capabilities
            .as_ref()
            .is_some_and(|grants| !project_grants_capability(grants, capability))
        {
            return Err(self.runtime_error(
                span,
                format!("runtime capability denied: `{capability}` is not granted"),
            ));
        }
        Ok(())
    }

    pub(crate) fn require_runtime_sql_table_scope(
        &self,
        query: &str,
        span: Span,
    ) -> Result<(), RuntimeError> {
        let Some(capabilities) = self.active_capabilities.last() else {
            return Ok(());
        };
        let declared = capabilities.iter().map(String::as_str).collect::<Vec<_>>();
        let known_tables: Vec<String> = self.program_context.storage_schema.as_ref().map_or_else(
            |_| Vec::new(),
            |schema| schema.tables.iter().map(|t| t.name.clone()).collect(),
        );
        crate::capabilities::check_sql_table_scope(query, &known_tables, &declared).map_err(
            |reason| self.runtime_error(span, format!("runtime capability denied: {reason}")),
        )
    }

    pub(crate) fn filesystem_roots(&self, write: bool) -> Vec<PathBuf> {
        self.execution_context
            .filesystem_policy
            .as_ref()
            .map_or_else(Vec::new, |policy| {
                if write {
                    policy.write_roots.clone()
                } else {
                    policy.read_roots.clone()
                }
            })
    }

    pub(crate) fn resolve_filesystem_path(
        &self,
        path: &str,
        roots: &[PathBuf],
        operation: &str,
        span: Span,
        allow_missing: bool,
    ) -> Result<PathBuf, RuntimeError> {
        let declared = self
            .active_capabilities
            .last()
            .map_or_else(Vec::new, |capabilities| {
                capabilities.iter().map(String::as_str).collect::<Vec<_>>()
            });
        let scoped = crate::capabilities::filesystem_path_is_scoped(&declared);
        if scoped {
            crate::capabilities::check_filesystem_path_scope(path, &declared)
                .map_err(|reason| self.runtime_error(span, reason))?;
        }
        let policy = self.execution_context.filesystem_policy.as_ref();
        let host = self.execution_context.host_services.as_ref();
        let resolved =
            resolve_filesystem_path_rule(policy, path, roots, operation, allow_missing, Some(host))
                .map_err(|message| self.runtime_error(span, message))?;
        if !scoped {
            return Ok(resolved);
        }

        let base = policy.map_or(Path::new("."), |policy| policy.base_dir.as_path());
        let base = host
            .canonicalize_path(base, false)
            .map_err(|error| self.runtime_error(span, error))?;
        let resolved = if policy.is_some() {
            resolved
        } else {
            host.canonicalize_path(&resolved, allow_missing)
                .map_err(|error| self.runtime_error(span, error))?
        };
        let relative = resolved
            .strip_prefix(&base)
            .ok()
            .and_then(Path::to_str)
            .ok_or_else(|| {
                self.runtime_error(
                    span,
                    "resolved path is outside the declared `FileSystem(scope: ...)`",
                )
            })?;
        let relative = relative.replace(std::path::MAIN_SEPARATOR, "/");
        crate::capabilities::check_filesystem_path_scope(&relative, &declared)
            .map_err(|reason| self.runtime_error(span, reason))?;
        Ok(resolved)
    }

    pub(crate) fn http_request(
        &self,
        method: &str,
        url: &str,
        request_headers: &[String],
        request_body: Option<&str>,
        span: Span,
    ) -> Result<Value, RuntimeError> {
        if let Some(capabilities) = self.active_capabilities.last() {
            let declared = capabilities.iter().map(String::as_str).collect::<Vec<_>>();
            crate::capabilities::check_network_url_scope(url, &declared).map_err(|reason| {
                self.runtime_error(span, format!("runtime capability denied: {reason}"))
            })?;
        }
        let response = execute_http_request_with_host(
            method,
            url,
            request_headers,
            request_body,
            self.execution_context.network_policy.as_ref(),
            self.execution_context.host_services.as_ref(),
        )
        .map_err(|error| self.runtime_error(span, error))?;
        http_response_value_from_host(response).map_err(|error| self.runtime_error(span, error))
    }

    pub(crate) fn http_json(
        &self,
        method: &str,
        url: &str,
        request_headers: &[String],
        request_body: Option<&Value>,
        response_type: &Type,
        span: Span,
    ) -> Result<Value, RuntimeError> {
        let encoded_body = request_body
            .map(|value| self.json_encode(value, span))
            .transpose()?;
        let response =
            self.http_request(method, url, request_headers, encoded_body.as_deref(), span)?;
        let Value::Object { fields, .. } = response else {
            return Err(self.runtime_error(span, "http_json received an invalid response"));
        };
        let status = match fields.get("status") {
            Some(Value::Int(status)) => *status,
            _ => return Err(self.runtime_error(span, "http_json received an invalid status")),
        };
        if !(200..300).contains(&status) {
            return Err(
                self.runtime_error(span, format!("http_json received HTTP status {status}"))
            );
        }
        let Some(Value::String(body)) = fields.get("body") else {
            return Err(self.runtime_error(span, "http_json received an invalid body"));
        };
        self.json_decode(body, response_type, span)
    }

    pub(crate) fn http_result(
        &self,
        method: &str,
        url: &str,
        request_headers: &[String],
        request_body: Option<&Value>,
        response_type: &Type,
        span: Span,
    ) -> Result<Value, RuntimeError> {
        let encoded_body = request_body
            .map(|value| self.json_encode(value, span))
            .transpose()?;
        let response =
            self.http_request(method, url, request_headers, encoded_body.as_deref(), span)?;
        let Value::Object { fields, .. } = response else {
            return Err(self.runtime_error(span, "http_result received an invalid response"));
        };
        let status = match fields.get("status") {
            Some(Value::Int(status)) => *status,
            _ => return Err(self.runtime_error(span, "http_result received an invalid status")),
        };
        let headers = match fields.get("headers") {
            Some(Value::Array(headers)) => headers.clone(),
            _ => return Err(self.runtime_error(span, "http_result received invalid headers")),
        };
        let body = match fields.get("body") {
            Some(Value::String(body)) => body.clone(),
            _ => return Err(self.runtime_error(span, "http_result received an invalid body")),
        };
        let successful = (200..300).contains(&status);
        let data = if successful {
            let decoded = if matches!(response_type, Type::Unit) && body.trim().is_empty() {
                Value::Unit
            } else {
                self.json_decode(&body, response_type, span)?
            };
            Value::Option(Some(Box::new(decoded)))
        } else {
            Value::Option(None)
        };
        let error = if successful {
            Value::Option(None)
        } else {
            Value::Option(Some(Box::new(Value::Object {
                type_name: "HttpError".into(),
                type_args: Vec::new(),
                fields: HashMap::from([
                    ("status".into(), Value::Int(status)),
                    ("headers".into(), Value::Array(headers.clone())),
                    ("body".into(), Value::String(body.clone())),
                    (
                        "message".into(),
                        Value::String(format!("HTTP status {status}")),
                    ),
                ]),
            })))
        };
        Ok(Value::Object {
            type_name: "HttpResult".into(),
            type_args: Vec::new(),
            fields: HashMap::from([
                ("status".into(), Value::Int(status)),
                ("headers".into(), Value::Array(headers)),
                ("body".into(), Value::String(body)),
                ("data".into(), data),
                ("error".into(), error),
            ]),
        })
    }

    pub(crate) fn http_get(&self, url: &str, span: Span) -> Result<String, RuntimeError> {
        let response = self.http_request("GET", url, &[], None, span)?;
        let Value::Object { fields, .. } = response else {
            return Err(self.runtime_error(span, "http_get received an invalid response"));
        };
        let status = match fields.get("status") {
            Some(Value::Int(status)) => *status,
            _ => return Err(self.runtime_error(span, "http_get received an invalid status")),
        };
        if !(200..300).contains(&status) {
            return Err(self.runtime_error(span, format!("http_get received HTTP status {status}")));
        }
        match fields.get("body") {
            Some(Value::String(body)) => Ok(body.clone()),
            _ => Err(self.runtime_error(span, "http_get received an invalid body")),
        }
    }

    pub(crate) fn run_process(
        &self,
        command: &str,
        arguments: &[String],
        span: Span,
    ) -> Result<String, RuntimeError> {
        run_process_with_host_services(
            command,
            arguments,
            self.execution_context.process_policy.as_ref(),
            self.execution_context.host_services.as_ref(),
        )
        .map_err(|error| self.runtime_error(span, error))
    }

    pub(crate) fn run_process_piped(
        &self,
        command: &str,
        arguments: &[String],
        stdin: &str,
        timeout_ms: u64,
        span: Span,
    ) -> Result<HostProcessResult, RuntimeError> {
        run_process_piped_with_host_services(
            command,
            arguments,
            stdin,
            timeout_ms,
            self.execution_context.process_policy.as_ref(),
            self.execution_context.host_services.as_ref(),
        )
        .map_err(|error| self.runtime_error(span, error))
    }
}
