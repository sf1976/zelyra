use super::*;

const DEFAULT_OUTBOX_LIMIT: usize = 50;
const DEFAULT_OUTBOX_LEASE_SECONDS: u64 = 300;

fn mail_tenant_id_from_outbox_event(event_type: &str, payload_json: &str) -> Option<i64> {
    if event_type != "zelyra.mail.send" {
        return None;
    }
    serde_json::from_str::<serde_json::Value>(payload_json)
        .ok()?
        .get("tenant_id")?
        .as_i64()
        .filter(|tenant_id| *tenant_id > 0)
}

pub(super) fn outbox_command(mut args: impl Iterator<Item = String>) -> ExitCode {
    let Some(action) = args.next() else {
        outbox_usage();
        return ExitCode::from(2);
    };

    let mut event_id = None;
    if action == "requeue" {
        event_id = args.next();
        if event_id.is_none() {
            outbox_usage();
            return ExitCode::from(2);
        }
    }
    let mut path = "main.zyl".to_owned();
    let mut path_given = false;
    let mut limit = DEFAULT_OUTBOX_LIMIT;
    let mut format = "text";
    let mut handler_specs = Vec::new();
    let mut once = false;
    let mut lease_seconds = DEFAULT_OUTBOX_LEASE_SECONDS;
    let mut retention_cutoff = None;
    let mut delivered_before = None;
    let mut failed_before = None;
    let mut provider_events_before = None;
    let mut confirm_retention = false;
    while let Some(argument) = args.next() {
        if argument == "--limit" && action == "list" {
            let Some(value) = args.next() else {
                outbox_usage();
                return ExitCode::from(2);
            };
            limit = match value.parse::<usize>() {
                Ok(value)
                    if (1..=zelyra_database::outbox::MAX_OUTBOX_INSPECTION_LIMIT)
                        .contains(&value) =>
                {
                    value
                }
                _ => {
                    eprintln!(
                        "error[E-OUTBOX-001]: --limit must be between 1 and {}",
                        zelyra_database::outbox::MAX_OUTBOX_INSPECTION_LIMIT
                    );
                    return ExitCode::from(2);
                }
            };
        } else if argument == "--format" && action == "list" {
            let Some(value) = args.next() else {
                outbox_usage();
                return ExitCode::from(2);
            };
            if value != "text" && value != "json" {
                eprintln!("error[E-OUTBOX-001]: --format must be `text` or `json`");
                return ExitCode::from(2);
            }
            format = if value == "json" { "json" } else { "text" };
        } else if argument == "--handler" && action == "run" {
            let Some(value) = args.next() else {
                outbox_usage();
                return ExitCode::from(2);
            };
            let Some((event_type, function_name)) = value.split_once('=') else {
                eprintln!("error[E-OUTBOX-001]: --handler must use event.type=function_name");
                return ExitCode::from(2);
            };
            if event_type.is_empty() || function_name.is_empty() || function_name.contains('=') {
                eprintln!("error[E-OUTBOX-001]: --handler must use event.type=function_name");
                return ExitCode::from(2);
            }
            handler_specs.push((event_type.to_owned(), function_name.to_owned()));
        } else if argument == "--once" && action == "run" {
            once = true;
        } else if argument == "--lease-seconds" && action == "run" {
            let Some(value) = args.next() else {
                outbox_usage();
                return ExitCode::from(2);
            };
            lease_seconds = match value.parse::<u64>() {
                Ok(seconds) if (5..=3600).contains(&seconds) => seconds,
                _ => {
                    eprintln!("error[E-OUTBOX-001]: --lease-seconds must be between 5 and 3600");
                    return ExitCode::from(2);
                }
            };
        } else if argument == "--before" && action == "prune-provider-events" {
            let Some(value) = args.next() else {
                outbox_usage();
                return ExitCode::from(2);
            };
            retention_cutoff = match chrono::DateTime::parse_from_rfc3339(&value) {
                Ok(value) if value.timestamp_millis() >= 0 => Some(value.timestamp_millis()),
                _ => {
                    eprintln!("error[E-OUTBOX-001]: --before must be an RFC 3339 UTC timestamp at or after 1970-01-01");
                    return ExitCode::from(2);
                }
            };
        } else if argument == "--confirm"
            && matches!(action.as_str(), "prune-provider-events" | "prune-retention")
        {
            confirm_retention = true;
        } else if matches!(
            argument.as_str(),
            "--delivered-before" | "--failed-before" | "--provider-events-before"
        ) && action == "prune-retention"
        {
            let Some(value) = args.next() else {
                outbox_usage();
                return ExitCode::from(2);
            };
            let parsed = match chrono::DateTime::parse_from_rfc3339(&value) {
                Ok(value) if value.timestamp_millis() >= 0 => value.timestamp_millis(),
                _ => {
                    eprintln!("error[E-OUTBOX-001]: {argument} must be an RFC 3339 UTC timestamp at or after 1970-01-01");
                    return ExitCode::from(2);
                }
            };
            match argument.as_str() {
                "--delivered-before" => delivered_before = Some(parsed),
                "--failed-before" => failed_before = Some(parsed),
                "--provider-events-before" => provider_events_before = Some(parsed),
                _ => unreachable!(),
            }
        } else if !argument.starts_with('-') && !path_given {
            path = argument;
            path_given = true;
        } else {
            outbox_usage();
            return ExitCode::from(2);
        }
    }

    if !matches!(
        action.as_str(),
        "setup" | "list" | "requeue" | "run" | "prune-provider-events" | "prune-retention"
    ) {
        eprintln!("error[E-OUTBOX-001]: unknown outbox action `{action}`");
        outbox_usage();
        return ExitCode::from(2);
    }
    if action == "run" && handler_specs.is_empty() {
        eprintln!("error[E-OUTBOX-001]: outbox run requires at least one --handler mapping");
        outbox_usage();
        return ExitCode::from(2);
    }
    if action == "prune-provider-events" && retention_cutoff.is_none() {
        eprintln!("error[E-OUTBOX-001]: outbox prune-provider-events requires --before <RFC3339 timestamp>");
        outbox_usage();
        return ExitCode::from(2);
    }
    if action == "prune-retention"
        && delivered_before.is_none()
        && failed_before.is_none()
        && provider_events_before.is_none()
    {
        eprintln!("error[E-OUTBOX-001]: outbox prune-retention requires at least one of --delivered-before, --failed-before, or --provider-events-before");
        outbox_usage();
        return ExitCode::from(2);
    }
    if action != "prune-provider-events" && retention_cutoff.is_some() {
        outbox_usage();
        return ExitCode::from(2);
    }
    if !matches!(action.as_str(), "prune-provider-events" | "prune-retention") && confirm_retention
    {
        outbox_usage();
        return ExitCode::from(2);
    }
    let schema = match database_cli::load_schema(&path) {
        Ok(schema) => schema,
        Err(()) => return ExitCode::from(1),
    };
    if schema.backend() == Backend::Sqlite {
        eprintln!("error[E-OUTBOX-002]: the local outbox supports MariaDB, MySQL, and PostgreSQL projects only");
        return ExitCode::from(1);
    }
    let database_url = match project_outbox_database_url(&path, &schema) {
        Ok(database_url) => database_url,
        Err(_) => {
            eprintln!("error[E-OUTBOX-003]: could not read the project database configuration");
            return ExitCode::from(1);
        }
    };
    let Some(database_url) = database_url else {
        eprintln!("error[E-OUTBOX-003]: a MariaDB, MySQL, or PostgreSQL database URL is required for outbox {action}");
        eprintln!(
            "hint: set DATABASE_URL in the project .env file or export it in the environment; credentials are never copied into source"
        );
        return ExitCode::from(1);
    };

    match action.as_str() {
        "setup" => match zelyra_database::outbox::ensure_outbox(&database_url) {
            Ok(()) => {
                println!("Database outbox is ready");
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("error[E-OUTBOX-004]: {error}");
                ExitCode::from(1)
            }
        },
        "list" => match zelyra_database::outbox::inspect_outbox(&database_url, limit) {
            Ok(events) => {
                print_events(&events, format == "json");
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!(
                    "{}",
                    describe_outbox_inspection_error(&error.message, &path)
                );
                ExitCode::from(1)
            }
        },
        "run" => run_outbox_worker(&path, &database_url, &handler_specs, once, lease_seconds),
        "requeue" => match zelyra_database::outbox::requeue_exhausted_event(
            &database_url,
            event_id.as_deref().expect("requeue event id was parsed"),
        ) {
            Ok(true) => {
                println!("outbox event was released for another delivery attempt");
                ExitCode::SUCCESS
            }
            Ok(false) => {
                eprintln!("error[E-OUTBOX-006]: event was not found or is not exhausted");
                ExitCode::from(1)
            }
            Err(error) => {
                eprintln!("error[E-OUTBOX-007]: {error}");
                ExitCode::from(1)
            }
        },
        "prune-provider-events" => {
            let cutoff = retention_cutoff.expect("provider retention cutoff was validated");
            let timestamp = chrono::DateTime::from_timestamp_millis(cutoff)
                .expect("validated retention timestamp")
                .to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
            if confirm_retention {
                let program = match validate(&path) {
                    Ok(program) => program,
                    Err(()) => return ExitCode::from(1),
                };
                let Some(auth) = program.auth.first() else {
                    eprintln!("error[E-OUTBOX-010]: confirmed provider event retention requires an auth definition with an audit table");
                    return ExitCode::from(1);
                };
                let Some(audit_table) = auth.audit_table.as_deref() else {
                    eprintln!("error[E-OUTBOX-010]: confirmed provider event retention requires `audit: <table>` in the auth definition");
                    return ExitCode::from(1);
                };
                if auth.audit_chain {
                    eprintln!("error[E-OUTBOX-010]: provider event retention does not support chained audit tables");
                    return ExitCode::from(1);
                }
                match zelyra_database::outbox::prune_mandrill_delivery_events_before(
                    &database_url,
                    cutoff,
                    audit_table,
                ) {
                    Ok(deleted) => {
                        println!("Provider delivery event retention applied: {deleted} rows received before {timestamp} deleted and audited.");
                        ExitCode::SUCCESS
                    }
                    Err(error) => {
                        eprintln!(
                            "error[E-OUTBOX-007]: cannot apply provider event retention: {error}"
                        );
                        ExitCode::from(1)
                    }
                }
            } else {
                match zelyra_database::outbox::count_mandrill_delivery_events_before(
                    &database_url,
                    cutoff,
                ) {
                    Ok(count) => {
                        println!("Provider delivery event retention preview: {count} rows received before {timestamp} would be deleted. No data changed. Re-run with --confirm to apply.");
                        ExitCode::SUCCESS
                    }
                    Err(error) => {
                        eprintln!(
                            "error[E-OUTBOX-006]: cannot plan provider event retention: {error}"
                        );
                        ExitCode::from(1)
                    }
                }
            }
        }
        "prune-retention" => {
            let policy = zelyra_database::outbox::MailRetentionPolicy {
                delivered_before_ms: delivered_before,
                failed_before_ms: failed_before,
                provider_events_before_ms: provider_events_before,
            };
            if confirm_retention {
                let program = match validate(&path) {
                    Ok(program) => program,
                    Err(()) => return ExitCode::from(1),
                };
                let Some(auth) = program.auth.first() else {
                    eprintln!("error[E-OUTBOX-010]: confirmed mail retention requires an auth definition with an audit table");
                    return ExitCode::from(1);
                };
                let Some(audit_table) = auth.audit_table.as_deref() else {
                    eprintln!("error[E-OUTBOX-010]: confirmed mail retention requires `audit: <table>` in the auth definition");
                    return ExitCode::from(1);
                };
                if auth.audit_chain {
                    eprintln!(
                        "error[E-OUTBOX-010]: mail retention does not support chained audit tables"
                    );
                    return ExitCode::from(1);
                }
                match zelyra_database::outbox::prune_mail_retention(
                    &database_url,
                    &policy,
                    audit_table,
                ) {
                    Ok(counts) => {
                        println!(
                            "Mail retention applied: deleted {} delivered mail row(s), {} failed/cancelled mail row(s), and {} provider event row(s).",
                            counts.delivered_mail, counts.failed_mail, counts.provider_events
                        );
                        ExitCode::SUCCESS
                    }
                    Err(error) => {
                        eprintln!("error[E-OUTBOX-007]: cannot apply mail retention: {error}");
                        ExitCode::from(1)
                    }
                }
            } else {
                match zelyra_database::outbox::count_mail_retention(&database_url, &policy) {
                    Ok(counts) => {
                        println!(
                            "Mail retention preview: {} delivered mail row(s), {} failed/cancelled mail row(s), and {} provider event row(s) would be deleted. No data changed. Re-run with --confirm to apply.",
                            counts.delivered_mail, counts.failed_mail, counts.provider_events
                        );
                        ExitCode::SUCCESS
                    }
                    Err(error) => {
                        eprintln!("error[E-OUTBOX-006]: cannot plan mail retention: {error}");
                        ExitCode::from(1)
                    }
                }
            }
        }
        _ => unreachable!("action was validated above"),
    }
}

