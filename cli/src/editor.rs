use super::*;
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread;
use std::time::Duration;
use zelyra_web::{parse_request, Request};

#[path = "editor_events.rs"]
mod editor_events;
use editor_events::EventHub;
#[path = "editor_ai.rs"]
mod editor_ai;
#[path = "editor_business_model.rs"]
mod editor_business_model;
#[path = "editor_canvas.rs"]
mod editor_canvas;
#[path = "editor_capabilities.rs"]
mod editor_capabilities;
#[path = "editor_completion.rs"]
mod editor_completion;
#[path = "editor_module_settings.rs"]
mod editor_module_settings;
#[path = "editor_signature_help.rs"]
mod editor_signature_help;
pub(crate) use editor_module_settings::ProjectModuleSettingsStore;
#[path = "editor_database_records.rs"]
mod editor_database_records;
#[path = "editor_outbox.rs"]
mod editor_outbox;
#[path = "editor_pdf.rs"]
mod editor_pdf;
#[path = "editor_sql.rs"]
mod editor_sql;
#[path = "editor_terminal.rs"]
mod editor_terminal;
#[path = "editor_transactions.rs"]
mod editor_transactions;
#[path = "editor_watcher.rs"]
mod editor_watcher;

const EDITOR_HTML: &str = include_str!("../assets/editor.html");
const EDITOR_JS: &str = include_str!("../assets/editor.js");
const EDITOR_CSS: &str = include_str!("../assets/editor.css");
const EDITOR_THEME_JS: &str = include_str!("../assets/theme.js");
const ZELYRA_LOGO_PNG: &[u8] = include_bytes!("../../assets/zelyra-logo.png");
const EDITOR_PATH: &str = "/__zelyra/editor";
const EDITOR_MAX_CONNECTIONS: usize = 16;
const EDITOR_MAX_EVENT_STREAMS: usize = 4;
const EDITOR_MAX_FILE_BYTES: usize = 1_048_576;
const EDITOR_MAX_ANALYSIS_OVERLAYS: usize = 16;
const EDITOR_MAX_FILES: usize = 2_000;
const EDITOR_MAX_DEPTH: usize = 8;
const EDITOR_DATABASE_MAX_TABLES: usize = 500;
const EDITOR_DATABASE_MAX_COLUMNS: usize = 500;
const EDITOR_DATABASE_MAX_TOTAL_COLUMNS: usize = 10_000;
const EDITOR_DATABASE_MAX_FOREIGN_KEYS: usize = 5_000;
const EDITOR_DATABASE_PREVIEW_MAX_COLUMNS: usize = 40;
const EDITOR_TIMEOUT: Duration = Duration::from_secs(30);
const EDITOR_WEB_APP_STARTUP_TIMEOUT: Duration = Duration::from_secs(30);

struct EditorConnection(Arc<AtomicUsize>);

impl Drop for EditorConnection {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Release);
    }
}

fn acquire_editor_connection(active: &AtomicUsize) -> bool {
    acquire_editor_connection_limit(active, EDITOR_MAX_CONNECTIONS)
}

fn acquire_editor_connection_limit(active: &AtomicUsize, limit: usize) -> bool {
    let mut count = active.load(Ordering::Acquire);
    loop {
        if count >= limit {
            return false;
        }
        match active.compare_exchange_weak(count, count + 1, Ordering::AcqRel, Ordering::Acquire) {
            Ok(_) => return true,
            Err(current) => count = current,
        }
    }
}

#[derive(Clone)]
struct EditorState {
    root: PathBuf,
    token: String,
    authority: String,
    web_process: Arc<std::sync::Mutex<Option<std::process::Child>>>,
    events: Arc<EventHub>,
    active_event_streams: Arc<AtomicUsize>,
    active_runs: Arc<AtomicUsize>,
    run_cancel: Arc<AtomicBool>,
    run_stdin: Arc<std::sync::Mutex<Option<std::process::ChildStdin>>>,
    run_output: Arc<std::sync::Mutex<EditorRunOutput>>,
    terminal: Arc<std::sync::Mutex<editor_terminal::Session>>,
    module_settings_write_lock: Arc<std::sync::Mutex<()>>,
}

#[derive(Default)]
struct EditorRunOutput {
    active: bool,
    text: String,
}

struct EditorConsoleRunGuard {
    stdin: Arc<std::sync::Mutex<Option<std::process::ChildStdin>>>,
    output: Arc<std::sync::Mutex<EditorRunOutput>>,
}

impl Drop for EditorConsoleRunGuard {
    fn drop(&mut self) {
        if let Ok(mut stdin) = self.stdin.lock() {
            stdin.take();
        }
        if let Ok(mut output) = self.output.lock() {
            output.active = false;
        }
    }
}

impl Drop for EditorState {
    fn drop(&mut self) {
        if Arc::strong_count(&self.web_process) != 1 {
            return;
        }
        editor_terminal::shutdown(&self.terminal);
        if let Ok(mut process) = self.web_process.lock() {
            if let Some(mut child) = process.take() {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
    }
}

pub(super) fn command(mut arguments: impl Iterator<Item = String>) -> ExitCode {
    let mut directory = PathBuf::from(".");
    let mut directory_given = false;
    let mut port = 4177_u16;
    let mut open_browser = true;
    while let Some(argument) = arguments.next() {
        if argument == "--port" {
            let Some(value) = arguments.next() else {
                eprintln!("error[E-EDITOR-001]: --port requires a port number");
                return ExitCode::from(2);
            };
            port = match parse_port(&value, "editor") {
                Ok(port) => port,
                Err(error) => {
                    eprintln!("error[E-EDITOR-001]: {error}");
                    return ExitCode::from(2);
                }
            };
        } else if argument == "--no-open" {
            open_browser = false;
        } else if !argument.starts_with('-') && !directory_given {
            directory = PathBuf::from(argument);
            directory_given = true;
        } else {
            eprintln!(
                "error[E-EDITOR-001]: usage: zelyra editor [directory] [--port <port>] [--no-open]"
            );
            return ExitCode::from(2);
        }
    }
    let root = match fs::canonicalize(&directory) {
        Ok(root) if root.is_dir() => root,
        _ => {
            eprintln!(
                "error[E-EDITOR-002]: project directory `{}` does not exist",
                directory.display()
            );
            return ExitCode::from(1);
        }
    };
    if let Err(error) = editor_transactions::recover(&root) {
        eprintln!(
            "error[E-EDITOR-005]: could not recover pending Studio file transaction: {error}"
        );
        return ExitCode::from(1);
    }
    if !root.join("zelyra.toml").is_file()
        && !root.join("main.zyl").is_file()
        && !root.join(".zelyra").is_dir()
    {
        eprintln!(
            "error[E-EDITOR-002]: `{}` is not a Zelyra project; expected zelyra.toml or main.zyl",
            root.display()
        );
        return ExitCode::from(1);
    }
    let authority = format!("127.0.0.1:{port}");
    let listener = match TcpListener::bind(&authority) {
        Ok(listener) => listener,
        Err(error) => {
            eprintln!("error[E-EDITOR-003]: cannot start local editor on {authority}: {error}");
            return ExitCode::from(1);
        }
    };
    let mut token_bytes = [0_u8; 32];
    if OsRng.try_fill_bytes(&mut token_bytes).is_err() {
        eprintln!("error[E-EDITOR-004]: could not create an editor session token");
        return ExitCode::from(1);
    }
    let token = token_bytes
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    let state = Arc::new(EditorState {
        root,
        token: token.clone(),
        authority: authority.clone(),
        web_process: Arc::new(std::sync::Mutex::new(None)),
        events: Arc::new(EventHub::default()),
        active_event_streams: Arc::new(AtomicUsize::new(0)),
        active_runs: Arc::new(AtomicUsize::new(0)),
        run_cancel: Arc::new(AtomicBool::new(false)),
        run_stdin: Arc::new(std::sync::Mutex::new(None)),
        run_output: Arc::new(std::sync::Mutex::new(EditorRunOutput::default())),
        terminal: Arc::new(std::sync::Mutex::new(editor_terminal::Session::default())),
        module_settings_write_lock: Arc::new(std::sync::Mutex::new(())),
    });
    let active = Arc::new(AtomicUsize::new(0));
    editor_watcher::start(Arc::clone(&state));
    println!("Zelyra Studio ist lokal erreichbar: http://{authority}{EDITOR_PATH}/#{token}");
    println!("Projekt: {}", state.root.display());
    if open_browser && has_graphical_session() {
        if open_system_browser(&format!("http://{authority}{EDITOR_PATH}/#{token}")) {
            println!("Der Standardbrowser wird geöffnet. Mit Ctrl+C beendest du Studio.");
        } else {
            println!(
                "Kein Browser konnte automatisch geöffnet werden. Rufe die URL oben manuell auf."
            );
        }
    } else if open_browser {
        println!("Keine grafische Browsersitzung erkannt. Rufe die URL oben manuell auf. Mit Ctrl+C beendest du Studio.");
    } else {
        println!(
            "Browserstart übersprungen. Öffne die URL oben selbst. Mit Ctrl+C beendest du Studio."
        );
    }
    println!("Studio akzeptiert ausschließlich Verbindungen von diesem Rechner.");
    for incoming in listener.incoming() {
        match incoming {
            Ok(stream) => {
                let peer = stream.peer_addr().ok();
                if !peer.is_some_and(|address| address.ip().is_loopback()) {
                    continue;
                }
                if !acquire_editor_connection(&active) {
                    continue;
                }
                let state = Arc::clone(&state);
                let worker_active = Arc::clone(&active);
                if let Err(error) = thread::Builder::new()
                    .name("zelyra-editor-http".into())
                    .spawn(move || {
                        let _slot = EditorConnection(worker_active);
                        if let Err(error) = handle_editor_connection(stream, peer, &state) {
                            if !is_expected_editor_disconnect(&error) {
                                eprintln!("zelyra editor: request failed: {error}");
                            }
                        }
                    })
                {
                    active.fetch_sub(1, Ordering::Release);
                    eprintln!("zelyra editor: could not start request worker: {error}");
                }
            }
            Err(error) => eprintln!("zelyra editor: connection failed: {error}"),
        }
    }
    ExitCode::SUCCESS
}

fn is_expected_editor_disconnect(error: &std::io::Error) -> bool {
    matches!(
        error.kind(),
        std::io::ErrorKind::BrokenPipe
            | std::io::ErrorKind::ConnectionReset
            | std::io::ErrorKind::ConnectionAborted
    )
}

pub(super) fn has_graphical_session() -> bool {
    if env::var_os("CI").is_some() {
        return false;
    }
    #[cfg(target_os = "linux")]
    {
        env::var_os("DISPLAY").is_some() || env::var_os("WAYLAND_DISPLAY").is_some()
    }
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    {
        true
    }
    #[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
    {
        false
    }
}

pub(super) fn open_system_browser(url: &str) -> bool {
    #[cfg(target_os = "windows")]
    let mut command = {
        let mut command = Command::new("cmd.exe");
        command.args(["/C", "start", "", url]);
        command
    };
    #[cfg(target_os = "macos")]
    let mut command = {
        let mut command = Command::new("open");
        command.arg(url);
        command
    };
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut command = {
        let mut command = Command::new("xdg-open");
        command.arg(url);
        command
    };
    #[cfg(not(any(unix, target_os = "windows")))]
    let mut command = {
        let _ = url;
        return false;
    };

    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .is_ok()
}

fn handle_editor_connection(
    mut stream: TcpStream,
    peer: Option<SocketAddr>,
    state: &EditorState,
) -> io::Result<()> {
    stream.set_read_timeout(Some(EDITOR_TIMEOUT))?;
    stream.set_write_timeout(Some(EDITOR_TIMEOUT))?;
    let raw = read_editor_request(&mut stream)?;
    let request = match parse_request(&raw) {
        Ok(request) => request,
        Err(error) => {
            return write_editor_response(
                &mut stream,
                400,
                "application/json; charset=utf-8",
                &json!({"error": error.message}).to_string(),
            )
        }
    };
    let host = request
        .headers
        .get("host")
        .map(String::as_str)
        .unwrap_or_default();
    if host != state.authority || !peer.is_some_and(|address| address.ip().is_loopback()) {
        return write_editor_response(
            &mut stream,
            403,
            "application/json; charset=utf-8",
            r#"{"error":"editor is local-only"}"#,
        );
    }
    if request.path.starts_with("/__zelyra/") && !request.path.starts_with(EDITOR_PATH) {
        return write_editor_response(
            &mut stream,
            404,
            "application/json; charset=utf-8",
            r#"{"error":"not found"}"#,
        );
    }
    if request.path == format!("{EDITOR_PATH}/api/events") {
        return editor_event_stream(stream, &request, state);
    }
    if let Some((content_type, body)) = editor_image_asset(&request.path, &request.method) {
        return write_editor_response_bytes(&mut stream, 200, content_type, body);
    }
    let (status, content_type, body) = match editor_response(&request, state) {
        Ok(response) => response,
        Err((status, message)) => (
            status,
            "application/json; charset=utf-8",
            json!({"error": message}).to_string(),
        ),
    };
    write_editor_response(&mut stream, status, content_type, &body)
}

fn editor_event_stream(
    mut stream: TcpStream,
    request: &Request,
    state: &EditorState,
) -> io::Result<()> {
    let rejection = authorize_editor_event_request(request, state)
        .err()
        .or_else(|| {
            (!acquire_editor_connection_limit(
                &state.active_event_streams,
                EDITOR_MAX_EVENT_STREAMS,
            ))
            .then_some((429, "too many active event streams"))
        });
    if let Some((status, message)) = rejection {
        return write_editor_response(
            &mut stream,
            status,
            "application/json; charset=utf-8",
            &json!({"error":message}).to_string(),
        );
    }
    let _slot = EditorConnection(Arc::clone(&state.active_event_streams));
    let (subscriber_id, receiver) = state.events.subscribe();
    let result = editor_events::stream(stream, receiver);
    state.events.unsubscribe(subscriber_id);
    result
}

fn authorize_editor_event_request(
    request: &Request,
    state: &EditorState,
) -> Result<(), (u16, &'static str)> {
    if request.method != "GET" {
        return Err((405, "event streams require GET"));
    }
    if request
        .headers
        .get("x-zelyra-editor-token")
        .map(String::as_str)
        != Some(state.token.as_str())
    {
        return Err((403, "invalid editor session"));
    }
    if request
        .headers
        .get("origin")
        .is_some_and(|origin| origin != &format!("http://{}", state.authority))
        || request
            .headers
            .get("sec-fetch-site")
            .is_some_and(|site| site != "same-origin")
    {
        return Err((403, "event stream must come from the editor origin"));
    }
    Ok(())
}

fn editor_response(
    request: &Request,
    state: &EditorState,
) -> Result<(u16, &'static str, String), (u16, String)> {
    if request.path == EDITOR_PATH || request.path == format!("{EDITOR_PATH}/") {
        if request.method != "GET" {
            return Err((405, "method not allowed".into()));
        }
        let project = state
            .root
            .file_name()
            .and_then(|value| value.to_str())
            .unwrap_or("Zelyra");
        let html = EDITOR_HTML.replace(
            "data-project=\"\"",
            &format!("data-project=\"{}\"", html_escape(project)),
        );
        return Ok((200, "text/html; charset=utf-8", html));
    }
    if request.path == format!("{EDITOR_PATH}/assets/editor.js") && request.method == "GET" {
        return Ok((200, "text/javascript; charset=utf-8", EDITOR_JS.into()));
    }
    if request.path == format!("{EDITOR_PATH}/assets/editor.css") && request.method == "GET" {
        return Ok((200, "text/css; charset=utf-8", EDITOR_CSS.into()));
    }
    if request.path == format!("{EDITOR_PATH}/assets/theme.js") && request.method == "GET" {
        return Ok((
            200,
            "text/javascript; charset=utf-8",
            EDITOR_THEME_JS.into(),
        ));
    }
    let api_prefix = format!("{EDITOR_PATH}/api/");
    let Some(operation) = request.path.strip_prefix(&api_prefix) else {
        return Err((404, "not found".into()));
    };
    if request
        .headers
        .get("x-zelyra-editor-token")
        .map(String::as_str)
        != Some(state.token.as_str())
    {
        return Err((403, "invalid editor session".into()));
    }
    if request.method != "GET" {
        let origin = request
            .headers
            .get("origin")
            .map(String::as_str)
            .unwrap_or_default();
        let expected_origin = format!("http://{}", state.authority);
        if origin != expected_origin {
            return Err((
                403,
                "state-changing requests must come from the editor origin".into(),
            ));
        }
    }
    match (request.method.as_str(), operation) {
        ("GET", "tree") => tree_response(state),
        ("GET", "search") => {
            let query = request
                .target
                .split_once('?')
                .map(|(_, query)| query)
                .unwrap_or_default();
            let values =
                zelyra_web::parse_urlencoded(query).map_err(|error| (400, error.message))?;
            search_editor_project(state, values.get("q").map(String::as_str).unwrap_or(""))
        }
        ("GET", "references") => {
            let query = request
                .target
                .split_once('?')
                .map(|(_, query)| query)
                .unwrap_or_default();
            let values =
                zelyra_web::parse_urlencoded(query).map_err(|error| (400, error.message))?;
            find_editor_identifier_occurrences(
                state,
                values.get("name").map(String::as_str).unwrap_or(""),
            )
        }
        ("GET", "project-map") => editor_project_map(state, &json!({})),
        ("POST", "project-map") => editor_project_map(state, &parse_json_body(&request.body)?),
        ("GET", "business-model") => editor_business_model::inspect(state, &json!({})),
        ("POST", "business-model") => {
            editor_business_model::inspect(state, &parse_json_body(&request.body)?)
        }
        ("GET", "pdf-views") => editor_pdf::views(state),
        ("POST", "pdf-render") => editor_pdf::render(state, &parse_json_body(&request.body)?),
        ("GET", "outbox") => editor_outbox::list(state, request),
        ("GET", "module-settings") => editor_module_settings::read(state),
        ("POST", "module-settings") => {
            editor_module_settings::write(state, &parse_json_body(&request.body)?)
        }
        ("POST", "outbox-requeue") => {
            editor_outbox::requeue(state, &parse_json_body(&request.body)?)
        }
        ("POST", "capabilities") => {
            editor_capabilities::inspect(state, &parse_json_body(&request.body)?)
        }
        ("POST", "capability-grant-preview") => {
            editor_capabilities::preview_grant(state, &parse_json_body(&request.body)?)
        }
        ("POST", "capability-grant-apply") => {
            editor_capabilities::apply_grant(state, &parse_json_body(&request.body)?)
        }
        ("POST", "canvas-list") => editor_canvas::list(state, &parse_json_body(&request.body)?),
        ("POST", "canvas-render") => editor_canvas::render(state, &parse_json_body(&request.body)?),
        ("GET", "logs") => editor_logs_response(state),
        ("GET", "run-progress") => editor_run_progress(state),
        ("GET", "terminal-state") => editor_terminal::state(state),
        ("POST", "terminal-start") => editor_terminal::start(state),
        ("POST", "terminal-input") => {
            editor_terminal::input(state, &parse_json_body(&request.body)?)
        }
        ("POST", "terminal-stop") => editor_terminal::stop(state),
        ("GET", "database-schema") => database_schema_response(state),
        ("GET", "database-target") => database_target_response(state),
        ("GET", "database-rows") => database_rows_response(state, request),
        ("POST", "database-query") => editor_sql::query(state, &parse_json_body(&request.body)?),
        ("POST", "database-record-mutate") => {
            editor_database_records::mutate(state, &parse_json_body(&request.body)?)
        }
        ("POST", "database-chart-preview") => {
            database_chart_preview(state, parse_json_body(&request.body)?)
        }
        ("GET", "ai-assistant") => editor_ai::status(state),
        ("POST", "ai-assistant") => editor_ai::suggest(state, &parse_json_body(&request.body)?),
        ("GET", "symbols") => {
            let query = request
                .target
                .split_once('?')
                .map(|(_, query)| query)
                .unwrap_or_default();
            let values =
                zelyra_web::parse_urlencoded(query).map_err(|error| (400, error.message))?;
            editor_symbols(
                state,
                values.get("path").map(String::as_str).unwrap_or("main.zyl"),
                None,
            )
        }
        ("POST", "symbols") => {
            let value = parse_json_body(&request.body)?;
            editor_symbols(
                state,
                value
                    .get("path")
                    .and_then(Value::as_str)
                    .unwrap_or("main.zyl"),
                value.get("source").and_then(Value::as_str),
            )
        }
        ("POST", "locals") => local_editor_symbols(state, &parse_json_body(&request.body)?),
        ("POST", "semantic") => semantic_editor_query(state, &parse_json_body(&request.body)?),
        ("GET", "file") => {
            let query = request
                .target
                .split_once('?')
                .map(|(_, query)| query)
                .unwrap_or_default();
            let values =
                zelyra_web::parse_urlencoded(query).map_err(|error| (400, error.message))?;
            let path = values.get("path").ok_or((400, "missing path".into()))?;
            read_editor_file(state, path)
        }
        ("PUT", "file") => write_existing_file(state, parse_json_body(&request.body)?, false),
        ("POST", "file") => write_existing_file(state, parse_json_body(&request.body)?, true),
        ("POST", "file-save-batch") => {
            save_editor_files_batch(state, parse_json_body(&request.body)?)
        }
        ("POST", "file-rename-preview") => {
            preview_editor_file_rename(state, parse_json_body(&request.body)?)
        }
        ("POST", "file-rename") => rename_editor_file(state, parse_json_body(&request.body)?),
        ("DELETE", "file") => delete_editor_file(state, parse_json_body(&request.body)?),
        ("POST", "check") => check_project(state, &parse_json_body(&request.body)?),
        ("POST", "verify") => verify_editor_project(state, &parse_json_body(&request.body)?),
        ("POST", "typed-hole") => editor_typed_hole(state, &parse_json_body(&request.body)?),
        ("POST", "field-completion") => {
            editor_completion::field_completion(state, &parse_json_body(&request.body)?)
        }
        ("POST", "signature-help") => {
            editor_signature_help::signature_help(state, &parse_json_body(&request.body)?)
        }
        ("POST", "runtime-profile") => runtime_profile(state, &parse_json_body(&request.body)?),
        ("POST", "run") => run_editor_program(state, &parse_json_body(&request.body)?),
        ("POST", "run-input") => {
            submit_editor_console_input(state, &parse_json_body(&request.body)?)
        }
        ("POST", "cancel-run") => cancel_editor_run(state),
        ("POST", "stop-web-preview") => stop_editor_web_app(state),
        ("POST", "format") => format_editor_file(state, &parse_json_body(&request.body)?),
        ("POST", "crud-preview") => preview_crud_resource(state, &parse_json_body(&request.body)?),
        ("POST", "crud-apply") => apply_crud_resource(state, &parse_json_body(&request.body)?),
        ("POST", "schema-column-preview") => {
            preview_schema_column(state, &parse_json_body(&request.body)?)
        }
        ("POST", "schema-column-apply") => {
            apply_schema_column(state, &parse_json_body(&request.body)?)
        }
        ("POST", "database-create") => {
            create_project_database(state, &parse_json_body(&request.body)?)
        }
        _ => Err((404, "not found".into())),
    }
}

fn editor_image_asset(path: &str, method: &str) -> Option<(&'static str, &'static [u8])> {
    (method == "GET" && path == format!("{EDITOR_PATH}/assets/zelyra-logo.png"))
        .then_some(("image/png", ZELYRA_LOGO_PNG))
}

fn editor_analysis_overlays(
    state: &EditorState,
    request: &Value,
) -> Result<Vec<language_service::SourceOverlay>, (u16, String)> {
    let extra = match request.get("overlays") {
        None => &[][..],
        Some(Value::Array(items)) => items.as_slice(),
        Some(_) => return Err((400, "overlays must be an array".into())),
    };
    if extra.len() >= EDITOR_MAX_ANALYSIS_OVERLAYS {
        return Err((413, "too many unsaved source overlays".into()));
    }
    let mut overlays = Vec::with_capacity(extra.len() + 1);
    let mut seen = HashSet::new();
    let mut total_bytes = 0_usize;
    for item in extra.iter().chain(std::iter::once(request)) {
        let Some(source) = item.get("source") else {
            if std::ptr::eq(item, request) {
                continue;
            }
            return Err((400, "overlay source is required".into()));
        };
        let relative = item
            .get("path")
            .and_then(Value::as_str)
            .filter(|path| path.ends_with(".zyl"))
            .ok_or((400, "choose a Zelyra source file".into()))?;
        let _ = safe_editor_path(&state.root, relative, false)?;
        let source = source
            .as_str()
            .ok_or((400, "overlay source must be UTF-8 text".into()))?;
        total_bytes = total_bytes.saturating_add(source.len());
        if source.len() > EDITOR_MAX_FILE_BYTES || total_bytes > EDITOR_MAX_FILE_BYTES {
            return Err((413, "source overlays exceed the 1 MiB editor limit".into()));
        }
        if !seen.insert(relative) {
            return Err((400, "duplicate source overlay path".into()));
        }
        overlays.push(language_service::SourceOverlay {
            path: relative.into(),
            text: source.into(),
            version: item.get("version").and_then(Value::as_i64).unwrap_or(0),
        });
    }
    Ok(overlays)
}

fn editor_typed_hole(
    state: &EditorState,
    value: &Value,
) -> Result<(u16, &'static str, String), (u16, String)> {
    let relative = value
        .get("path")
        .and_then(Value::as_str)
        .filter(|path| path.ends_with(".zyl"))
        .ok_or((400, "choose a Zelyra source file".into()))?;
    let _path = safe_editor_path(&state.root, relative, false)?;
    let source = value
        .get("source")
        .and_then(Value::as_str)
        .ok_or((400, "source is required".into()))?;
    if source.len() > EDITOR_MAX_FILE_BYTES {
        return Err((413, "source exceeds the 1 MiB editor limit".into()));
    }
    let offset = value
        .get("offset")
        .and_then(Value::as_u64)
        .ok_or((400, "UTF-16 offset is required".into()))?;
    let entry = state.root.join("main.zyl");
    if !entry.is_file() {
        return Err((422, "project entry file main.zyl is missing".into()));
    }
    let version = value.get("version").and_then(Value::as_i64).unwrap_or(0);
    let overlays = editor_analysis_overlays(state, value)?;
    let analysis = language_service::analyze(&entry, &overlays);
    let byte_offset = utf16_to_byte(source, usize::try_from(offset).unwrap_or(usize::MAX));
    let result = language_service::typed_hole_entry(&analysis, relative, byte_offset)
        .unwrap_or_else(|| json!({"found":false,"version":version}));
    Ok((200, "application/json; charset=utf-8", result.to_string()))
}

fn verify_editor_project(
    state: &EditorState,
    value: &Value,
) -> Result<(u16, &'static str, String), (u16, String)> {
    let relative = value
        .get("path")
        .and_then(Value::as_str)
        .filter(|path| path.ends_with(".zyl"))
        .ok_or((400, "choose a Zelyra source file".into()))?;
    let _path = safe_editor_path(&state.root, relative, false)?;
    let source = value
        .get("source")
        .and_then(Value::as_str)
        .ok_or((400, "source is required".into()))?;
    if source.len() > EDITOR_MAX_FILE_BYTES {
        return Err((413, "source exceeds the 1 MiB editor limit".into()));
    }
    let entry = state.root.join("main.zyl");
    if !entry.is_file() {
        return Err((422, "project entry file main.zyl is missing".into()));
    }
    let version = value.get("version").and_then(Value::as_i64).unwrap_or(0);
    let overlays = editor_analysis_overlays(state, value)?;
    let analysis = language_service::analyze(&entry, &overlays);
    let results = language_service::verification_entries(&analysis);
    publish_editor_event(
        state,
        "verification",
        relative,
        value,
        json!({"success":analysis.success,"diagnostics":analysis.diagnostics,"results":results}),
    );
    Ok((
        200,
        "application/json; charset=utf-8",
        json!({
            "success":analysis.success,"version":version,"diagnostics":analysis.diagnostics,
            "results":results
        })
        .to_string(),
    ))
}

fn semantic_editor_query(
    state: &EditorState,
    value: &Value,
) -> Result<(u16, &'static str, String), (u16, String)> {
    let relative = value
        .get("path")
        .and_then(Value::as_str)
        .filter(|path| path.ends_with(".zyl"))
        .ok_or((400, "choose a Zelyra source file".into()))?;
    let _source_path = safe_editor_path(&state.root, relative, false)?;
    let source = value
        .get("source")
        .and_then(Value::as_str)
        .ok_or((400, "source is required".into()))?;
    if source.len() > EDITOR_MAX_FILE_BYTES {
        return Err((413, "source exceeds the 1 MiB editor limit".into()));
    }
    let offset = value
        .get("offset")
        .and_then(Value::as_u64)
        .ok_or((400, "UTF-16 offset is required".into()))?;
    let action = value
        .get("action")
        .and_then(Value::as_str)
        .ok_or((400, "semantic action is required".into()))?;
    if !matches!(
        action,
        "definition" | "references" | "hover" | "rename-preview"
    ) {
        return Err((400, "unsupported semantic action".into()));
    }
    let entry = state.root.join("main.zyl");
    if !entry.is_file() {
        return Err((422, "project entry file main.zyl is missing".into()));
    }
    let overlays = editor_analysis_overlays(state, value)?;
    let analysis = language_service::analyze(&entry, &overlays);
    let index = semantic_index::SemanticIndex::from_analysis(&analysis);
    let byte_offset = utf16_to_byte(source, usize::try_from(offset).unwrap_or(usize::MAX));
    let selected = index.at(relative, byte_offset).or_else(|| {
        byte_offset
            .checked_sub(1)
            .and_then(|offset| index.at(relative, offset))
    });
    let Some(occurrence) = selected else {
        return Ok((
            200,
            "application/json; charset=utf-8",
            json!({"found":false,"version":value.get("version")}).to_string(),
        ));
    };
    let Some(symbol) = index.symbol(&occurrence.key) else {
        return Ok((
            200,
            "application/json; charset=utf-8",
            json!({"found":false,"version":value.get("version")}).to_string(),
        ));
    };
    let result = match action {
        "definition" => {
            let declaration = &symbol.declaration;
            let target = analysis
                .sources
                .iter()
                .find(|source| source.path == declaration.path)
                .ok_or((422, "definition source is unavailable".into()))?;
            json!({
                "found":true,"path":declaration.path,
                "start":byte_to_utf16(&target.text, declaration.start),
                "end":byte_to_utf16(&target.text, declaration.end),
                "detail":symbol.detail,"version":value.get("version"),
            })
        }
        "references" => json!({
            "found":true,"symbol":symbol.name,"version":value.get("version"),
            "matches":index.references(&symbol.key, true).iter().filter_map(|reference| {
                let source = analysis.sources.iter().find(|source| source.path == reference.path)?;
                let prefix = source.text.get(..reference.start)?;
                let line_start = prefix.rfind('\n').map_or(0, |offset| offset + 1);
                let line_end = source.text[reference.start..].find('\n').map_or(source.text.len(), |offset| reference.start + offset);
                Some(json!({
                    "path":reference.path,
                    "line":prefix.bytes().filter(|byte| *byte == b'\n').count()+1,
                    "column":prefix[line_start..].encode_utf16().count()+1,
                    "snippet":source.text[line_start..line_end].trim(),
                }))
            }).collect::<Vec<_>>()
        }),
        "rename-preview" => {
            let replacement = value
                .get("newName")
                .and_then(Value::as_str)
                .ok_or((400, "newName is required".into()))?;
            let changes = semantic_index::plan_symbol_rename(
                &entry,
                &analysis,
                &index,
                symbol,
                replacement,
                &overlays,
            )
            .map_err(|error| (422, error))?;
            json!({
                "found":true,"symbol":symbol.name,"newName":replacement,
                "version":value.get("version"),
                "changes":changes.iter().map(|change| json!({
                    "path":change.path,
                    "before":change.before,
                    "after":change.after,
                    "edits":change.edits.iter().map(|edit| json!({
                        "start":byte_to_utf16(&change.before,edit.start),
                        "end":byte_to_utf16(&change.before,edit.end),
                        "newText":edit.replacement,
                    })).collect::<Vec<_>>(),
                })).collect::<Vec<_>>()
            })
        }
        "hover" => json!({"found":true,"detail":symbol.detail,"version":value.get("version")}),
        _ => unreachable!(),
    };
    Ok((200, "application/json; charset=utf-8", result.to_string()))
}

fn editor_symbols(
    state: &EditorState,
    relative_entry: &str,
    source_override: Option<&str>,
) -> Result<(u16, &'static str, String), (u16, String)> {
    let entry = safe_editor_path(&state.root, "main.zyl", false)?;
    let requested = safe_editor_path(&state.root, relative_entry, false)?;
    let relative_path = requested
        .strip_prefix(&state.root)
        .map_err(|_| (400, "symbol path must stay inside the project".into()))?
        .to_string_lossy()
        .replace('\\', "/");
    let loaded = project::load(&entry.to_string_lossy()).map_err(|_| {
        (
            422,
            "project symbols are unavailable until the imported source parses".into(),
        )
    })?;
    let active_source = match source_override {
        Some(source) => source.to_owned(),
        None => fs::read_to_string(&requested)
            .map_err(|_| (415, "active Zelyra source is not UTF-8 text".into()))?,
    };
    let active_program = lex(&active_source)
        .ok()
        .and_then(|tokens| parse(&tokens).ok())
        .or_else(|| editor_import_header_program(&active_source))
        .ok_or_else(|| {
            (
                422,
                "active source declarations are not parseable yet".into(),
            )
        })?;
    let imported_paths = active_program
        .imports
        .iter()
        .map(|import| import.path.as_str())
        .collect::<BTreeSet<_>>();
    let mut project_sources = loaded.sources.clone();
    if let Some(source) = project_sources
        .iter_mut()
        .find(|source| source.path == relative_path)
    {
        source.text.clone_from(&active_source);
    } else {
        project_sources.push(project::ProjectSource {
            path: relative_path.clone(),
            text: active_source.clone(),
        });
    }
    for import in &active_program.imports {
        if project_sources
            .iter()
            .any(|source| source.path == import.path)
            || import.path.starts_with("pkg:")
        {
            continue;
        }
        let Ok(path) = safe_editor_path(&state.root, &import.path, false) else {
            continue;
        };
        let Ok(text) = fs::read_to_string(&path) else {
            continue;
        };
        project_sources.push(project::ProjectSource {
            path: import.path.clone(),
            text,
        });
    }
    let mut symbols = Vec::new();

    for source in project_sources.iter().filter(|source| {
        source.path == relative_path || imported_paths.contains(source.path.as_str())
    }) {
        let is_local = source.path == relative_path;
        let Ok(tokens) = lex(&source.text) else {
            continue;
        };
        let Ok(parsed) = parse(&tokens) else {
            continue;
        };
        for item in &parsed.functions {
            if is_local || item.is_public {
                push_editor_symbol(
                    &mut symbols,
                    &source.path,
                    &source.text,
                    &item.name,
                    "function",
                    "function",
                    item.span,
                );
            }
        }
        for item in &parsed.types {
            if is_local || item.is_public {
                push_editor_symbol(
                    &mut symbols,
                    &source.path,
                    &source.text,
                    &item.name,
                    "type",
                    "type",
                    item.span,
                );
            }
        }
        for item in &parsed.records {
            if is_local || item.is_public {
                let (kind, detail) = if item.is_class {
                    ("class", "class")
                } else {
                    ("type", "record")
                };
                push_editor_symbol(
                    &mut symbols,
                    &source.path,
                    &source.text,
                    &item.name,
                    kind,
                    detail,
                    item.span,
                );
            }
        }
        for item in &parsed.views {
            if is_local || item.is_public {
                push_editor_symbol(
                    &mut symbols,
                    &source.path,
                    &source.text,
                    &item.name,
                    "class",
                    "view",
                    item.span,
                );
            }
        }
        for item in &parsed.components {
            if is_local || item.is_public {
                push_editor_symbol(
                    &mut symbols,
                    &source.path,
                    &source.text,
                    &item.name,
                    "class",
                    "component",
                    item.span,
                );
            }
        }
        if is_local {
            symbols.extend(
                parsed
                    .forms
                    .iter()
                    .map(|item| json!({"label": item.name, "kind": "class", "detail": "form"})),
            );
            symbols.extend(
                parsed
                    .cruds
                    .iter()
                    .map(|item| json!({"label": item.name, "kind": "class", "detail": "crud"})),
            );
            symbols.extend(
                parsed
                    .pages
                    .iter()
                    .map(|item| json!({"label": item.path, "kind": "class", "detail": "page"})),
            );
            symbols.extend(
                parsed
                    .apis
                    .iter()
                    .map(|item| json!({"label": item.path, "kind": "class", "detail": "api"})),
            );
            symbols.extend(
                parsed.tableviews.iter().map(
                    |item| json!({"label": item.name, "kind": "class", "detail": "tableview"}),
                ),
            );
        }
    }
    symbols.extend(
        loaded
            .program
            .tables
            .iter()
            .map(|item| json!({"label": item.name, "kind": "class", "detail": "table"})),
    );
    let modules = active_program
        .imports
        .iter()
        .map(|import| {
            let members = symbols
                .iter()
                .filter(|symbol| symbol["path"] == import.path)
                .map(|symbol| {
                    json!({
                        "label": symbol["label"],
                        "kind": symbol["kind"],
                        "detail": symbol["detail"],
                    })
                })
                .collect::<Vec<_>>();
            json!({"alias": import.alias, "path": import.path, "symbols": members})
        })
        .collect::<Vec<_>>();
    Ok((
        200,
        "application/json; charset=utf-8",
        json!({"symbols": symbols, "modules": modules}).to_string(),
    ))
}

fn editor_import_header_program(source: &str) -> Option<Program> {
    let mut imports = Vec::new();
    let mut in_block_comment = false;
    for line in source.lines() {
        let trimmed = line.trim();
        if in_block_comment {
            if trimmed == "##" {
                in_block_comment = false;
            }
            continue;
        }
        if trimmed == "##" {
            in_block_comment = true;
            continue;
        }
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with("//") {
            continue;
        }
        if trimmed
            .strip_prefix("import")
            .is_some_and(|rest| rest.starts_with(char::is_whitespace))
        {
            imports.push(line);
            continue;
        }
        break;
    }
    let header = format!(
        "{}\nfn __zelyra_studio_completion_context() {{}}\n",
        imports.join("\n")
    );
    parse(&lex(&header).ok()?).ok()
}

fn editor_project_map(
    state: &EditorState,
    request: &Value,
) -> Result<(u16, &'static str, String), (u16, String)> {
    let mut project_files = Vec::new();
    collect_editor_files(&state.root, &state.root, 0, &mut project_files)?;
    if project_files.len() >= EDITOR_MAX_FILES {
        return Err((413, "project map is limited to 2,000 project files".into()));
    }
    let mut total_source_bytes = 0_u64;
    for relative in project_files.iter().filter(|path| path.ends_with(".zyl")) {
        let path = safe_editor_path(&state.root, relative, false)?;
        let size = fs::metadata(path)
            .map_err(|_| (500, "could not inspect project source".into()))?
            .len();
        total_source_bytes = total_source_bytes.saturating_add(size);
        if size > EDITOR_MAX_FILE_BYTES as u64 || total_source_bytes > 32 * 1024 * 1024 {
            return Err((
                413,
                "project map source is limited to 1 MiB per file and 32 MiB total".into(),
            ));
        }
    }
    let entry = safe_editor_path(&state.root, "main.zyl", false)?;
    let overlays = editor_analysis_overlays(state, request)?;
    let loaded = language_service::analyze(&entry, &overlays);
    if loaded.program.is_none() {
        return Err((
            422,
            "project map is unavailable until imported source files parse".into(),
        ));
    }
    let mut nodes = BTreeMap::<String, Value>::new();
    let mut edges = BTreeSet::<(String, String, String)>::new();
    let mut issues = BTreeSet::<String>::new();
    let node_limit = 500;
    for module in &loaded.modules {
        let id = format!("module:{}", module.path);
        if nodes.len() >= node_limit {
            issues.insert("limit.nodes".into());
            break;
        }
        nodes.insert(
            id.clone(),
            json!({"id": id, "kind": "module", "label": module.path, "path": module.path}),
        );
        for import in &module.imports {
            let target = format!("module:{}", import.path);
            if loaded
                .modules
                .iter()
                .any(|candidate| candidate.path == import.path)
            {
                edges.insert((id.clone(), target, "imports".into()));
            } else {
                issues.insert("import.unresolved".into());
            }
        }
    }

    let mut tables_by_name = BTreeMap::<String, Vec<String>>::new();
    let known_tables = loaded
        .program
        .as_ref()
        .unwrap()
        .tables
        .iter()
        .map(|table| table.name.clone())
        .collect::<Vec<_>>();
    let mut records_by_name = BTreeMap::<String, Vec<(String, String, bool)>>::new();
    let mut forms = Vec::<(String, String)>::new();
    let mut sql_queries = Vec::<(String, String)>::new();
    let mut typed_results = Vec::<(String, String, String, bool)>::new();
    let mut cruds = Vec::<(String, String)>::new();
    let mut api_handlers = Vec::<(String, String)>::new();
    let mut functions_by_name = BTreeMap::<String, Vec<String>>::new();
    let mut views_by_name = BTreeMap::<String, Vec<(String, String, bool)>>::new();
    let mut page_views = Vec::<(String, String, String)>::new();
    let mut crud_layouts = Vec::<(String, String, String)>::new();
    let mut tableview_layouts = Vec::<(String, String, String)>::new();
    {
        let mut node_sink = ProjectMapNodeSink {
            nodes: &mut nodes,
            issues: &mut issues,
            limit: node_limit,
        };
        for source in &loaded.sources {
            let tokens =
                lex(&source.text).map_err(|_| (422, "project source is not parseable".into()))?;
            let program =
                parse(&tokens).map_err(|_| (422, "project source is not parseable".into()))?;
            let module_id = format!("module:{}", source.path);

            for table in &program.tables {
                let id = format!("table:{}:{}", source.path, table.name);
                node_sink.insert(
                    &id,
                    "table",
                    &table.name,
                    &source.path,
                    &source.text,
                    table.span,
                );
                if let Some(node) = node_sink.nodes.get_mut(&id) {
                    node["columns"] = json!(table
                        .columns
                        .iter()
                        .map(|column| &column.name)
                        .collect::<Vec<_>>());
                    node["editable_fields"] = json!(table
                        .columns
                        .iter()
                        .filter(|column| {
                            !column.primary_key
                                && !column.auto
                                && column.computed.is_none()
                                && column.auto_sequence.is_none()
                        })
                        .map(|column| &column.name)
                        .collect::<Vec<_>>());
                }
                tables_by_name
                    .entry(table.name.clone())
                    .or_default()
                    .push(id.clone());
                edges.insert((module_id.clone(), id, "declares".into()));
            }
            for record in &program.records {
                let id = format!("struct:{}:{}", source.path, record.name);
                node_sink.insert(
                    &id,
                    if record.is_class { "class" } else { "struct" },
                    &record.name,
                    &source.path,
                    &source.text,
                    record.span,
                );
                records_by_name
                    .entry(record.name.clone())
                    .or_default()
                    .push((id.clone(), source.path.clone(), record.is_public));
                edges.insert((module_id.clone(), id, "declares".into()));
            }
            for form in &program.forms {
                let id = format!("form:{}:{}", source.path, form.name);
                node_sink.insert(
                    &id,
                    "form",
                    &form.name,
                    &source.path,
                    &source.text,
                    form.span,
                );
                edges.insert((module_id.clone(), id.clone(), "declares".into()));
                if let Some(table) = &form.table {
                    forms.push((id, table.clone()));
                }
            }
            for view in &program.views {
                let id = format!("view:{}:{}", source.path, view.name);
                node_sink.insert(
                    &id,
                    "view",
                    &view.name,
                    &source.path,
                    &source.text,
                    view.span,
                );
                views_by_name.entry(view.name.clone()).or_default().push((
                    id.clone(),
                    source.path.clone(),
                    view.is_public,
                ));
                edges.insert((module_id.clone(), id, "declares".into()));
            }
            for tableview in &program.tableviews {
                let id = format!("tableview:{}:{}", source.path, tableview.name);
                node_sink.insert(
                    &id,
                    "tableview",
                    &tableview.name,
                    &source.path,
                    &source.text,
                    tableview.span,
                );
                edges.insert((module_id.clone(), id.clone(), "declares".into()));
                let sql_id = format!("sql:tableview:{}:{}", source.path, tableview.name);
                let sql_span = tokens
                    .iter()
                    .find(|token| {
                        matches!(token.kind, TokenKind::SqlBody(_))
                            && token.span.start >= tableview.span.start
                            && token.span.end <= tableview.span.end
                    })
                    .map(|token| token.span)
                    .unwrap_or(tableview.span);
                node_sink.insert(
                    &sql_id,
                    "sql",
                    &format!("{} query", tableview.name),
                    &source.path,
                    &source.text,
                    sql_span,
                );
                edges.insert((module_id.clone(), sql_id.clone(), "declares".into()));
                edges.insert((sql_id.clone(), id.clone(), "feeds".into()));
                sql_queries.push((sql_id.clone(), tableview.source.clone()));
                if let Some(record_name) = project_map_record_name(&tableview.result_type) {
                    typed_results.push((id.clone(), record_name.into(), source.path.clone(), true));
                    typed_results.push((sql_id, record_name.into(), source.path.clone(), true));
                }
                if let Some(layout) = &tableview.layout {
                    tableview_layouts.push((id, layout.clone(), source.path.clone()));
                }
            }
            for crud in &program.cruds {
                let id = format!("crud:{}:{}", source.path, crud.name);
                node_sink.insert(
                    &id,
                    "crud",
                    &crud.name,
                    &source.path,
                    &source.text,
                    crud.span,
                );
                edges.insert((module_id.clone(), id.clone(), "declares".into()));
                cruds.push((id.clone(), crud.table.clone()));
                if let Some(layout) = &crud.layout {
                    crud_layouts.push((id, layout.clone(), source.path.clone()));
                }
            }
            for page in &program.pages {
                let id = format!("page:{}:{}", source.path, page.path);
                node_sink.insert(
                    &id,
                    "page",
                    &page.path,
                    &source.path,
                    &source.text,
                    page.span,
                );
                edges.insert((module_id.clone(), id.clone(), "declares".into()));
                for data in &page.data {
                    let sql_id = format!("sql:page:{}:{}:{}", source.path, page.path, data.name);
                    node_sink.insert(
                        &sql_id,
                        "sql",
                        &format!("{} data", data.name),
                        &source.path,
                        &source.text,
                        data.span,
                    );
                    edges.insert((module_id.clone(), sql_id.clone(), "declares".into()));
                    edges.insert((sql_id.clone(), id.clone(), "feeds".into()));
                    sql_queries.push((sql_id.clone(), data.query.clone()));
                    if let Some(record_name) = project_map_record_name(&data.result_type) {
                        typed_results.push((
                            sql_id,
                            record_name.into(),
                            source.path.clone(),
                            false,
                        ));
                    }
                }
                if let Some(view) = &page.view {
                    page_views.push((id, view.clone(), source.path.clone()));
                }
            }
            for api in &program.apis {
                let id = format!("api:{}:{}:{}", source.path, api.method, api.path);
                node_sink.insert(
                    &id,
                    "api",
                    &format!("{} {}", api.method, api.path),
                    &source.path,
                    &source.text,
                    api.span,
                );
                edges.insert((module_id.clone(), id.clone(), "declares".into()));
                if let Some(record_name) = project_map_record_name(&api.output) {
                    typed_results.push((
                        id.clone(),
                        record_name.into(),
                        source.path.clone(),
                        false,
                    ));
                }
                if let Some(handler) = &api.handler {
                    api_handlers.push((id, handler.clone()));
                }
            }
            for function in &program.functions {
                let id = format!("function:{}:{}", source.path, function.name);
                node_sink.insert(
                    &id,
                    "function",
                    &function.name,
                    &source.path,
                    &source.text,
                    function.span,
                );
                edges.insert((module_id.clone(), id.clone(), "declares".into()));
                functions_by_name
                    .entry(function.name.clone())
                    .or_default()
                    .push(id);
            }
        }
    }

    for (form, table) in forms {
        match tables_by_name.get(&table) {
            Some(targets) if targets.len() == 1 => {
                edges.insert((form, targets[0].clone(), "writes table".into()));
            }
            _ => {
                issues.insert("form.table_unresolved".into());
            }
        }
    }
    for (sql_id, query) in sql_queries {
        let (operation, accesses) =
            zelyra_database::sql::analyze_table_access(&query, &known_tables);
        if operation.is_none() || accesses.is_empty() {
            issues.insert("sql.access_unresolved".into());
        }
        for access in accesses {
            match tables_by_name.get(&access.table) {
                Some(targets) if targets.len() == 1 => {
                    edges.insert((
                        targets[0].clone(),
                        sql_id.clone(),
                        access.mode.as_str().into(),
                    ));
                }
                _ => {
                    issues.insert("sql.access_unresolved".into());
                }
            }
        }
    }
    for (consumer, record_name, source_path, required_record) in typed_results {
        let (name, owner_path) = if let Some((alias, name)) = record_name.split_once("::") {
            let owner = loaded
                .modules
                .iter()
                .find(|module| module.path == source_path)
                .and_then(|module| module.imports.iter().find(|import| import.alias == alias))
                .map(|import| import.path.as_str());
            (name, owner)
        } else {
            (record_name.as_str(), None)
        };
        let imported_paths = loaded
            .modules
            .iter()
            .find(|module| module.path == source_path)
            .map(|module| {
                module
                    .imports
                    .iter()
                    .map(|import| import.path.as_str())
                    .collect::<BTreeSet<_>>()
            })
            .unwrap_or_default();
        let candidates = records_by_name
            .get(name)
            .into_iter()
            .flatten()
            .filter(|(_, path, public)| {
                owner_path.map_or_else(
                    || path == &source_path || (*public && imported_paths.contains(path.as_str())),
                    |owner| path == owner && *public,
                )
            })
            .collect::<Vec<_>>();
        match candidates.as_slice() {
            [(record, _, _)] => {
                if consumer.starts_with("sql:") {
                    edges.insert((consumer, record.clone(), "returns".into()));
                } else {
                    edges.insert((record.clone(), consumer, "typed as".into()));
                }
            }
            [_, ..] => {
                issues.insert("struct.ambiguous".into());
            }
            [] if required_record => {
                issues.insert("struct.unresolved".into());
            }
            [] => {}
        }
    }

    for (crud, table) in cruds {
        match tables_by_name.get(&table) {
            Some(targets) if targets.len() == 1 => {
                edges.insert((crud, targets[0].clone(), "uses table".into()));
            }
            _ => {
                issues.insert("crud.table_unresolved".into());
            }
        }
    }
    for (page, view, source_path) in page_views
        .into_iter()
        .chain(crud_layouts)
        .chain(tableview_layouts)
    {
        let imported_paths = loaded
            .modules
            .iter()
            .find(|module| module.path == source_path)
            .map(|module| {
                module
                    .imports
                    .iter()
                    .map(|import| import.path.as_str())
                    .collect::<BTreeSet<_>>()
            })
            .unwrap_or_default();
        let candidates = views_by_name
            .get(&view)
            .into_iter()
            .flatten()
            .filter(|(_, view_path, is_public)| {
                view_path == &source_path
                    || (*is_public && imported_paths.contains(view_path.as_str()))
            })
            .collect::<Vec<_>>();
        match candidates.as_slice() {
            [(target, _, _)] => {
                edges.insert((page, target.clone(), "uses view".into()));
            }
            [_, ..] => {
                issues.insert("view.ambiguous".into());
            }
            [] => {
                issues.insert("view.unresolved".into());
            }
        }
    }
    for (route, handler) in api_handlers {
        match functions_by_name.get(&handler) {
            Some(targets) if targets.len() == 1 => {
                edges.insert((route, targets[0].clone(), "handled by".into()));
            }
            _ => {
                issues.insert("api.handler_unresolved".into());
            }
        }
    }
    // Table-view SQL may contain joins and aliases that the visual map cannot
    // safely infer yet. Keep declarations visible; do not invent table edges.
    edges.retain(|(from, to, _)| {
        let keep = nodes.contains_key(from) && nodes.contains_key(to);
        if !keep {
            issues.insert("edge.target_missing".into());
        }
        keep
    });
    if edges.len() > 1_000 {
        issues.insert("limit.edges".into());
        edges = edges.into_iter().take(1_000).collect();
    }
    let incomplete = !issues.is_empty();
    let nullability_radar = loaded
        .diagnostics
        .iter()
        .filter(|item| {
            item["code"] == "E-SQL-004"
                && item["message"]
                    .as_str()
                    .is_some_and(|message| message.contains("may be NULL but is not optional"))
        })
        .cloned()
        .collect::<Vec<_>>();
    Ok((
        200,
        "application/json; charset=utf-8",
        json!({
            "nodes": nodes.into_values().collect::<Vec<_>>(),
            "edges": edges.into_iter().map(|(from, to, label)| json!({"from": from, "to": to, "label": label})).collect::<Vec<_>>(),
            "incomplete": incomplete,
            "issues": issues,
            "nullabilityRadar": nullability_radar,
            "version":request.get("version"),
            "projectSource":"local files",
        })
        .to_string(),
    ))
}

fn project_map_record_name(ty: &zelyra_ast::Type) -> Option<&str> {
    use zelyra_ast::Type;
    match ty {
        Type::Named(name) | Type::Applied { name, .. } => Some(name),
        Type::Array(inner)
        | Type::Option(inner)
        | Type::HttpResult(inner)
        | Type::Result(inner, _) => project_map_record_name(inner),
        _ => None,
    }
}

struct ProjectMapNodeSink<'a> {
    nodes: &'a mut BTreeMap<String, Value>,
    issues: &'a mut BTreeSet<String>,
    limit: usize,
}

impl ProjectMapNodeSink<'_> {
    fn insert(
        &mut self,
        id: &str,
        kind: &str,
        label: &str,
        path: &str,
        source: &str,
        span: zelyra_ast::Span,
    ) {
        if self.nodes.len() >= self.limit {
            self.issues.insert("limit.nodes".into());
            return;
        }
        self.nodes.insert(
            id.into(),
            json!({
                "id": id,
                "kind": kind,
                "label": label,
                "path": path,
                "line": span.line,
                "position": byte_to_utf16(source, span.start),
            }),
        );
    }
}

