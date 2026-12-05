use super::*;

struct InitDatabaseConfig {
    engine: String,
    host: String,
    port: u16,
    database: String,
    username: String,
    password: String,
    test_and_initialize: bool,
}

#[cfg(unix)]
fn prompt_init_password(prompt: &str) -> std::io::Result<String> {
    use std::{io, mem::MaybeUninit, os::fd::AsRawFd};
    let terminal = io::stdin();
    let fd = terminal.as_raw_fd();
    unsafe {
        let mut original = MaybeUninit::<libc::termios>::uninit();
        if libc::tcgetattr(fd, original.as_mut_ptr()) != 0 {
            return Err(io::Error::last_os_error());
        }
        let original = original.assume_init();
        let mut hidden = original;
        hidden.c_lflag &= !(libc::ECHO | libc::ECHONL);
        let mut interrupts = MaybeUninit::<libc::sigset_t>::uninit();
        libc::sigemptyset(interrupts.as_mut_ptr());
        libc::sigaddset(interrupts.as_mut_ptr(), libc::SIGINT);
        let mut previous = MaybeUninit::<libc::sigset_t>::uninit();
        let status =
            libc::pthread_sigmask(libc::SIG_BLOCK, interrupts.as_ptr(), previous.as_mut_ptr());
        if status != 0 {
            return Err(io::Error::from_raw_os_error(status));
        }
        let result = if libc::tcsetattr(fd, libc::TCSANOW, &hidden) == 0 {
            let config = rpassword::ConfigBuilder::new()
                .input_file_path("/dev/fd/0")
                .output_writer(io::stdout())
                .build();
            let result = rpassword::prompt_password_with_config(prompt, config);
            if libc::tcsetattr(fd, libc::TCSANOW, &original) == 0 {
                result
            } else {
                Err(io::Error::last_os_error())
            }
        } else {
            Err(io::Error::last_os_error())
        };
        // rpassword raises SIGINT on Ctrl+C. Restore echo before delivering it.
        libc::pthread_sigmask(libc::SIG_SETMASK, previous.as_ptr(), std::ptr::null_mut());
        result
    }
}

#[cfg(windows)]
fn prompt_init_password(prompt: &str) -> std::io::Result<String> {
    use windows_sys::Win32::System::Console::{
        GetConsoleMode, GetStdHandle, SetConsoleMode, ENABLE_ECHO_INPUT, STD_INPUT_HANDLE,
    };
    let handle = unsafe { GetStdHandle(STD_INPUT_HANDLE) };
    let mut original = 0;
    if unsafe { GetConsoleMode(handle, &mut original) } == 0
        || unsafe { SetConsoleMode(handle, original & !ENABLE_ECHO_INPUT) } == 0
    {
        return Err(std::io::Error::last_os_error());
    }
    let result = rpassword::prompt_password(prompt);
    if unsafe { SetConsoleMode(handle, original) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    result
}

#[cfg(not(any(unix, windows)))]
fn prompt_init_password(prompt: &str) -> std::io::Result<String> {
    rpassword::prompt_password(prompt)
}

fn prompt_yes_no(prompt: &str) -> Result<bool, String> {
    use std::io::{self, Write};
    print!("{prompt}");
    io::stdout()
        .flush()
        .map_err(|error| format!("cannot display prompt: {error}"))?;
    let mut answer = String::new();
    io::stdin()
        .read_line(&mut answer)
        .map_err(|error| format!("cannot read answer: {error}"))?;
    Ok(matches!(
        answer.trim().to_ascii_lowercase().as_str(),
        "y" | "yes" | "j" | "ja"
    ))
}

fn prompt_database_engine() -> Result<String, String> {
    loop {
        match prompt_line(
            "Database type [mariadb/postgres, default mariadb]: ",
            "mariadb",
        ) {
            Ok(engine) if matches!(engine.as_str(), "mariadb" | "postgres") => return Ok(engine),
            Ok(_) => eprintln!("Please enter `mariadb` or `postgres`."),
            Err(error) => return Err(error),
        }
    }
}

fn prompt_line(prompt: &str, default: &str) -> Result<String, String> {
    use std::io::{self, Write};
    print!("{prompt}");
    io::stdout()
        .flush()
        .map_err(|error| format!("cannot display prompt: {error}"))?;
    let mut value = String::new();
    io::stdin()
        .read_line(&mut value)
        .map_err(|error| format!("cannot read answer: {error}"))?;
    let value = value.trim();
    Ok(if value.is_empty() {
        default.to_owned()
    } else {
        value.to_owned()
    })
}

fn prompt_or_default_database_config(
    project_path: &str,
    engine: &str,
    non_interactive: bool,
) -> Result<InitDatabaseConfig, String> {
    let path_name = std::path::Path::new(project_path)
        .file_name()
        .and_then(|value| value.to_str())
        .filter(|value| !value.is_empty() && *value != ".")
        .unwrap_or("zelyra_app");
    let project_name = path_name
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || matches!(character, '_' | '-' | '$') {
                character
            } else {
                '_'
            }
        })
        .collect::<String>();
    let fallback_port = if engine == "postgres" { 5432 } else { 3306 };
    let default_host = env::var("ZELYRA_DB_HOST").unwrap_or_else(|_| "127.0.0.1".to_owned());
    let default_port = match env::var("ZELYRA_DB_PORT") {
        Ok(value) => value
            .parse::<u16>()
            .ok()
            .filter(|port| *port != 0)
            .ok_or_else(|| "ZELYRA_DB_PORT must be an integer between 1 and 65535".to_owned())?,
        Err(_) => fallback_port,
    };
    let default_database = env::var("ZELYRA_DB_NAME").unwrap_or(project_name);
    let default_user = env::var("ZELYRA_DB_USER").unwrap_or_else(|_| "zelyra".to_owned());
    let (host, port, database, username, password) = if non_interactive {
        (
            default_host,
            default_port,
            default_database,
            default_user,
            env::var("ZELYRA_DB_PASSWORD").unwrap_or_default(),
        )
    } else {
        let host = prompt_line(&format!("Database host [{default_host}]: "), &default_host)?;
        let port_text = prompt_line(
            &format!("Database port [{default_port}]: "),
            &default_port.to_string(),
        )?;
        let port = port_text
            .parse::<u16>()
            .ok()
            .filter(|port| *port != 0)
            .ok_or_else(|| "database port must be an integer between 1 and 65535".to_owned())?;
        let database = prompt_line(
            &format!("Database name [{default_database}]: "),
            &default_database,
        )?;
        let username = prompt_line(
            &format!("Database username [{default_user}]: "),
            &default_user,
        )?;
        let password = prompt_init_password("Database password (input hidden): ")
            .map_err(|error| format!("cannot read database password: {error}"))?;
        (host, port, database, username, password)
    };
    let test_and_initialize = if non_interactive {
        false
    } else {
        prompt_yes_no("Test the connection and initialize the schema now? [y/N] ")?
    };
    Ok(InitDatabaseConfig {
        engine: engine.to_owned(),
        host,
        port,
        database,
        username,
        password,
        test_and_initialize,
    })
}