pub(super) fn describe_outbox_inspection_error(error: &str, source_path: &str) -> String {
    if error.contains("1146") && error.contains("_zelyra_outbox") {
        let source_path = shell_command_argument(source_path);
        format!(
            "error[E-OUTBOX-005]: the database outbox table is missing\nhint: from the project directory, run `zelyra outbox setup {source_path}` once, then retry `zelyra outbox list`"
        )
    } else {
        format!("error[E-OUTBOX-005]: {error}")
    }
}

fn shell_command_argument(value: &str) -> String {
    if !value.is_empty()
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_./-".contains(&byte))
    {
        value.to_owned()
    } else {
        format!("'{}'", value.replace('\'', "'\\''"))
    }
}

pub(super) fn project_outbox_database_url(
    source_path: &str,
    schema: &zelyra_database::Schema,
) -> Result<Option<String>, String> {
    let source_path = std::path::Path::new(source_path);
    let directory = source_path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| std::path::Path::new("."));
    database_url_for_project(
        directory,
        schema
            .database
            .as_ref()
            .map(|database| database.name.as_str()),
    )
}

pub(super) fn run_outbox_worker(
    path: &str,
    database_url: &str,
    handler_specs: &[(String, String)],
    once: bool,
    lease_seconds: u64,
) -> ExitCode {
    let program = match validate(path) {
        Ok(program) => Arc::new(program),
        Err(()) => return ExitCode::from(1),
    };
    let grants = match project_capability_grants(path) {
        Ok(grants) => grants,
        Err(error) => {
            eprintln!("error[E-OUTBOX-008]: {error}");
            return ExitCode::from(1);
        }
    };
    let policy = match project_runtime_policy(path) {
        Ok(policy) => policy,
        Err(error) => {
            eprintln!("error[E-OUTBOX-008]: {error}");
            return ExitCode::from(1);
        }
    };
    let mut handlers = zelyra_database::outbox::OutboxHandlerRegistry::default();
    for (event_type, function_name) in handler_specs {
        let Some(function) = program
            .functions
            .iter()
            .find(|function| function.name == *function_name && function.is_public)
        else {
            eprintln!(
                "error[E-OUTBOX-009]: `{function_name}` is not a public function in `{path}`"
            );
            return ExitCode::from(1);
        };
        if function.params.len() != 3
            || function
                .params
                .iter()
                .any(|parameter| parameter.ty != Type::String)
            || function.return_type.as_ref() != Some(&Type::Bool)
        {
            eprintln!("error[E-OUTBOX-009]: handler `{function_name}` must be `pub fn name(event_id: String, event_type: String, payload_json: String) -> Bool`");
            return ExitCode::from(1);
        }
        let program = Arc::clone(&program);
        let function_name = function_name.clone();
        let database_url = database_url.to_owned();
        let grants = grants.clone();
        let policy = policy.clone();
        if let Err(error) = handlers.register(event_type.clone(), move |event, _context| {
            let args = vec![
                RuntimeValue::String(event.id.clone()),
                RuntimeValue::String(event.event_type.clone()),
                RuntimeValue::String(event.payload_json.clone()),
            ];
            let mail_tenant_id =
                mail_tenant_id_from_outbox_event(&event.event_type, &event.payload_json);
            let result = if let Some(tenant_id) = mail_tenant_id {
                execute_outbox_function_with_capabilities_and_policies(
                    &program,
                    &function_name,
                    args,
                    Some(&database_url),
                    grants.as_ref(),
                    policy.as_ref(),
                    tenant_id,
                )
            } else {
                execute_function_with_capabilities_and_policies(
                    &program,
                    &function_name,
                    args,
                    Some(&database_url),
                    grants.as_ref(),
                    policy.as_ref(),
                )
            };
            if matches!(result, Ok(RuntimeValue::Bool(true))) {
                Ok(())
            } else {
                Err(zelyra_database::outbox::OutboxHandlerFailure)
            }
        }) {
            eprintln!("error[E-OUTBOX-010]: {error}");
            return ExitCode::from(2);
        }
    }

    let mut delivered = 0usize;
    let mut retried = 0usize;
    let mut exhausted = 0usize;
    let mut cancelled = 0usize;
    let mut lease_lost = 0usize;
    loop {
        let mut random = [0u8; 32];
        OsRng.fill_bytes(&mut random);
        let lease_token = format!(
            "outbox-worker-{}",
            random
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>()
        );
        let result = match zelyra_database::outbox::run_outbox_once(
            database_url,
            &handlers,
            &lease_token,
            lease_seconds,
        ) {
            Ok(result) => result,
            Err(error) => {
                eprintln!("error[E-OUTBOX-011]: {error}");
                return ExitCode::from(1);
            }
        };
        match result {
            zelyra_database::outbox::OutboxWorkerResult::Idle => break,
            zelyra_database::outbox::OutboxWorkerResult::Delivered { .. } => delivered += 1,
            zelyra_database::outbox::OutboxWorkerResult::RetryScheduled { .. } => retried += 1,
            zelyra_database::outbox::OutboxWorkerResult::Exhausted { .. } => exhausted += 1,
            zelyra_database::outbox::OutboxWorkerResult::Cancelled { .. } => cancelled += 1,
            zelyra_database::outbox::OutboxWorkerResult::LeaseLost { .. } => lease_lost += 1,
        }
        if once {
            break;
        }
    }
    println!(
        "outbox worker stopped: {delivered} delivered, {retried} retry scheduled, {exhausted} exhausted, {cancelled} cancelled, {lease_lost} lease lost"
    );
    ExitCode::SUCCESS
}