fn push_editor_symbol(
    symbols: &mut Vec<Value>,
    path: &str,
    source: &str,
    name: &str,
    kind: &str,
    detail: &str,
    span: zelyra_ast::Span,
) {
    let Some(declaration) = source.get(span.start..span.end.min(source.len())) else {
        return;
    };
    let Some(offset) = declaration.find(name) else {
        return;
    };
    let byte_position = span.start + offset;
    let Some(prefix) = source.get(..byte_position) else {
        return;
    };
    symbols.push(json!({
        "label": name,
        "kind": kind,
        "detail": detail,
        "path": path,
        "position": prefix.encode_utf16().count(),
    }));
}

fn local_editor_symbols(
    state: &EditorState,
    value: &Value,
) -> Result<(u16, &'static str, String), (u16, String)> {
    let relative = value
        .get("path")
        .and_then(Value::as_str)
        .filter(|path| path.ends_with(".zyl"))
        .ok_or((400, "choose a Zelyra source file".into()))?;
    let _path = safe_editor_path(&state.root, relative, false)?;
    let source = value
        .get("source")
        .and_then(Value::as_str)
        .ok_or((400, "source is required".into()))?;
    if source.len() > EDITOR_MAX_FILE_BYTES {
        return Err((413, "source exceeds the 1 MiB editor limit".into()));
    }
    let offset = value
        .get("offset")
        .and_then(Value::as_u64)
        .ok_or((400, "editor offset is required".into()))?;
    let byte_offset = utf16_to_byte(source, usize::try_from(offset).unwrap_or(usize::MAX));
    let tokens = lex(source).map_err(|_| (422, "source is not parseable yet".into()))?;
    let program = parse(&tokens).map_err(|_| (422, "source is not parseable yet".into()))?;
    let locals = semantic_index::visible_local_symbols(&program, 0, byte_offset);
    Ok((
        200,
        "application/json; charset=utf-8",
        json!({"symbols": locals}).to_string(),
    ))
}

fn utf16_to_byte(source: &str, requested: usize) -> usize {
    let mut utf16_offset = 0;
    for (byte_offset, character) in source.char_indices() {
        if utf16_offset >= requested {
            return byte_offset;
        }
        utf16_offset += character.len_utf16();
        if utf16_offset > requested {
            return byte_offset;
        }
    }
    source.len()
}

fn editor_database_schemas(
    state: &EditorState,
) -> Result<(zelyra_database::Schema, zelyra_database::Schema, Value), (u16, String)> {
    let entry = state.root.join("main.zyl");
    if !entry.is_file() {
        return Err((
            422,
            "database tools need a project entry file named main.zyl".into(),
        ));
    }
    let entry_text = entry.to_string_lossy().into_owned();
    let declared = database_cli::load_schema(&entry_text).map_err(|_| {
        (
            422,
            "the project schema could not be read; fix project diagnostics first".into(),
        )
    })?;
    let database_name = declared
        .database
        .as_ref()
        .map(|database| database.name.as_str());
    let database_url = super::database_url_for_project(&state.root, database_name)
        .map_err(|_| (422, "the project environment file could not be read".into()))?
        .ok_or((
        422,
        "database connection is not configured; set DATABASE_URL in the environment or project .env file".into(),
    ))?;
    let live =
        database_cli::inspect_for_backend(declared.backend(), &database_url).map_err(|_| {
            (
                502,
                "database metadata could not be loaded; check the local database connection".into(),
            )
        })?;
    let total_columns = declared
        .tables
        .iter()
        .chain(&live.tables)
        .map(|table| table.columns.len())
        .sum::<usize>();
    let total_foreign_keys = declared
        .tables
        .iter()
        .chain(&live.tables)
        .map(|table| table.foreign_keys.len())
        .sum::<usize>();
    if declared.tables.len() > EDITOR_DATABASE_MAX_TABLES
        || live.tables.len() > EDITOR_DATABASE_MAX_TABLES
        || total_columns > EDITOR_DATABASE_MAX_TOTAL_COLUMNS
        || total_foreign_keys > EDITOR_DATABASE_MAX_FOREIGN_KEYS
        || declared
            .tables
            .iter()
            .chain(&live.tables)
            .any(|table| table.columns.len() > EDITOR_DATABASE_MAX_COLUMNS)
    {
        return Err((
            413,
            "database schema exceeds the Studio display limit of 500 tables, 500 columns per table, 10,000 columns, or 5,000 relationships"
                .into(),
        ));
    }
    let project = load_project(&entry_text)
        .map_err(|_| (422, "the project modules could not be loaded".into()))?;
    let owners = module_declaration_owners(&project.program);
    let mut map = database_cli::database_map_json(&declared, &live, &owners);
    if let Some(modules) = map.get_mut("modules").and_then(Value::as_array_mut) {
        for source_table in &project.program.tables {
            let mapped_table = modules
                .iter_mut()
                .flat_map(|module| module["tables"].as_array_mut().into_iter().flatten())
                .find(|table| table["name"].as_str() == Some(source_table.name.as_str()));
            let Some(mapped_table) = mapped_table else {
                continue;
            };
            for source_column in &source_table.columns {
                let Some(mapped_column) =
                    mapped_table["declared_columns"]
                        .as_array_mut()
                        .and_then(|columns| {
                            columns.iter_mut().find(|column| {
                                column["name"].as_str() == Some(source_column.name.as_str())
                            })
                        })
                else {
                    continue;
                };
                let zelyra_type = if let Some(length) = source_column.length {
                    format!("{}({length})", source_column.ty)
                } else {
                    source_column.ty.to_string()
                };
                mapped_column["zelyra_type"] = Value::String(zelyra_type);
                mapped_column["zelyra_required"] = Value::Bool(source_column.required);
            }
        }
    }
    map["crud_resources"] = json!(project
        .program
        .cruds
        .iter()
        .map(|crud| json!({"table": crud.table, "name": crud.name}))
        .collect::<Vec<_>>());
    let mut crud_targets = vec!["main.zyl".to_owned()];
    crud_targets.extend(project.modules.iter().map(|module| module.path.clone()));
    crud_targets.sort();
    crud_targets.dedup();
    map["crud_targets"] = json!(crud_targets);
    Ok((declared, live, map))
}

fn database_schema_response(
    state: &EditorState,
) -> Result<(u16, &'static str, String), (u16, String)> {
    let (_declared, _live, map) = editor_database_schemas(state)?;
    Ok((200, "application/json; charset=utf-8", map.to_string()))
}

fn database_target_response(
    state: &EditorState,
) -> Result<(u16, &'static str, String), (u16, String)> {
    let entry = state.root.join("main.zyl");
    let declared = database_cli::load_schema(&entry.to_string_lossy()).map_err(|_| {
        (
            422,
            "the project database declaration could not be read".into(),
        )
    })?;
    let database = declared.database.as_ref();
    let database_url = super::database_url_for_project(
        &state.root,
        database.map(|database| database.name.as_str()),
    )
    .map_err(|_| (422, "the project environment file could not be read".into()))?;
    let configured = database_url.is_some();
    let engine = database
        .map(|database| database.engine.as_str())
        .unwrap_or("none");
    let target_database = database
        .and_then(|database| database.database.clone())
        .or_else(|| {
            database_url.as_deref().and_then(|value| {
                url::Url::parse(value)
                    .ok()
                    .and_then(|url| url.path_segments()?.next_back().map(str::to_owned))
            })
        });
    let project_scope = format!(
        "{:x}",
        Sha256::digest(state.root.to_string_lossy().as_bytes())
    );
    let response = json!({
        "engine": engine,
        "database": target_database,
        "projectScope": &project_scope[..16],
        "configured": configured,
        "creationSupported": (engine.eq_ignore_ascii_case("mariadb") || engine.eq_ignore_ascii_case("mysql")) && configured,
    });
    Ok((200, "application/json; charset=utf-8", response.to_string()))
}