fn initialize_database_after_prompt(project: &std::path::Path) {
    let executable = match env::current_exe() {
        Ok(executable) => executable,
        Err(_) => {
            eprintln!("database check could not start; project files were created safely");
            return;
        }
    };
    let inspect = Command::new(&executable)
        .args(["db", "inspect", "main.zyl"])
        .current_dir(project)
        .status();
    match inspect {
        Ok(status) if status.success() => {}
        Ok(_) => {
            eprintln!("database connection check failed; no schema changes were attempted");
            return;
        }
        Err(_) => {
            eprintln!(
                "database connection check could not start; no schema changes were attempted"
            );
            return;
        }
    }
    match Command::new(&executable)
        .args(["db", "setup", "main.zyl"])
        .current_dir(project)
        .status()
    {
        Ok(status) if status.success() => println!("database schema initialized"),
        _ => eprintln!("database schema initialization failed; project files remain available; run `zelyra db check main.zyl` for diagnosis"),
    }
}

pub(super) fn parse_entry_arguments(
    entry: &str,
    parameters: &[zelyra_ast::Param],
    raw_arguments: Option<&str>,
    program: &zelyra_ast::Program,
) -> Result<Vec<RuntimeValue>, String> {
    let json_arguments = match raw_arguments {
        Some(raw) => serde_json::from_str::<Vec<serde_json::Value>>(raw)
            .map_err(|error| format!("--entry-args must be a JSON array: {error}"))?,
        None if parameters.is_empty() => Vec::new(),
        None => {
            return Err(format!(
                "entry function `{entry}` expects {} argument(s); provide them with --entry-args '<JSON array>'",
                parameters.len()
            ));
        }
    };
    if json_arguments.len() != parameters.len() {
        return Err(format!(
            "entry function `{entry}` expects {} argument(s), received {}",
            parameters.len(),
            json_arguments.len()
        ));
    }
    parameters
        .iter()
        .zip(json_arguments.iter())
        .map(|(parameter, value)| {
            entry_argument_value(value, &parameter.ty, program, 0).map_err(|reason| {
                format!(
                    "entry argument `{}` does not match `{}`: {reason}",
                    parameter.name, parameter.ty
                )
            })
        })
        .collect()
}

fn entry_argument_value(
    value: &serde_json::Value,
    ty: &zelyra_ast::Type,
    program: &zelyra_ast::Program,
    depth: usize,
) -> Result<RuntimeValue, String> {
    use zelyra_ast::Type;

    if depth >= 64 {
        return Err("argument type nesting exceeds the supported limit".into());
    }
    match ty {
        Type::Int => value
            .as_i64()
            .map(RuntimeValue::Int)
            .ok_or_else(|| "expected a JSON integer in the signed 64-bit range".into()),
        Type::UInt => value.as_u64().map(RuntimeValue::UInt).ok_or_else(|| {
            "expected a non-negative JSON integer in the unsigned 64-bit range".into()
        }),
        Type::Float => value
            .as_f64()
            .filter(|number| number.is_finite())
            .map(RuntimeValue::Float)
            .ok_or_else(|| "expected a finite JSON number".into()),
        Type::Bool => value
            .as_bool()
            .map(RuntimeValue::Bool)
            .ok_or_else(|| "expected a JSON boolean".into()),
        Type::String => value
            .as_str()
            .map(|value| RuntimeValue::String(value.to_owned()))
            .ok_or_else(|| "expected a JSON string".into()),
        Type::Char => {
            let value = value
                .as_str()
                .ok_or_else(|| "expected a one-character JSON string".to_owned())?;
            let mut chars = value.chars();
            match (chars.next(), chars.next()) {
                (Some(character), None) => Ok(RuntimeValue::Char(character)),
                _ => Err("expected a one-character JSON string".into()),
            }
        }
        Type::Json => Ok(RuntimeValue::Json(value.clone())),
        Type::Option(inner) if value.is_null() => Ok(RuntimeValue::Option(None)),
        Type::Option(inner) => entry_argument_value(value, inner, program, depth + 1)
            .map(|value| RuntimeValue::Option(Some(Box::new(value)))),
        Type::Array(inner) => {
            let values = value
                .as_array()
                .ok_or_else(|| "expected a JSON array".to_owned())?;
            values
                .iter()
                .map(|value| entry_argument_value(value, inner, program, depth + 1))
                .collect::<Result<Vec<_>, _>>()
                .map(RuntimeValue::Array)
        }
        Type::Named(name) => {
            let alias = program
                .types
                .iter()
                .find(|definition| definition.name == *name)
                .ok_or_else(|| {
                    format!("named type `{name}` is not a supported JSON entry-argument type")
                })?;
            entry_argument_value(value, &alias.target, program, depth + 1)
        }
        Type::Decimal => Err(
            "Decimal arguments are not accepted as JSON numbers because that could lose precision"
                .into(),
        ),
        _ => Err("this parameter type is not supported by --entry-args".into()),
    }
}