fn print_events(events: &[zelyra_database::outbox::OutboxEventSummary], json_format: bool) {
    if json_format {
        let events = events
            .iter()
            .map(|event| {
                json!({
                    "id": event.id,
                    "event_type": event.event_type,
                    "attempts": event.attempts,
                    "status": event.status,
                    "created_at": event.created_at,
                    "available_at": event.available_at,
                    "lease_until": event.lease_until,
                    "last_error": event.last_error,
                    "cancelled_at": event.cancelled_at,
                })
            })
            .collect::<Vec<_>>();
        println!("{}", json!({"events": events}));
        return;
    }
    println!("id\ttype\tstatus\tattempts\tcreated_at\tavailable_at\tlease_until\terror");
    for event in events {
        println!(
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
            event.id,
            event.event_type,
            event.status,
            event.attempts,
            event.created_at,
            event.available_at,
            event.lease_until.as_deref().unwrap_or("-"),
            event.last_error.as_deref().unwrap_or("-")
        );
    }
}

fn outbox_usage() {
    eprintln!(
        "Usage:\n  zelyra outbox setup [file.zyl]\n  zelyra outbox list [file.zyl] [--limit <1..200>] [--format text|json]\n  zelyra outbox requeue <event-id> [file.zyl]\n  zelyra outbox run [file.zyl] --handler <event.type=function_name> [--handler ...] [--once] [--lease-seconds <5..3600>]\n  zelyra outbox prune-provider-events [file.zyl] --before <RFC3339 timestamp> [--confirm]\n  zelyra outbox prune-retention [file.zyl] [--delivered-before <RFC3339>] [--failed-before <RFC3339>] [--provider-events-before <RFC3339>] [--confirm]"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outbox_mail_tenant_binding_is_limited_to_valid_mail_events() {
        assert_eq!(
            mail_tenant_id_from_outbox_event("zelyra.mail.send", r#"{"tenant_id":17}"#),
            Some(17)
        );
        assert_eq!(
            mail_tenant_id_from_outbox_event("invoice.created", r#"{"tenant_id":17}"#),
            None
        );
        assert_eq!(
            mail_tenant_id_from_outbox_event("zelyra.mail.send", r#"{"tenant_id":-1}"#),
            None
        );
        assert_eq!(
            mail_tenant_id_from_outbox_event("zelyra.mail.send", "not-json"),
            None
        );
    }
}