fn create_project_database(
    state: &EditorState,
    value: &Value,
) -> Result<(u16, &'static str, String), (u16, String)> {
    if value.get("confirm").and_then(Value::as_bool) != Some(true) {
        return Err((
            400,
            "explicit confirmation is required to create the project database".into(),
        ));
    }
    let entry = state.root.join("main.zyl");
    let declared = database_cli::load_schema(&entry.to_string_lossy()).map_err(|_| {
        (
            422,
            "the project database declaration could not be read".into(),
        )
    })?;
    let database = declared.database.as_ref().ok_or((
        422,
        "declare a MariaDB or MySQL database in the project first".into(),
    ))?;
    if !database.engine.eq_ignore_ascii_case("mariadb")
        && !database.engine.eq_ignore_ascii_case("mysql")
    {
        return Err((
            501,
            "Studio database creation currently supports MariaDB and MySQL projects with existing connection configuration".into(),
        ));
    }
    let database_url = super::database_url_for_project(&state.root, Some(database.name.as_str()))
        .map_err(|_| (422, "the project environment file could not be read".into()))?
        .ok_or((
            422,
            "configure the MariaDB or MySQL URL in the process environment or project .env file first"
                .into(),
        ))?;
    let root_password = env::var("MARIADB_ROOT_PASSWORD").ok().or_else(|| {
        let environment_file = state.root.join(".env");
        read_env_value(&environment_file.to_string_lossy(), "MARIADB_ROOT_PASSWORD")
            .ok()
            .flatten()
    });
    let creation = root_password
        .and_then(|root_password| root_mariadb_url(&database_url, &root_password).ok())
        .and_then(|admin_url| {
            create_mariadb_database_with_admin_url(&database_url, &admin_url).ok()
        })
        .map_or_else(
            || zelyra_database::create_mariadb_database(&database_url).map_err(|_| ()),
            |_| Ok(()),
        );
    creation.map_err(|_| {
        (
            502,
            "database server could not create or verify the declared database; check server access and privileges".into(),
        )
    })?;
    let target_database = database.database.clone().or_else(|| {
        url::Url::parse(&database_url)
            .ok()
            .and_then(|url| url.path_segments()?.next_back().map(str::to_owned))
    });
    let response = json!({
        "created": true,
        "database": target_database,
        "message": "The declared database now exists. Review and apply its schema separately.",
    });
    Ok((200, "application/json; charset=utf-8", response.to_string()))
}

fn root_mariadb_url(database_url: &str, root_password: &str) -> Result<String, ()> {
    let mut url = url::Url::parse(database_url).map_err(|_| ())?;
    url.set_username("root").map_err(|_| ())?;
    url.set_password(Some(root_password)).map_err(|_| ())?;
    url.set_path("/mysql");
    Ok(url.to_string())
}

fn database_rows_response(
    state: &EditorState,
    request: &Request,
) -> Result<(u16, &'static str, String), (u16, String)> {
    const MAX_ROWS: usize = 25;
    const MAX_CELL_CHARACTERS: usize = 512;
    const MAX_OFFSET: usize = 100_000;

    let query = request
        .target
        .split_once('?')
        .map(|(_, query)| query)
        .unwrap_or_default();
    let values = zelyra_web::parse_urlencoded(query).map_err(|error| (400, error.message))?;
    let table_name = values
        .get("table")
        .filter(|table| !table.is_empty())
        .ok_or((400, "table is required".into()))?;
    let parse_bounded = |key: &str, default: usize, maximum: usize| {
        values.get(key).map_or(Ok(default), |value| {
            value
                .parse::<usize>()
                .ok()
                .filter(|value| *value <= maximum)
                .ok_or_else(|| (400, format!("{key} must be from 0 to {maximum}")))
        })
    };
    let limit = parse_bounded("limit", MAX_ROWS, MAX_ROWS)?;
    if limit == 0 {
        return Err((400, "limit must be from 1 to 25".into()));
    }
    let offset = parse_bounded("offset", 0, MAX_OFFSET)?;

    let (declared, live, _) = editor_database_schemas(state)?;
    if !declared
        .tables
        .iter()
        .any(|table| table.name == *table_name)
        && !live.tables.iter().any(|table| table.name == *table_name)
    {
        return Err((
            404,
            "table is not present in the declared or live schema".into(),
        ));
    }
    let live_table = live
        .tables
        .iter()
        .find(|table| table.name == *table_name)
        .ok_or((
            409,
            "table is declared but missing from the live database".into(),
        ))?;
    if live_table.columns.is_empty() {
        return Err((422, "table has no readable columns".into()));
    }

    let backend = declared.backend();
    if backend == zelyra_database::Backend::Sqlite {
        return Err((
            501,
            "Studio data browsing currently supports MariaDB and PostgreSQL projects".into(),
        ));
    }
    let columns = live_table
        .columns
        .iter()
        .take(EDITOR_DATABASE_PREVIEW_MAX_COLUMNS)
        .cloned()
        .collect::<Vec<_>>();
    let sql = database_rows_sql(
        table_name,
        &live_table.columns,
        backend,
        limit.saturating_add(1),
        offset,
    );

    let database_name = declared
        .database
        .as_ref()
        .map(|database| database.name.as_str());
    let database_url = super::database_url_for_project(&state.root, database_name)
        .map_err(|_| (422, "the project environment file could not be read".into()))?
        .ok_or((
        422,
        "database connection is not configured; set DATABASE_URL in the environment or project .env file".into(),
    ))?;
    let result = zelyra_database::execute_query(&database_url, &sql, Vec::new()).map_err(|_| {
        (
            502,
            "table rows could not be loaded; check the local database connection".into(),
        )
    })?;
    let has_next = result.rows.len() > limit;
    let mut truncated = live_table.columns.len() > columns.len();
    let rows = result
        .rows
        .into_iter()
        .take(limit)
        .map(|row| {
            row.into_iter()
                .map(|cell| {
                    let mut characters = cell.chars();
                    let shown = characters
                        .by_ref()
                        .take(MAX_CELL_CHARACTERS)
                        .collect::<String>();
                    if characters.next().is_some() {
                        truncated = true;
                        format!("{shown}…")
                    } else {
                        shown
                    }
                })
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();
    let column_names = columns
        .iter()
        .map(|column| column.name.as_str())
        .collect::<Vec<_>>();
    let response = json!({
        "readOnly": true,
        "table": table_name,
        "columns": column_names,
        "rows": rows,
        "limit": limit,
        "offset": offset,
        "nextOffset": has_next.then_some(offset + limit),
        "truncated": truncated,
    });
    Ok((200, "application/json; charset=utf-8", response.to_string()))
}

fn database_chart_preview(
    state: &EditorState,
    value: Value,
) -> Result<(u16, &'static str, String), (u16, String)> {
    const MAX_GROUPS: usize = 20;
    const MAX_CELL_CHARACTERS: usize = 256;

    let table_name = value
        .get("table")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty() && value.len() <= 128)
        .ok_or((
            400,
            "table must be a non-empty name of at most 128 bytes".into(),
        ))?;
    let group_name = value
        .get("groupBy")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty() && value.len() <= 128)
        .ok_or((
            400,
            "groupBy must be a non-empty column name of at most 128 bytes".into(),
        ))?;
    let aggregation = value
        .get("aggregation")
        .and_then(Value::as_str)
        .filter(|value| matches!(*value, "count" | "sum" | "avg" | "min" | "max"))
        .ok_or((
            400,
            "aggregation must be count, sum, avg, min, or max".into(),
        ))?;
    let measure_name = value
        .get("measure")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty() && value.len() <= 128);
    if aggregation != "count" && measure_name.is_none() {
        return Err((400, "measure is required for this aggregation".into()));
    }
    let filter = match value.get("filter") {
        None | Some(Value::Null) => None,
        Some(filter) => {
            let column = filter
                .get("column")
                .and_then(Value::as_str)
                .filter(|value| !value.is_empty() && value.len() <= 128)
                .ok_or((400, "filter.column must be a non-empty column name".into()))?;
            let filter_value = filter
                .get("value")
                .and_then(Value::as_str)
                .filter(|value| value.len() <= 256)
                .ok_or((400, "filter.value must be text up to 256 bytes".into()))?;
            Some((column.to_owned(), filter_value.to_owned()))
        }
    };
    let date_range = match value.get("dateRange") {
        None | Some(Value::Null) => None,
        Some(range) => {
            let column = range
                .get("column")
                .and_then(Value::as_str)
                .filter(|value| !value.is_empty() && value.len() <= 128)
                .ok_or((
                    400,
                    "dateRange.column must be a non-empty column name".into(),
                ))?;
            let parse_date = |key: &str| -> Result<Option<String>, (u16, String)> {
                match range.get(key) {
                    None | Some(Value::Null) => Ok(None),
                    Some(value) => {
                        let value = value
                            .as_str()
                            .ok_or((400, format!("dateRange.{key} must be an ISO date")))?;
                        if value.is_empty() {
                            return Ok(None);
                        }
                        if !is_valid_chart_date(value) {
                            return Err((
                                400,
                                format!("dateRange.{key} must be a valid YYYY-MM-DD date"),
                            ));
                        }
                        Ok(Some(value.to_owned()))
                    }
                }
            };
            let from = parse_date("from")?;
            let to = parse_date("to")?;
            if from.is_none() && to.is_none() {
                None
            } else {
                if from
                    .as_deref()
                    .zip(to.as_deref())
                    .is_some_and(|(from, to)| from > to)
                {
                    return Err((400, "dateRange.from must not be after dateRange.to".into()));
                }
                Some((column.to_owned(), from, to))
            }
        }
    };

    let (declared, live, _) = editor_database_schemas(state)?;
    let declared_table = declared
        .tables
        .iter()
        .find(|table| table.name == table_name);
    if declared_table.is_none() {
        return Err((
            422,
            "charts can only query tables declared in the current Zelyra project".into(),
        ));
    }
    let declared_table = declared_table.expect("declared table presence was checked above");
    if !declared_table
        .columns
        .iter()
        .any(|column| column.name == group_name)
    {
        return Err((
            422,
            "the grouping column must be declared in the current Zelyra project".into(),
        ));
    }
    let live_table = live
        .tables
        .iter()
        .find(|table| table.name == table_name)
        .ok_or((
            409,
            "the declared chart table is missing from the live database".into(),
        ))?;
    let group_column = live_table
        .columns
        .iter()
        .find(|column| column.name == group_name)
        .ok_or((
            409,
            "the selected grouping column is missing from the live table".into(),
        ))?;
    if is_binary_sql_type(&group_column.sql_type) {
        return Err((
            422,
            "chart grouping does not support binary database columns".into(),
        ));
    }
    let measure = match measure_name {
        Some(name) => {
            if !declared_table
                .columns
                .iter()
                .any(|column| column.name == name)
            {
                return Err((
                    422,
                    "the measure column must be declared in the current Zelyra project".into(),
                ));
            }
            Some(
                live_table
                    .columns
                    .iter()
                    .find(|column| column.name == name)
                    .ok_or((
                        409,
                        "the selected measure column is missing from the live table".into(),
                    ))?,
            )
        }
        None => None,
    };
    if let Some((filter_column, _)) = &filter {
        if !declared_table
            .columns
            .iter()
            .any(|column| column.name == *filter_column)
        {
            return Err((
                422,
                "the filter column must be declared in the current Zelyra project".into(),
            ));
        }
        let column = live_table
            .columns
            .iter()
            .find(|column| column.name == *filter_column)
            .ok_or((
                409,
                "the selected filter column is missing from the live table".into(),
            ))?;
        if !is_text_sql_type(&column.sql_type) {
            return Err((
                422,
                "exact chart filters currently require a text database column".into(),
            ));
        }
    }
    if let Some((date_column, _, _)) = &date_range {
        if !declared_table
            .columns
            .iter()
            .any(|column| column.name == *date_column)
        {
            return Err((
                422,
                "the date-range column must be declared in the current Zelyra project".into(),
            ));
        }
        let column = live_table
            .columns
            .iter()
            .find(|column| column.name == *date_column)
            .ok_or((
                409,
                "the selected date-range column is missing from the live table".into(),
            ))?;
        if !is_date_sql_type(&column.sql_type) {
            return Err((
                422,
                "chart date ranges require a DATE database column".into(),
            ));
        }
    }
    if matches!(aggregation, "sum" | "avg")
        && !measure.is_some_and(|column| is_numeric_sql_type(&column.sql_type))
    {
        return Err((
            422,
            "sum and avg require a numeric live database column".into(),
        ));
    }
    if matches!(aggregation, "min" | "max")
        && !measure.is_some_and(|column| is_orderable_chart_sql_type(&column.sql_type))
    {
        return Err((
            422,
            "min and max require a numeric, text, date, or time live database column".into(),
        ));
    }

    let backend = declared.backend();
    if backend == zelyra_database::Backend::Sqlite {
        return Err((
            501,
            "Studio chart previews currently support MariaDB, MySQL, and PostgreSQL projects"
                .into(),
        ));
    }
    let sql = database_chart_sql(
        ChartSqlRequest {
            table: table_name,
            group_by: group_name,
            aggregation,
            measure: measure_name,
            filter_column: filter.as_ref().map(|(column, _)| column.as_str()),
            date_column: date_range
                .as_ref()
                .map(|(column, from, to)| (column.as_str(), from.is_some(), to.is_some())),
        },
        backend,
        MAX_GROUPS + 1,
    );
    let database_name = declared
        .database
        .as_ref()
        .map(|database| database.name.as_str());
    let database_url = super::database_url_for_project(&state.root, database_name)
        .map_err(|_| (422, "the project environment file could not be read".into()))?
        .ok_or((
            422,
            "database connection is not configured; set DATABASE_URL in the environment or project .env file".into(),
        ))?;
    let mut params = Vec::new();
    if let Some((_, filter_value)) = &filter {
        params.push((
            "zelyra_chart_filter".into(),
            zelyra_database::QueryValue::String(filter_value.clone()),
        ));
    }
    if let Some((_, from, to)) = &date_range {
        if let Some(from) = from {
            params.push((
                "zelyra_chart_from".into(),
                zelyra_database::QueryValue::String(from.clone()),
            ));
        }
        if let Some(to) = to {
            params.push((
                "zelyra_chart_to".into(),
                zelyra_database::QueryValue::String(to.clone()),
            ));
        }
    }
    let result = zelyra_database::execute_query(&database_url, &sql, params).map_err(|_| {
        (
            502,
            "chart data could not be loaded; check the local database connection and selected columns".into(),
        )
    })?;
    let truncated = result.rows.len() > MAX_GROUPS;
    let rows = result
        .rows
        .into_iter()
        .take(MAX_GROUPS)
        .map(|row| {
            row.into_iter()
                .map(|cell| {
                    let mut characters = cell.chars();
                    let shown = characters
                        .by_ref()
                        .take(MAX_CELL_CHARACTERS)
                        .collect::<String>();
                    if characters.next().is_some() {
                        format!("{shown}…")
                    } else {
                        shown
                    }
                })
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();
    let response = json!({
        "readOnly": true,
        "table": table_name,
        "groupBy": group_name,
        "aggregation": aggregation,
        "measure": measure_name,
        "columns": [group_name, "value"],
        "rows": rows,
        "limit": MAX_GROUPS,
        "truncated": truncated,
    });
    Ok((200, "application/json; charset=utf-8", response.to_string()))
}

fn is_numeric_sql_type(sql_type: &str) -> bool {
    let normalized = sql_type.trim().to_ascii_uppercase();
    [
        "INT",
        "INTEGER",
        "BIGINT",
        "SMALLINT",
        "TINYINT",
        "MEDIUMINT",
        "DECIMAL",
        "NUMERIC",
        "FLOAT",
        "DOUBLE",
        "REAL",
    ]
    .iter()
    .any(|prefix| normalized.starts_with(prefix))
}

fn is_binary_sql_type(sql_type: &str) -> bool {
    let normalized = sql_type.trim().to_ascii_uppercase();
    ["BINARY", "VARBINARY", "BLOB", "BYTEA", "IMAGE"]
        .iter()
        .any(|prefix| normalized.starts_with(prefix))
}

fn is_text_sql_type(sql_type: &str) -> bool {
    let normalized = sql_type.trim().to_ascii_uppercase();
    [
        "CHAR",
        "VARCHAR",
        "TEXT",
        "TINYTEXT",
        "MEDIUMTEXT",
        "LONGTEXT",
        "ENUM",
        "SET",
        "UUID",
        "CHARACTER",
    ]
    .iter()
    .any(|prefix| normalized.starts_with(prefix))
}

fn is_date_sql_type(sql_type: &str) -> bool {
    sql_type.trim().eq_ignore_ascii_case("DATE")
}

fn is_orderable_chart_sql_type(sql_type: &str) -> bool {
    let normalized = sql_type.trim().to_ascii_uppercase();
    is_numeric_sql_type(&normalized)
        || is_text_sql_type(&normalized)
        || ["DATE", "TIME", "TIMESTAMP", "DATETIME"]
            .iter()
            .any(|prefix| normalized.starts_with(prefix))
}

fn is_valid_chart_date(value: &str) -> bool {
    if value.len() != 10 || !value.is_ascii() {
        return false;
    }
    let mut parts = value.split('-');
    let (Some(year), Some(month), Some(day), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return false;
    };
    let (Ok(year), Ok(month), Ok(day)) =
        (year.parse::<u16>(), month.parse::<u8>(), day.parse::<u8>())
    else {
        return false;
    };
    if year == 0 || !(1..=12).contains(&month) {
        return false;
    }
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = match month {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    (1..=days).contains(&day)
}

struct ChartSqlRequest<'a> {
    table: &'a str,
    group_by: &'a str,
    aggregation: &'a str,
    measure: Option<&'a str>,
    filter_column: Option<&'a str>,
    date_column: Option<(&'a str, bool, bool)>,
}

fn database_chart_sql(
    request: ChartSqlRequest<'_>,
    backend: zelyra_database::Backend,
    limit: usize,
) -> String {
    let quote = |identifier: &str| match backend {
        zelyra_database::Backend::Postgres | zelyra_database::Backend::Sqlite => {
            format!("\"{}\"", identifier.replace('\"', "\"\""))
        }
        zelyra_database::Backend::MariaDb => format!("`{}`", identifier.replace('`', "``")),
    };
    let aggregate = match request.aggregation {
        "count" => "COUNT(*)".to_owned(),
        "sum" => format!("SUM({})", quote(request.measure.unwrap_or_default())),
        "avg" => format!("AVG({})", quote(request.measure.unwrap_or_default())),
        "min" => format!("MIN({})", quote(request.measure.unwrap_or_default())),
        "max" => format!("MAX({})", quote(request.measure.unwrap_or_default())),
        _ => unreachable!("aggregation is validated before SQL generation"),
    };
    let as_text = |expression: &str| match backend {
        zelyra_database::Backend::Postgres => format!("CAST({expression} AS TEXT)"),
        _ => format!("CAST({expression} AS CHAR)"),
    };
    let mut query = format!(
        "SELECT {}, {} AS {} FROM {}",
        as_text(&quote(request.group_by)),
        as_text(&aggregate),
        quote("value"),
        quote(request.table)
    );
    let mut predicates = Vec::new();
    if let Some(column) = request.filter_column {
        predicates.push(format!("{} = :zelyra_chart_filter", quote(column)));
    }
    if let Some((column, has_from, has_to)) = request.date_column {
        let date_value = |parameter: &str| match backend {
            zelyra_database::Backend::Postgres => {
                format!("TO_DATE(:{parameter}, 'YYYY-MM-DD')")
            }
            _ => format!("CAST(:{parameter} AS DATE)"),
        };
        if has_from {
            predicates.push(format!(
                "{} >= {}",
                quote(column),
                date_value("zelyra_chart_from")
            ));
        }
        if has_to {
            predicates.push(format!(
                "{} <= {}",
                quote(column),
                date_value("zelyra_chart_to")
            ));
        }
    }
    if !predicates.is_empty() {
        query.push_str(" WHERE ");
        query.push_str(&predicates.join(" AND "));
    }
    query.push_str(&format!(
        " GROUP BY {} ORDER BY {} ASC LIMIT {limit}",
        quote(request.group_by),
        quote(request.group_by)
    ));
    query
}

fn database_rows_sql(
    table: &str,
    columns: &[zelyra_database::Column],
    backend: zelyra_database::Backend,
    limit: usize,
    offset: usize,
) -> String {
    let quote = |identifier: &str| match backend {
        zelyra_database::Backend::Postgres => {
            format!("\"{}\"", identifier.replace('\"', "\"\""))
        }
        zelyra_database::Backend::MariaDb => format!("`{}`", identifier.replace('`', "``")),
        zelyra_database::Backend::Sqlite => unreachable!(),
    };
    let select = columns
        .iter()
        .take(EDITOR_DATABASE_PREVIEW_MAX_COLUMNS)
        .map(|column| quote(&column.name))
        .collect::<Vec<_>>()
        .join(", ");
    let order = columns
        .iter()
        .filter(|column| column.primary_key)
        .map(|column| quote(&column.name))
        .collect::<Vec<_>>();
    let order = if order.is_empty() {
        String::new()
    } else {
        format!(" ORDER BY {}", order.join(", "))
    };
    format!(
        "SELECT {select} FROM {}{order} LIMIT {limit} OFFSET {offset}",
        quote(table)
    )
}

fn preview_crud_resource(
    state: &EditorState,
    value: &Value,
) -> Result<(u16, &'static str, String), (u16, String)> {
    let preview = build_crud_preview(state, value)?;
    Ok((200, "application/json; charset=utf-8", preview.to_string()))
}

fn apply_crud_resource(
    state: &EditorState,
    value: &Value,
) -> Result<(u16, &'static str, String), (u16, String)> {
    let preview = build_crud_preview(state, value)?;
    if !preview["success"].as_bool().unwrap_or(false) {
        return Err((
            422,
            "generated CRUD source did not pass the project compiler".into(),
        ));
    }
    let path = preview["path"]
        .as_str()
        .ok_or((500, "generated preview is missing its target path".into()))?;
    let candidate = preview["candidate"]
        .as_str()
        .ok_or((500, "generated preview is missing its source".into()))?;
    let base_hash = preview["baseHash"]
        .as_str()
        .ok_or((500, "generated preview is missing its file hash".into()))?;
    let saved = write_existing_file(
        state,
        json!({"path": path, "content": candidate, "baseHash": base_hash}),
        false,
    )?;
    let mut response: Value = zelyra_ast::json::parse(&saved.2)
        .map_err(|_| (500, "saved editor response could not be encoded".into()))?;
    response["applied"] = Value::Bool(true);
    Ok((200, "application/json; charset=utf-8", response.to_string()))
}

fn preview_schema_column(
    state: &EditorState,
    value: &Value,
) -> Result<(u16, &'static str, String), (u16, String)> {
    let preview = build_schema_column_preview(state, value)?;
    Ok((200, "application/json; charset=utf-8", preview.to_string()))
}

fn apply_schema_column(
    state: &EditorState,
    value: &Value,
) -> Result<(u16, &'static str, String), (u16, String)> {
    if value.get("confirm").and_then(Value::as_bool) != Some(true) {
        return Err((
            400,
            "explicit confirmation is required to apply this source change".into(),
        ));
    }
    let preview = build_schema_column_preview(state, value)?;
    if !preview["success"].as_bool().unwrap_or(false) {
        return Err((
            422,
            "the table change did not pass the project compiler".into(),
        ));
    }
    let candidate_hash = preview["candidateHash"]
        .as_str()
        .ok_or((500, "schema preview is missing its candidate hash".into()))?;
    if value.get("candidateHash").and_then(Value::as_str) != Some(candidate_hash) {
        return Err((
            409,
            "schema preview changed; review the current preview again".into(),
        ));
    }
    let path = preview["path"]
        .as_str()
        .ok_or((500, "schema preview is missing its source path".into()))?;
    let candidate = preview["candidate"]
        .as_str()
        .ok_or((500, "schema preview is missing its candidate source".into()))?;
    let base_hash = preview["baseHash"]
        .as_str()
        .ok_or((500, "schema preview is missing its base hash".into()))?;
    let saved = write_existing_file(
        state,
        json!({"path": path, "content": candidate, "baseHash": base_hash}),
        false,
    )?;
    let mut response: Value = zelyra_ast::json::parse(&saved.2)
        .map_err(|_| (500, "saved editor response could not be encoded".into()))?;
    response["applied"] = Value::Bool(true);
    response["requiresDatabasePlan"] = Value::Bool(true);
    Ok((200, "application/json; charset=utf-8", response.to_string()))
}

fn build_schema_column_preview(state: &EditorState, value: &Value) -> Result<Value, (u16, String)> {
    let table_name = value
        .get("table")
        .and_then(Value::as_str)
        .ok_or((400, "table is required".into()))?;
    let column_name = value
        .get("column")
        .and_then(Value::as_str)
        .ok_or((400, "column name is required".into()))?;
    let type_name = value
        .get("type")
        .and_then(Value::as_str)
        .ok_or((400, "column type is required".into()))?;
    let required = value
        .get("required")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let operation = value
        .get("operation")
        .and_then(Value::as_str)
        .unwrap_or("add");
    if !matches!(operation, "add" | "edit") {
        return Err((400, "operation must be `add` or `edit`".into()));
    }
    if !is_zelyra_identifier(table_name) || !is_zelyra_identifier(column_name) {
        return Err((
            400,
            "table and column names must be valid Zelyra identifiers".into(),
        ));
    }
    let supported_types = [
        "String",
        "String(120)",
        "Int",
        "UInt",
        "Float",
        "Decimal",
        "Bool",
        "Char",
        "Timestamp",
        "Date",
        "Time",
        "Duration",
        "Bytes",
    ];
    let supported_string_length = type_name
        .strip_prefix("String(")
        .and_then(|length| length.strip_suffix(')'))
        .and_then(|length| length.parse::<u32>().ok())
        .is_some_and(|length| (1..=65_535).contains(&length));
    if !supported_types.contains(&type_name) && !supported_string_length {
        return Err((400, "choose a supported scalar database field type".into()));
    }
    let entry = state.root.join("main.zyl");
    let project = load_project(&entry.to_string_lossy())
        .map_err(|_| (422, "the project modules could not be loaded".into()))?;
    let table = project
        .program
        .tables
        .iter()
        .find(|table| table.name == table_name)
        .ok_or((404, "table is not declared in the project".into()))?;
    let existing_column = if operation == "edit" {
        Some(
            table
                .columns
                .iter()
                .find(|column| column.name == column_name)
                .ok_or((404, "the selected source column does not exist".into()))?,
        )
    } else {
        if table
            .columns
            .iter()
            .any(|column| column.name == column_name)
        {
            return Err((409, format!("column `{column_name}` already exists")));
        }
        None
    };
    if existing_column.is_some_and(|column| {
        column.primary_key || column.auto || column.unique || column.default.is_some()
    }) {
        return Err((
            422,
            "visual editing is limited to plain columns without key, unique, or default rules"
                .into(),
        ));
    }
    let source = project
        .sources
        .get(table.span.source_id as usize)
        .ok_or((422, "the table source file could not be located".into()))?;
    let source_path = safe_editor_path(&state.root, &source.path, false)?;
    let current = fs::read_to_string(&source_path)
        .map_err(|_| (415, "table source is not UTF-8 text".into()))?;
    if current.len() > EDITOR_MAX_FILE_BYTES {
        return Err((
            413,
            "table source exceeds the editor file size limit".into(),
        ));
    }
    if value
        .get("path")
        .and_then(Value::as_str)
        .is_some_and(|path| path != source.path)
    {
        return Err((
            409,
            "table declarations can only be changed in their owning source module".into(),
        ));
    }
    let base_hash = content_hash(current.as_bytes());
    if value.get("baseHash").and_then(Value::as_str) != Some(base_hash.as_str()) {
        return Err((
            409,
            "table source changed; reload it before creating a preview".into(),
        ));
    }
    let close_offset = table
        .span
        .end
        .checked_sub(1)
        .filter(|offset| *offset < current.len() && current.is_char_boundary(*offset))
        .ok_or((
            422,
            "could not locate the end of the table declaration".into(),
        ))?;
    if current.as_bytes().get(close_offset) != Some(&b'}') {
        return Err((
            422,
            "table must use a closing brace on its own line for visual editing".into(),
        ));
    }
    let line_start = current[..close_offset]
        .rfind('\n')
        .map_or(0, |index| index + 1);
    if !current[line_start..close_offset].trim().is_empty() {
        return Err((
            422,
            "table must use a closing brace on its own line for visual editing".into(),
        ));
    }
    let indent = table
        .columns
        .first()
        .map(|column| {
            let start = column.span.start.min(current.len());
            let start_of_line = current[..start].rfind('\n').map_or(0, |index| index + 1);
            current[start_of_line..start].to_owned()
        })
        .filter(|indent| indent.chars().all(char::is_whitespace))
        .unwrap_or_else(|| "    ".into());
    let (candidate, diff) = if let Some(column) = existing_column {
        let start = column.span.start.min(current.len());
        let field_line_start = current[..start].rfind('\n').map_or(0, |index| index + 1);
        let field_line_end = current[start..]
            .find('\n')
            .map_or(current.len(), |index| start + index);
        let line = &current[field_line_start..field_line_end];
        let field_offset = start - field_line_start;
        let field_indent = &line[..field_offset];
        if !field_indent.chars().all(char::is_whitespace) {
            return Err((
                422,
                "column must start on its own line for visual editing".into(),
            ));
        }
        let comment = line.find('#').map(|index| line[index..].trim());
        let suffix = comment.map_or(String::new(), |comment| format!(" {comment}"));
        let previous = line.to_owned();
        let replacement = format!(
            "{field_indent}{column_name}: {type_name}{}{suffix}",
            if required { " required" } else { "" }
        );
        let candidate = format!(
            "{}{}{}",
            &current[..field_line_start],
            replacement,
            &current[field_line_end..]
        );
        let diff = format!("- {previous}\n+ {replacement}");
        (candidate, diff)
    } else {
        let declaration = format!(
            "{indent}{column_name}: {type_name}{}\n",
            if required { " required" } else { "" }
        );
        let candidate = format!(
            "{}{}{}",
            &current[..line_start],
            declaration,
            &current[line_start..]
        );
        let diff = format!("+ {declaration}");
        (candidate, diff)
    };
    let (success, diagnostics) = validate_editor_candidate(state, &source.path, &candidate)?;
    Ok(json!({
        "success": success,
        "path": source.path,
        "baseHash": base_hash,
        "candidateHash": content_hash(candidate.as_bytes()),
        "candidate": candidate,
        "diff": diff,
        "diagnostics": diagnostics,
        "table": table_name,
        "column": column_name,
        "type": type_name,
        "required": required,
        "operation": operation,
        "impact": {
            "files": [source.path],
            "tables": [table_name],
            "requiresDatabasePlan": true,
            "note": "The source declaration changed only. Review `zelyra db plan main.zyl` before applying any database migration.",
        },
    }))
}

fn build_crud_preview(state: &EditorState, value: &Value) -> Result<Value, (u16, String)> {
    let target = value
        .get("path")
        .and_then(Value::as_str)
        .unwrap_or("main.zyl");
    if !target.ends_with(".zyl") {
        return Err((400, "CRUD source must be added to a .zyl file".into()));
    }
    let target_path = safe_editor_path(&state.root, target, false)?;
    let current = fs::read_to_string(&target_path)
        .map_err(|_| (415, "target source is not UTF-8 text".into()))?;
    let base_hash = content_hash(current.as_bytes());
    if value.get("baseHash").and_then(Value::as_str) != Some(base_hash.as_str()) {
        return Err((
            409,
            "target file changed; reload it before creating the preview".into(),
        ));
    }
    let table_name = value
        .get("table")
        .and_then(Value::as_str)
        .ok_or((400, "table is required".into()))?;
    let fields = value
        .get("fields")
        .and_then(Value::as_array)
        .ok_or((400, "choose at least one field".into()))?
        .iter()
        .map(|field| {
            field
                .as_str()
                .map(str::to_owned)
                .ok_or((400, "field names must be text".into()))
        })
        .collect::<Result<Vec<_>, _>>()?;
    if fields.is_empty() || fields.len() > EDITOR_DATABASE_MAX_COLUMNS {
        return Err((400, "choose between 1 and 500 fields".into()));
    }
    let (declared, live, _) = editor_database_schemas(state)?;
    let table = declared
        .tables
        .iter()
        .find(|table| table.name == table_name)
        .ok_or((404, "table is not declared in the project".into()))?;
    let live_table = live
        .tables
        .iter()
        .find(|table| table.name == table_name)
        .ok_or((
            409,
            "table is declared in source but missing from the live database".into(),
        ))?;
    let live_columns = live_table
        .columns
        .iter()
        .map(|column| column.name.as_str())
        .collect::<HashSet<_>>();
    let mut unique_fields = HashSet::new();
    for field in &fields {
        if !unique_fields.insert(field.as_str())
            || !table.columns.iter().any(|column| column.name == *field)
            || !live_columns.contains(field.as_str())
            || !is_zelyra_identifier(field)
        {
            return Err((
                400,
                format!("field `{field}` is not a unique, declared live column"),
            ));
        }
    }
    let project = load_project(&state.root.join("main.zyl").to_string_lossy())
        .map_err(|_| (422, "project modules could not be loaded".into()))?;
    if target != "main.zyl" && !project.modules.iter().any(|module| module.path == target) {
        return Err((
            400,
            "choose a Zelyra source file imported by main.zyl".into(),
        ));
    }
    if project
        .program
        .cruds
        .iter()
        .any(|crud| crud.table == table_name)
    {
        return Err((
            409,
            "this table already has a generated CRUD resource".into(),
        ));
    }
    let default_name = resource_name_from_table(table_name);
    let resource_name = value
        .get("resourceName")
        .and_then(Value::as_str)
        .unwrap_or(&default_name);
    if !is_zelyra_identifier(resource_name)
        || project
            .program
            .cruds
            .iter()
            .any(|crud| crud.name == resource_name)
    {
        return Err((
            400,
            "resource name must be a unique Zelyra identifier".into(),
        ));
    }
    let title = value
        .get("title")
        .and_then(Value::as_str)
        .filter(|title| !title.trim().is_empty())
        .unwrap_or(resource_name);
    if title.len() > 120 || title.chars().any(char::is_control) {
        return Err((400, "title must be at most 120 printable characters".into()));
    }
    let snippet = generated_crud_source(resource_name, table_name, title, &fields);
    let candidate = format!(
        "{}{}{}",
        current,
        if current.ends_with('\n') {
            "\n"
        } else {
            "\n\n"
        },
        snippet
    );
    let (success, diagnostics) = validate_editor_candidate(state, target, &candidate)?;
    let diff = snippet
        .lines()
        .map(|line| format!("+ {line}"))
        .collect::<Vec<_>>()
        .join("\n");
    let incoming_relationships = declared
        .tables
        .iter()
        .flat_map(|source| {
            source
                .foreign_keys
                .iter()
                .filter(move |key| key.referenced_table == table_name)
                .map(move |key| {
                    json!({
                        "fromTable": source.name,
                        "fromColumn": key.column,
                        "toTable": key.referenced_table,
                        "toColumn": key.referenced_column,
                        "onDelete": key.on_delete.to_string(),
                    })
                })
        })
        .collect::<Vec<_>>();
    let relationships = table
        .foreign_keys
        .iter()
        .map(|key| {
            json!({
                "fromTable": table_name,
                "fromColumn": key.column,
                "toTable": key.referenced_table,
                "toColumn": key.referenced_column,
                "onDelete": key.on_delete.to_string(),
            })
        })
        .chain(incoming_relationships)
        .collect::<Vec<_>>();
    let base_route = format!("/{table_name}");
    let id_route = format!("{base_route}/{{id}}");
    let affected_routes = [
        ("GET", base_route.clone()),
        ("GET", format!("{base_route}/new")),
        ("POST", format!("{base_route}/new")),
        ("GET", id_route.clone()),
        ("GET", format!("{id_route}/edit")),
        ("POST", format!("{id_route}/edit")),
        ("POST", format!("{id_route}/delete")),
        ("POST", format!("{id_route}/restore")),
    ];
    Ok(json!({
        "success": success,
        "path": target,
        "baseHash": base_hash,
        "snippet": snippet,
        "candidate": candidate,
        "diff": diff,
        "diagnostics": diagnostics,
        "table": table_name,
        "resourceName": resource_name,
        "fields": fields,
        "impact": {
            "files": [target],
            "tables": [table_name],
            "relationships": relationships,
            "routes": affected_routes.iter().map(|(method, path)| json!({"method": method, "path": path})).collect::<Vec<_>>(),
        },
    }))
}

fn validate_editor_candidate(
    state: &EditorState,
    target: &str,
    candidate: &str,
) -> Result<(bool, Vec<Value>), (u16, String)> {
    if safe_editor_path(&state.root, target, false).is_ok() {
        let entry = state.root.join("main.zyl");
        if !entry.is_file() {
            return Err((422, "project entry file main.zyl is missing".into()));
        }
        let analysis = language_service::analyze(
            &entry,
            &[language_service::SourceOverlay {
                path: target.to_owned(),
                text: candidate.to_owned(),
                version: 0,
            }],
        );
        return Ok((analysis.success, analysis.diagnostics));
    }
    let cleanup = create_editor_preview_directory()?;
    let temporary_root = cleanup.0.clone();
    let mut file_count = 0;
    copy_editor_sources(
        &state.root,
        &state.root,
        &temporary_root,
        0,
        &mut file_count,
    )?;
    let relative = Path::new(target);
    let candidate_path = temporary_root.join(relative);
    let parent = candidate_path
        .parent()
        .ok_or((400, "invalid preview path".into()))?;
    fs::create_dir_all(parent)
        .map_err(|_| (500, "could not prepare the compiler preview".into()))?;
    fs::write(&candidate_path, candidate)
        .map_err(|_| (500, "could not write the private compiler preview".into()))?;
    let entry = temporary_root.join("main.zyl");
    if !entry.is_file() {
        return Err((422, "project entry file main.zyl is missing".into()));
    }
    let entry_source = fs::read_to_string(&entry)
        .map_err(|_| (415, "project entry file is not UTF-8 text".into()))?;
    begin_json_diagnostics(&entry.to_string_lossy(), &entry_source);
    let success = validate(&entry.to_string_lossy()).is_ok();
    let diagnostics = finish_json_diagnostics()
        .into_iter()
        .map(|mut item| {
            if let Some(file) = item.get("file").and_then(Value::as_str) {
                let relative = Path::new(file)
                    .strip_prefix(&temporary_root)
                    .map(|path| path.to_string_lossy().replace('\\', "/"))
                    .unwrap_or_else(|_| "main.zyl".into());
                item["file"] = Value::String(relative.clone());
                let diagnostic_source = if relative == target {
                    Some(candidate.to_owned())
                } else {
                    safe_editor_path(&state.root, &relative, false)
                        .ok()
                        .and_then(|path| fs::read_to_string(path).ok())
                };
                if let Some(diagnostic_source) = diagnostic_source {
                    let start = item
                        .pointer("/span/start/offset")
                        .and_then(Value::as_u64)
                        .unwrap_or(0) as usize;
                    let end = item
                        .pointer("/span/end/offset")
                        .and_then(Value::as_u64)
                        .unwrap_or(start as u64) as usize;
                    item["editorSpan"] = json!({
                        "start": byte_to_utf16(&diagnostic_source, start),
                        "end": byte_to_utf16(&diagnostic_source, end),
                    });
                }
            }
            item
        })
        .collect();
    drop(cleanup);
    Ok((success, diagnostics))
}

fn copy_editor_sources(
    root: &Path,
    directory: &Path,
    destination: &Path,
    depth: usize,
    file_count: &mut usize,
) -> Result<(), (u16, String)> {
    if depth > EDITOR_MAX_DEPTH {
        return Err((
            413,
            "project exceeds the compiler preview depth limit".into(),
        ));
    }
    let entries = fs::read_dir(directory).map_err(|_| {
        (
            500,
            "could not read project sources for compiler preview".into(),
        )
    })?;
    for entry in entries {
        let entry = entry.map_err(|_| (500, "could not read project source entry".into()))?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        if name.starts_with('.')
            || matches!(
                name,
                "target" | "node_modules" | "vendor" | "dist" | "build"
            )
        {
            continue;
        }
        let metadata = fs::symlink_metadata(entry.path())
            .map_err(|_| (500, "could not inspect project source entry".into()))?;
        if metadata.file_type().is_symlink() {
            continue;
        }
        if metadata.is_dir() {
            copy_editor_sources(root, &entry.path(), destination, depth + 1, file_count)?;
            continue;
        }
        if !metadata.is_file()
            || entry.path().extension().and_then(|value| value.to_str()) != Some("zyl")
        {
            continue;
        }
        if metadata.len() > EDITOR_MAX_FILE_BYTES as u64 {
            return Err((
                413,
                "a source file exceeds the 1 MiB compiler preview limit".into(),
            ));
        }
        *file_count += 1;
        if *file_count > EDITOR_MAX_FILES {
            return Err((
                413,
                "project exceeds the compiler preview file limit".into(),
            ));
        }
        let relative = entry
            .path()
            .strip_prefix(root)
            .map_err(|_| (403, "project source resolves outside the project".into()))?
            .to_path_buf();
        let target = destination.join(relative);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)
                .map_err(|_| (500, "could not prepare compiler preview directories".into()))?;
        }
        fs::copy(entry.path(), target).map_err(|_| {
            (
                500,
                "could not copy project source into compiler preview".into(),
            )
        })?;
    }
    Ok(())
}