fn report_error_language_selection_failure(language: ErrorLanguage, message: &str) {
    let message = diagnostic_language::translate(language, "E-CLI-002", message);
    eprintln!("error[E-CLI-002]: {message}");
}

pub(super) fn run() -> ExitCode {
    #[cfg(unix)]
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
    }

    let raw_arguments = env::args().skip(1).collect::<Vec<_>>();
    let mut language = ErrorLanguage::English;
    let mut language_seen = false;
    let mut arguments = Vec::with_capacity(raw_arguments.len());
    let mut index = 0;
    while index < raw_arguments.len() {
        let argument = &raw_arguments[index];
        let value = if argument == "--error-language" {
            index += 1;
            raw_arguments.get(index).map(String::as_str)
        } else if let Some(value) = argument.strip_prefix("--error-language=") {
            Some(value)
        } else {
            arguments.push(argument.clone());
            index += 1;
            continue;
        };
        if language_seen {
            report_error_language_selection_failure(
                language,
                "`--error-language` may be specified only once",
            );
            return ExitCode::from(2);
        }
        let Some(value) = value else {
            report_error_language_selection_failure(
                language,
                "`--error-language` requires `en` or `de`",
            );
            return ExitCode::from(2);
        };
        let Some(parsed) = ErrorLanguage::parse(value) else {
            report_error_language_selection_failure(
                language,
                "unsupported error language; expected `en` or `de`",
            );
            return ExitCode::from(2);
        };
        language = parsed;
        language_seen = true;
        index += 1;
    }
    set_error_language(language);
    let mut args = arguments.into_iter();
    let Some(command) = args.next() else {
        usage();
        return ExitCode::from(2);
    };
    if command == "--help" || command == "-h" {
        usage();
        return ExitCode::SUCCESS;
    }
    if command == "--version" || command == "-V" || command == "version" {
        if args.next().is_some() {
            usage();
            return ExitCode::from(2);
        }
        return version_command();
    }
    let arguments = args.collect::<Vec<_>>();
    if help::print_if_requested(&command, &arguments) {
        return ExitCode::SUCCESS;
    }
    if let Err(error) = load_project_environment(&command, &arguments) {
        eprintln!("error[E-ENV-001]: {error}");
        return ExitCode::from(1);
    }
    if command == "wasm" {
        return wasm_cli::command(&arguments);
    }
    if command == "explain" {
        return decision_cli::command(&arguments);
    }
    if command == "diff-verify" {
        return diff_verify::command(&arguments);
    }
    if command == "certify" {
        return proof_cli::certify(&arguments);
    }
    if command == "build" && arguments.iter().any(|argument| argument == "--bundle") {
        return proof_cli::build_bundle(&arguments);
    }
    let mut args = arguments.into_iter();
    if command == "update" {
        let check_only = match (args.next(), args.next()) {
            (None, None) => false,
            (Some(flag), None) if flag == "--check" => true,
            _ => {
                usage();
                return ExitCode::from(2);
            }
        };
        return updater::command(check_only);
    }
    if command == "uninstall" {
        return uninstall::command(args);
    }
    if command == "--tutorial" {
        return tutorial::command(args);
    }
    if command == "db" {
        return database_command(args);
    }
    if command == "files" {
        return upload_cli::files_command(args);
    }
    if command == "form" {
        return form_command(args);
    }
    if command == "auth" {
        return auth_command(args);
    }
    if command == "audit" {
        return audit_command(args);
    }
    if command == "privacy" {
        return privacy_cli::privacy_command(args);
    }
    if command == "outbox" {
        return outbox_cli::outbox_command(args);
    }
    if command == "task" {
        return task_cli::task_command(args);
    }
    if command == "test" {
        return test_cli::command(args);
    }
    if command == "schedule" {
        return task_cli::schedule_command(args);
    }
    if command == "service" {
        return service_cli::service_command(args);
    }
    if command == "editor" {
        return editor::command(args);
    }
    if command == "lsp" {
        if args.next().is_some() {
            usage();
            return ExitCode::from(2);
        }
        return lsp::command();
    }
    if command == "console" {
        return console::command(args);
    }
    if command == "import" {
        return laravel_migrator::command(args);
    }
    if command == "setup" {
        let mut path = ".".to_owned();
        let mut path_given = false;
        let mut web = false;
        let mut action = "prepare";
        let mut web_port = DEFAULT_SETUP_WEB_PORT;
        let mut web_port_given = false;
        let mut setup_options = SetupOptions::default();
        let mut arguments = args;
        while let Some(argument) = arguments.next() {
            if argument == "--web" {
                web = true;
            } else if argument == "--database" {
                action = "database";
            } else if argument == "--schema" {
                action = "schema";
            } else if argument == "--all" {
                action = "all";
            } else if argument == "--port" {
                let Some(value) = arguments.next() else {
                    usage();
                    return ExitCode::from(2);
                };
                web_port_given = true;
                web_port = match parse_web_port(&value) {
                    Ok(port) => port,
                    Err(error) => {
                        eprintln!("error[E-SETUP-WEB-001]: {error}");
                        return ExitCode::from(2);
                    }
                };
            } else if argument == "--host-port" {
                let Some(value) = arguments.next() else {
                    usage();
                    return ExitCode::from(2);
                };
                setup_options.host_port = match parse_web_port(&value) {
                    Ok(port) => Some(port),
                    Err(error) => {
                        eprintln!("error[E-SETUP-002]: {error}");
                        return ExitCode::from(2);
                    }
                };
            } else if argument == "--db-host-port" {
                let Some(value) = arguments.next() else {
                    usage();
                    return ExitCode::from(2);
                };
                setup_options.database_host_port = match parse_database_host_port(&value) {
                    Ok(port) => Some(port),
                    Err(error) => {
                        eprintln!("error[E-SETUP-002]: {error}");
                        return ExitCode::from(2);
                    }
                };
            } else if !argument.starts_with('-') && !path_given {
                path = argument;
                path_given = true;
            } else {
                usage();
                return ExitCode::from(2);
            }
        }
        if web {
            if setup_options.host_port.is_some() || setup_options.database_host_port.is_some() {
                eprintln!(
                    "error[E-SETUP-002]: --host-port and --db-host-port cannot be used with --web"
                );
                return ExitCode::from(2);
            }
            return setup_web_command(&path, web_port, web_port_given);
        }
        if web_port_given {
            eprintln!("error[E-SETUP-002]: --port requires --web");
            return ExitCode::from(2);
        }
        if action == "prepare" {
            return setup_project(&path, &setup_options);
        }
        let english = std::env::var("ZELYRA_LANGUAGE")
            .is_ok_and(|language| language.eq_ignore_ascii_case("en"));
        println!(
            "{}",
            match (english, action) {
                (true, "database") => "Starting the local MariaDB and web application...",
                (true, "schema") => "Starting the local stack and applying the project schema...",
                (true, _) => "Starting the local stack and applying the project schema...",
                (false, "database") => "Lokale MariaDB und Webanwendung werden gestartet...",
                (false, "schema") =>
                    "Lokaler Stack wird gestartet und das Projektschema wird eingerichtet...",
                (false, _) =>
                    "Lokaler Stack wird gestartet und das Projektschema wird eingerichtet...",
            }
        );
        return match setup_action(&path, action, &setup_options, true) {
            Ok(message) => {
                println!("{message}");
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("error[E-SETUP-006]: {error}");
                ExitCode::from(1)
            }
        };
    }
    if command == "new" {
        let Some(path) = args.next() else {
            usage();
            return ExitCode::from(2);
        };
        let mut with_mariadb = false;
        let mut crud_template = false;
        let mut auth_template = false;
        let mut business_template = false;
        let mut canonical_layout = false;
        let mut strict_architecture = false;
        let mut web_port = DEFAULT_WEB_PORT;
        let mut web_port_given = false;
        let mut host_port = DEFAULT_WEB_PORT;
        let mut host_port_given = false;
        let mut database_host_port = DEFAULT_DATABASE_HOST_PORT;
        let mut database_host_port_given = false;
        let mut arguments = args;
        while let Some(argument) = arguments.next() {
            if argument == "--mariadb" && !with_mariadb {
                with_mariadb = true;
            } else if argument == "--layout" && !canonical_layout {
                let Some(value) = arguments.next() else {
                    eprintln!("error[E-CLI-001]: --layout requires the value `standard`");
                    return ExitCode::from(2);
                };
                if value != "standard" {
                    eprintln!("error[E-CLI-001]: unknown layout `{value}`; expected `standard`");
                    return ExitCode::from(2);
                }
                canonical_layout = true;
            } else if argument == "--strict" && !strict_architecture {
                strict_architecture = true;
            } else if argument == "--template" {
                let Some(value) = arguments.next() else {
                    eprintln!("error[E-CLI-001]: --template requires a value");
                    return ExitCode::from(2);
                };
                match value.as_str() {
                    "minimal" => {
                        crud_template = false;
                        auth_template = false;
                        business_template = false;
                    }
                    "mariadb-crud" => {
                        with_mariadb = true;
                        crud_template = true;
                        auth_template = false;
                        business_template = false;
                    }
                    "mariadb-auth" => {
                        with_mariadb = true;
                        crud_template = false;
                        auth_template = true;
                        business_template = false;
                    }
                    "mariadb-business" => {
                        with_mariadb = true;
                        crud_template = false;
                        auth_template = false;
                        business_template = true;
                    }
                    _ => {
                        eprintln!(
                            "error[E-CLI-001]: unknown template `{value}`; expected `minimal`, `mariadb-crud`, `mariadb-auth`, or `mariadb-business`"
                        );
                        return ExitCode::from(2);
                    }
                }
            } else if argument == "--web-port" {
                let Some(value) = arguments.next() else {
                    eprintln!("error[E-CLI-001]: --web-port requires a value");
                    return ExitCode::from(2);
                };
                web_port_given = true;
                web_port = match parse_web_port(&value) {
                    Ok(port) => port,
                    Err(error) => {
                        eprintln!("error[E-CLI-001]: {error}");
                        return ExitCode::from(2);
                    }
                };
            } else if argument == "--host-port" {
                let Some(value) = arguments.next() else {
                    eprintln!("error[E-CLI-001]: --host-port requires a value");
                    return ExitCode::from(2);
                };
                host_port_given = true;
                host_port = match parse_web_port(&value) {
                    Ok(port) => port,
                    Err(error) => {
                        eprintln!("error[E-CLI-001]: {error}");
                        return ExitCode::from(2);
                    }
                };
            } else if argument == "--db-host-port" {
                let Some(value) = arguments.next() else {
                    eprintln!("error[E-CLI-001]: --db-host-port requires a value");
                    return ExitCode::from(2);
                };
                database_host_port_given = true;
                database_host_port = match parse_database_host_port(&value) {
                    Ok(port) => port,
                    Err(error) => {
                        eprintln!("error[E-CLI-001]: {error}");
                        return ExitCode::from(2);
                    }
                };
            } else {
                usage();
                return ExitCode::from(2);
            }
        }
        if strict_architecture && !canonical_layout {
            eprintln!("error[E-CLI-001]: --strict requires --layout standard");
            return ExitCode::from(2);
        }
        if (web_port_given || host_port_given || database_host_port_given) && !with_mariadb {
            eprintln!(
                "error[E-CLI-001]: --web-port, --host-port, and --db-host-port require --mariadb"
            );
            return ExitCode::from(2);
        }
        return create_project(
            &path,
            ProjectOptions {
                allow_current_directory: false,
                with_mariadb,
                crud_template,
                auth_template,
                business_template,
                canonical_layout,
                strict_architecture,
                web_port,
                host_port,
                database_host_port,
                host_port_given,
                database_host_port_given,
            },
        );
    }
    if command == "init" {
        let mut path = ".".to_owned();
        let mut path_given = false;
        let mut with_mariadb = false;
        let mut database_selection: Option<String> = None;
        let mut non_interactive = false;
        let mut crud_template = false;
        let mut auth_template = false;
        let mut business_template = false;
        let mut web_port = DEFAULT_WEB_PORT;
        let mut web_port_given = false;
        let mut host_port = DEFAULT_WEB_PORT;
        let mut host_port_given = false;
        let mut database_host_port = DEFAULT_DATABASE_HOST_PORT;
        let mut database_host_port_given = false;
        let mut arguments = args;
        while let Some(argument) = arguments.next() {
            if argument == "--mariadb" && !with_mariadb {
                with_mariadb = true;
            } else if argument == "--db" && database_selection.is_none() {
                let Some(value) = arguments.next() else {
                    eprintln!("error[E-CLI-001]: --db requires mariadb, postgres, or none");
                    return ExitCode::from(2);
                };
                if !matches!(value.as_str(), "mariadb" | "postgres" | "none") {
                    eprintln!("error[E-CLI-001]: unsupported database `{value}`; expected mariadb, postgres, or none");
                    return ExitCode::from(2);
                }
                database_selection = Some(value);
            } else if argument == "--no-db" && database_selection.is_none() {
                database_selection = Some("none".to_owned());
            } else if argument == "--non-interactive" {
                non_interactive = true;
            } else if argument == "--template" {
                let Some(value) = arguments.next() else {
                    eprintln!("error[E-CLI-001]: --template requires a value");
                    return ExitCode::from(2);
                };
                match value.as_str() {
                    "minimal" => {
                        crud_template = false;
                        auth_template = false;
                        business_template = false;
                    }
                    "mariadb-crud" => {
                        with_mariadb = true;
                        crud_template = true;
                        auth_template = false;
                        business_template = false;
                    }
                    "mariadb-auth" => {
                        with_mariadb = true;
                        crud_template = false;
                        auth_template = true;
                        business_template = false;
                    }
                    "mariadb-business" => {
                        with_mariadb = true;
                        crud_template = false;
                        auth_template = false;
                        business_template = true;
                    }
                    _ => {
                        eprintln!(
                            "error[E-CLI-001]: unknown template `{value}`; expected `minimal`, `mariadb-crud`, `mariadb-auth`, or `mariadb-business`"
                        );
                        return ExitCode::from(2);
                    }
                }
            } else if argument == "--web-port" {
                let Some(value) = arguments.next() else {
                    eprintln!("error[E-CLI-001]: --web-port requires a value");
                    return ExitCode::from(2);
                };
                web_port_given = true;
                web_port = match parse_web_port(&value) {
                    Ok(port) => port,
                    Err(error) => {
                        eprintln!("error[E-CLI-001]: {error}");
                        return ExitCode::from(2);
                    }
                };
            } else if argument == "--host-port" {
                let Some(value) = arguments.next() else {
                    eprintln!("error[E-CLI-001]: --host-port requires a value");
                    return ExitCode::from(2);
                };
                host_port_given = true;
                host_port = match parse_web_port(&value) {
                    Ok(port) => port,
                    Err(error) => {
                        eprintln!("error[E-CLI-001]: {error}");
                        return ExitCode::from(2);
                    }
                };
            } else if argument == "--db-host-port" {
                let Some(value) = arguments.next() else {
                    eprintln!("error[E-CLI-001]: --db-host-port requires a value");
                    return ExitCode::from(2);
                };
                database_host_port_given = true;
                database_host_port = match parse_database_host_port(&value) {
                    Ok(port) => port,
                    Err(error) => {
                        eprintln!("error[E-CLI-001]: {error}");
                        return ExitCode::from(2);
                    }
                };
            } else if !argument.starts_with('-') && !path_given {
                path = argument;
                path_given = true;
            } else {
                usage();
                return ExitCode::from(2);
            }
        }
        if database_selection.is_some() && with_mariadb {
            eprintln!(
                "error[E-CLI-001]: choose either --db or the legacy --mariadb scaffold options"
            );
            return ExitCode::from(2);
        }
        if database_selection.is_none() && !non_interactive && std::io::stdin().is_terminal() {
            match prompt_yes_no("Configure a database now? [y/N] ") {
                Ok(true) => match prompt_database_engine() {
                    Ok(engine) => database_selection = Some(engine),
                    Err(error) => {
                        eprintln!("error[E-INIT-008]: {error}");
                        return ExitCode::from(1);
                    }
                },
                Ok(false) => {}
                Err(error) => {
                    eprintln!("error[E-INIT-008]: {error}");
                    return ExitCode::from(1);
                }
            }
        }
        if database_selection.is_none() && non_interactive {
            database_selection = Some("none".to_owned());
        }
        let database_config = match database_selection.as_deref() {
            Some("mariadb" | "postgres") => {
                match prompt_or_default_database_config(
                    &path,
                    database_selection.as_deref().unwrap(),
                    non_interactive,
                ) {
                    Ok(config) => Some(config),
                    Err(error) => {
                        eprintln!("error[E-INIT-008]: {error}");
                        return ExitCode::from(2);
                    }
                }
            }
            _ => None,
        };
        let preserve_existing = {
            let directory = std::path::Path::new(&path);
            ExistingProjectFiles {
                config: directory.join("zelyra.toml").exists(),
                main: directory.join("main.zyl").exists(),
                env: directory.join(".env").exists(),
                env_example: directory.join(".env.example").exists(),
            }
        };
        if database_config.is_some() && (preserve_existing.config || preserve_existing.main) {
            eprintln!("error[E-INIT-009]: database setup was not applied because zelyra.toml or main.zyl already exists; existing project files are preserved");
            return ExitCode::from(1);
        }
        if (web_port_given || host_port_given || database_host_port_given) && !with_mariadb {
            eprintln!(
                "error[E-CLI-001]: --web-port, --host-port, and --db-host-port require --mariadb"
            );
            return ExitCode::from(2);
        }
        let result = create_project(
            &path,
            ProjectOptions {
                allow_current_directory: true,
                with_mariadb,
                crud_template,
                auth_template,
                business_template,
                canonical_layout: false,
                strict_architecture: false,
                web_port,
                host_port,
                database_host_port,
                host_port_given,
                database_host_port_given,
            },
        );
        if result != ExitCode::SUCCESS {
            return result;
        }
        if let Some(config) = database_config {
            let test_and_initialize = config.test_and_initialize;
            if let Err(error) = configure_initialized_database(
                std::path::Path::new(&path),
                &InitializedDatabaseConfig {
                    engine: &config.engine,
                    host: &config.host,
                    port: config.port,
                    database_name: &config.database,
                    username: &config.username,
                    password: &config.password,
                    existing_files: preserve_existing,
                },
            ) {
                eprintln!("error[E-INIT-010]: {error}");
                return ExitCode::from(1);
            }
            println!("configured {} database in protected .env", config.engine);
            println!("next: cd {} && zelyra db setup main.zyl", path);
            if test_and_initialize {
                initialize_database_after_prompt(std::path::Path::new(&path));
            }
        }
        return result;
    }
    if command == "serve" {
        return serve_command(args);
    }
    if command == "doctor" {
        return doctor_command(args);
    }
    if command == "doc" {
        return doc_command(args);
    }
    if command == "check" {
        return check_command(args);
    }
    if command == "migrate-layout" {
        return architecture::migrate_layout(args);
    }
    if command == "routes" {
        return route_cli::command(args);
    }
    if command == "reflect" {
        return reflect::command(args);
    }
    if command == "fmt" {
        return fmt_command(args);
    }
    if command == "impact" {
        return impact_command(args);
    }
    if command == "edit" {
        return edit_command(args);
    }
    if command == "text" {
        return text_edit::command(args);
    }
    if command == "context" {
        return context_command(args);
    }
    if command == "module" {
        return module_command(args);
    }
    if command == "package" {
        return packages::command(args);
    }
    if command == "config" {
        return config_command(args);
    }
    if command == "verify" {
        let Some(path) = args.next() else {
            usage();
            return ExitCode::from(2);
        };
        let mut options = VerifyOptions::default();
        while let Some(argument) = args.next() {
            match argument.as_str() {
                "--json" if !options.json => options.json = true,
                "--smt-solver" if options.solver.is_none() => {
                    let Some(value) = args.next() else {
                        usage();
                        return ExitCode::from(2);
                    };
                    options.solver = Some(value.into());
                }
                "--smt-solver-arg" if options.solver.is_some() => {
                    let Some(value) = args.next() else {
                        usage();
                        return ExitCode::from(2);
                    };
                    options.solver_arguments.push(value);
                }
                "--smt-solver-version"
                    if options.solver.is_some() && options.solver_version.is_none() =>
                {
                    let Some(value) = args.next() else {
                        usage();
                        return ExitCode::from(2);
                    };
                    if value.trim().is_empty() || value.len() > 128 {
                        usage();
                        return ExitCode::from(2);
                    }
                    options.solver_version = Some(value);
                }
                "--smt-timeout-ms" if options.solver.is_some() && options.timeout_ms.is_none() => {
                    let Some(value) = args.next() else {
                        usage();
                        return ExitCode::from(2);
                    };
                    options.timeout_ms = match value.parse::<u64>() {
                        Ok(timeout) if (1..=60_000).contains(&timeout) => Some(timeout),
                        _ => {
                            usage();
                            return ExitCode::from(2);
                        }
                    };
                }
                _ => {
                    usage();
                    return ExitCode::from(2);
                }
            }
        }
        return verify_command(&path, options);
    }
    let Some(path) = args.next() else {
        usage();
        return ExitCode::from(2);
    };
    let mut step_budget = None;
    let mut entry_function = None;
    let mut entry_arguments_json = None;
    let mut run_backend = "ast";
    let mut backend_given = false;
    let mut optimize_mir = false;
    if command == "run" {
        while let Some(argument) = args.next() {
            match argument.as_str() {
                "--max-steps" if step_budget.is_none() => {
                    let Some(value) = args.next() else {
                        eprintln!("error[E-CLI-001]: --max-steps requires a positive integer");
                        return ExitCode::from(2);
                    };
                    step_budget = match value.parse::<usize>() {
                        Ok(value) if value > 0 => Some(value),
                        _ => {
                            eprintln!("error[E-CLI-001]: --max-steps requires a positive integer");
                            return ExitCode::from(2);
                        }
                    };
                }
                "--entry" if entry_function.is_none() => {
                    let Some(value) = args.next() else {
                        eprintln!("error[E-CLI-001]: --entry requires a function name");
                        return ExitCode::from(2);
                    };
                    if value.is_empty() || value.starts_with('-') {
                        eprintln!("error[E-CLI-001]: --entry requires a function name");
                        return ExitCode::from(2);
                    }
                    entry_function = Some(value);
                }
                "--entry-args" if entry_arguments_json.is_none() => {
                    let Some(value) = args.next() else {
                        eprintln!("error[E-CLI-001]: --entry-args requires a JSON array");
                        return ExitCode::from(2);
                    };
                    entry_arguments_json = Some(value);
                }
                "--backend" if !backend_given => {
                    let Some(value) = args.next() else {
                        eprintln!(
                            "error[E-CLI-001]: --backend requires `ast`, `mir`, or `bytecode`"
                        );
                        return ExitCode::from(2);
                    };
                    if value != "ast" && value != "mir" && value != "bytecode" {
                        eprintln!(
                            "error[E-CLI-001]: --backend requires `ast`, `mir`, or `bytecode`"
                        );
                        return ExitCode::from(2);
                    }
                    backend_given = true;
                    run_backend = match value.as_str() {
                        "mir" => "mir",
                        "bytecode" => "bytecode",
                        _ => "ast",
                    };
                }
                "--optimize-mir" if !optimize_mir => optimize_mir = true,
                _ => {
                    usage();
                    return ExitCode::from(2);
                }
            }
        }
        if entry_arguments_json.is_some() && entry_function.is_none() {
            eprintln!("error[E-CLI-001]: --entry-args requires --entry");
            return ExitCode::from(2);
        }
        if optimize_mir && run_backend != "mir" {
            eprintln!("error[E-CLI-001]: --optimize-mir requires --backend mir");
            return ExitCode::from(2);
        }
    } else if args.next().is_some() {
        usage();
        return ExitCode::from(2);
    }
    match command.as_str() {
        "check" | "build" => {
            if validate(&path).is_ok() {
                println!("{}", terminal::success(&format!("ok: {path}")));
                ExitCode::SUCCESS
            } else {
                ExitCode::from(1)
            }
        }
        "run" => match validate(&path).and_then(|program| {
            validate_execution_settings(&path)?;
            let selected_entry = entry_function.as_deref().unwrap_or("main");
            let computed_api_entry = program.apis.iter().any(|api| {
                api.handler.as_deref() == Some(selected_entry)
                    && api.validates_table.as_ref().is_some_and(|table_name| {
                        program.tables.iter().any(|table| {
                            &table.name == table_name
                                && table.columns.iter().any(|column| column.computed.is_some())
                        })
                    })
            });
            if computed_api_entry {
                diagnostic(
                    &path,
                    "E-CLI-001",
                    "a computed-field API handler can only run through its validated API route",
                    1,
                    1,
                );
                return Err(());
            }
            let entry_arguments = if let Some(entry) = entry_function.as_deref() {
                match program.functions.iter().find(|function| function.name == entry) {
                    Some(function) if !function.type_params.is_empty() => {
                        diagnostic(
                            &path,
                            "E-CLI-001",
                            &format!("entry function `{entry}` must not have generic type parameters"),
                            1,
                            1,
                        );
                        return Err(());
                    }
                    Some(function) => {
                        match parse_entry_arguments(
                            entry,
                            &function.params,
                            entry_arguments_json.as_deref(),
                            &program,
                        ) {
                            Ok(arguments) => arguments,
                            Err(error) => {
                                diagnostic(&path, "E-CLI-001", &error, 1, 1);
                                return Err(());
                            }
                        }
                    }
                    None => {
                        diagnostic(
                            &path,
                            "E-CLI-001",
                            &format!("entry function `{entry}` was not found"),
                            1,
                            1,
                        );
                        return Err(());
                    }
                }
            } else {
                Vec::new()
            };
            let grants = match project_capability_grants(&path) {
                Ok(grants) => grants,
                Err(error) => {
                    diagnostic(&path, "E-CAP-002", &error, 1, 1);
                    return Err(());
                }
            };
            let mut runtime_policy = match project_runtime_policy(&path) {
                Ok(policy) => policy,
                Err(error) => {
                    diagnostic(&path, "E-POLICY-002", &error, 1, 1);
                    return Err(());
                }
            };
            if let Some(step_budget) = step_budget {
                runtime_policy
                    .get_or_insert_with(RuntimePolicy::default)
                    .step_budget = Some(step_budget);
            }
            let project_directory = std::path::Path::new(&path)
                .parent()
                .filter(|directory| !directory.as_os_str().is_empty())
                .unwrap_or(std::path::Path::new("."));
            let database_name = program
                .databases
                .first()
                .map(|database| database.name.as_str());
            let database_url = match database_url_for_project(project_directory, database_name) {
                Ok(database_url) => database_url,
                Err(error) => {
                    diagnostic(&path, "E-ENV-001", &error, 1, 1);
                    return Err(());
                }
            };
            let function_name = entry_function.as_deref().unwrap_or("main");
            let (_output, error, return_value) = match run_backend {
                "ast" => {
                    let outcome = execute_function_streaming_captured_with_host_services_and_capabilities_and_policies(
                        &program,
                        function_name,
                        entry_arguments.clone(),
                        database_url.as_deref(),
                        grants.as_ref(),
                        runtime_policy.as_ref(),
                        Arc::new(SystemHostServices),
                    );
                    (outcome.output, outcome.error, outcome.value)
                }
                "mir" => {
                    let mut mir = match zelyra_mir::lower(&program) {
                        Ok(mir) => mir,
                        Err(errors) => {
                            for error in errors {
                                diagnostic_with_span(&path, error.code, &error.message, error.span);
                            }
                            return Err(());
                        }
                    };
                    if optimize_mir {
                        if let Err(errors) = zelyra_mir::optimize_scalar_constants(&mut mir) {
                            for error in errors {
                                diagnostic_with_span(&path, error.code, &error.message, error.span);
                            }
                            return Err(());
                        }
                    }
                    let limits = zelyra_mir::execution::ExecutionLimits {
                        max_steps: runtime_policy
                            .as_ref()
                            .and_then(|policy| policy.step_budget)
                            .unwrap_or(100_000),
                        max_stack_depth: runtime_policy
                            .as_ref()
                            .and_then(|policy| policy.max_stack_depth)
                            .unwrap_or(20),
                    };
                    let execution = match database_url.as_deref() {
                        Some(database_url) => {
                            zelyra_mir::execution::execute_function_streaming_captured_with_database_and_host_services_and_policy(
                                &mir,
                                function_name,
                                entry_arguments.clone(),
                                limits,
                                grants.as_ref(),
                                runtime_policy.as_ref(),
                                zelyra_mir::execution::DatabaseExecution {
                                    url: database_url,
                                    host_services: Arc::new(SystemHostServices),
                                },
                            )
                        }
                        None => zelyra_mir::execution::execute_function_streaming_captured_with_host_services_and_policy(
                            &mir,
                            function_name,
                            entry_arguments.clone(),
                            limits,
                            grants.as_ref(),
                            runtime_policy.as_ref(),
                            Arc::new(SystemHostServices),
                        ),
                    };
                    (execution.output, execution.error, execution.value)
                }
                "bytecode" => {
                    let mir = match zelyra_mir::lower(&program) {
                        Ok(mir) => mir,
                        Err(errors) => {
                            for error in errors {
                                diagnostic_with_span(&path, error.code, &error.message, error.span);
                            }
                            return Err(());
                        }
                    };
                    let bytecode = match zelyra_mir::bytecode::compile(&mir, function_name) {
                        Ok(bytecode) => bytecode,
                        Err(errors) => {
                            for error in errors {
                                diagnostic_with_span(&path, error.code, &error.message, error.span);
                            }
                            return Err(());
                        }
                    };
                    let limits = zelyra_mir::execution::ExecutionLimits {
                        max_steps: runtime_policy
                            .as_ref()
                            .and_then(|policy| policy.step_budget)
                            .unwrap_or(100_000),
                        max_stack_depth: runtime_policy
                            .as_ref()
                            .and_then(|policy| policy.max_stack_depth)
                            .unwrap_or(20),
                    };
                    let host = Arc::new(SystemHostServices);
                    let execution = match database_url.as_deref() {
                        Some(database_url) => zelyra_mir::bytecode::execute_with_database_and_host_services_and_policy_streaming_captured(
                            &bytecode,
                            entry_arguments.clone(),
                            limits,
                            grants.as_ref(),
                            runtime_policy.as_ref(),
                            zelyra_mir::bytecode::BytecodeDatabaseExecution {
                                url: database_url,
                                schema: &mir.database_schema,
                            },
                            host,
                        ),
                        None => zelyra_mir::bytecode::execute_with_host_services_and_policy_streaming_captured(
                            &bytecode,
                            entry_arguments.clone(),
                            limits,
                            grants.as_ref(),
                            runtime_policy.as_ref(),
                            host,
                        ),
                    };
                    (execution.output, execution.error, execution.value)
                }
                _ => unreachable!("run backend is validated while parsing options"),
            };
            if let Some(error) = error {
                diagnostic_with_span(&path, "E-RUNTIME-001", &error.message, error.span);
                Err(())
            } else {
                match return_value {
                    None | Some(RuntimeValue::Unit) | Some(RuntimeValue::Result(Ok(_))) => Ok(0),
                    Some(RuntimeValue::Int(code)) if (0..=255).contains(&code) => {
                        Ok(code as u8)
                    }
                    Some(RuntimeValue::UInt(code)) if code <= 255 => Ok(code as u8),
                    Some(RuntimeValue::Result(Err(error))) => {
                        diagnostic(
                            &path,
                            "E-RUNTIME-001",
                            &format!("entry function returned Err: {}", error.output()),
                            1,
                            1,
                        );
                        Err(())
                    }
                    Some(value) => {
                        diagnostic(
                            &path,
                            "E-CLI-001",
                            &format!(
                                "entry function must return Unit, Result, or an exit code from 0 through 255; found {}",
                                value.ty()
                            ),
                            1,
                            1,
                        );
                        Err(())
                    }
                }
            }
        }) {
            Ok(code) => ExitCode::from(code),
            Err(()) => ExitCode::from(1),
        },
        _ => {
            usage();
            ExitCode::from(2)
        }
    }
}