struct EditorPreviewDirectory(PathBuf);

fn create_editor_preview_directory() -> Result<EditorPreviewDirectory, (u16, String)> {
    for _ in 0..8 {
        let mut random = [0_u8; 16];
        OsRng
            .try_fill_bytes(&mut random)
            .map_err(|_| (500, "could not create a private compiler preview".into()))?;
        let name = random
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        let path = std::env::temp_dir().join(format!(
            "zelyra-studio-preview-{}-{name}",
            std::process::id()
        ));
        let builder = fs::DirBuilder::new();
        #[cfg(unix)]
        let builder = {
            use std::os::unix::fs::DirBuilderExt;
            let mut builder = builder;
            builder.mode(0o700);
            builder
        };
        match builder.create(&path) {
            Ok(()) => return Ok(EditorPreviewDirectory(path)),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(_) => return Err((500, "could not create a private compiler preview".into())),
        }
    }
    Err((500, "could not create a private compiler preview".into()))
}

impl Drop for EditorPreviewDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn generated_crud_source(resource: &str, table: &str, title: &str, fields: &[String]) -> String {
    let fields = fields
        .iter()
        .map(|field| format!("            {field}"))
        .collect::<Vec<_>>()
        .join("\n");
    format!(
        "crud {resource} -> {table} {{\n    title: \"{}\"\n\n    view {{\n        fields {{\n{fields}\n        }}\n\n        list {{\n            mode: cards\n        }}\n\n        detail {{\n            mode: cards\n        }}\n\n        form {{\n            mode: cards\n        }}\n    }}\n}}",
        title.replace('\\', "\\\\").replace('"', "\\\"")
    )
}

fn is_zelyra_identifier(value: &str) -> bool {
    let mut characters = value.chars();
    characters
        .next()
        .is_some_and(|first| first == '_' || first.is_ascii_alphabetic())
        && characters.all(|character| character == '_' || character.is_ascii_alphanumeric())
}

fn resource_name_from_table(table: &str) -> String {
    table
        .split('_')
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut characters = part.chars();
            characters
                .next()
                .map(|first| first.to_ascii_uppercase().to_string() + characters.as_str())
                .unwrap_or_default()
        })
        .collect()
}

fn parse_json_body(body: &str) -> Result<Value, (u16, String)> {
    zelyra_ast::json::parse(body).map_err(|_| (400, "request body must be valid JSON".into()))
}

fn tree_response(state: &EditorState) -> Result<(u16, &'static str, String), (u16, String)> {
    let mut files = Vec::new();
    collect_editor_files(&state.root, &state.root, 0, &mut files)?;
    files.sort();
    Ok((
        200,
        "application/json; charset=utf-8",
        json!({"files": files}).to_string(),
    ))
}

fn search_editor_project(
    state: &EditorState,
    query: &str,
) -> Result<(u16, &'static str, String), (u16, String)> {
    let query = query.trim();
    if query.is_empty() || query.chars().count() > 120 {
        return Err((400, "search text must contain 1 to 120 characters".into()));
    }
    let mut files = Vec::new();
    collect_editor_files(&state.root, &state.root, 0, &mut files)?;
    files.sort();
    let mut matches = Vec::new();
    let mut truncated = files.len() >= EDITOR_MAX_FILES;
    'files: for relative in files.iter().filter(|path| path.ends_with(".zyl")) {
        let path = safe_editor_path(&state.root, relative, false)?;
        let source = match fs::read_to_string(path) {
            Ok(source) => source,
            Err(_) => continue,
        };
        for (line_index, line) in source.lines().enumerate() {
            for (byte_column, _) in line.match_indices(query) {
                if matches.len() == 500 {
                    truncated = true;
                    break 'files;
                }
                let prefix = &line[..byte_column];
                let mut snippet_start = byte_column.saturating_sub(100);
                while !line.is_char_boundary(snippet_start) {
                    snippet_start += 1;
                }
                let mut snippet_end = byte_column
                    .saturating_add(query.len())
                    .saturating_add(140)
                    .min(line.len());
                while !line.is_char_boundary(snippet_end) {
                    snippet_end -= 1;
                }
                let snippet = format!(
                    "{}{}{}",
                    if snippet_start > 0 { "…" } else { "" },
                    &line[snippet_start..snippet_end],
                    if snippet_end < line.len() { "…" } else { "" }
                );
                matches.push(json!({
                    "path": relative,
                    "line": line_index + 1,
                    "column": prefix.encode_utf16().count() + 1,
                    "snippet": snippet,
                }));
            }
        }
    }
    Ok((
        200,
        "application/json; charset=utf-8",
        json!({"matches": matches, "truncated": truncated}).to_string(),
    ))
}

fn find_editor_identifier_occurrences(
    state: &EditorState,
    name: &str,
) -> Result<(u16, &'static str, String), (u16, String)> {
    let mut chars = name.chars();
    let valid_start = chars
        .next()
        .is_some_and(|ch| ch == '_' || ch.is_alphabetic());
    if !valid_start
        || chars.clone().any(|ch| ch != '_' && !ch.is_alphanumeric())
        || name.len() > 120
    {
        return Err((400, "choose a valid Zelyra identifier to find".into()));
    }

    let mut files = Vec::new();
    collect_editor_files(&state.root, &state.root, 0, &mut files)?;
    files.sort();
    let mut matches = Vec::new();
    let mut truncated = files.len() >= EDITOR_MAX_FILES;
    let mut scanned_bytes = 0_usize;
    const MAX_REFERENCE_SCAN_BYTES: usize = 32 * 1024 * 1024;

    'files: for relative in files.iter().filter(|path| path.ends_with(".zyl")) {
        let path = safe_editor_path(&state.root, relative, false)?;
        let metadata = match fs::metadata(&path) {
            Ok(metadata) => metadata,
            Err(_) => {
                truncated = true;
                continue;
            }
        };
        let Ok(file_bytes) = usize::try_from(metadata.len()) else {
            truncated = true;
            break;
        };
        if file_bytes > EDITOR_MAX_FILE_BYTES
            || scanned_bytes.saturating_add(file_bytes) > MAX_REFERENCE_SCAN_BYTES
        {
            truncated = true;
            break;
        }
        let source = match fs::read_to_string(&path) {
            Ok(source) => source,
            Err(_) => {
                truncated = true;
                continue;
            }
        };
        scanned_bytes = scanned_bytes.saturating_add(source.len());
        let tokens = match lex(&source) {
            Ok(tokens) => tokens,
            Err(_) => {
                truncated = true;
                continue;
            }
        };
        for token in tokens {
            if !matches!(&token.kind, TokenKind::Ident(identifier) if identifier == name) {
                continue;
            }
            if matches.len() == 500 {
                truncated = true;
                break 'files;
            }
            let line_number = token.span.line.max(1);
            let Some(line) = source.lines().nth(line_number - 1) else {
                continue;
            };
            let column = source
                .get(..token.span.start.min(source.len()))
                .and_then(|prefix| {
                    prefix
                        .rsplit_once('\n')
                        .map(|(_, tail)| tail)
                        .or(Some(prefix))
                })
                .map(|prefix| prefix.encode_utf16().count() + 1)
                .unwrap_or(1);
            let snippet = if line.encode_utf16().count() <= 240 {
                line.to_owned()
            } else {
                let start = token.span.start.min(source.len());
                let line_start = source[..start].rfind('\n').map_or(0, |index| index + 1);
                let local_start = start.saturating_sub(line_start);
                let mut from = local_start.saturating_sub(100);
                while !line.is_char_boundary(from) {
                    from = from.saturating_sub(1);
                }
                let mut to = local_start.saturating_add(140).min(line.len());
                while !line.is_char_boundary(to) {
                    to -= 1;
                }
                format!(
                    "{}{}{}",
                    if from > 0 { "…" } else { "" },
                    &line[from..to],
                    if to < line.len() { "…" } else { "" }
                )
            };
            matches.push(json!({
                "path": relative,
                "line": line_number,
                "column": column,
                "snippet": snippet,
            }));
        }
    }
    Ok((
        200,
        "application/json; charset=utf-8",
        json!({"matches": matches, "truncated": truncated, "mode": "lexical-identifiers"})
            .to_string(),
    ))
}

fn collect_editor_files(
    root: &Path,
    directory: &Path,
    depth: usize,
    files: &mut Vec<String>,
) -> Result<(), (u16, String)> {
    if depth > EDITOR_MAX_DEPTH {
        return Ok(());
    }
    let entries = fs::read_dir(directory)
        .map_err(|error| (500, format!("could not read project directory: {error}")))?;
    let mut entries = entries
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| (500, format!("could not read project entry: {error}")))?;
    entries.sort_by_key(|entry| entry.file_name());
    for entry in entries {
        if files.len() >= EDITOR_MAX_FILES {
            return Ok(());
        }
        let name = entry.file_name();
        let Some(name_text) = name.to_str() else {
            continue;
        };
        if name_text.starts_with('.')
            || matches!(
                name_text,
                "target" | "node_modules" | "vendor" | "dist" | "build"
            )
        {
            continue;
        }
        let metadata = fs::symlink_metadata(entry.path())
            .map_err(|error| (500, format!("could not inspect project entry: {error}")))?;
        if metadata.file_type().is_symlink() {
            continue;
        }
        if metadata.is_dir() {
            collect_editor_files(root, &entry.path(), depth + 1, files)?;
        } else if metadata.is_file()
            && metadata.len() <= EDITOR_MAX_FILE_BYTES as u64
            && editor_file_allowed(&entry.path())
        {
            let entry_path = entry.path();
            let relative = entry_path
                .strip_prefix(root)
                .map_err(|_| (403, "file is outside the project".into()))?;
            files.push(relative.to_string_lossy().replace('\\', "/"));
        }
    }
    Ok(())
}

fn editor_file_allowed(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|value| value.to_str()) else {
        return false;
    };
    if name.starts_with('.')
        || name.ends_with("~")
        || name.ends_with(".pem")
        || name.ends_with(".key")
    {
        return false;
    }
    matches!(
        path.extension().and_then(|value| value.to_str()),
        Some("zyl" | "toml" | "css" | "json" | "md" | "html" | "sql" | "txt" | "yaml" | "yml")
    ) || matches!(name, "Dockerfile" | "Makefile" | "README" | "LICENSE")
}

fn safe_editor_path(
    root: &Path,
    relative: &str,
    allow_missing_leaf: bool,
) -> Result<PathBuf, (u16, String)> {
    if relative.is_empty() || relative.len() > 512 || relative.contains(['\\', '\0']) {
        return Err((400, "invalid project-relative path".into()));
    }
    let relative_path = Path::new(relative);
    if relative_path.is_absolute()
        || relative_path
            .components()
            .any(|part| !matches!(part, Component::Normal(_)))
    {
        return Err((
            400,
            "path must stay inside the project and cannot use hidden or parent components".into(),
        ));
    }
    if !editor_file_allowed(relative_path) {
        return Err((
            403,
            "this file type is not editable in the web editor".into(),
        ));
    }
    let mut current = root.to_path_buf();
    let components = relative_path.components().collect::<Vec<_>>();
    for (index, component) in components.iter().enumerate() {
        let Component::Normal(part) = component else {
            return Err((400, "invalid project path".into()));
        };
        let text = part
            .to_str()
            .ok_or((400, "project path must be valid UTF-8".into()))?;
        if text.starts_with('.')
            || matches!(
                text,
                "target" | "node_modules" | "vendor" | "dist" | "build"
            )
        {
            return Err((403, "hidden and generated paths are not editable".into()));
        }
        current.push(part);
        let is_leaf = index + 1 == components.len();
        match fs::symlink_metadata(&current) {
            Ok(metadata) if metadata.file_type().is_symlink() => {
                return Err((
                    403,
                    "symbolic links are not editable in the web editor".into(),
                ))
            }
            Ok(metadata) if !is_leaf && !metadata.is_dir() => {
                return Err((400, "parent path is not a directory".into()))
            }
            Ok(metadata) if is_leaf && !metadata.is_file() => {
                return Err((400, "path is not a regular file".into()))
            }
            Ok(_) => {}
            Err(error)
                if error.kind() == io::ErrorKind::NotFound && is_leaf && allow_missing_leaf => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Err((404, "file not found".into()))
            }
            Err(_) => return Err((500, "could not inspect project path".into())),
        }
    }
    let parent = current
        .parent()
        .ok_or((400, "invalid file path".into()))?
        .canonicalize()
        .map_err(|_| (404, "parent directory not found".into()))?;
    if !parent.starts_with(root) {
        return Err((403, "file is outside the project".into()));
    }
    if current.exists() {
        let canonical = current
            .canonicalize()
            .map_err(|_| (404, "file not found".into()))?;
        if !canonical.starts_with(root) {
            return Err((403, "file is outside the project".into()));
        }
    }
    Ok(current)
}

fn read_editor_file(
    state: &EditorState,
    relative: &str,
) -> Result<(u16, &'static str, String), (u16, String)> {
    let path = safe_editor_path(&state.root, relative, false)?;
    let metadata = fs::metadata(&path).map_err(|_| (404, "file not found".into()))?;
    if metadata.len() > EDITOR_MAX_FILE_BYTES as u64 {
        return Err((413, "file exceeds the 1 MiB editor limit".into()));
    }
    let content =
        fs::read_to_string(&path).map_err(|_| (415, "file is not valid UTF-8 text".into()))?;
    let hash = content_hash(content.as_bytes());
    Ok((
        200,
        "application/json; charset=utf-8",
        json!({"path": relative, "content": content, "hash": hash}).to_string(),
    ))
}

fn write_existing_file(
    state: &EditorState,
    value: Value,
    create: bool,
) -> Result<(u16, &'static str, String), (u16, String)> {
    let relative = value
        .get("path")
        .and_then(Value::as_str)
        .ok_or((400, "path is required".into()))?;
    let content = value
        .get("content")
        .and_then(Value::as_str)
        .ok_or((400, "content must be text".into()))?;
    if content.len() > EDITOR_MAX_FILE_BYTES {
        return Err((413, "file exceeds the 1 MiB editor limit".into()));
    }
    let path = safe_editor_path(&state.root, relative, create)?;
    if create {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .map_err(|error| {
                if error.kind() == io::ErrorKind::AlreadyExists {
                    (409, "file already exists".into())
                } else {
                    (500, "could not create file".into())
                }
            })?;
        if file.write_all(content.as_bytes()).is_err() {
            drop(file);
            let _ = fs::remove_file(&path);
            return Err((500, "could not write file".into()));
        }
    } else {
        let base_hash = value
            .get("baseHash")
            .and_then(Value::as_str)
            .ok_or((400, "baseHash is required".into()))?;
        let current = fs::read(&path).map_err(|_| (404, "file not found".into()))?;
        if content_hash(&current) != base_hash {
            return Err((
                409,
                "file changed on disk since it was opened; reload it before saving".into(),
            ));
        }
        super::edit::apply_atomically(&path.to_string_lossy(), content)
            .map_err(|_| (500, "could not atomically replace file".into()))?;
    }
    let hash = content_hash(content.as_bytes());
    state
        .events
        .changed(relative, if create { "create" } else { "save" });
    Ok((
        200,
        "application/json; charset=utf-8",
        json!({"path": relative, "content": content, "hash": hash}).to_string(),
    ))
}

fn save_editor_files_batch(
    state: &EditorState,
    request: Value,
) -> Result<(u16, &'static str, String), (u16, String)> {
    let files = request
        .get("files")
        .and_then(Value::as_array)
        .ok_or((400, "files must be an array".into()))?;
    if files.is_empty() || files.len() > EDITOR_MAX_ANALYSIS_OVERLAYS {
        return Err((400, "save batch must contain between 1 and 16 files".into()));
    }
    let mut seen = HashSet::new();
    let mut total_bytes = 0_usize;
    let mut changes = Vec::new();
    let mut saved = Vec::new();
    for item in files {
        let relative = item
            .get("path")
            .and_then(Value::as_str)
            .ok_or((400, "each saved file needs a path".into()))?;
        if !seen.insert(relative) {
            return Err((400, "save batch contains a duplicate path".into()));
        }
        let path = safe_editor_path(&state.root, relative, false)?;
        let content = item
            .get("content")
            .and_then(Value::as_str)
            .ok_or((400, "file content must be text".into()))?;
        total_bytes = total_bytes.saturating_add(content.len());
        if content.len() > EDITOR_MAX_FILE_BYTES || total_bytes > EDITOR_MAX_FILE_BYTES {
            return Err((413, "save batch exceeds the 1 MiB source limit".into()));
        }
        let base_hash = item
            .get("baseHash")
            .and_then(Value::as_str)
            .ok_or((400, "each saved file needs a baseHash".into()))?;
        let before = fs::read(&path).map_err(|_| (404, "file not found".into()))?;
        if content_hash(&before) != base_hash {
            return Err((
                409,
                format!("`{relative}` changed on disk; reload it before saving"),
            ));
        }
        let after = content.as_bytes().to_vec();
        if before != after {
            let create_mode =
                editor_transactions::file_mode(&path).map_err(|error| (500, error))?;
            changes.push(editor_transactions::FileChange {
                path: relative.into(),
                before: Some(before),
                after: Some(after.clone()),
                create_mode,
            });
        }
        saved.push(json!({"path":relative,"content":content,"hash":content_hash(&after)}));
    }
    editor_transactions::apply(&state.root, &changes).map_err(|error| (500, error))?;
    for item in &saved {
        if let Some(path) = item.get("path").and_then(Value::as_str) {
            state.events.changed(path, "save");
        }
    }
    Ok((
        200,
        "application/json; charset=utf-8",
        json!({"files":saved,"transactional":true}).to_string(),
    ))
}

fn editor_file_hash(
    state: &EditorState,
    relative: &str,
    field: &str,
    value: &Value,
) -> Result<PathBuf, (u16, String)> {
    let path = safe_editor_path(&state.root, relative, false)?;
    let expected = value
        .get(field)
        .and_then(Value::as_str)
        .ok_or((400, format!("{field} is required")))?;
    let current = fs::read(&path).map_err(|_| (404, "file not found".into()))?;
    if content_hash(&current) != expected {
        return Err((
            409,
            "file changed on disk; reload it before changing its path".into(),
        ));
    }
    Ok(path)
}

fn protected_editor_file(relative: &str) -> bool {
    matches!(relative, "main.zyl" | "zelyra.toml")
}

fn file_rename_plan(
    state: &EditorState,
    value: &Value,
) -> Result<(Vec<editor_transactions::FileChange>, Value, String), (u16, String)> {
    let relative = value
        .get("path")
        .and_then(Value::as_str)
        .ok_or((400, "path is required".into()))?;
    let new_relative = value
        .get("newPath")
        .and_then(Value::as_str)
        .ok_or((400, "newPath is required".into()))?;
    if protected_editor_file(relative) || protected_editor_file(new_relative) {
        return Err((
            403,
            "the project entry file and project configuration cannot be renamed".into(),
        ));
    }
    let source = editor_file_hash(state, relative, "baseHash", value)?;
    let target = safe_editor_path(&state.root, new_relative, true)?;
    if source == target {
        return Err((400, "newPath must differ from path".into()));
    }
    if target.exists() {
        return Err((409, "destination file already exists".into()));
    }
    if !source.is_file() {
        return Err((404, "source file not found".into()));
    }
    let source_bytes = fs::read(&source).map_err(|_| (404, "source file not found".into()))?;
    let source_mode = editor_transactions::file_mode(&source).map_err(|error| (500, error))?;
    let mut files = vec![
        editor_transactions::FileChange {
            path: relative.to_owned(),
            before: Some(source_bytes.clone()),
            after: None,
            create_mode: source_mode,
        },
        editor_transactions::FileChange {
            path: new_relative.to_owned(),
            before: None,
            after: Some(source_bytes.clone()),
            create_mode: source_mode,
        },
    ];
    let mut affected = Vec::new();
    if relative.ends_with(".zyl") && new_relative.ends_with(".zyl") {
        let mut paths = Vec::new();
        collect_editor_files(&state.root, &state.root, 0, &mut paths)?;
        if paths.len() >= EDITOR_MAX_FILES {
            return Err((
                413,
                "project source inventory reached the rename safety limit".into(),
            ));
        }
        for import_path in paths
            .into_iter()
            .filter(|path| path.ends_with(".zyl") && path != relative)
        {
            let path = safe_editor_path(&state.root, &import_path, false)?;
            let bytes =
                fs::read(&path).map_err(|_| (500, format!("could not read `{import_path}`")))?;
            let text = std::str::from_utf8(&bytes)
                .map_err(|_| (415, format!("`{import_path}` is not UTF-8 text")))?;
            let tokens = lex(text).map_err(|error| {
                (
                    422,
                    format!("cannot safely inspect imports in `{import_path}`: {error:?}"),
                )
            })?;
            let mut edits = Vec::new();
            let mut index = 0;
            while index < tokens.len() {
                if tokens[index].kind != TokenKind::Import {
                    index += 1;
                    continue;
                }
                let mut next = index + 1;
                while matches!(
                    tokens.get(next).map(|token| &token.kind),
                    Some(TokenKind::Newline | TokenKind::Semicolon)
                ) {
                    next += 1;
                }
                let Some(token) = tokens.get(next) else { break };
                if let TokenKind::String(imported) = &token.kind {
                    if imported == relative {
                        let replacement = serde_json::to_string(new_relative)
                            .map_err(|_| (500, "could not encode the new module path".into()))?;
                        edits.push((token.span.start, token.span.end, replacement));
                    }
                }
                index += 1;
            }
            if !edits.is_empty() {
                let mut updated = text.to_owned();
                for (start, end, replacement) in edits.iter().rev() {
                    if *end > updated.len()
                        || *start > *end
                        || !updated.is_char_boundary(*start)
                        || !updated.is_char_boundary(*end)
                    {
                        return Err((
                            422,
                            format!("invalid import source span in `{import_path}`"),
                        ));
                    }
                    updated.replace_range(*start..*end, replacement);
                }
                if updated.len() > EDITOR_MAX_FILE_BYTES {
                    return Err((
                        413,
                        format!("updated imports make `{import_path}` exceed the 1 MiB limit"),
                    ));
                }
                let mode = editor_transactions::file_mode(&path).map_err(|error| (500, error))?;
                files.push(editor_transactions::FileChange {
                    path: import_path.clone(),
                    before: Some(bytes),
                    after: Some(updated.into_bytes()),
                    create_mode: mode,
                });
                affected.push(import_path);
            }
        }
    }
    // Validate the complete moved project with the compiler before offering a preview.
    let cleanup = create_editor_preview_directory()?;
    let temporary_root = cleanup.0.clone();
    let mut count = 0;
    copy_editor_sources(&state.root, &state.root, &temporary_root, 0, &mut count)?;
    for change in &files {
        let path = temporary_root.join(&change.path);
        if let Some(content) = &change.after {
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)
                    .map_err(|_| (500, "could not prepare rename validation".into()))?;
            }
            fs::write(path, content)
                .map_err(|_| (500, "could not write rename validation source".into()))?;
        } else if path.exists() {
            fs::remove_file(path).map_err(|_| (500, "could not prepare renamed project".into()))?;
        }
    }
    let entry = temporary_root.join("main.zyl");
    let entry_text = fs::read_to_string(&entry)
        .map_err(|_| (422, "project entry main.zyl is missing or not UTF-8".into()))?;
    begin_json_diagnostics(&entry.to_string_lossy(), &entry_text);
    if validate(&entry.to_string_lossy()).is_err() {
        let diagnostics = finish_json_diagnostics();
        return Err((
            422,
            format!(
                "compiler rejected the renamed project: {}",
                diagnostics
                    .iter()
                    .filter_map(|item| item.get("message").and_then(Value::as_str))
                    .take(3)
                    .collect::<Vec<_>>()
                    .join("; ")
            ),
        ));
    }
    let _ = finish_json_diagnostics();
    let mut material = files.iter().map(|change| json!({"path":change.path,"before":change.before.as_deref().map(content_hash),"after":change.after.as_deref().map(content_hash)})).collect::<Vec<_>>();
    material.sort_by_key(|item| item["path"].as_str().unwrap_or_default().to_owned());
    let fingerprint = content_hash(
        serde_json::to_string(&material)
            .unwrap_or_default()
            .as_bytes(),
    );
    let preview = json!({"path":relative,"newPath":new_relative,"updatedImports":affected,"importCount":affected.len(),"planId":fingerprint});
    Ok((files, preview, fingerprint))
}

fn preview_editor_file_rename(
    state: &EditorState,
    value: Value,
) -> Result<(u16, &'static str, String), (u16, String)> {
    let (_, preview, _) = file_rename_plan(state, &value)?;
    Ok((200, "application/json; charset=utf-8", preview.to_string()))
}

fn rename_editor_file(
    state: &EditorState,
    value: Value,
) -> Result<(u16, &'static str, String), (u16, String)> {
    let (files, preview, fingerprint) = file_rename_plan(state, &value)?;
    if value.get("planId").and_then(Value::as_str) != Some(fingerprint.as_str()) {
        return Err((409, "rename preview is stale; create a new preview".into()));
    }
    editor_transactions::apply(&state.root, &files).map_err(|error| (409, error))?;
    let relative = preview["path"].as_str().unwrap_or_default();
    let new_relative = preview["newPath"].as_str().unwrap_or_default();
    let hash = files
        .iter()
        .find(|change| change.path == new_relative)
        .and_then(|change| change.after.as_deref())
        .map(content_hash)
        .unwrap_or_default();
    let updated_imports = preview["updatedImports"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let updated_files = files
        .iter()
        .filter(|change| {
            updated_imports
                .iter()
                .any(|path| path.as_str() == Some(change.path.as_str()))
        })
        .filter_map(|change| {
            let content = String::from_utf8(change.after.clone()?).ok()?;
            Some(json!({"path":change.path,"content":content,"hash":content_hash(content.as_bytes())}))
        })
        .collect::<Vec<_>>();
    state.events.changed(relative, "rename");
    state.events.changed(new_relative, "create");
    for importer in updated_imports.iter().filter_map(Value::as_str) {
        state.events.changed(importer, "save");
    }
    Ok((200, "application/json; charset=utf-8", json!({"path":relative,"newPath":new_relative,"hash":hash,"updatedImports":updated_imports,"updatedFiles":updated_files}).to_string()))
}

fn delete_editor_file(
    state: &EditorState,
    value: Value,
) -> Result<(u16, &'static str, String), (u16, String)> {
    let relative = value
        .get("path")
        .and_then(Value::as_str)
        .ok_or((400, "path is required".into()))?;
    if protected_editor_file(relative) {
        return Err((
            403,
            "the project entry file and project configuration cannot be deleted".into(),
        ));
    }
    let path = editor_file_hash(state, relative, "baseHash", &value)?;
    fs::remove_file(&path).map_err(|_| (500, "could not delete file".into()))?;
    state.events.changed(relative, "delete");
    Ok((
        200,
        "application/json; charset=utf-8",
        json!({"path": relative, "deleted": true}).to_string(),
    ))
}

fn publish_editor_event(
    state: &EditorState,
    kind: &str,
    path: &str,
    request: &Value,
    payload: Value,
) {
    let version = request.get("version").and_then(Value::as_i64);
    let client_id = request
        .get("clientId")
        .and_then(Value::as_str)
        .filter(|id| {
            id.len() <= 64
                && id
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        });
    state.events.publish(json!({
        "schema":1,"kind":kind,
        "document":{"path":path,"version":version,"clientId":client_id},
        "workspaceRevision":state.events.revision(),"payload":payload
    }));
}

fn check_project(
    state: &EditorState,
    value: &Value,
) -> Result<(u16, &'static str, String), (u16, String)> {
    let entry = value
        .get("path")
        .and_then(Value::as_str)
        .filter(|path| path.ends_with(".zyl"))
        .or_else(|| state.root.join("main.zyl").is_file().then_some("main.zyl"))
        .ok_or((400, "choose a Zelyra entry file to check".into()))?;
    let path = safe_editor_path(&state.root, entry, false)?;
    let source = value
        .get("source")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .map(Ok)
        .unwrap_or_else(|| {
            fs::read_to_string(&path).map_err(|_| (415, "entry file is not UTF-8 text".into()))
        })?;
    publish_editor_event(
        state,
        "analysis.progress",
        entry,
        value,
        json!({"phase":"started"}),
    );
    if value.get("source").is_some() || value.get("overlays").is_some() {
        let overlays = editor_analysis_overlays(state, value)?;
        let project_entry = state.root.join("main.zyl");
        if !project_entry.is_file() {
            return Err((422, "project entry file main.zyl is missing".into()));
        }
        let analysis = language_service::analyze(&project_entry, &overlays);
        let (success, diagnostics) = (analysis.success, analysis.diagnostics);
        publish_editor_event(
            state,
            "diagnostics",
            entry,
            value,
            json!({"success":success,"diagnostics":diagnostics}),
        );
        return Ok((
            200,
            "application/json; charset=utf-8",
            json!({"success": success, "diagnostics": diagnostics}).to_string(),
        ));
    }
    begin_json_diagnostics(&path.to_string_lossy(), &source);
    let success = validate(&path.to_string_lossy()).is_ok();
    let diagnostics = finish_json_diagnostics()
        .into_iter()
        .map(|mut item| {
            if let Some(file) = item.get("file").and_then(Value::as_str) {
                let file_path = Path::new(file);
                let relative = file_path
                    .strip_prefix(&state.root)
                    .map(|path| path.to_string_lossy().replace('\\', "/"))
                    .unwrap_or_else(|_| file.to_owned());
                item["file"] = Value::String(relative.clone());
                if let Ok(source_path) = safe_editor_path(&state.root, &relative, false) {
                    if let Ok(source) = fs::read_to_string(source_path) {
                        let start = item
                            .pointer("/span/start/offset")
                            .and_then(Value::as_u64)
                            .unwrap_or(0) as usize;
                        let end = item
                            .pointer("/span/end/offset")
                            .and_then(Value::as_u64)
                            .unwrap_or(start as u64) as usize;
                        item["editorSpan"] = json!({
                            "start": byte_to_utf16(&source, start),
                            "end": byte_to_utf16(&source, end),
                        });
                    }
                }
            }
            item
        })
        .collect::<Vec<_>>();
    publish_editor_event(
        state,
        "diagnostics",
        entry,
        value,
        json!({"success":success,"diagnostics":diagnostics}),
    );
    Ok((
        200,
        "application/json; charset=utf-8",
        json!({"success": success, "diagnostics": diagnostics}).to_string(),
    ))
}

pub(super) fn zelyra_executable() -> Result<PathBuf, (u16, String)> {
    if let Some(path) = option_env!("CARGO_BIN_EXE_zelyra") {
        let candidate = PathBuf::from(path);
        if candidate.is_file() {
            return Ok(candidate);
        }
    }
    if let Ok(current) = env::current_exe() {
        if let Some(name) = current.file_name().and_then(|n| n.to_str()) {
            if name.starts_with("zelyra-") {
                if let Some(bin) = env::var_os("ZELYRA_BIN").map(PathBuf::from) {
                    if bin.is_file() {
                        return Ok(bin);
                    }
                }
                for ancestor in current.ancestors().skip(1).take(6) {
                    let bin = ancestor.join("zelyra");
                    if bin.is_file() {
                        return Ok(bin);
                    }
                    let release_bin = ancestor.join("release").join("zelyra");
                    if release_bin.is_file() {
                        return Ok(release_bin);
                    }
                }
                if let Some(paths) = env::var_os("PATH") {
                    for dir in env::split_paths(&paths) {
                        let candidate = dir.join("zelyra");
                        if candidate.is_file() {
                            return Ok(candidate);
                        }
                    }
                }
                return Err((
                    500,
                    "could not locate the Zelyra CLI binary (build with `cargo build --bin zelyra`)".into(),
                ));
            }
        }
        return Ok(current);
    }
    Err((500, "could not locate the running Zelyra CLI".into()))
}

fn runtime_profile(
    state: &EditorState,
    value: &Value,
) -> Result<(u16, &'static str, String), (u16, String)> {
    let relative = value
        .get("path")
        .and_then(Value::as_str)
        .filter(|path| path.ends_with(".zyl"))
        .ok_or((400, "choose a Zelyra source file".into()))?;
    let _path = safe_editor_path(&state.root, relative, false)?;
    let entry = state.root.join("main.zyl");
    if !entry.is_file() {
        return Err((422, "project entry file main.zyl is missing".into()));
    }
    let source = value.get("source").and_then(Value::as_str);
    if source.is_some_and(|text| text.len() > EDITOR_MAX_FILE_BYTES) {
        return Err((413, "source exceeds the 1 MiB editor limit".into()));
    }
    let version = value.get("version").and_then(Value::as_i64).unwrap_or(0);
    let overlays = editor_analysis_overlays(state, value)?;
    let analysis = language_service::analyze(&entry, &overlays);
    let index = semantic_index::SemanticIndex::from_analysis(&analysis);
    let (recursion_risks, recursion_incomplete) = index.recursion_risks(&analysis);
    let runtime_limits =
        super::project_runtime_limits(&entry.to_string_lossy()).map_err(|error| (422, error))?;
    Ok((
        200,
        "application/json; charset=utf-8",
        json!({
            "path":relative,"version":version,"success":analysis.success,
            "maxStackDepth":runtime_limits.max_stack_depth.unwrap_or(20),
            "configured":runtime_limits.max_stack_depth.is_some(),
            "maxSteps":runtime_limits.max_steps,
            "schedulerJobTimeoutSeconds":runtime_limits.scheduler_job_timeout_seconds
                .unwrap_or(task_cli::DEFAULT_SCHEDULER_JOB_TIMEOUT.as_secs()),
            "schedulerJobTimeoutConfigured":runtime_limits.scheduler_job_timeout_seconds.is_some(),
            "recursionRisks":recursion_risks,"recursionAnalysisIncomplete":recursion_incomplete,
            "diagnostics":analysis.diagnostics,
        })
        .to_string(),
    ))
}

fn run_editor_program(
    state: &EditorState,
    value: &Value,
) -> Result<(u16, &'static str, String), (u16, String)> {
    const MAX_STUDIO_STEPS: u64 = 100_000_000;
    let backend = match value.get("backend") {
        None | Some(Value::Null) => "ast",
        Some(Value::String(backend)) if matches!(backend.as_str(), "ast" | "mir" | "bytecode") => {
            backend.as_str()
        }
        _ => return Err((400, "backend must be one of: ast, mir, bytecode".into())),
    };
    let max_steps = match value.get("maxSteps") {
        None | Some(Value::Null) => None,
        Some(raw) => Some(
            raw.as_u64()
                .filter(|steps| (1..=MAX_STUDIO_STEPS).contains(steps))
                .ok_or((
                    400,
                    "maxSteps must be an integer from 1 through 100000000".into(),
                ))?,
        ),
    };
    let relative = value
        .get("path")
        .and_then(Value::as_str)
        .filter(|path| path.ends_with(".zyl"))
        .ok_or((400, "choose a Zelyra entry file to run".into()))?;
    let path = safe_editor_path(&state.root, relative, false)?;
    if fs::metadata(&path)
        .map_err(|_| (404, "entry file could not be read".into()))?
        .len()
        > EDITOR_MAX_FILE_BYTES as u64
    {
        return Err((413, "entry file exceeds the 1 MiB editor limit".into()));
    }
    if !acquire_editor_connection_limit(&state.active_runs, 1) {
        return Err((429, "another Studio program run is already active".into()));
    }
    let _run_slot = EditorConnection(Arc::clone(&state.active_runs));
    state.run_cancel.store(false, Ordering::Release);
    if let Ok(project) = project::load(&path.to_string_lossy()) {
        let program = project.program;
        let database_name = program
            .databases
            .first()
            .map(|database| database.name.clone());
        if !program.pages.is_empty()
            || !program.forms.is_empty()
            || !program.cruds.is_empty()
            || !program.tableviews.is_empty()
            || !program.apis.is_empty()
        {
            if backend != "ast" {
                return Err((
                    422,
                    "Studio web previews currently use the AST backend; select AST to run this web application".into(),
                ));
            }
            append_editor_log(
                state,
                "info",
                "studio.run",
                &format!("starting web preview from {relative}"),
            );
            let result = start_editor_web_app(state, relative, database_name.as_deref());
            if let Err((_, message)) = &result {
                append_editor_log(state, "error", "studio.setup", message);
            }
            return result;
        }
    }

    append_editor_log(
        state,
        "info",
        "studio.run",
        &format!("starting program {relative}"),
    );
    let executable = zelyra_executable()?;
    let mut command = Command::new(executable);
    command.arg("run").arg(relative);
    if backend != "ast" {
        command.arg("--backend").arg(backend);
    }
    if let Some(steps) = max_steps {
        command.arg("--max-steps").arg(steps.to_string());
    }
    {
        let mut output = state
            .run_output
            .lock()
            .map_err(|_| (500, "could not prepare program output".into()))?;
        output.active = true;
        output.text.clear();
    }
    let _console_run = EditorConsoleRunGuard {
        stdin: Arc::clone(&state.run_stdin),
        output: Arc::clone(&state.run_output),
    };
    let mut child = command
        .current_dir(&state.root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|_| (500, "could not start the Zelyra program".into()))?;
    let Some(stdin) = child.stdin.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return Err((500, "could not open program input".into()));
    };
    match state.run_stdin.lock() {
        Ok(mut input) => *input = Some(stdin),
        Err(_) => {
            let _ = child.kill();
            let _ = child.wait();
            return Err((500, "could not prepare program input".into()));
        }
    }
    let Some(stdout) = child.stdout.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return Err((500, "could not capture program output".into()));
    };
    let Some(stderr) = child.stderr.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return Err((500, "could not capture program errors".into()));
    };
    let secrets = editor_secret_values(state);
    let stdout_reader = read_editor_output(
        stdout,
        state.clone(),
        "program.stdout",
        "info",
        secrets.clone(),
        Some(Arc::clone(&state.run_output)),
    );
    let stderr_reader = read_editor_output(
        stderr,
        state.clone(),
        "program.stderr",
        "error",
        secrets.clone(),
        None,
    );
    let started = std::time::Instant::now();
    let timeout = Duration::from_secs(15);
    let mut timed_out = false;
    let mut cancelled = false;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {}
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err((500, "could not read program status".into()));
            }
        }
        if state.run_cancel.load(Ordering::Acquire) {
            cancelled = true;
            let _ = child.kill();
            break child
                .wait()
                .map_err(|_| (500, "could not cancel the program".into()))?;
        }
        if started.elapsed() >= timeout {
            timed_out = true;
            let _ = child.kill();
            break child
                .wait()
                .map_err(|_| (500, "could not stop the timed-out program".into()))?;
        }
        thread::sleep(Duration::from_millis(25));
    };
    let (stdout, stdout_truncated) = collect_editor_output(stdout_reader);
    let (stderr, stderr_truncated) = collect_editor_output(stderr_reader);
    let stdout = redact_editor_secrets(String::from_utf8_lossy(&stdout).into_owned(), &secrets);
    let stderr = redact_editor_secrets(String::from_utf8_lossy(&stderr).into_owned(), &secrets);
    let budget_exceeded = stderr.contains("execution step budget exceeded");
    Ok((
        200,
        "application/json; charset=utf-8",
        json!({
            "success": status.success() && !timed_out,
            "exitCode": status.code(),
            "timedOut": timed_out,
            "cancelled":cancelled,
            "maxSteps": max_steps,
            "budgetExceeded": budget_exceeded,
            "durationMs": started.elapsed().as_millis(),
            "stdout": stdout,
            "stderr": stderr,
            "truncated": stdout_truncated || stderr_truncated,
        })
        .to_string(),
    ))
}

fn cancel_editor_run(state: &EditorState) -> Result<(u16, &'static str, String), (u16, String)> {
    let running = state.active_runs.load(Ordering::Acquire) > 0;
    if running {
        state.run_cancel.store(true, Ordering::Release);
    }
    Ok((
        200,
        "application/json; charset=utf-8",
        json!({"cancelRequested":running}).to_string(),
    ))
}

fn editor_run_progress(state: &EditorState) -> Result<(u16, &'static str, String), (u16, String)> {
    let secrets = editor_secret_values(state);
    let output = state
        .run_output
        .lock()
        .map_err(|_| (500, "could not read program output state".into()))?;
    Ok((
        200,
        "application/json; charset=utf-8",
        json!({"active":output.active,"text":redact_editor_secrets(output.text.clone(), &secrets)})
            .to_string(),
    ))
}

fn submit_editor_console_input(
    state: &EditorState,
    value: &Value,
) -> Result<(u16, &'static str, String), (u16, String)> {
    let eof = value.get("eof").and_then(Value::as_bool).unwrap_or(false);
    let line = value.get("line").and_then(Value::as_str);
    if eof == line.is_some() {
        return Err((400, "provide exactly one console line or eof=true".into()));
    }
    if let Some(line) = line {
        if line.len() > 4096 || line.contains(['\r', '\n']) {
            return Err((
                400,
                "console input must be one line of at most 4096 bytes".into(),
            ));
        }
    }
    let active = state
        .run_output
        .lock()
        .map_err(|_| (500, "could not read program output state".into()))?
        .active;
    if !active {
        return Err((409, "there is no active console program".into()));
    }
    let mut input = state
        .run_stdin
        .lock()
        .map_err(|_| (500, "could not access program input".into()))?;
    let Some(stdin) = input.as_mut() else {
        return Err((409, "program input has already reached EOF".into()));
    };
    if eof {
        input.take();
    } else if let Some(line) = line {
        stdin
            .write_all(line.as_bytes())
            .and_then(|()| stdin.write_all(b"\n"))
            .and_then(|()| stdin.flush())
            .map_err(|_| (409, "program is no longer accepting console input".into()))?;
    }
    Ok((
        200,
        "application/json; charset=utf-8",
        json!({"accepted":true,"eof":eof}).to_string(),
    ))
}

fn start_editor_web_app(
    state: &EditorState,
    relative: &str,
    database_name: Option<&str>,
) -> Result<(u16, &'static str, String), (u16, String)> {
    let executable = zelyra_executable()?;
    let declared_schema =
        database_cli::load_schema(&state.root.join("main.zyl").to_string_lossy()).ok();
    let should_setup_local_schema = declared_schema.as_ref().is_some_and(|schema| {
        schema.database.is_some() && schema.backend() != zelyra_database::Backend::Postgres
    });
    let database_url = super::database_url_for_project(&state.root, database_name)
        .map_err(|_| (422, "the project environment file could not be read".into()))?;

    // Bootstrap only a URL sourced from this project's .env. An environment
    // override may point at an external service even when its URL text matches
    // .env, so it must not trigger Compose startup or automatic schema changes.
    let has_compose_file = state.root.join("docker-compose.mariadb.yml").is_file();
    let has_process_database_url_override =
        super::database_url_from_environment(database_name).is_some();
    let project_file_database_url = if has_compose_file {
        super::project_file_database_url_for_compose(
            &state.root,
            database_name,
            has_process_database_url_override,
        )
        .map_err(|_| (422, "the project environment file could not be read".into()))?
    } else {
        None
    };
    let project_host_port = if project_file_database_url.is_some() {
        super::project_database_host_port(&state.root)
            .map_err(|_| (422, "the project environment file could not be read".into()))?
    } else {
        String::new()
    };
    let compose_database_url = if has_compose_file {
        super::project_compose_database_url(
            database_url.as_deref(),
            project_file_database_url.as_deref(),
            &project_host_port,
            has_process_database_url_override,
        )
    } else {
        None
    };
    if let Some(compose_database_url) = compose_database_url {
        start_mariadb_compose(&state.root, true, true).map_err(|error| {
            let secrets = editor_secret_values(state);
            (502, redact_editor_secrets(error, &secrets))
        })?;
        // Apply a MariaDB schema only to the matched project-local service.
        // Retrying transient startup disconnects avoids launching the app
        // against a half-ready cold database.
        if should_setup_local_schema {
            run_local_schema_setup(&state.root, compose_database_url).map_err(|error| {
                let secrets = editor_secret_values(state);
                (502, redact_editor_secrets(error, &secrets))
            })?;
        }
    }

    let listener = std::net::TcpListener::bind("127.0.0.1:0")
        .map_err(|_| (500, "could not reserve a local preview port".into()))?;
    let address = listener
        .local_addr()
        .map_err(|_| (500, "could not read the local preview port".into()))?;
    drop(listener);

    let mut current = state
        .web_process
        .lock()
        .map_err(|_| (500, "could not access the local web preview".into()))?;
    if let Some(mut previous) = current.take() {
        let _ = previous.kill();
        let _ = previous.wait();
    }
    let mut command = Command::new(executable);
    command
        .arg("serve")
        .arg(relative)
        .arg(address.to_string())
        .current_dir(&state.root)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let env_path = state.root.join(".env");
    if let Ok(content) = fs::read_to_string(&env_path) {
        for line in content.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let line = line.strip_prefix("export ").unwrap_or(line);
            if let Some((key, value)) = line.split_once('=') {
                let key = key.trim();
                let value = value.trim().trim_matches('"').trim_matches('\'');
                if !key.is_empty() && env::var(key).is_err() {
                    command.env(key, value);
                }
            }
        }
    }
    if let Some(database_url) = database_url {
        command.env("DATABASE_URL", &database_url);
        if let Some(database_name) = database_name {
            command.env(database_url_environment_name(database_name), &database_url);
        }
    }
    let mut child = command
        .spawn()
        .map_err(|_| (500, "could not start the local web application".into()))?;

    let stdout = child
        .stdout
        .take()
        .ok_or((500, "could not capture web application output".into()))?;
    let stderr = child
        .stderr
        .take()
        .ok_or((500, "could not capture web application errors".into()))?;
    let secrets = editor_secret_values(state);
    let stdout_reader = read_editor_output(
        stdout,
        state.clone(),
        "preview.stdout",
        "info",
        secrets.clone(),
        None,
    );
    let stderr_reader = read_editor_output(
        stderr,
        state.clone(),
        "preview.stderr",
        "error",
        secrets.clone(),
        None,
    );
    let started = std::time::Instant::now();

    let preview_url = format!("http://{address}");
    let ready_by = std::time::Instant::now() + EDITOR_WEB_APP_STARTUP_TIMEOUT;
    loop {
        if let Some(status) = child
            .try_wait()
            .map_err(|_| (500, "could not read the web application status".into()))?
        {
            let (stdout_bytes, stdout_truncated) = collect_editor_output(stdout_reader);
            let (stderr_bytes, stderr_truncated) = collect_editor_output(stderr_reader);
            let secrets = editor_secret_values(state);
            let stdout = redact_editor_secrets(
                String::from_utf8_lossy(&stdout_bytes).into_owned(),
                &secrets,
            );
            let mut stderr = redact_editor_secrets(
                String::from_utf8_lossy(&stderr_bytes).into_owned(),
                &secrets,
            );
            if stderr.contains("E-DB-PRECISION")
                || stderr.contains("could not verify declared Decimal/Money/UInt storage")
                || stderr.contains("fixed-point storage")
                || stderr.to_ascii_lowercase().contains("connection refused")
            {
                stderr.push_str("\n\nHinweis: Die MariaDB-Datenbank ist nicht erreichbar oder das Datenbankschema wurde noch nicht eingerichtet.\nFühre im Projektverzeichnis `zelyra setup . --all` oder `zelyra db apply main.zyl` aus, oder starte den MariaDB-Dienst.");
            }
            return Ok((
                200,
                "application/json; charset=utf-8",
                json!({
                    "success": false,
                    "webApp": false,
                    "exitCode": status.code(),
                    "durationMs": started.elapsed().as_millis(),
                    "stdout": stdout,
                    "stderr": stderr,
                    "truncated": stdout_truncated || stderr_truncated,
                })
                .to_string(),
            ));
        }
        if TcpStream::connect_timeout(&address, Duration::from_millis(100)).is_ok() {
            *current = Some(child);
            state.events.publish(json!({
                "schema":1,"kind":"preview.changed",
                "document":{"path":relative,"version":null},
                "workspaceRevision":state.events.revision(),
                "payload":{"running":true,"url":preview_url}
            }));
            return Ok((
                200,
                "application/json; charset=utf-8",
                json!({
                    "success": true,
                    "webApp": true,
                    "webUrl": preview_url,
                    "stdout": "",
                    "stderr": "",
                    "durationMs": started.elapsed().as_millis(),
                    "truncated": false,
                })
                .to_string(),
            ));
        }
        if std::time::Instant::now() >= ready_by {
            let _ = child.kill();
            let _ = child.wait();
            let (stdout_bytes, stdout_truncated) = collect_editor_output(stdout_reader);
            let (stderr_bytes, stderr_truncated) = collect_editor_output(stderr_reader);
            let secrets = editor_secret_values(state);
            let stdout = redact_editor_secrets(
                String::from_utf8_lossy(&stdout_bytes).into_owned(),
                &secrets,
            );
            let mut stderr = redact_editor_secrets(
                String::from_utf8_lossy(&stderr_bytes).into_owned(),
                &secrets,
            );
            if stderr.is_empty() {
                stderr = format!(
                    "Web application did not become ready within {} seconds; check project and database configuration.",
                    EDITOR_WEB_APP_STARTUP_TIMEOUT.as_secs()
                );
            }
            if stderr.contains("E-DB-PRECISION")
                || stderr.contains("could not verify declared Decimal/Money/UInt storage")
                || stderr.contains("fixed-point storage")
                || stderr.to_ascii_lowercase().contains("connection refused")
                || stderr.contains("Web application did not become ready within ")
            {
                stderr.push_str("\n\nHinweis: Die MariaDB-Datenbank ist nicht erreichbar oder das Datenbankschema wurde noch nicht eingerichtet.\nFühre im Projektverzeichnis `zelyra setup . --all` oder `zelyra db apply main.zyl` aus, oder starte den MariaDB-Dienst.");
            }
            return Ok((
                200,
                "application/json; charset=utf-8",
                json!({
                    "success": false,
                    "webApp": false,
                    "timedOut": true,
                    "exitCode": None::<i32>,
                    "durationMs": started.elapsed().as_millis(),
                    "stdout": stdout,
                    "stderr": stderr,
                    "truncated": stdout_truncated || stderr_truncated,
                })
                .to_string(),
            ));
        }
        thread::sleep(Duration::from_millis(50));
    }
}

fn stop_editor_web_app(state: &EditorState) -> Result<(u16, &'static str, String), (u16, String)> {
    let mut current = state
        .web_process
        .lock()
        .map_err(|_| (500, "could not access the local web preview".into()))?;
    let stopped = if let Some(mut child) = current.take() {
        if child.try_wait().ok().flatten().is_none() {
            let _ = child.kill();
        }
        let _ = child.wait();
        true
    } else {
        false
    };
    if stopped {
        state.events.publish(json!({
            "schema":1,"kind":"preview.changed",
            "document":{"path":"main.zyl","version":null},
            "workspaceRevision":state.events.revision(),
            "payload":{"running":false}
        }));
    }
    Ok((
        200,
        "application/json; charset=utf-8",
        json!({"success": true, "stopped": stopped}).to_string(),
    ))
}

fn read_editor_output<R: Read + Send + 'static>(
    mut reader: R,
    state: EditorState,
    source: &'static str,
    level: &'static str,
    secrets: Vec<String>,
    live_console_output: Option<Arc<std::sync::Mutex<EditorRunOutput>>>,
) -> std::sync::mpsc::Receiver<(Vec<u8>, bool)> {
    let (sender, receiver) = std::sync::mpsc::channel();
    thread::spawn(move || {
        const OUTPUT_LIMIT: usize = 65_536;
        let mut captured = Vec::new();
        let mut buffer = [0_u8; 8192];
        let mut log_pending = Vec::new();
        let mut truncated = false;
        loop {
            match reader.read(&mut buffer) {
                Ok(0) | Err(_) => break,
                Ok(count) => {
                    if let Some(output) = &live_console_output {
                        if let Ok(mut output) = output.lock() {
                            const LIVE_OUTPUT_LIMIT: usize = 65_536;
                            if output.text.len() < LIVE_OUTPUT_LIMIT {
                                output
                                    .text
                                    .push_str(&String::from_utf8_lossy(&buffer[..count]));
                                if output.text.len() > LIVE_OUTPUT_LIMIT {
                                    let mut boundary = LIVE_OUTPUT_LIMIT;
                                    while !output.text.is_char_boundary(boundary) {
                                        boundary -= 1;
                                    }
                                    output.text.truncate(boundary);
                                }
                            }
                        }
                    }
                    let remaining = OUTPUT_LIMIT.saturating_sub(captured.len());
                    let retained = count.min(remaining);
                    captured.extend_from_slice(&buffer[..retained]);
                    truncated |= retained < count;
                    log_pending.extend_from_slice(&buffer[..count]);
                    while let Some(newline) = log_pending.iter().position(|byte| *byte == b'\n') {
                        let line = log_pending.drain(..=newline).collect::<Vec<_>>();
                        log_editor_output(&state, source, level, &line, &secrets);
                    }
                    while log_pending.len() > 65_536 {
                        let line = log_pending.drain(..65_536).collect::<Vec<_>>();
                        log_editor_output(&state, source, level, &line, &secrets);
                    }
                }
            }
        }
        if !log_pending.is_empty() {
            log_editor_output(&state, source, level, &log_pending, &secrets);
        }
        let _ = sender.send((captured, truncated));
    });
    receiver
}

fn log_editor_output(
    state: &EditorState,
    source: &str,
    level: &str,
    bytes: &[u8],
    secrets: &[String],
) {
    let message = redact_editor_secrets(String::from_utf8_lossy(bytes).into_owned(), secrets);
    append_editor_log(state, level, source, message.trim_end_matches(['\r', '\n']));
}

fn append_editor_log(state: &EditorState, level: &str, source: &str, message: &str) {
    let Some(path) = editor_log_path(state) else {
        return;
    };
    let Some(parent) = path.parent() else { return };
    if fs::create_dir_all(parent).is_err() {
        return;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if fs::set_permissions(parent, fs::Permissions::from_mode(0o700)).is_err() {
            return;
        }
    }
    const MAX_LOG_BYTES: u64 = 5 * 1024 * 1024;
    let backup = path.with_extension("jsonl.1");
    if fs::metadata(&path).is_ok_and(|metadata| metadata.len() > MAX_LOG_BYTES) {
        let _ = fs::remove_file(&backup);
        let _ = fs::rename(&path, &backup);
    }
    let timestamp_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis())
        .unwrap_or_default();
    let mut record = json!({
        "timestamp_ms": timestamp_ms,
        "level": level,
        "source": source,
        "message": message,
    })
    .to_string();
    record.push('\n');
    let mut options = fs::OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    if let Ok(mut file) = options.open(path) {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = file.set_permissions(fs::Permissions::from_mode(0o600));
        }
        let _ = file.write_all(record.as_bytes());
    }
}

fn editor_log_path(state: &EditorState) -> Option<PathBuf> {
    let base = if cfg!(windows) {
        env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)?
            .join("Zelyra")
            .join("Logs")
    } else if cfg!(target_os = "macos") {
        env::var_os("HOME")
            .map(PathBuf::from)?
            .join("Library")
            .join("Logs")
            .join("Zelyra")
    } else {
        env::var_os("XDG_STATE_HOME")
            .map(PathBuf::from)
            .or_else(|| {
                env::var_os("HOME")
                    .map(PathBuf::from)
                    .map(|home| home.join(".local").join("state"))
            })?
            .join("zelyra")
            .join("logs")
    };
    let digest = Sha256::digest(state.root.to_string_lossy().as_bytes());
    let digest = format!("{digest:x}");
    Some(base.join(format!("studio-{}.jsonl", &digest[..16])))
}

fn editor_logs_response(state: &EditorState) -> Result<(u16, &'static str, String), (u16, String)> {
    let Some(path) = editor_log_path(state) else {
        return Ok((
            200,
            "application/json; charset=utf-8",
            json!({"records": []}).to_string(),
        ));
    };
    let contents = match fs::read_to_string(path) {
        Ok(contents) => contents,
        Err(error) if error.kind() == io::ErrorKind::NotFound => String::new(),
        Err(_) => return Err((500, "could not read local Studio logs".into())),
    };
    if contents.len() > 6 * 1024 * 1024 {
        return Err((413, "local Studio log file exceeds the read limit".into()));
    }
    let mut lines = contents.lines().collect::<Vec<_>>();
    if lines.len() > 500 {
        lines.drain(..lines.len() - 500);
    }
    let records = lines
        .into_iter()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .collect::<Vec<_>>();
    Ok((
        200,
        "application/json; charset=utf-8",
        json!({"records": records}).to_string(),
    ))
}

fn collect_editor_output(receiver: std::sync::mpsc::Receiver<(Vec<u8>, bool)>) -> (Vec<u8>, bool) {
    receiver
        .recv_timeout(Duration::from_secs(2))
        .unwrap_or_else(|_| (Vec::new(), true))
}

fn editor_secret_values(state: &EditorState) -> Vec<String> {
    let is_secret_key = |key: &str| {
        let key = key.to_ascii_uppercase();
        [
            "PASSWORD",
            "SECRET",
            "TOKEN",
            "API_KEY",
            "DATABASE_URL",
            "PRIVATE_KEY",
            "CREDENTIAL",
        ]
        .iter()
        .any(|marker| key.contains(marker))
    };
    let mut secrets = env::vars_os()
        .filter_map(|(key, value)| {
            let key = key.to_string_lossy();
            is_secret_key(&key).then(|| value.to_string_lossy().into_owned())
        })
        .filter(|value| !value.is_empty())
        .collect::<Vec<_>>();
    if let Ok(contents) = fs::read_to_string(state.root.join(".env")) {
        if contents.len() <= 256 * 1024 {
            secrets.extend(contents.lines().filter_map(|line| {
                let (key, value) = line.split_once('=')?;
                if !is_secret_key(key.trim()) {
                    return None;
                }
                let value = value.trim().trim_matches(['"', '\'']).to_owned();
                (!value.is_empty()).then_some(value)
            }));
        }
    }
    secrets.sort_by_key(|value| std::cmp::Reverse(value.len()));
    secrets.dedup();
    secrets
}

fn redact_editor_secrets(mut output: String, secrets: &[String]) -> String {
    for secret in secrets {
        output = output.replace(secret, "[redacted]");
    }
    output
}

fn byte_to_utf16(source: &str, byte_offset: usize) -> usize {
    let mut boundary = byte_offset.min(source.len());
    while !source.is_char_boundary(boundary) {
        boundary = boundary.saturating_sub(1);
    }
    source[..boundary].encode_utf16().count()
}

fn format_editor_file(
    state: &EditorState,
    value: &Value,
) -> Result<(u16, &'static str, String), (u16, String)> {
    let relative = value
        .get("path")
        .and_then(Value::as_str)
        .ok_or((400, "path is required".into()))?;
    if !relative.ends_with(".zyl") {
        return Err((400, "only .zyl files can be formatted".into()));
    }
    let path = safe_editor_path(&state.root, relative, false)?;
    let source = fs::read_to_string(&path).map_err(|_| (415, "file is not UTF-8 text".into()))?;
    let base_hash = value
        .get("baseHash")
        .and_then(Value::as_str)
        .ok_or((400, "baseHash is required".into()))?;
    if content_hash(source.as_bytes()) != base_hash {
        return Err((
            409,
            "file changed on disk since it was opened; reload it before formatting".into(),
        ));
    }
    let tokens = lex(&source).map_err(|error| (422, format!("E-LEX-001: {}", error.message)))?;
    parse(&tokens).map_err(|error| (422, format!("E-PARSE-001: {}", error.message)))?;
    let formatted = format_source(&source, &tokens);
    if formatted != source {
        fs::write(&path, formatted.as_bytes())
            .map_err(|_| (500, "could not write formatted file".into()))?;
    }
    let hash = content_hash(formatted.as_bytes());
    Ok((
        200,
        "application/json; charset=utf-8",
        json!({"path": relative, "content": formatted, "hash": hash}).to_string(),
    ))
}

fn content_hash(contents: &[u8]) -> String {
    let digest = Sha256::digest(contents);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn read_editor_request(stream: &mut TcpStream) -> io::Result<String> {
    const HEADER_LIMIT: usize = 64 * 1024;
    const BODY_LIMIT: usize = 1024 * 1024;
    let mut bytes = Vec::new();
    let mut chunk = [0_u8; 8192];
    let (header_end, body_len) = loop {
        let count = stream.read(&mut chunk)?;
        if count == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "incomplete HTTP request",
            ));
        }
        bytes.extend_from_slice(&chunk[..count]);
        let Some(end) = bytes.windows(4).position(|window| window == b"\r\n\r\n") else {
            if bytes.len() > HEADER_LIMIT {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "HTTP headers exceed the size limit",
                ));
            }
            continue;
        };
        if end > HEADER_LIMIT {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "HTTP headers exceed the size limit",
            ));
        }
        let headers = std::str::from_utf8(&bytes[..end]).map_err(|_| {
            io::Error::new(io::ErrorKind::InvalidData, "HTTP headers are not UTF-8")
        })?;
        let mut body_len = 0_usize;
        let mut transfer_encoding = false;
        for line in headers.split("\r\n").skip(1) {
            let Some((name, value)) = line.split_once(':') else {
                continue;
            };
            if name.eq_ignore_ascii_case("content-length") {
                body_len = value.trim().parse().map_err(|_| {
                    io::Error::new(io::ErrorKind::InvalidData, "invalid Content-Length")
                })?;
            }
            if name.eq_ignore_ascii_case("transfer-encoding") {
                transfer_encoding = true;
            }
        }
        if transfer_encoding {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Transfer-Encoding is unsupported",
            ));
        }
        if body_len > BODY_LIMIT {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "request body exceeds the 1 MiB limit",
            ));
        }
        break (end + 4, body_len);
    };
    let expected = header_end + body_len;
    while bytes.len() < expected {
        let count = stream.read(&mut chunk)?;
        if count == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "incomplete HTTP request body",
            ));
        }
        bytes.extend_from_slice(&chunk[..count]);
    }
    bytes.truncate(expected);
    String::from_utf8(bytes)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "HTTP request is not UTF-8"))
}

fn write_editor_response(
    stream: &mut TcpStream,
    status: u16,
    content_type: &str,
    body: &str,
) -> io::Result<()> {
    write_editor_response_bytes(stream, status, content_type, body.as_bytes())
}

fn write_editor_response_bytes(
    stream: &mut TcpStream,
    status: u16,
    content_type: &str,
    body: &[u8],
) -> io::Result<()> {
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        409 => "Conflict",
        413 => "Payload Too Large",
        415 => "Unsupported Media Type",
        501 => "Not Implemented",
        502 => "Bad Gateway",
        422 => "Unprocessable Content",
        _ => "Internal Server Error",
    };
    let csp = "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; connect-src 'self' blob:; img-src 'self' data:; font-src 'self'; frame-src blob:; object-src 'none'; base-uri 'none'; frame-ancestors 'none'; form-action 'none'";
    write!(stream, "HTTP/1.1 {status} {reason}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\nCross-Origin-Resource-Policy: same-origin\r\nX-Frame-Options: DENY\r\nContent-Security-Policy: {csp}\r\n\r\n", body.len())?;
    stream.write_all(body)?;
    stream.flush()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_DIRECTORY: AtomicU64 = AtomicU64::new(0);

    #[test]
    fn editor_connection_limit_uses_atomic_compare_exchange() {
        let active = AtomicUsize::new(EDITOR_MAX_CONNECTIONS - 1);
        assert!(acquire_editor_connection(&active));
        assert_eq!(active.load(Ordering::Acquire), EDITOR_MAX_CONNECTIONS);
        assert!(!acquire_editor_connection(&active));
        assert_eq!(active.load(Ordering::Acquire), EDITOR_MAX_CONNECTIONS);
    }

    #[test]
    fn browser_disconnects_are_not_reported_as_studio_request_failures() {
        for kind in [
            std::io::ErrorKind::BrokenPipe,
            std::io::ErrorKind::ConnectionReset,
            std::io::ErrorKind::ConnectionAborted,
        ] {
            assert!(is_expected_editor_disconnect(&std::io::Error::from(kind)));
        }
        assert!(!is_expected_editor_disconnect(&std::io::Error::from(
            std::io::ErrorKind::PermissionDenied
        )));
    }

    #[test]
    fn event_stream_requires_session_and_rejects_foreign_origin() {
        let state = project();
        let path = "/__zelyra/editor/api/events";
        assert_eq!(
            authorize_editor_event_request(&request("GET", path, &[]), &state),
            Err((403, "invalid editor session"))
        );
        assert_eq!(
            authorize_editor_event_request(
                &request(
                    "GET",
                    path,
                    &[
                        ("x-zelyra-editor-token", "local-session-token"),
                        ("origin", "https://attacker.invalid"),
                    ]
                ),
                &state
            ),
            Err((403, "event stream must come from the editor origin"))
        );
        assert_eq!(
            authorize_editor_event_request(
                &request(
                    "GET",
                    path,
                    &[
                        ("x-zelyra-editor-token", "local-session-token"),
                        ("sec-fetch-site", "cross-site"),
                    ]
                ),
                &state
            ),
            Err((403, "event stream must come from the editor origin"))
        );
        assert!(authorize_editor_event_request(
            &request(
                "GET",
                path,
                &[
                    ("x-zelyra-editor-token", "local-session-token"),
                    ("origin", "http://127.0.0.1:4177"),
                    ("sec-fetch-site", "same-origin"),
                ]
            ),
            &state
        )
        .is_ok());
        let active = AtomicUsize::new(EDITOR_MAX_EVENT_STREAMS);
        assert!(!acquire_editor_connection_limit(
            &active,
            EDITOR_MAX_EVENT_STREAMS
        ));
        fs::remove_dir_all(state.root.clone()).unwrap();
    }

    #[test]
    fn project_map_resolves_views_across_modules_and_lists_table_views() {
        let state = project();
        fs::create_dir_all(state.root.join("src")).expect("create module directory");
        fs::write(
            state.root.join("src/layout.zyl"),
            r#"pub view SharedLayout {
    html {
        <!doctype html>
        <html><body><slot /></body></html>
    }
}
"#,
        )
        .expect("write shared layout");
        fs::write(
            state.root.join("main.zyl"),
            r#"import "src/layout.zyl" as ui
database main {
    engine: mariadb
}

table customers {
    id: Id primary auto
    name: String(80) required
}

page "/" {
    view: SharedLayout
    html { <h1>Home</h1> }
}

struct Summary {
    name: String
}

tableview SummaryView {
    source sql<Summary[]> { SELECT name FROM customers }
    columns { name }
}

crud SummaryResource -> customers {
    layout: SharedLayout
    list { name }
}

fn main() {}
"#,
        )
        .expect("write entry source");

        let entry = state.root.join("main.zyl");
        project::load(&entry.to_string_lossy()).expect("test project should load");
        let (_, _, body) = editor_project_map(&state, &json!({})).expect("build project map");
        let map: Value = serde_json::from_str(&body).expect("parse project map JSON");
        assert_eq!(map["incomplete"], false);
        assert_eq!(map["issues"], json!([]));
        assert!(map["nodes"]
            .as_array()
            .expect("nodes")
            .iter()
            .any(|node| { node["kind"] == "tableview" && node["label"] == "SummaryView" }));
        assert!(map["edges"].as_array().expect("edges").iter().any(|edge| {
            edge["from"] == "page:main.zyl:/"
                && edge["to"] == "view:src/layout.zyl:SharedLayout"
                && edge["label"] == "uses view"
        }));
        assert!(map["edges"].as_array().expect("edges").iter().any(|edge| {
            edge["from"] == "crud:main.zyl:SummaryResource"
                && edge["to"] == "view:src/layout.zyl:SharedLayout"
                && edge["label"] == "uses view"
        }));

        fs::write(
            state.root.join("main.zyl"),
            r#"page "/broken" {
    view: MissingLayout
    html { <h1>Missing view</h1> }
}
fn main() {}
"#,
        )
        .expect("write unresolved-view fixture");
        let (_, _, body) =
            editor_project_map(&state, &json!({})).expect("build incomplete project map");
        let incomplete: Value = serde_json::from_str(&body).expect("parse project map JSON");
        assert_eq!(incomplete["incomplete"], true);
        assert!(incomplete["issues"]
            .as_array()
            .expect("issues")
            .contains(&json!("view.unresolved")));
        let _ = fs::remove_dir_all(state.root.clone());
    }

    #[test]
    fn project_map_links_sql_tables_and_structs_and_reports_compiler_nullability() {
        let state = project();
        let source = "database main { engine: mariadb }\ntable items { id: Id primary auto name: String? }\nstruct ItemRow { id: Id name: String? }\ntableview Items { source sql<ItemRow[]> { SELECT id, name FROM items } columns { id name } }\ntableview ItemsAgain { source sql<ItemRow[]> { SELECT id, name FROM items } columns { id name } }\n";
        fs::write(state.root.join("main.zyl"), source).unwrap();
        let changed = source.replace("name: String? }\ntableview", "name: String }\ntableview");
        let (_, _, body) = editor_project_map(
            &state,
            &json!({
                "path":"main.zyl","source":changed,"version":9
            }),
        )
        .unwrap();
        let map: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(map["version"], 9);
        let table_node = map["nodes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|node| node["kind"] == "table" && node["label"] == "items")
            .expect("declared table node");
        assert_eq!(table_node["columns"], json!(["id", "name"]));
        assert_eq!(table_node["editable_fields"], json!(["name"]));
        let edges = map["edges"].as_array().unwrap();
        assert!(
            edges
                .iter()
                .any(|edge| edge["from"] == "table:main.zyl:items"
                    && edge["to"] == "sql:tableview:main.zyl:Items"),
            "{edges:?}"
        );
        assert!(
            edges
                .iter()
                .any(|edge| edge["from"] == "table:main.zyl:items"
                    && edge["to"] == "sql:tableview:main.zyl:ItemsAgain"),
            "{edges:?}"
        );
        assert!(
            edges
                .iter()
                .any(|edge| edge["from"] == "struct:main.zyl:ItemRow"
                    && edge["to"] == "tableview:main.zyl:Items"),
            "{edges:?}"
        );
        assert!(map["nullabilityRadar"]
            .as_array()
            .unwrap()
            .iter()
            .any(|warning| warning["code"] == "E-SQL-004"));
        assert_eq!(
            fs::read_to_string(state.root.join("main.zyl")).unwrap(),
            source
        );
        fs::remove_dir_all(state.root.clone()).unwrap();
    }

    #[test]
    fn project_map_tracks_cross_file_table_consumers_in_unsaved_module() {
        let state = project();
        fs::create_dir_all(state.root.join("src")).unwrap();
        fs::write(
            state.root.join("main.zyl"),
            "import \"src/report.zyl\" as report\nfn main() {}\n",
        )
        .unwrap();
        fs::write(state.root.join("src/data.zyl"),
            "database main { engine: mariadb }\ntable items { id: Id primary auto name: String required }\n").unwrap();
        let saved = "import \"src/data.zyl\" as data\nstruct ItemRow { id: Id name: String }\ntableview Items { source sql<ItemRow[]> { SELECT id, name FROM items } columns { id name } }\n";
        fs::write(state.root.join("src/report.zyl"), saved).unwrap();
        let unsaved = format!("{saved}tableview ItemsAgain {{ source sql<ItemRow[]> {{ SELECT id, name FROM items }} columns {{ id name }} }}\n");
        let (_, _, body) = editor_project_map(
            &state,
            &json!({
                "path":"src/report.zyl","source":unsaved,"version":3
            }),
        )
        .unwrap();
        let map: Value = serde_json::from_str(&body).unwrap();
        let edges = map["edges"].as_array().unwrap();
        for view in ["Items", "ItemsAgain"] {
            assert!(
                edges
                    .iter()
                    .any(|edge| edge["from"] == "table:src/data.zyl:items"
                        && edge["to"] == format!("sql:tableview:src/report.zyl:{view}")),
                "{edges:?}"
            );
        }
        assert_eq!(
            fs::read_to_string(state.root.join("src/report.zyl")).unwrap(),
            saved
        );
        fs::remove_dir_all(state.root.clone()).unwrap();
    }

    fn project() -> EditorState {
        let directory = std::env::temp_dir().join(format!(
            "zelyra-editor-{}-{}",
            std::process::id(),
            NEXT_DIRECTORY.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&directory).expect("create editor test project");
        fs::write(directory.join("zelyra.toml"), "name = \"editor-test\"\n")
            .expect("write project config");
        fs::write(directory.join("main.zyl"), "fn main() {}\n").expect("write entry source");
        EditorState {
            root: directory.canonicalize().expect("canonical project root"),
            token: "local-session-token".into(),
            authority: "127.0.0.1:4177".into(),
            web_process: Arc::new(std::sync::Mutex::new(None)),
            events: Arc::new(EventHub::default()),
            active_event_streams: Arc::new(AtomicUsize::new(0)),
            active_runs: Arc::new(AtomicUsize::new(0)),
            run_cancel: Arc::new(AtomicBool::new(false)),
            run_stdin: Arc::new(std::sync::Mutex::new(None)),
            run_output: Arc::new(std::sync::Mutex::new(EditorRunOutput::default())),
            terminal: Arc::new(std::sync::Mutex::new(editor_terminal::Session::default())),
            module_settings_write_lock: Arc::new(std::sync::Mutex::new(())),
        }
    }

    #[test]
    fn studio_business_model_is_deterministic_read_only_and_redacts_sensitive_text() {
        let state = project();
        fs::write(
            state.root.join("main.zyl"),
            r#"
table purchase_orders {
    id: Id primary auto
    created_by: Id required
    contact: String(120) required @pii @redact
    access_token: String(128) required @secret default "secret-canary-value"
    status: String(24) default "draft"
    states status {
        draft -> submitted
        submitted -> approved requires role("approver"), four_eyes(created_by) when contact != "" : "private guard message"
        approved -> final
    }
}

fn notify_approved() { print("private hook body") }
workflow PurchaseApproval on purchase_orders.status {
    after 72h in submitted -> notify_approved
    on enter approved { notify_approved() }
}
fn main() {}
"#,
        )
        .unwrap();

        let (_, _, first_body) = editor_business_model::inspect(&state, &json!({})).unwrap();
        let (_, _, second_body) = editor_business_model::inspect(&state, &json!({})).unwrap();
        assert_eq!(first_body, second_body);
        let model: Value = serde_json::from_str(&first_body).unwrap();
        assert_eq!(model["schema_version"], 1);
        assert_eq!(model["status"], "valid");
        assert_eq!(model["summary"]["tables"], 1);
        assert_eq!(model["summary"]["classified_fields"], 2);
        assert_eq!(model["tables"][0]["name"], "purchase_orders");
        assert_eq!(model["tables"][0]["state_machines"][0]["initial"], "draft");
        let guarded_transition = model["tables"][0]["state_machines"][0]["transitions"]
            .as_array()
            .unwrap()
            .iter()
            .find(|transition| transition["from"] == "submitted")
            .unwrap();
        assert_eq!(guarded_transition["required_roles"][0], "approver");
        assert_eq!(guarded_transition["four_eyes"], true);
        assert_eq!(model["workflows"][0]["timers"][0]["after_seconds"], 259_200);
        assert_eq!(model["source_data_included"], false);
        for private_text in [
            "secret-canary-value",
            "private guard message",
            "private hook body",
        ] {
            assert!(!first_body.contains(private_text));
        }

        fs::write(state.root.join("main.zyl"), "fn main( {\n").unwrap();
        let error = editor_business_model::inspect(&state, &json!({})).unwrap_err();
        assert_eq!(error.0, 422);
        fs::remove_dir_all(state.root.clone()).unwrap();
    }

    #[test]
    fn pdf_preview_renders_real_bytes_from_unsaved_view_without_running_main() {
        let state = project();
        let disk =
            "view InvoicePrint { html { <h1>Disk {number}</h1> } } fn main() { assert(false) }";
        let overlay =
            "view InvoicePrint { html { <h1>Overlay {number}</h1> } } fn main() { assert(false) }";
        fs::write(state.root.join("main.zyl"), disk).unwrap();
        let request = json!({"view":"InvoicePrint","record":{"number":"R-104"},"path":"main.zyl","source":overlay});
        let (_, _, body) = editor_pdf::render(&state, &request).unwrap();
        let response: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(response["mimeType"], "application/pdf");
        assert!(response["bytes"].as_u64().unwrap() > 500);
        assert!(response["base64"].as_str().unwrap().starts_with("JVBERi0"));
        assert_eq!(
            fs::read_to_string(state.root.join("main.zyl")).unwrap(),
            disk
        );
        let (_, _, disk_body) = editor_pdf::render(
            &state,
            &json!({"view":"InvoicePrint","record":{"number":"R-104"}}),
        )
        .unwrap();
        assert_ne!(body, disk_body);
    }

    #[test]
    fn pdf_preview_rejects_invalid_data_unknown_views_and_escaping_paths() {
        let state = project();
        fs::write(
            state.root.join("main.zyl"),
            "view Receipt { html { <h1>Receipt</h1> } }",
        )
        .unwrap();
        assert_eq!(
            editor_pdf::render(&state, &json!({"view":"Receipt","record":[]}))
                .unwrap_err()
                .0,
            400
        );
        assert_eq!(
            editor_pdf::render(&state, &json!({"view":"Other","record":{}}))
                .unwrap_err()
                .0,
            404
        );
        assert!(editor_pdf::render(
            &state,
            &json!({"view":"Receipt","record":{},"path":"../outside.zyl","source":""})
        )
        .is_err());
    }

    #[test]
    fn pdf_preview_api_requires_session_and_same_origin() {
        let state = project();
        let list = request("GET", "/__zelyra/editor/api/pdf-views", &[]);
        assert_eq!(editor_response(&list, &state).unwrap_err().0, 403);
        let render = request(
            "POST",
            "/__zelyra/editor/api/pdf-render",
            &[
                ("x-zelyra-editor-token", state.token.as_str()),
                ("origin", "http://example.test"),
            ],
        );
        assert_eq!(editor_response(&render, &state).unwrap_err().0, 403);
    }

    #[test]
    fn studio_business_model_api_requires_session_and_omits_private_values() {
        let state = project();
        fs::write(
            state.root.join("main.zyl"),
            "table customers { id: Id primary auto email: Email required @pii token: String(80) required @secret default \"private-value-canary\" }\nfn main() {}\n",
        )
        .unwrap();
        let path = "/__zelyra/editor/api/business-model";
        assert_eq!(
            editor_response(&request("GET", path, &[]), &state)
                .unwrap_err()
                .0,
            403
        );

        let authorized = request(
            "GET",
            path,
            &[("x-zelyra-editor-token", state.token.as_str())],
        );
        let (_, content_type, body) = editor_response(&authorized, &state).unwrap();
        assert!(content_type.starts_with("application/json"));
        let model: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(model["status"], "valid");
        assert_eq!(model["tables"][0]["privacy_fields"][1]["privacy"], "secret");
        assert!(!body.contains("private-value-canary"));

        fs::write(state.root.join("main.zyl"), "fn main( {\n").unwrap();
        let invalid = request(
            "GET",
            path,
            &[("x-zelyra-editor-token", state.token.as_str())],
        );
        assert_eq!(editor_response(&invalid, &state).unwrap_err().0, 422);
        fs::remove_dir_all(state.root.clone()).unwrap();
    }

    #[test]
    fn canvas_uses_compiled_unsaved_page_without_running_project_code() {
        let state = project();
        let disk = "page \"/\" { html { <main>Disk</main> } } fn main() { assert(false) }\n";
        fs::write(state.root.join("main.zyl"), disk).unwrap();
        fs::write(
            state.root.join("zelyra.theme.css"),
            ":where(html[data-z-ui]) { --z-color-primary: #23654f; }\n",
        )
        .unwrap();
        let source =
            "page \"/\" { html { <main><h1>Unsaved</h1></main> } } fn main() { assert(false) }\n";
        let (_, _, body) = editor_canvas::render(
            &state,
            &json!({
                "path":"main.zyl","source":source,"version":7,
                "kind":"page","name":"/","sample":{}
            }),
        )
        .unwrap();
        let result: Value = serde_json::from_str(&body).unwrap();
        assert!(result["html"].as_str().unwrap().contains("Unsaved"));
        assert!(!result["html"].as_str().unwrap().contains("Disk"));
        assert!(result["stylesheet"]
            .as_str()
            .unwrap()
            .contains("--z-color-primary"));
        assert!(result["theme"].as_str().unwrap().contains("#23654f"));
        assert_eq!(result["sampleOnly"], true);
        assert_eq!(result["scriptsExecuted"], false);
        assert_eq!(result["source"]["path"], "main.zyl");
        assert_eq!(
            fs::read_to_string(state.root.join("main.zyl")).unwrap(),
            disk
        );
        fs::remove_dir_all(state.root.clone()).unwrap();
    }

    #[test]
    fn canvas_rejects_unknown_views_and_excessive_sample_rows() {
        let state = project();
        fs::write(
            state.root.join("main.zyl"),
            "page \"/\" { html { <h1>Hello</h1> } }\n",
        )
        .unwrap();
        assert_eq!(
            editor_canvas::render(
                &state,
                &json!({
                    "kind":"view","name":"Missing","sample":{}
                })
            )
            .unwrap_err()
            .0,
            404
        );
        let rows = (0..101)
            .map(|index| json!({"name":index}))
            .collect::<Vec<_>>();
        assert_eq!(
            editor_canvas::render(
                &state,
                &json!({
                    "kind":"page","name":"/","sample":{"items":rows}
                })
            )
            .unwrap_err()
            .0,
            413
        );
        assert_eq!(
            editor_canvas::render(
                &state,
                &json!({
                    "path":"../outside.zyl","source":"","kind":"page","name":"/","sample":{}
                })
            )
            .unwrap_err()
            .0,
            400
        );
        fs::remove_dir_all(state.root.clone()).unwrap();
    }

    #[test]
    fn canvas_lists_views_and_escapes_explicit_sample_values() {
        let state = project();
        fs::write(state.root.join("main.zyl"),
            "component Banner { html { <aside><slot /></aside> } }\nview Shell { html { <html><body><main><Banner><slot /></Banner></main></body></html> } }\npage \"/reports/{id}\" { view: Shell input { term: String } html { <h1>{term}</h1> } }\n").unwrap();
        let (_, _, list_body) = editor_canvas::list(&state, &json!({})).unwrap();
        let entries: Value = serde_json::from_str(&list_body).unwrap();
        assert_eq!(entries["success"], true);
        assert!(entries["entries"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry["kind"] == "page" && entry["name"] == "/reports/{id}"));
        assert!(entries["entries"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry["kind"] == "view" && entry["name"] == "Shell"));
        let (_, _, body) = editor_canvas::render(
            &state,
            &json!({
                "kind":"page","name":"/reports/{id}","sample":{"term":"<Acme & Co>"}
            }),
        )
        .unwrap();
        let rendered: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(rendered["components"][0]["name"], "Banner");
        assert_eq!(rendered["components"][0]["source"]["path"], "main.zyl");
        assert_eq!(rendered["components"][0]["uses"][0]["path"], "main.zyl");
        assert_eq!(rendered["components"][0]["uses"][0]["line"], 2);
        assert!(
            rendered["components"][0]["uses"][0]["column"]
                .as_u64()
                .unwrap()
                > 1
        );
        assert!(rendered["html"]
            .as_str()
            .unwrap()
            .contains("&lt;Acme &amp; Co&gt;"));
        assert!(rendered["html"].as_str().unwrap().contains("<main>"));
        assert!(!rendered["html"].as_str().unwrap().contains("<Acme & Co>"));
        fs::remove_dir_all(state.root.clone()).unwrap();
    }

    #[test]
    fn outbox_api_requires_session_origin_and_explicit_confirmation() {
        let state = project();
        let list = request("GET", "/__zelyra/editor/api/outbox", &[]);
        assert_eq!(editor_response(&list, &state).unwrap_err().0, 403);
        let requeue = request(
            "POST",
            "/__zelyra/editor/api/outbox-requeue",
            &[
                ("x-zelyra-editor-token", state.token.as_str()),
                ("origin", "http://example.test"),
            ],
        );
        assert_eq!(editor_response(&requeue, &state).unwrap_err().0, 403);
        assert_eq!(
            editor_outbox::requeue(&state, &json!({"eventId":"evt-1"}))
                .unwrap_err()
                .0,
            400
        );
    }

    #[test]
    fn capability_matrix_inspects_unsaved_uses_and_runtime_file_roots() {
        let state = project();
        fs::create_dir(state.root.join("notes")).unwrap();
        fs::write(state.root.join("zelyra.toml"),
            "name = \"editor-test\"\n[capabilities]\nfilesystem = false\nclock = true\nnetwork = true\n[filesystem]\nread_roots = [\".\"]\nwrite_roots = [\"notes\"]\n").unwrap();
        let source = "fn main() uses FileSystem, Clock { write_text(\"notes/a.txt\", \"ok\") write_text(\"../outside.txt\", \"no\") now() }\n";
        let response = editor_capabilities::inspect(
            &state,
            &json!({"path":"main.zyl","source":source,"version":9}),
        )
        .unwrap();
        let value: Value = serde_json::from_str(&response.2).unwrap();
        assert_eq!(value["version"], 9);
        assert!(value["needed"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry["capability"] == "FileSystem" && entry["granted"] == false));
        assert!(value["needed"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry["capability"] == "Clock" && entry["granted"] == true));
        assert!(value["filePaths"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry["path"] == "notes/a.txt" && entry["status"] == "allowed"));
        assert!(value["filePaths"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry["path"] == "../outside.txt" && entry["status"] == "denied"));
        assert_eq!(value["success"], false);
        assert!(value["grantsWithoutFunctionUse"]
            .as_array()
            .unwrap()
            .is_empty());
        assert_eq!(
            fs::read_to_string(state.root.join("main.zyl")).unwrap(),
            "fn main() {}\n"
        );
        fs::remove_dir_all(state.root.clone()).unwrap();
    }

    #[test]
    fn capability_matrix_reports_unused_grants_only_for_valid_projects() {
        let state = project();
        fs::write(
            state.root.join("zelyra.toml"),
            "name = \"editor-test\"\n[capabilities]\nnetwork = true\n",
        )
        .unwrap();
        let response = editor_capabilities::inspect(
            &state,
            &json!({"path":"main.zyl","source":"fn main() {}\n"}),
        )
        .unwrap();
        let value: Value = serde_json::from_str(&response.2).unwrap();
        assert_eq!(value["success"], true);
        assert!(value["grantsWithoutFunctionUse"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry == "Network"));
        fs::remove_dir_all(state.root.clone()).unwrap();
    }

    #[test]
    fn capability_grant_requires_review_and_preserves_toml_comments() {
        let state = project();
        let config = "name = \"editor-test\"\n# keep this comment\n[capabilities]\nfilesystem = false # reviewed separately\n";
        fs::write(state.root.join("zelyra.toml"), config).unwrap();
        let (_, _, body) =
            editor_capabilities::preview_grant(&state, &json!({"capability":"FileSystem"}))
                .unwrap();
        let preview: Value = serde_json::from_str(&body).unwrap();
        assert!(preview["after"]
            .as_str()
            .unwrap()
            .contains("# keep this comment"));
        assert!(preview["after"]
            .as_str()
            .unwrap()
            .contains("filesystem = true"));
        assert_eq!(editor_capabilities::apply_grant(&state, &json!({
            "capability":"FileSystem","baseHash":preview["baseHash"],"after":preview["after"]
        })).unwrap_err().0, 400);
        assert_eq!(editor_capabilities::apply_grant(&state, &json!({
            "capability":"FileSystem","baseHash":"stale","after":preview["after"],"confirm":true
        })).unwrap_err().0, 409);
        assert_eq!(
            fs::read_to_string(state.root.join("zelyra.toml")).unwrap(),
            config
        );
        editor_capabilities::apply_grant(&state, &json!({
            "capability":"FileSystem","baseHash":preview["baseHash"],"after":preview["after"],"confirm":true
        })).unwrap();
        assert!(fs::read_to_string(state.root.join("zelyra.toml"))
            .unwrap()
            .contains("filesystem = true"));
        fs::remove_dir_all(state.root.clone()).unwrap();
    }

    #[test]
    fn capability_write_api_rejects_missing_token_and_foreign_origin() {
        let state = project();
        let path = "/__zelyra/editor/api/capability-grant-apply";
        assert_eq!(
            editor_response(&request("POST", path, &[]), &state)
                .unwrap_err()
                .0,
            403
        );
        assert_eq!(
            editor_response(
                &request(
                    "POST",
                    path,
                    &[
                        ("x-zelyra-editor-token", state.token.as_str()),
                        ("origin", "http://attacker.test"),
                    ]
                ),
                &state
            )
            .unwrap_err()
            .0,
            403
        );
        fs::remove_dir_all(state.root.clone()).unwrap();
    }

    #[test]
    fn studio_outbox_reads_mariadb_metadata_and_requeues_without_sending() {
        let Ok(database_url) = env::var("ZELYRA_DB_TIMEOUT_TEST_URL") else {
            eprintln!("skipping Studio outbox integration: test database URL is not configured");
            return;
        };
        let state = project();
        fs::write(
            state.root.join("main.zyl"),
            "database main { engine: mariadb } fn main() {}\n",
        )
        .unwrap();
        fs::write(
            state.root.join(".env"),
            format!("DATABASE_URL={database_url}\n"),
        )
        .unwrap();
        zelyra_database::outbox::ensure_mariadb_outbox(&database_url).unwrap();
        let id = format!(
            "studio-outbox-{}-{}",
            std::process::id(),
            NEXT_DIRECTORY.fetch_add(1, Ordering::Relaxed)
        );
        let event = zelyra_database::outbox::OutboxEvent::new(
            &id,
            "zelyra.mail.send",
            &json!({"to":"client@example.test","subject":"test","text":"not delivered","attachments":[{"filename":"invoice.pdf","content_type":"application/pdf","content":"JVBERi0xLjQ="}]}),
        )
        .unwrap();
        zelyra_database::with_mariadb_transaction(&database_url, |transaction| {
            zelyra_database::outbox::enqueue_mariadb_event(transaction, &event)
        })
        .unwrap();
        let request = request("GET", "/__zelyra/editor/api/outbox?offset=0", &[]);
        let (_, _, body) = editor_outbox::list(&state, &request).unwrap();
        let page: Value = serde_json::from_str(&body).unwrap();
        let item = page["events"]
            .as_array()
            .unwrap()
            .iter()
            .find(|item| item["id"] == id)
            .unwrap();
        assert_eq!(item["recipient"], "client@example.test");
        assert_eq!(item["attachmentName"], "invoice.pdf");
        assert!(body.contains("client@example.test"));
        assert!(!body.contains("not delivered"));
        zelyra_database::execute_mariadb_query(
            &database_url,
            "UPDATE `_zelyra_outbox` SET `exhausted_at` = UTC_TIMESTAMP(6), `attempts` = 8 WHERE `event_id` = :id",
            vec![("id".into(), zelyra_database::QueryValue::String(id.clone()))],
        )
        .unwrap();
        let (_, _, body) =
            editor_outbox::requeue(&state, &json!({"eventId":id,"confirm":true})).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&body).unwrap()["sent"], false);
        let row = zelyra_database::execute_mariadb_query(
            &database_url,
            "SELECT `delivered_at` IS NULL, `attempts` FROM `_zelyra_outbox` WHERE `event_id` = :id",
            vec![("id".into(), zelyra_database::QueryValue::String(id.clone()))],
        )
        .unwrap();
        assert_eq!(row.rows[0], ["1", "0"]);
        zelyra_database::execute_mariadb_query(
            &database_url,
            "DELETE FROM `_zelyra_outbox` WHERE `event_id` = :id",
            vec![("id".into(), zelyra_database::QueryValue::String(id))],
        )
        .unwrap();
    }

    fn request(method: &str, path: &str, headers: &[(&str, &str)]) -> Request {
        Request {
            method: method.into(),
            target: path.into(),
            path: path.split('?').next().unwrap_or(path).into(),
            headers: headers
                .iter()
                .map(|(key, value)| (key.to_string(), value.to_string()))
                .collect(),
            body: String::new(),
            remote_addr: None,
        }
    }

    #[test]
    fn editor_api_requires_session_token() {
        let state = project();
        for path in [
            "/__zelyra/editor/api/tree",
            "/__zelyra/editor/api/run-progress",
        ] {
            let request = request("GET", path, &[]);
            let error = editor_response(&request, &state).expect_err("missing token must fail");
            assert_eq!(
                error.0, 403,
                "endpoint {path} must require the session token"
            );
        }
        let _ = fs::remove_dir_all(state.root.clone());
    }

    #[test]
    fn saved_light_theme_loads_from_a_local_script_before_the_stylesheet() {
        let state = project();
        let page = editor_response(&request("GET", EDITOR_PATH, &[]), &state)
            .expect("Studio page should load");
        let theme_script_position = page
            .2
            .find("/__zelyra/editor/assets/theme.js")
            .expect("theme initializer should be external and local");
        let stylesheet_position = page
            .2
            .find("/__zelyra/editor/assets/editor.css")
            .expect("editor stylesheet should load");
        assert!(theme_script_position < stylesheet_position);
        assert!(page.2.contains("id=\"studio-splash\""));
        assert!(
            !page.2.contains("<script>"),
            "the CSP blocks inline scripts"
        );
        let theme_script = editor_response(
            &request("GET", "/__zelyra/editor/assets/theme.js", &[]),
            &state,
        )
        .expect("local theme initializer should load");
        assert!(theme_script.2.contains("zelyra-editor-theme"));
        assert!(theme_script.2.contains("studio-splash"));
        let stylesheet = editor_response(
            &request("GET", "/__zelyra/editor/assets/editor.css", &[]),
            &state,
        )
        .expect("local Studio stylesheet should load");
        assert!(stylesheet.2.contains("prefers-reduced-motion:reduce"));
        let _ = fs::remove_dir_all(state.root.clone());
    }

    #[test]
    fn studio_branding_uses_the_original_logo_as_a_local_image_asset() {
        let state = project();
        let page = editor_response(&request("GET", EDITOR_PATH, &[]), &state)
            .expect("Studio page should load");
        assert!(page.2.contains("/__zelyra/editor/assets/zelyra-logo.png"));

        let (content_type, image) =
            editor_image_asset(&format!("{EDITOR_PATH}/assets/zelyra-logo.png"), "GET")
                .expect("the original logo should be available to the local Studio");
        assert_eq!(content_type, "image/png");
        assert!(image.starts_with(b"\x89PNG\r\n\x1a\n"));
        assert!(
            editor_image_asset(&format!("{EDITOR_PATH}/assets/zelyra-logo.png"), "POST").is_none()
        );
        let _ = fs::remove_dir_all(state.root.clone());
    }

    #[test]
    fn database_record_browser_is_explicit_read_only_and_uses_session_protected_api() {
        let state = project();
        let page = editor_response(&request("GET", EDITOR_PATH, &[]), &state)
            .expect("Studio page should load");
        assert!(page.2.contains("database-record-browser"));
        let script = editor_response(
            &request("GET", "/__zelyra/editor/assets/editor.js", &[]),
            &state,
        )
        .expect("Studio application bundle should load");
        assert!(script.2.contains("database-rows?table="));
        let rows = request("GET", "/__zelyra/editor/api/database-rows?table=users", &[]);
        let error = editor_response(&rows, &state).expect_err("database data requires token");
        assert_eq!(error.0, 403);
        let _ = fs::remove_dir_all(state.root.clone());
    }

    #[test]
    fn database_rows_queries_quote_identifiers_and_order_by_primary_key() {
        let columns = vec![
            zelyra_database::Column {
                name: "id\"key".into(),
                sql_type: "BIGINT".into(),
                nullable: false,
                primary_key: true,
                auto: false,
                unique: false,
                default: None,
            },
            zelyra_database::Column {
                name: "display`name".into(),
                sql_type: "TEXT".into(),
                nullable: true,
                primary_key: false,
                auto: false,
                unique: false,
                default: None,
            },
        ];
        let postgres = database_rows_sql(
            "invoice\"items",
            &columns,
            zelyra_database::Backend::Postgres,
            25,
            50,
        );
        assert_eq!(
            postgres,
            "SELECT \"id\"\"key\", \"display`name\" FROM \"invoice\"\"items\" ORDER BY \"id\"\"key\" LIMIT 25 OFFSET 50"
        );
        let mariadb = database_rows_sql(
            "invoice`items",
            &columns,
            zelyra_database::Backend::MariaDb,
            25,
            0,
        );
        assert_eq!(
            mariadb,
            "SELECT `id\"key`, `display``name` FROM `invoice``items` ORDER BY `id\"key` LIMIT 25 OFFSET 0"
        );
    }

    #[test]
    fn database_chart_queries_accept_only_fixed_aggregations_and_quote_identifiers() {
        let postgres = database_chart_sql(
            ChartSqlRequest {
                table: "order\"items",
                group_by: "product\"name",
                aggregation: "sum",
                measure: Some("net_total"),
                filter_column: Some("state"),
                date_column: Some(("created_at", true, true)),
            },
            zelyra_database::Backend::Postgres,
            21,
        );
        assert_eq!(
            postgres,
            "SELECT CAST(\"product\"\"name\" AS TEXT), CAST(SUM(\"net_total\") AS TEXT) AS \"value\" FROM \"order\"\"items\" WHERE \"state\" = :zelyra_chart_filter AND \"created_at\" >= TO_DATE(:zelyra_chart_from, 'YYYY-MM-DD') AND \"created_at\" <= TO_DATE(:zelyra_chart_to, 'YYYY-MM-DD') GROUP BY \"product\"\"name\" ORDER BY \"product\"\"name\" ASC LIMIT 21"
        );
        let mariadb = database_chart_sql(
            ChartSqlRequest {
                table: "orders",
                group_by: "status",
                aggregation: "count",
                measure: None,
                filter_column: None,
                date_column: None,
            },
            zelyra_database::Backend::MariaDb,
            21,
        );
        assert_eq!(
            mariadb,
            "SELECT CAST(`status` AS CHAR), CAST(COUNT(*) AS CHAR) AS `value` FROM `orders` GROUP BY `status` ORDER BY `status` ASC LIMIT 21"
        );
        assert!(is_numeric_sql_type("DECIMAL(12, 2)"));
        assert!(is_numeric_sql_type("bigint unsigned"));
        assert!(!is_numeric_sql_type("VARCHAR(100)"));
        assert!(is_binary_sql_type("BYTEA"));
        assert!(!is_binary_sql_type("TEXT"));
        assert!(is_text_sql_type("VARCHAR(80)"));
        assert!(is_date_sql_type("DATE"));
        assert!(!is_date_sql_type("DATETIME"));
        assert!(is_orderable_chart_sql_type("TIMESTAMP WITH TIME ZONE"));
        assert!(!is_orderable_chart_sql_type("JSONB"));
        assert!(is_valid_chart_date("2000-02-29"));
        assert!(!is_valid_chart_date("1900-02-29"));
        assert!(!is_valid_chart_date("2026-02-30"));
    }

    #[test]
    fn schema_column_preview_is_compiler_checked_and_apply_requires_confirmation() {
        let state = project();
        let source = "table customers {\n    id: Id primary auto\n    name: String(100) required\n}\n\nfn main() {}\n";
        fs::write(state.root.join("main.zyl"), source).expect("write source fixture");
        let request = json!({
            "path": "main.zyl",
            "table": "customers",
            "column": "active",
            "type": "Bool",
            "required": true,
            "baseHash": content_hash(source.as_bytes()),
        });
        let preview = build_schema_column_preview(&state, &request).expect("build schema preview");
        assert_eq!(preview["success"], true);
        assert!(preview["candidate"]
            .as_str()
            .unwrap()
            .contains("active: Bool required"));
        assert_eq!(preview["impact"]["requiresDatabasePlan"], true);
        assert_eq!(
            fs::read_to_string(state.root.join("main.zyl")).unwrap(),
            source
        );

        let mut apply = request.clone();
        apply["candidateHash"] = preview["candidateHash"].clone();
        let missing_confirmation =
            apply_schema_column(&state, &apply).expect_err("explicit confirmation is required");
        assert_eq!(missing_confirmation.0, 400);

        apply["confirm"] = Value::Bool(true);
        let applied = apply_schema_column(&state, &apply).expect("apply reviewed source change");
        let body: Value = serde_json::from_str(&applied.2).unwrap();
        assert_eq!(body["applied"], true);
        assert_eq!(body["requiresDatabasePlan"], true);
        assert!(fs::read_to_string(state.root.join("main.zyl"))
            .unwrap()
            .contains("active: Bool required"));
        let _ = fs::remove_dir_all(state.root.clone());
    }

    #[test]
    fn schema_column_preview_rejects_duplicate_fields_and_stale_source() {
        let state = project();
        let source = "table customers {\n    id: Id primary auto\n    name: String(100) required\n}\n\nfn main() {}\n";
        fs::write(state.root.join("main.zyl"), source).expect("write source fixture");
        let base = json!({
            "path": "main.zyl",
            "table": "customers",
            "column": "name",
            "type": "String(120)",
            "baseHash": content_hash(source.as_bytes()),
        });
        assert_eq!(
            build_schema_column_preview(&state, &base).unwrap_err().0,
            409
        );

        let mut add = base;
        add["column"] = Value::String("active".into());
        let preview = build_schema_column_preview(&state, &add).expect("build preview");
        fs::write(
            state.root.join("main.zyl"),
            format!("{source}// external edit\n"),
        )
        .expect("change source after preview");
        add["candidateHash"] = preview["candidateHash"].clone();
        add["confirm"] = Value::Bool(true);
        assert_eq!(apply_schema_column(&state, &add).unwrap_err().0, 409);
        let _ = fs::remove_dir_all(state.root.clone());
    }

    #[test]
    fn schema_column_editor_can_edit_plain_fields_and_rejects_key_changes() {
        let state = project();
        let source = "table customers {\n    id: Id primary auto\n    name: String(100) required\n}\n\nfn main() {}\n";
        fs::write(state.root.join("main.zyl"), source).expect("write source fixture");
        let request = json!({
            "path": "main.zyl",
            "table": "customers",
            "column": "name",
            "operation": "edit",
            "type": "String(120)",
            "required": false,
            "baseHash": content_hash(source.as_bytes()),
        });
        let preview = build_schema_column_preview(&state, &request).expect("build edit preview");
        assert_eq!(preview["success"], true);
        assert!(preview["candidate"]
            .as_str()
            .unwrap()
            .contains("    name: String(120)\n"));
        assert!(!preview["candidate"]
            .as_str()
            .unwrap()
            .contains("name: String(120) required"));

        let mut protected = request;
        protected["column"] = Value::String("id".into());
        assert_eq!(
            build_schema_column_preview(&state, &protected)
                .unwrap_err()
                .0,
            422
        );
        let _ = fs::remove_dir_all(state.root.clone());
    }

    #[test]
    fn editor_mutations_require_same_origin() {
        let state = project();
        for (method, path) in [
            ("POST", "/__zelyra/editor/api/file"),
            ("POST", "/__zelyra/editor/api/file-rename"),
            ("DELETE", "/__zelyra/editor/api/file"),
            ("POST", "/__zelyra/editor/api/database-create"),
            ("POST", "/__zelyra/editor/api/database-chart-preview"),
            ("POST", "/__zelyra/editor/api/run-input"),
        ] {
            let request = request(
                method,
                path,
                &[
                    ("x-zelyra-editor-token", "local-session-token"),
                    ("origin", "https://attacker.invalid"),
                ],
            );
            let error =
                editor_response(&request, &state).expect_err("cross-origin mutation must fail");
            assert_eq!(error.0, 403, "{method} {path} must be protected");
        }
        let _ = fs::remove_dir_all(state.root.clone());
    }

    #[test]
    fn database_endpoints_require_token_before_inspecting_project() {
        let state = project();
        for path in [
            "/__zelyra/editor/api/database-schema",
            "/__zelyra/editor/api/database-target",
            "/__zelyra/editor/api/database-rows?table=users",
            "/__zelyra/editor/api/database-chart-preview",
            "/__zelyra/editor/api/database-create",
            "/__zelyra/editor/api/crud-preview",
            "/__zelyra/editor/api/crud-apply",
        ] {
            let request = request("GET", path, &[]);
            let error = editor_response(&request, &state).expect_err("API token is required");
            assert_eq!(error.0, 403, "endpoint {path} must be protected");
        }
        let _ = fs::remove_dir_all(state.root.clone());
    }

    #[test]
    fn database_target_reports_only_safe_mariadb_configuration_metadata() {
        let state = project();
        fs::write(
            state.root.join("main.zyl"),
            "database main {\n    engine: mariadb\n}\nfn main() {}\n",
        )
        .expect("write MariaDB project source");
        fs::write(
            state.root.join(".env"),
            "DATABASE_URL=mysql://studio_user:studio_secret@127.0.0.1:3306/studio_db\n",
        )
        .expect("write local connection configuration");
        let (status, _, body) = database_target_response(&state).expect("inspect target metadata");
        let value: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(status, 200);
        assert_eq!(value["engine"], "mariadb");
        assert_eq!(value["database"], "studio_db");
        let project_scope = value["projectScope"].as_str().unwrap().to_owned();
        assert_eq!(project_scope.len(), 16);
        assert_eq!(value["configured"], true);
        assert_eq!(value["creationSupported"], true);
        assert!(!body.contains("studio_secret"));
        let other_state = project();
        fs::write(
            other_state.root.join("main.zyl"),
            "database main {\n    engine: mariadb\n}\nfn main() {}\n",
        )
        .expect("write second MariaDB project source");
        fs::write(
            other_state.root.join(".env"),
            "DATABASE_URL=mysql://studio_user:studio_secret@127.0.0.1:3306/studio_db\n",
        )
        .expect("write second local connection configuration");
        let (_, _, other_body) = database_target_response(&other_state)
            .expect("inspect second project's target metadata");
        let other_value: Value = serde_json::from_str(&other_body).unwrap();
        assert_ne!(other_value["projectScope"].as_str().unwrap(), project_scope);
        fs::write(
            state.root.join("main.zyl"),
            "database main {\n    engine: mysql\n}\nfn main() {}\n",
        )
        .expect("write MySQL project source");
        let (_, _, body) = database_target_response(&state).expect("inspect MySQL target metadata");
        let value: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(value["engine"], "mysql");
        assert_eq!(value["creationSupported"], true);
        assert!(!body.contains("studio_secret"));
        let _ = fs::remove_dir_all(state.root.clone());
        let _ = fs::remove_dir_all(other_state.root.clone());
    }

    #[test]
    fn studio_database_create_requires_confirmation_and_rejects_unavailable_backend() {
        let state = project();
        fs::write(
            state.root.join("main.zyl"),
            "database main {\n    engine: mariadb\n}\nfn main() {}\n",
        )
        .expect("write MariaDB project source");
        assert_eq!(
            create_project_database(&state, &json!({})).unwrap_err().0,
            400
        );
        fs::write(
            state.root.join("main.zyl"),
            "database main {\n    engine: postgres\n}\nfn main() {}\n",
        )
        .expect("write PostgreSQL project source");
        assert_eq!(
            create_project_database(&state, &json!({"confirm": true}))
                .unwrap_err()
                .0,
            501
        );
        let _ = fs::remove_dir_all(state.root.clone());
    }

    #[test]
    fn studio_admin_database_url_uses_root_credentials_without_changing_target() {
        let admin_url = root_mariadb_url(
            "mariadb://app-user:app-pass@127.0.0.1:3307/new_business_db",
            "root@secret:with/slash",
        )
        .expect("construct the local administrative connection");
        let parsed = url::Url::parse(&admin_url).expect("parse generated URL");
        assert_eq!(parsed.username(), "root");
        assert_eq!(parsed.password(), Some("root%40secret%3Awith%2Fslash"));
        assert_eq!(parsed.host_str(), Some("127.0.0.1"));
        assert_eq!(parsed.port(), Some(3307));
        assert_eq!(parsed.path(), "/mysql");
        assert_ne!(parsed.path(), "/new_business_db");
    }

    #[test]
    fn mysql_schema_introspection_requires_configuration_not_a_feature_fallback() {
        let state = project();
        fs::write(
            state.root.join("main.zyl"),
            "database main {\n    engine: mysql\n}\n",
        )
        .expect("write MySQL project fixture");
        let request = request(
            "GET",
            "/__zelyra/editor/api/database-schema",
            &[("x-zelyra-editor-token", "local-session-token")],
        );
        let error = editor_response(&request, &state)
            .expect_err("missing MySQL connection must be reported clearly");
        assert_eq!(error.0, 422);
        assert!(error.1.contains("database connection is not configured"));
        assert!(!error.1.contains("password") && !error.1.contains("secret"));
        let _ = fs::remove_dir_all(state.root.clone());
    }

    #[test]
    fn crud_preview_rejects_stale_source_before_database_access() {
        let state = project();
        let error = build_crud_preview(&state, &json!({"path":"main.zyl", "baseHash":"stale"}))
            .expect_err("stale source must block preview");
        assert_eq!(error.0, 409);
        let _ = fs::remove_dir_all(state.root.clone());
    }

    #[test]
    fn editor_paths_reject_traversal_and_secrets() {
        let state = project();
        for path in [
            "../outside.zyl",
            ".env",
            "nested/.env.local",
            "id_rsa.pem",
            "target/debug.zyl",
        ] {
            assert!(
                safe_editor_path(&state.root, path, true).is_err(),
                "path should be rejected: {path}"
            );
        }
        assert!(editor_file_allowed(Path::new("src/invoice.zyl")));
        assert!(!editor_file_allowed(Path::new(".env")));
        let _ = fs::remove_dir_all(state.root.clone());
    }

    #[test]
    fn editor_save_uses_optimistic_hash_and_never_overwrites_external_edits() {
        let state = project();
        let path = state.root.join("main.zyl");
        let original = fs::read(&path).expect("read fixture");
        let stale = json!({"path":"main.zyl", "content":"fn main() { }\n", "baseHash":"stale"});
        assert_eq!(
            write_existing_file(&state, stale, false)
                .expect_err("stale save must fail")
                .0,
            409
        );
        assert_eq!(fs::read(&path).expect("read after conflict"), original);

        let updated = "fn main() { }\n";
        let request =
            json!({"path":"main.zyl", "content":updated, "baseHash":content_hash(&original)});
        write_existing_file(&state, request, false).expect("fresh save should succeed");
        assert_eq!(
            fs::read_to_string(&path).expect("read saved source"),
            updated
        );
        let _ = fs::remove_dir_all(state.root.clone());
    }

    #[test]
    fn studio_batch_save_updates_files_and_rejects_conflicts_before_any_write() {
        let state = project();
        fs::create_dir(state.root.join("src")).unwrap();
        let main_path = state.root.join("main.zyl");
        let module_path = state.root.join("src/math.zyl");
        let main_before = fs::read(&main_path).unwrap();
        let module_before = b"pub fn answer() -> Int { return 1 }\n".to_vec();
        fs::write(&module_path, &module_before).unwrap();
        let response = save_editor_files_batch(&state, json!({"files":[
            {"path":"main.zyl","content":"fn main() { print(2) }\n","baseHash":content_hash(&main_before)},
            {"path":"src/math.zyl","content":"pub fn answer() -> Int { return 2 }\n","baseHash":content_hash(&module_before)}
        ]})).unwrap();
        let result: Value = serde_json::from_str(&response.2).unwrap();
        assert_eq!(result["transactional"], true);
        assert_eq!(result["files"].as_array().unwrap().len(), 2);
        let committed_main = fs::read(&main_path).unwrap();
        let committed_module = fs::read(&module_path).unwrap();
        fs::write(&main_path, b"external edit\n").unwrap();
        let error = save_editor_files_batch(&state, json!({"files":[
            {"path":"main.zyl","content":"fn main() {}\n","baseHash":content_hash(&committed_main)},
            {"path":"src/math.zyl","content":"pub fn answer() -> Int { return 3 }\n","baseHash":content_hash(&committed_module)}
        ]})).unwrap_err();
        assert_eq!(error.0, 409);
        assert_eq!(fs::read(&module_path).unwrap(), committed_module);
        let _ = fs::remove_dir_all(state.root.clone());
    }

    #[test]
    fn studio_recovers_interrupted_multi_file_save_from_private_journal() {
        let state = project();
        let source = state.root.join("main.zyl");
        let before = fs::read(&source).unwrap();
        let after = b"fn main() { print(99) }\n";
        let journal = state.root.join(".zelyra/studio-transactions/txn-fixture");
        fs::create_dir_all(&journal).unwrap();
        fs::write(journal.join("backup-0000"), &before).unwrap();
        fs::write(
            journal.join("manifest.json"),
            json!({"schema":1,"files":[{
                "path":"main.zyl","beforeHash":content_hash(&before),
                "afterHash":content_hash(after),"backup":"backup-0000"
            }]})
            .to_string(),
        )
        .unwrap();
        fs::write(journal.join("prepared"), b"prepared").unwrap();
        fs::write(&source, after).unwrap();
        editor_transactions::recover(&state.root).expect("incomplete transaction should roll back");
        assert_eq!(fs::read(source).unwrap(), before);
        assert!(!journal.exists());
        let _ = fs::remove_dir_all(state.root.clone());
    }

    #[test]
    fn editor_can_create_only_new_project_files() {
        let state = project();
        let request = json!({"path":"src/new_file.zyl", "content":"fn main() {}\n"});
        assert_eq!(
            write_existing_file(&state, request.clone(), true)
                .expect_err("missing parent must fail")
                .0,
            404
        );
        fs::create_dir(state.root.join("src")).expect("create source directory");
        write_existing_file(&state, request.clone(), true).expect("create source file");
        assert_eq!(
            write_existing_file(&state, request, true)
                .expect_err("duplicate file must fail")
                .0,
            409
        );
        let _ = fs::remove_dir_all(state.root.clone());
    }

    #[test]
    fn editor_rename_is_project_scoped_hash_checked_and_never_overwrites() {
        let state = project();
        fs::create_dir(state.root.join("src")).expect("create source directory");
        fs::write(
            state.root.join("main.zyl"),
            "import \"src/old.zyl\" as old\nfn main() {}\n",
        )
        .expect("write importer");
        fs::write(
            state.root.join("src/old.zyl"),
            "pub fn answer() -> Int { return 42 }\n",
        )
        .expect("write source");
        let source = state.root.join("src/old.zyl");
        let hash = content_hash(&fs::read(&source).expect("read source"));

        let error = rename_editor_file(
            &state,
            json!({"path":"src/old.zyl", "newPath":"../outside.zyl", "baseHash":hash}),
        )
        .expect_err("path traversal must fail");
        assert_eq!(error.0, 400);
        assert!(source.exists());

        fs::write(state.root.join("src/existing.zyl"), "keep me").expect("write destination");
        let error = rename_editor_file(
            &state,
            json!({"path":"src/old.zyl", "newPath":"src/existing.zyl", "baseHash":hash}),
        )
        .expect_err("existing file must not be overwritten");
        assert_eq!(error.0, 409);
        assert_eq!(
            fs::read_to_string(state.root.join("src/existing.zyl")).unwrap(),
            "keep me"
        );

        let preview = preview_editor_file_rename(
            &state,
            json!({"path":"src/old.zyl", "newPath":"src/new.zyl", "baseHash":hash}),
        )
        .expect("preview compiler-checked rename");
        let preview: Value = serde_json::from_str(&preview.2).unwrap();
        assert_eq!(preview["updatedImports"], json!(["main.zyl"]));
        assert!(fs::read_to_string(state.root.join("main.zyl"))
            .unwrap()
            .contains("src/old.zyl"));
        let stale = rename_editor_file(
            &state,
            json!({"path":"src/old.zyl", "newPath":"src/new.zyl", "baseHash":hash,"planId":"stale"}),
        ).expect_err("stale confirmation must be rejected");
        assert_eq!(stale.0, 409);
        let response = rename_editor_file(
            &state,
            json!({"path":"src/old.zyl", "newPath":"src/new.zyl", "baseHash":hash,"planId":preview["planId"]}),
        ).expect("apply reviewed rename");
        assert_eq!(response.0, 200);
        assert!(!source.exists());
        assert_eq!(
            fs::read_to_string(state.root.join("src/new.zyl")).unwrap(),
            "pub fn answer() -> Int { return 42 }\n"
        );
        assert!(fs::read_to_string(state.root.join("main.zyl"))
            .unwrap()
            .contains("src/new.zyl"));

        let _ = fs::remove_dir_all(state.root.clone());
    }

    #[test]
    fn editor_delete_requires_current_hash_and_protects_project_files() {
        let state = project();
        fs::create_dir(state.root.join("src")).expect("create source directory");
        let file = state.root.join("src/remove.zyl");
        fs::write(&file, "original").expect("write source");
        let stale =
            delete_editor_file(&state, json!({"path":"src/remove.zyl", "baseHash":"stale"}))
                .expect_err("stale delete must fail");
        assert_eq!(stale.0, 409);
        assert!(file.exists());
        let protected =
            delete_editor_file(&state, json!({"path":"main.zyl", "baseHash":"anything"}))
                .expect_err("entry file must be protected");
        assert_eq!(protected.0, 403);
        let hash = content_hash(&fs::read(&file).expect("read file"));
        assert_eq!(
            delete_editor_file(&state, json!({"path":"src/remove.zyl", "baseHash":hash}))
                .unwrap()
                .0,
            200
        );
        assert!(!file.exists());
        let _ = fs::remove_dir_all(state.root.clone());
    }

    #[test]
    fn compiler_byte_offsets_are_converted_for_browser_utf16_positions() {
        let source = "aä🙂z";
        assert_eq!(byte_to_utf16(source, 0), 0);
        assert_eq!(byte_to_utf16(source, 1), 1);
        assert_eq!(byte_to_utf16(source, 3), 2);
        assert_eq!(byte_to_utf16(source, 7), 4);
        assert_eq!(byte_to_utf16(source, usize::MAX), 5);
    }

    #[test]
    fn crud_builder_uses_valid_identifiers_and_escapes_display_text() {
        assert!(is_zelyra_identifier("InvoiceLine"));
        assert!(is_zelyra_identifier("_private"));
        assert!(!is_zelyra_identifier("1Invoice"));
        assert!(!is_zelyra_identifier("Invoice Line"));
        assert_eq!(resource_name_from_table("invoice_lines"), "InvoiceLines");

        let source = generated_crud_source(
            "InvoiceLines",
            "invoice_lines",
            "Line \"one\"",
            &["description".into(), "quantity".into()],
        );
        assert!(source.contains("crud InvoiceLines -> invoice_lines"));
        assert!(source.contains("title: \"Line \\\"one\\\"\""));
        assert!(source.contains("            description\n            quantity"));
    }

    #[test]
    fn generated_crud_source_passes_the_project_compiler() {
        let state = project();
        let path = state.root.join("main.zyl");
        let base = "database main {\n    engine: mariadb\n}\n\ntable customers {\n    id: Id primary auto\n    name: String(100) required\n}\n";
        fs::write(&path, base).expect("write compiler fixture");
        let snippet = generated_crud_source("Customer", "customers", "Customers", &["name".into()]);
        let candidate = format!("{base}\n{snippet}\n");
        let (success, diagnostics) = validate_editor_candidate(&state, "main.zyl", &candidate)
            .expect("private compiler preview should run");
        assert!(success, "generated source diagnostics: {diagnostics:?}");
        assert!(diagnostics.is_empty(), "diagnostics: {diagnostics:?}");
        assert_eq!(
            fs::read_to_string(path).expect("original remains intact"),
            base,
            "preview must not modify the project source"
        );
        let _ = fs::remove_dir_all(state.root.clone());
    }

    #[test]
    fn editor_live_check_validates_unsaved_source_without_writing_it() {
        let state = project();
        let path = state.root.join("main.zyl");
        let original = fs::read_to_string(&path).expect("read original source");
        let response = check_project(
            &state,
            &json!({
                "path": "main.zyl",
                "source": "fn main( {\n"
            }),
        )
        .expect("unsaved source can be checked");
        let payload: Value = serde_json::from_str(&response.2).expect("decode check result");
        assert_eq!(payload["success"], false);
        assert!(!payload["diagnostics"].as_array().unwrap().is_empty());
        assert_eq!(
            fs::read_to_string(path).expect("source remains untouched"),
            original
        );
        let _ = fs::remove_dir_all(state.root.clone());
    }

    #[test]
    fn studio_definition_and_references_share_the_resolved_function_index() {
        let state = project();
        fs::create_dir_all(state.root.join("src")).unwrap();
        let main = "import \"src/a.zyl\" as a\nimport \"src/b.zyl\" as b\nfn main() { print(a::answer()) print(b::answer()) }\n";
        fs::write(state.root.join("main.zyl"), main).unwrap();
        fs::write(
            state.root.join("src/a.zyl"),
            "pub fn answer() -> Int { return 1 }\n",
        )
        .unwrap();
        fs::write(
            state.root.join("src/b.zyl"),
            "pub fn answer() -> Int { return 2 }\n",
        )
        .unwrap();
        let offset = byte_to_utf16(main, main.find("a::answer()").unwrap() + 3);
        let definition = semantic_editor_query(
            &state,
            &json!({
                "path":"main.zyl","source":main,"offset":offset,"action":"definition"
            }),
        )
        .unwrap();
        let payload: Value = serde_json::from_str(&definition.2).unwrap();
        assert_eq!(payload["path"], "src/a.zyl");
        let references = semantic_editor_query(
            &state,
            &json!({
                "path":"main.zyl","source":main,"offset":offset,"action":"references"
            }),
        )
        .unwrap();
        let payload: Value = serde_json::from_str(&references.2).unwrap();
        assert_eq!(payload["matches"].as_array().unwrap().len(), 2);
        assert!(payload["matches"]
            .as_array()
            .unwrap()
            .iter()
            .all(|item| item["path"] != "src/b.zyl"));
        fs::remove_dir_all(state.root.clone()).unwrap();
    }

    #[test]
    fn studio_uses_multiple_unsaved_modules_for_analysis_and_definition() {
        let state = project();
        fs::create_dir_all(state.root.join("src")).unwrap();
        let main = "import \"src/math.zyl\" as math\nfn main() { print(math::answer()) }\n";
        let saved_math = "pub fn answer() -> Int { return 1 }\n";
        let unsaved_math = "// new line\npub fn answer() -> Int { return 2 }\n";
        fs::write(state.root.join("main.zyl"), main).unwrap();
        fs::write(state.root.join("src/math.zyl"), saved_math).unwrap();
        let request = json!({
            "path":"main.zyl","source":main,
            "overlays":[{"path":"src/math.zyl","source":unsaved_math,"version":7}]
        });
        let checked = check_project(&state, &request).unwrap();
        let checked: Value = serde_json::from_str(&checked.2).unwrap();
        assert_eq!(checked["success"], true, "{checked}");
        let definition = semantic_editor_query(
            &state,
            &json!({
                "path":"main.zyl","source":main,
                "offset":main.find("answer()").unwrap()+1,"action":"definition",
                "overlays":[{"path":"src/math.zyl","source":unsaved_math,"version":7}]
            }),
        )
        .unwrap();
        let definition: Value = serde_json::from_str(&definition.2).unwrap();
        assert_eq!(definition["path"], "src/math.zyl");
        assert_eq!(
            definition["start"],
            byte_to_utf16(unsaved_math, unsaved_math.find("answer").unwrap())
        );
        assert_eq!(
            fs::read_to_string(state.root.join("src/math.zyl")).unwrap(),
            saved_math
        );
        let rename = semantic_editor_query(
            &state,
            &json!({
                "path":"main.zyl","source":main,
                "offset":main.find("answer()").unwrap()+1,
                "action":"rename-preview","newName":"compute_answer",
                "overlays":[{"path":"src/math.zyl","source":unsaved_math,"version":7}]
            }),
        )
        .unwrap();
        let rename: Value = serde_json::from_str(&rename.2).unwrap();
        assert_eq!(rename["changes"].as_array().unwrap().len(), 2);
        assert!(rename["changes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|change| change["path"] == "src/math.zyl"
                && change["after"]
                    .as_str()
                    .unwrap()
                    .contains("fn compute_answer")));
        assert_eq!(
            fs::read_to_string(state.root.join("main.zyl")).unwrap(),
            main
        );
        let invalid = check_project(
            &state,
            &json!({
                "path":"main.zyl","source":main,
                "overlays":[{"path":"src/math.zyl","source":"pub fn answer( {"}]
            }),
        )
        .unwrap();
        let invalid: Value = serde_json::from_str(&invalid.2).unwrap();
        assert_eq!(invalid["success"], false);
        fs::remove_dir_all(state.root.clone()).unwrap();
    }

    #[test]
    fn studio_semantic_rename_updates_unique_resource_references_across_files() {
        let state = project();
        fs::create_dir_all(state.root.join("src")).unwrap();
        let main = "import \"src/schema.zyl\" as schema\nform CustomerCreate -> customers { fields { name } }\nfn main() {}\n";
        let schema = "table customers { id: Id primary auto name: String(100) required access { read_write: [\"main.zyl\"] } }\n";
        fs::write(state.root.join("main.zyl"), main).unwrap();
        fs::write(state.root.join("src/schema.zyl"), schema).unwrap();
        let response = semantic_editor_query(
            &state,
            &json!({
                "path":"main.zyl","source":main,
                "offset":main.find("customers {").unwrap(),
                "action":"rename-preview","newName":"clients"
            }),
        )
        .unwrap();
        let preview: Value = serde_json::from_str(&response.2).unwrap();
        assert_eq!(preview["changes"].as_array().unwrap().len(), 2);
        assert!(preview["changes"].as_array().unwrap().iter().any(|change| {
            change["path"] == "main.zyl"
                && change["after"]
                    .as_str()
                    .unwrap()
                    .contains("CustomerCreate -> clients")
        }));
        assert!(preview["changes"].as_array().unwrap().iter().any(|change| {
            change["path"] == "src/schema.zyl"
                && change["after"]
                    .as_str()
                    .unwrap()
                    .contains("table clients {")
        }));
        fs::remove_dir_all(state.root.clone()).unwrap();
    }

    #[test]
    fn studio_rejects_duplicate_and_unsafe_source_overlays() {
        let state = project();
        let source = fs::read_to_string(state.root.join("main.zyl")).unwrap();
        for overlay in [
            json!({"path":"main.zyl","source":source}),
            json!({"path":"../outside.zyl","source":"fn main() {}"}),
            json!({"path":"missing.zyl","source":"fn main() {}"}),
        ] {
            assert!(editor_analysis_overlays(
                &state,
                &json!({
                    "path":"main.zyl","source":source,"overlays":[overlay]
                })
            )
            .is_err());
        }
        assert!(editor_analysis_overlays(
            &state,
            &json!({
                "path":"main.zyl","source":source,
                "overlays":[{"path":"main.zyl","source":"x"}]
            })
        )
        .is_err());
        fs::remove_dir_all(state.root.clone()).unwrap();
    }

    #[test]
    fn studio_verify_reports_real_statuses_for_unsaved_contracts() {
        let state = project();
        let path = state.root.join("main.zyl");
        let original = "fn main() {}\n";
        fs::write(&path, original).unwrap();
        let source = "fn proven() requires { 1 < 2 } { }\nfn dynamic(value: Int) requires { value >= 0 } { }\nfn failed() ensures { 1 > 2 } { }\nfn main() {}\n";
        let response = verify_editor_project(
            &state,
            &json!({
                "path":"main.zyl","source":source,"version":12
            }),
        )
        .unwrap();
        let payload: Value = serde_json::from_str(&response.2).unwrap();
        assert_eq!(payload["success"], true);
        assert_eq!(payload["version"], 12);
        let results = payload["results"].as_array().unwrap();
        assert!(results.iter().any(|item| item["status"] == "PROVEN"));
        assert!(results.iter().any(|item| item["status"] == "RUNTIME_CHECK"));
        assert!(results.iter().any(|item| item["status"] == "FAILED"));
        let invalid = verify_editor_project(
            &state,
            &json!({
                "path":"main.zyl","source":"fn main( {\n","version":13
            }),
        )
        .unwrap();
        let invalid: Value = serde_json::from_str(&invalid.2).unwrap();
        assert_eq!(invalid["success"], false);
        assert!(invalid["results"].as_array().unwrap().is_empty());
        assert_eq!(fs::read_to_string(path).unwrap(), original);
        fs::remove_dir_all(state.root.clone()).unwrap();
    }

    #[test]
    fn studio_typed_hole_returns_exact_replace_span_without_writing() {
        let state = project();
        let path = state.root.join("main.zyl");
        let original = "fn main() {}\n";
        fs::write(&path, original).unwrap();
        let source = "fn pure() -> String { return \"x\" }\nfn target(name: String) -> String { message: String = _ return message }\nfn main() {}\n";
        let offset = byte_to_utf16(source, source.find("= _").unwrap() + 3);
        let response = editor_typed_hole(
            &state,
            &json!({
                "path":"main.zyl","source":source,"offset":offset,"version":3
            }),
        )
        .unwrap();
        let payload: Value = serde_json::from_str(&response.2).unwrap();
        assert_eq!(payload["found"], true);
        assert_eq!(payload["expectedType"], "String");
        assert_eq!(payload["version"], 3);
        assert_eq!(payload["editorSpan"]["start"], offset - 1);
        assert_eq!(payload["editorSpan"]["end"], offset);
        assert!(payload["suggestions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["expression"] == "name"));
        assert_eq!(fs::read_to_string(path).unwrap(), original);
        fs::remove_dir_all(state.root.clone()).unwrap();
    }

    #[test]
    fn studio_field_completion_uses_the_receiver_type_in_unsaved_source() {
        let state = project();
        let source = "struct Customer<T> { name: String, email: String, external_id: T }\nfn main() { customer: Customer<Int> = Customer<Int> { name: \"Ada\", email: \"ada@example.test\", external_id: 7 } print(customer.na) }\n";
        let disk_source = "fn main() {}\n";
        fs::write(state.root.join("main.zyl"), disk_source).unwrap();
        let byte_dot_end = source.find("customer.na").unwrap() + "customer.".len();
        let byte_cursor = source.find("customer.na").unwrap() + "customer.na".len();
        let dot_end = byte_to_utf16(source, byte_dot_end);
        let cursor = byte_to_utf16(source, byte_cursor);
        let response = editor_completion::field_completion(
            &state,
            &json!({
                "path":"main.zyl",
                "source":source,
                "dotEnd":dot_end,
                "cursor":cursor,
                "version":4,
                "overlays":[]
            }),
        )
        .unwrap();
        let result: Value = serde_json::from_str(&response.2).unwrap();
        let options = result["options"].as_array().unwrap();
        assert_eq!(result["found"], true);
        assert_eq!(result["from"], dot_end);
        assert_eq!(result["to"], cursor);
        assert!(options.iter().any(|item| item["label"] == "name"));
        assert!(options.iter().any(|item| item["label"] == "email"));
        assert!(options
            .iter()
            .any(|item| item["label"] == "external_id" && item["detail"] == "Int"));
        assert_eq!(
            fs::read_to_string(state.root.join("main.zyl")).unwrap(),
            disk_source
        );
        fs::remove_dir_all(state.root.clone()).unwrap();
    }

    #[test]
    fn studio_signature_help_resolves_unsaved_local_function_and_argument() {
        let state = project();
        let source = "fn format_invoice(number: String, include_tax: Bool) -> String { return number }\nfn main() { format_invoice(\"INV-1\", ) }\n";
        fs::write(state.root.join("main.zyl"), "fn main() {}\n").unwrap();
        let byte_offset = source.find(", )").unwrap() + 2;
        let offset = byte_to_utf16(source, byte_offset);
        let response = editor_signature_help::signature_help(
            &state,
            &json!({"path":"main.zyl","source":source,"offset":offset,"version":9,"overlays":[]}),
        )
        .unwrap();
        let result: Value = serde_json::from_str(&response.2).unwrap();
        assert_eq!(result["found"], true);
        assert_eq!(result["name"], "format_invoice");
        assert_eq!(result["activeParameter"], 1);
        assert_eq!(result["parameters"][0]["name"], "number");
        assert_eq!(result["parameters"][1]["name"], "include_tax");
        assert_eq!(result["parameters"][1]["type"], "Bool");
        assert_eq!(result["returnType"], "String");
        assert_eq!(result["version"], 9);
        fs::remove_dir_all(state.root.clone()).unwrap();
    }

    #[test]
    fn studio_field_completion_does_not_guess_for_non_record_types() {
        let state = project();
        let source = "fn main() { value: Int = 7 print(value.) }\n";
        fs::write(state.root.join("main.zyl"), source).unwrap();
        let dot_end = byte_to_utf16(source, source.find("value.").unwrap() + "value.".len());
        let response = editor_completion::field_completion(
            &state,
            &json!({
                "path":"main.zyl",
                "source":source,
                "dotEnd":dot_end,
                "cursor":dot_end,
                "version":0,
                "overlays":[]
            }),
        )
        .unwrap();
        let result: Value = serde_json::from_str(&response.2).unwrap();
        assert_eq!(result["found"], false);
        assert!(result["options"].as_array().unwrap().is_empty());
        assert_eq!(
            fs::read_to_string(state.root.join("main.zyl")).unwrap(),
            source
        );
        fs::remove_dir_all(state.root.clone()).unwrap();
    }

    #[test]
    fn studio_field_completion_resolves_public_imported_generic_records() {
        let state = project();
        fs::create_dir_all(state.root.join("src")).unwrap();
        let module = "pub struct Customer<T> { name: String, id: T }\n";
        let source = "import \"src/customer.zyl\" as customers\nfn main() { customer: customers::Customer<Int> = customers::Customer<Int> { name: \"Ada\", id: 7 } print(customer.na) }\n";
        fs::write(state.root.join("src/customer.zyl"), module).unwrap();
        fs::write(state.root.join("main.zyl"), "fn main() {}\n").unwrap();
        let byte_dot_end = source.find("customer.na").unwrap() + "customer.".len();
        let byte_cursor = source.find("customer.na").unwrap() + "customer.na".len();
        let dot_end = byte_to_utf16(source, byte_dot_end);
        let cursor = byte_to_utf16(source, byte_cursor);
        let response = editor_completion::field_completion(
            &state,
            &json!({
                "path":"main.zyl",
                "source":source,
                "dotEnd":dot_end,
                "cursor":cursor,
                "version":2,
                "overlays":[]
            }),
        )
        .unwrap();
        let result: Value = serde_json::from_str(&response.2).unwrap();
        let options = result["options"].as_array().unwrap();
        assert_eq!(result["found"], true);
        assert!(options
            .iter()
            .any(|item| item["label"] == "name" && item["detail"] == "String"));
        assert!(options
            .iter()
            .any(|item| item["label"] == "id" && item["detail"] == "Int"));
        fs::remove_dir_all(state.root.clone()).unwrap();
    }

    #[test]
    fn studio_signature_help_resolves_public_imported_functions() {
        let state = project();
        fs::create_dir_all(state.root.join("src")).unwrap();
        let module =
            "pub fn find_customer(id: Int, include_archived: Bool) -> String { return \"\" }\n";
        let source = "import \"src/customer.zyl\" as customers\nfn main() { customers::find_customer(7, ) }\n";
        fs::write(state.root.join("src/customer.zyl"), module).unwrap();
        fs::write(state.root.join("main.zyl"), "fn main() {}\n").unwrap();
        let byte_offset = source.find(", )").unwrap() + 2;
        let offset = byte_to_utf16(source, byte_offset);
        let response = editor_signature_help::signature_help(
            &state,
            &json!({"path":"main.zyl","source":source,"offset":offset,"version":2,"overlays":[]}),
        )
        .unwrap();
        let result: Value = serde_json::from_str(&response.2).unwrap();
        assert_eq!(result["found"], true);
        assert_eq!(result["name"], "find_customer");
        assert_eq!(result["activeParameter"], 1);
        assert_eq!(result["parameters"][0]["type"], "Int");
        assert_eq!(result["parameters"][1]["name"], "include_archived");
        assert_eq!(
            fs::read_to_string(state.root.join("main.zyl")).unwrap(),
            "fn main() {}\n"
        );
        fs::remove_dir_all(state.root.clone()).unwrap();
    }

    #[test]
    fn runtime_profile_uses_project_stack_setting_and_unsaved_call_graph() {
        let state = project();
        let original = "fn main() {}\n";
        fs::write(
            state.root.join("zelyra.toml"),
            "[project]\nname = \"runtime-profile\"\n[runtime]\nmax_stack_depth = 100\nmax_steps = 24000\nscheduler_job_timeout_seconds = 900\n",
        )
        .unwrap();
        let source = "fn direct() -> Int { return direct() }\nfn main() {}\n";
        let response = runtime_profile(
            &state,
            &json!({
                "path":"main.zyl","source":source,"version":7
            }),
        )
        .unwrap();
        let payload: Value = serde_json::from_str(&response.2).unwrap();
        assert_eq!(payload["maxStackDepth"], 100);
        assert_eq!(payload["maxSteps"], 24000);
        assert_eq!(payload["schedulerJobTimeoutSeconds"], 900);
        assert_eq!(payload["schedulerJobTimeoutConfigured"], true);
        assert_eq!(payload["configured"], true);
        assert_eq!(payload["version"], 7);
        assert_eq!(payload["recursionRisks"][0]["kind"], "direct");
        assert_eq!(
            fs::read_to_string(state.root.join("main.zyl")).unwrap(),
            original
        );
        fs::write(
            state.root.join("zelyra.toml"),
            "[project]\nname = \"runtime-profile\"\n[runtime]\nmax_stack_depth = 100\nmax_steps = 24000\n",
        )
        .unwrap();
        let default_response = runtime_profile(
            &state,
            &json!({"path":"main.zyl","source":source,"version":8}),
        )
        .unwrap();
        let default_payload: Value = serde_json::from_str(&default_response.2).unwrap();
        assert_eq!(default_payload["schedulerJobTimeoutSeconds"], 300);
        assert_eq!(default_payload["schedulerJobTimeoutConfigured"], false);
        fs::remove_dir_all(state.root.clone()).unwrap();
    }

    #[test]
    fn studio_run_passes_step_budget_to_real_runtime() {
        let state = project();
        fs::write(state.root.join("main.zyl"), "fn main() { loop { } }\n").unwrap();
        let result = run_editor_program(&state, &json!({"path":"main.zyl","maxSteps":30})).unwrap();
        let payload: Value = serde_json::from_str(&result.2).unwrap();
        assert_eq!(payload["success"], false);
        assert_eq!(payload["timedOut"], false);
        assert_eq!(payload["maxSteps"], 30);
        assert_eq!(payload["budgetExceeded"], true);
        assert!(payload["stderr"]
            .as_str()
            .unwrap()
            .contains("E-RUNTIME-001"));
        assert_eq!(
            run_editor_program(&state, &json!({"path":"main.zyl","maxSteps":0}))
                .unwrap_err()
                .0,
            400
        );
        fs::remove_dir_all(state.root.clone()).unwrap();
    }

    #[test]
    fn studio_run_passes_experimental_backend_to_real_runtime() {
        let state = project();
        fs::write(
            state.root.join("main.zyl"),
            "fn main() { print(\"Studio backend\") }\n",
        )
        .expect("write backend fixture");
        for backend in ["mir", "bytecode"] {
            let result = run_editor_program(&state, &json!({"path":"main.zyl","backend":backend}))
                .unwrap_or_else(|error| panic!("Studio could not run {backend}: {error:?}"));
            let payload: Value = serde_json::from_str(&result.2).unwrap();
            assert_eq!(payload["success"], true, "{backend}: {payload}");
            assert!(payload["stdout"]
                .as_str()
                .unwrap()
                .contains("Studio backend"));
        }
        assert_eq!(
            run_editor_program(&state, &json!({"path":"main.zyl","backend":"rust"}))
                .unwrap_err()
                .0,
            400
        );
        fs::remove_dir_all(state.root.clone()).unwrap();
    }

    #[test]
    fn studio_run_keeps_web_preview_on_ast_backend() {
        let state = project();
        fs::write(
            state.root.join("main.zyl"),
            "database main { engine: mariadb }\ntable items { id: Id primary auto unit_price: Decimal required }\npage \"/\" { html { <h1>Test</h1> } }\n",
        )
        .expect("write web fixture");
        let error =
            run_editor_program(&state, &json!({"path":"main.zyl","backend":"mir"})).unwrap_err();
        assert_eq!(error.0, 422);
        assert!(error
            .1
            .contains("web previews currently use the AST backend"));
        fs::remove_dir_all(state.root.clone()).unwrap();
    }

    #[test]
    fn studio_run_accepts_console_lines_and_explicit_eof() {
        let state = project();
        fs::write(
            state.root.join("zelyra.toml"),
            "name = \"console-test\"\n\n[capabilities]\nconsole = true\n",
        )
        .expect("grant console input for the test project");
        fs::write(
            state.root.join("main.zyl"),
            r#"fn main() uses Console {
    value = read_console("Name: ")
    match value {
        Some(name) => { print("Hello " + name) }
        None => { print("EOF") }
    }
}
"#,
        )
        .expect("write interactive program");

        let runner = state.clone();
        let run = thread::spawn(move || run_editor_program(&runner, &json!({"path":"main.zyl"})));
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            let (_, _, progress) = editor_run_progress(&state).expect("read console prompt");
            let progress: Value = serde_json::from_str(&progress).expect("parse progress");
            if progress["active"] == true
                && progress["text"].as_str().unwrap_or("").contains("Name: ")
            {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "program did not publish its prompt"
            );
            thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(
            submit_editor_console_input(&state, &json!({"line":"Ada"}))
                .unwrap()
                .0,
            200
        );
        let (_, _, body) = run.join().expect("join interactive run").unwrap();
        let response: Value = serde_json::from_str(&body).expect("parse run response");
        assert_eq!(response["success"], true);
        assert!(response["stdout"].as_str().unwrap().contains("Hello Ada"));

        let runner = state.clone();
        let run = thread::spawn(move || run_editor_program(&runner, &json!({"path":"main.zyl"})));
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            let (_, _, progress) = editor_run_progress(&state).expect("read second console prompt");
            let progress: Value = serde_json::from_str(&progress).expect("parse progress");
            if progress["active"] == true
                && progress["text"].as_str().unwrap_or("").contains("Name: ")
            {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "second program did not publish its prompt"
            );
            thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(
            submit_editor_console_input(&state, &json!({"eof":true}))
                .unwrap()
                .0,
            200
        );
        let (_, _, body) = run.join().expect("join EOF run").unwrap();
        let response: Value = serde_json::from_str(&body).expect("parse EOF response");
        assert_eq!(response["success"], true);
        assert!(response["stdout"].as_str().unwrap().contains("EOF"));
        assert_eq!(
            submit_editor_console_input(&state, &json!({"line":"late"}))
                .unwrap_err()
                .0,
            409
        );
        assert_eq!(
            submit_editor_console_input(&state, &json!({"line":"one\ntwo"}))
                .unwrap_err()
                .0,
            400
        );
        assert_eq!(
            submit_editor_console_input(&state, &json!({"line":"x".repeat(4097)}))
                .unwrap_err()
                .0,
            400
        );

        let runner = state.clone();
        let run = thread::spawn(move || run_editor_program(&runner, &json!({"path":"main.zyl"})));
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            let (_, _, progress) = editor_run_progress(&state).expect("read cancellable prompt");
            let progress: Value = serde_json::from_str(&progress).expect("parse progress");
            if progress["active"] == true
                && progress["text"].as_str().unwrap_or("").contains("Name: ")
            {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "cancellable program did not publish its prompt"
            );
            thread::sleep(Duration::from_millis(10));
        }
        cancel_editor_run(&state).expect("cancel input-blocked console process");
        let (_, _, body) = run.join().expect("join cancelled console run").unwrap();
        let response: Value = serde_json::from_str(&body).expect("parse cancelled response");
        assert_eq!(response["cancelled"], true);
        fs::remove_dir_all(state.root.clone()).unwrap();
    }

    #[test]
    fn studio_console_run_can_be_cancelled_and_rejects_parallel_runs() {
        let state = project();
        fs::write(state.root.join("main.zyl"), "fn main() { loop { } }\n").unwrap();
        let runner = state.clone();
        let running =
            thread::spawn(move || run_editor_program(&runner, &json!({"path":"main.zyl"})));
        for _ in 0..100 {
            if state.active_runs.load(Ordering::Acquire) > 0 {
                break;
            }
            thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(state.active_runs.load(Ordering::Acquire), 1);
        assert_eq!(
            run_editor_program(&state, &json!({"path":"main.zyl"}))
                .unwrap_err()
                .0,
            429
        );
        let cancel = cancel_editor_run(&state).unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&cancel.2).unwrap()["cancelRequested"],
            true
        );
        let result = running.join().unwrap().unwrap();
        let payload: Value = serde_json::from_str(&result.2).unwrap();
        assert_eq!(payload["cancelled"], true);
        assert_eq!(payload["timedOut"], false);
        assert_eq!(state.active_runs.load(Ordering::Acquire), 0);
        fs::remove_dir_all(state.root.clone()).unwrap();
    }

    #[test]
    fn editor_symbols_come_from_linked_project_declarations() {
        let state = project();
        fs::write(
            state.root.join("main.zyl"),
            "pub class Customer { id: Int }\nstruct Invoice { id: Int }\nfn main() {}\nfn calculate_total() -> Int { return 1 }\n",
        )
        .expect("write project declarations");
        let response = editor_symbols(&state, "main.zyl", None).expect("load project symbols");
        let payload: Value = serde_json::from_str(&response.2).expect("decode symbols");
        let names = payload["symbols"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|item| item["label"].as_str())
            .collect::<Vec<_>>();
        assert!(names.contains(&"main"));
        assert!(names.contains(&"calculate_total"));
        let customer = payload["symbols"]
            .as_array()
            .unwrap()
            .iter()
            .find(|item| item["label"] == "Customer")
            .expect("public class should be available to Studio navigation");
        assert_eq!(customer["kind"], "class");
        assert_eq!(customer["detail"], "class");
        let _ = fs::remove_dir_all(state.root.clone());
    }

    #[test]
    fn editor_symbols_resolve_import_namespace_members_from_unsaved_source() {
        let state = project();
        fs::create_dir_all(state.root.join("src")).unwrap();
        fs::write(
            state.root.join("src/math.zyl"),
            "pub fn add(left: Int, right: Int) -> Int { return left + right }\nfn private_helper() -> Int { return 0 }\n",
        )
        .unwrap();
        let overlay = "# project helper\n// module import\nimport \"src/math.zyl\" as arithmetic\nfn main() { let total = arithmetic:: }\n";
        let response = editor_symbols(&state, "main.zyl", Some(overlay))
            .expect("load namespace members from unsaved imports");
        let payload: Value = serde_json::from_str(&response.2).unwrap();
        assert_eq!(payload["modules"].as_array().unwrap().len(), 1);
        assert_eq!(payload["modules"][0]["alias"], "arithmetic");
        let names = payload["modules"][0]["symbols"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|item| item["label"].as_str())
            .collect::<Vec<_>>();
        assert_eq!(names, ["add"]);
        assert!(!payload["symbols"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["label"] == "private_helper"));
        assert_eq!(
            fs::read_to_string(state.root.join("main.zyl")).unwrap(),
            "fn main() {}\n",
            "completion must not save or mutate the user's file"
        );
        let _ = fs::remove_dir_all(state.root.clone());
    }

    #[cfg(unix)]
    #[test]
    fn compiler_preview_directory_is_private_and_removed_after_use() {
        use std::os::unix::fs::PermissionsExt;

        let preview = create_editor_preview_directory().expect("create private preview");
        let path = preview.0.clone();
        assert_eq!(
            fs::metadata(&path)
                .expect("inspect preview permissions")
                .permissions()
                .mode()
                & 0o777,
            0o700
        );
        drop(preview);
        assert!(!path.exists(), "preview directory is cleaned up");
    }

    #[test]
    fn run_editor_program_does_not_auto_setup_an_unrelated_database() {
        let _environment = crate::TEST_ENVIRONMENT_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let state = project();
        let path = state.root.join("main.zyl");
        fs::write(
            state.root.join("zelyra.toml"),
            "name = \"test\"\n\n[capabilities]\ndatabase = true\n",
        )
        .expect("write config");
        let source = "database main { engine: mariadb }\ntable items { id: Id primary auto unit_price: Decimal required }\npage \"/\" { html { <h1>Test</h1> } }\n";
        fs::write(&path, source).expect("write web fixture");
        fs::write(
            state.root.join(".env"),
            "DATABASE_URL=postgres://invalid:invalid@127.0.0.1:5432/nonexistent\n",
        )
        .expect("write invalid env");

        let response = run_editor_program(&state, &json!({"path": "main.zyl"}))
            .expect("Studio should not apply the MariaDB schema to a PostgreSQL URL");
        assert_eq!(response.0, 200);
        let payload: Value = serde_json::from_str(&response.2).expect("decode run result");
        assert_eq!(payload["success"], false);
        assert_eq!(payload["webApp"], false);
        let stderr = payload["stderr"].as_str().unwrap();
        assert!(
            stderr.contains("E-DB-PRECISION"),
            "unexpected Studio run diagnostic: {stderr}"
        );
        assert!(!payload["stderr"]
            .as_str()
            .unwrap()
            .contains("schema setup stopped"));
        let _ = fs::remove_dir_all(state.root.clone());
    }
}
