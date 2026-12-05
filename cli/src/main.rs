#![recursion_limit = "256"]

use canonical_templates::canonical_template_modules;
use rand_core::{OsRng, RngCore};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque},
    env,
    fmt::Write as _,
    fs,
    io::{IsTerminal, Read, Write as _},
    net::{SocketAddr, TcpListener, ToSocketAddrs},
    path::{Path, PathBuf},
    process::ExitCode,
    process::Stdio,
    process::{Child, Command, Output},
    sync::{Arc, Mutex},
};
use tenant_boundary::validate_tenant_access_boundaries;
use zelyra_ast::{Program, Type};
use zelyra_database::{
    apply_mariadb, apply_postgres, apply_sqlite, build_schema, count_duplicate_value_groups,
    count_foreign_key_orphans, count_null_values, create_mariadb_database,
    create_mariadb_database_with_admin_url, diff, inspect_mariadb, inspect_postgres,
    inspect_sqlite, mariadb_schema_migration_lock_is_held, query_mariadb,
    sql::check_program as check_sql_program, table_has_rows, with_mariadb_schema_lock, Backend,
    DatabaseError, Query, QueryResult, QueryValue, Risk, Schema,
};
use zelyra_forms::{check_program as check_form_program, validate as validate_form};
use zelyra_hir::lower;
use zelyra_lexer::{lex, TokenKind};
use zelyra_parser::parse;
use zelyra_runtime::{
    check, check_apis, check_capabilities_with_grants, check_privacy,
    execute_api_function_with_capabilities_and_policies,
    execute_function_captured_with_capabilities_and_policies,
    execute_function_streaming_captured_with_host_services_and_capabilities_and_policies,
    execute_function_with_capabilities_and_policies,
    execute_outbox_function_with_capabilities_and_policies, verify as verify_program,
    FileSystemPolicy, HostFileMetadata, HostHttpResponse, HostServices, MailAccount, MailPolicy,
    NetworkPolicy, ProcessPolicy, RuntimePolicy, SystemHostServices, Value as RuntimeValue,
    VerificationResult, VerificationStatus, KNOWN_CAPABILITIES, MAX_CONFIGURED_FUNCTION_CALL_DEPTH,
};
use zelyra_web::{
    html_escape, parse_urlencoded, serve_app, serve_app_listener, ApiRoute, AuthRoute, CorsPolicy,
    CrudActionRoute, CrudRoute, CsrfProtection, FormRoute, ProjectUiCatalogs, Response, Route,
    RouteData, RouteQuery, TableViewFilter, TableViewFilterKind, TableViewRoute, UiLanguage,
    UiLevel, WebApp, PROJECT_THEME_CSS_PATH,
};
use zeroize::{Zeroize, Zeroizing};

#[cfg(test)]
static TEST_ENVIRONMENT_LOCK: Mutex<()> = Mutex::new(());

mod account_cli;
mod architecture;
mod auth_permission_schema;
mod auth_reset_limits;
mod calendar_admin;
mod calendar_public_booking;
mod calendar_views;
mod canonical_templates;
mod command_dispatch;
mod console;
mod database_cli;
mod decision_cli;
mod diagnostic_language;
mod diff_verify;
mod docs;
mod edit;
mod editor;
mod file_retention_admin;
mod formatter;
mod help;
mod holes;
mod impact;
mod language_service;
mod laravel_migrator;
mod lsp;
mod mail_overview;
mod mail_webhook;
mod module_cli;
mod module_init;
mod module_settings;
mod outbox_cli;
mod packages;
mod privacy_admin;
mod privacy_cli;
mod project;
mod project_layout;
mod proof_cli;
mod reflect;
mod route_cli;
mod semantic_index;
mod service_cli;
mod smt_cli;
mod storage_accounts_admin;
mod task_cli;
mod tenant_boundary;
mod terminal;
mod test_cli;
#[cfg(test)]
mod tests;
mod text_edit;
mod tutorial;
mod uninstall;
mod updater;
mod upload_cli;
mod wasm_cli;
use account_cli::{audit_command, auth_command};
#[cfg(test)]
use account_cli::{audit_rows_csv, audit_rows_json};
use database_cli::{database_command, inspect_for_backend};
#[cfg(test)]
use database_cli::{schema_fingerprint, schema_plan_json};
use formatter::format_source;
use holes::collect_typed_holes;
use impact::{build_impact_with_modules, build_impact_with_sources, focus_impact};
#[cfg(test)]
use module_cli::publish_directory_no_replace;
use module_cli::{
    context_command, context_entry, module_command, module_declaration_owners,
    module_uses_database, project_name,
};

const MARIADB_CRUD_TEMPLATE: &str = include_str!("../../examples/machine_form.zyl");
const MACHINE_MANAGEMENT_DEMO_DATA: &str =
    include_str!("../../examples/machine_management_demo.sql");
const MARIADB_MINIMAL_TEMPLATE: &str = include_str!("../../examples/mariadb_starter.zyl");
const MARIADB_AUTH_TEMPLATE: &str = include_str!("../../examples/auth.zyl");
const MARIADB_BUSINESS_TEMPLATE: &str = include_str!("../../examples/auth_crud_api.zyl");
const TABLER_CORE_CSS: &str = include_str!("../../assets/vendor/tabler/tabler.min.css");
const TABLER_UI_COMPATIBILITY_CSS: &str = r#"
:where(html[data-z-ui] .badge, html[data-z-ui] .badge *,
  html[data-z-ui] .bg-blue-lt, html[data-z-ui] .bg-green-lt,
  html[data-z-ui] .bg-orange-lt, html[data-z-ui] .bg-primary-lt,
  html[data-z-ui] .bg-secondary-lt, html[data-z-ui] .bg-success-lt,
  html[data-z-ui] .bg-warning-lt, html[data-z-ui] .bg-danger-lt,
  html[data-z-ui] .bg-azure-lt) { color: #000 !important; }
:where(html[data-z-ui] .badge.bg-blue:not(.bg-blue-lt),
  html[data-z-ui] .badge.bg-green:not(.bg-green-lt),
  html[data-z-ui] .badge.bg-primary:not(.bg-primary-lt),
  html[data-z-ui] .badge.bg-secondary:not(.bg-secondary-lt),
  html[data-z-ui] .badge.bg-success:not(.bg-success-lt),
  html[data-z-ui] .badge.bg-danger:not(.bg-danger-lt)) { color: #fff !important; }
/* Tabler warning and orange backgrounds keep their contrasting dark text. */
"#;
const MARIADB_DATABASE_DECLARATION: &str = "database main {\n    engine: mariadb\n}\n\n";
const MARIADB_DATABASE_MODULE: &str = "database main {\n    engine: mariadb\n}\n";
const PROJECT_THEME_TEMPLATE: &str = r#"/*
Projekt-CSS für Zelyra UI. Diese Datei wird nach dem UI-Stylesheet geladen;
du kannst hier vorhandene Komponenten anpassen, ohne Framework-Dateien zu ändern.

So überschreibst du vorhandene UI-Gestaltung:
1. Begrenze eigene Regeln auf :where(html[data-z-ui]) oder nutze z- Klassen.
2. Ändere Farben über --z- Tokens. Primär-Hintergrund und Textfarbe gehören
   zusammen: --z-color-primary und --z-color-on-primary.
3. Für einzelne Komponenten kannst du z. B. .z-card oder .z-button ergänzen.
   Eigene CSS-Klassen kannst du im HTML deiner Zelyra-Seiten verwenden.
4. Halte Selektoren möglichst spezifitätsarm; !important ist normalerweise
   nicht nötig. Die UI-Dokumentation steht unter https://siedelmann.com/handbuch.

Für ein vollständig ersetzendes Stylesheet setze ZELYRA_UI_STYLESHEET in .env.
Diese Datei wird an Browser ausgeliefert: niemals Passwörter, API-Schlüssel
oder andere private Daten eintragen.
Token- und Konfigurationsreferenz: https://github.com/sf1976/zelyra/blob/main/docs/env.md
*/
:where(html[data-z-ui]) {
    /* Pair foreground and background tokens when changing a color. */
    /* --z-color-primary: #3157a4; */
    /* --z-color-on-primary: #ffffff; */
    /* --z-color-primary-hover: #274889; */
    /* --z-color-primary-soft: #eaf0fb; */
    /* --z-color-success: #16734c; */
    /* --z-color-on-success: #ffffff; */
    /* --z-color-success-soft: #e9f6ef; */
    /* --z-color-warning: #795000; */
    /* --z-color-on-warning: #ffffff; */
    /* --z-color-warning-soft: #fff4d8; */
    /* --z-color-danger: #a12e39; */
    /* --z-color-on-danger: #ffffff; */
    /* --z-color-danger-soft: #fff0f0; */
    /* --z-color-info: #175e83; */
    /* --z-color-on-info: #ffffff; */
    /* --z-color-info-soft: #eaf5fa; */
    /* --z-color-canvas: #f4f6fa; */
    /* --z-color-surface: #ffffff; */
    /* --z-color-surface-raised: #ffffff; */
    /* --z-color-text: #182230; */
    /* --z-color-text-muted: #526174; */
    /* --z-color-border: #d8e0e9; */
    /* --z-color-focus: #275fc5; */
    /* --z-color-link: #244f9a; */
    /* --z-font-sans: system-ui, -apple-system, "Segoe UI", sans-serif; */
    /* --z-font-mono: ui-monospace, "Cascadia Code", monospace; */
    /* --z-font-size: 1rem; */
    /* --z-line-height: 1.5; */
    /* --z-space-1: .25rem; */
    /* --z-space-2: .5rem; */
    /* --z-space-3: .75rem; */
    /* --z-space-4: 1rem; */
    /* --z-space-5: 1.25rem; */
    /* --z-space-6: 1.5rem; */
    /* --z-space-8: 2rem; */
    /* --z-radius-sm: .35rem; */
    /* --z-content-width: 76rem; */
    /* --z-radius-pill: 999px; */
    /* --z-shadow-sm: 0 1px 3px rgb(20 34 54 / 8%); */
    /* --z-shadow-md: 0 12px 32px rgb(20 34 54 / 12%); */
    /* --z-control-height: 2.75rem; */
    /* --z-radius-md: .65rem; */
    /* --z-radius-lg: 1rem; */
    /* --z-layer-sticky: 10; */
    /* --z-layer-dropdown: 20; */
    /* --z-layer-dialog: 100; */
    /* --z-layer-toast: 120; */
    /* --z-motion-fast: 140ms; */
    /* --z-motion-normal: 220ms; */
}
"#;

fn usage() {
    eprintln!("  global: [--error-language en|de] selects supported diagnostic text (default: en)");
    eprintln!(
        "  zelyra uninstall [--yes] [--dry-run] removes the active installation after confirmation"
    );
    eprintln!("  zelyra --tutorial invoice [directory] [--no-start] creates the guided invoice app, starts it, and opens the browser");
    eprintln!("  zelyra editor [directory] [--port <port>] [--no-open] starts local Studio and opens the default browser");
    eprintln!("  zelyra lsp starts the local JSON-RPC language server over stdio");
    eprintln!(
        "  zelyra files cleanup|backup|restore|transfers [main.zyl] [options] manages private uploads and persistent transfers; restore requires --apply\n  zelyra files transfers <setup|list|recover> [main.zyl] [options]\n  zelyra privacy setup-ledger <file.zyl> initializes the privacy retention ledger tables"
    );
    eprintln!(
        "  zelyra console [entry.zyl] starts an incremental AST language REPL (sandbox by default)"
    );
    eprintln!("  zelyra import laravel analyze|generate <project> imports selected website behavior as native Zelyra modules");
    eprintln!("  zelyra migrate-layout --check [entry.zyl] [--format human|json] previews source placement without changing files");
    eprintln!("  zelyra text edit <plan.zedit> [--apply --plan-id sha256:<id>] previews or applies checked text edits");
    eprintln!("  zelyra certify <file.zyl> [--output zelyra-proof.json]");
    eprintln!("  zelyra diff-verify <before.zyl> <after.zyl> [--fail-on-privilege-escalation]");
    eprintln!("  zelyra build <file.zyl> --bundle --output <directory> --signing-key <key.pkcs8>");
    eprintln!("  zelyra explain <file.zyl> [--entry <function> [--entry-args '<JSON-array>']]");
    eprintln!("  zelyra wasm run <module.wasm> <export> [<i32>...]");
    eprintln!("  impact focus: use `--symbol <kind:name>` to inspect one known node");
    eprintln!("  module plan: `zelyra module plan <entry.zyl> <module.zyl|resource-id>` previews known dependencies");
    eprintln!("  module bundle: `zelyra module bundle <entry.zyl> <module.zyl|resource-id> --output <dir> [--dry-run] [--docker --compiler-ref <40-char-commit>]` plans or writes a checked experimental bundle");
    eprintln!("  module bundle --dry-run emits a machine-readable file plan without publishing the bundle");
    eprintln!("  package keygen|sign|verify|trust manages signed Zelyra source packages and trusted publishers");
    eprintln!("  package registry build <dir> [--output index.json] builds a deterministic static-host registry index");
    eprintln!(
        "  package search <index-url> [name-filter] searches an untrusted static registry index"
    );
    eprintln!("  package add <index-url> <name> <exact-version> --as <alias> installs one explicitly trusted package release");
    eprintln!("  package update <index-url> <name> <exact-version> --as <alias> explicitly upgrades one dependency to an exact release");
    eprintln!("  package remove <alias> removes a dependency and refreshes its lock while retaining cached sources");
    eprintln!(
        "  package cache clean [--apply] previews or removes unreferenced cached package versions"
    );
    eprintln!(
        "  package recover [--apply] previews or restores an interrupted package transaction"
    );
    eprintln!("  package lock [entry.zyl] [--check|--update] resolves local packages and checks or writes zelyra.lock");
    eprintln!("  doctor supports `--env-file <path>` for generated MariaDB projects");
    eprintln!("  setup supports `--database`, `--schema`, `--all`, `--host-port`, `--db-host-port`, and `--web [--port <port>]`");
    eprintln!("  outbox: `setup [file.zyl]`, `list [file.zyl] [--limit <1..200>] [--format text|json]`, `requeue <event-id> [file.zyl]`, or `run [file.zyl] --handler <event.type=function_name> [--once] [--lease-seconds <5..3600>]");
    eprintln!("  Detailhilfe / detailed help: `zelyra fmt --help`, `zelyra init --help`, or `zelyra db plan --help` shows options and examples");
    eprintln!("{}", terminal::help(&format!("Zelyra {}\n\nUsage:\n  zelyra --help\n  zelyra --version\n  zelyra version\n  zelyra update [--check]\n  zelyra uninstall [--yes] [--dry-run]\n  zelyra --tutorial invoice [directory] [--no-start]\n  zelyra new <directory> [--layout standard [--strict]] [--mariadb] [--template minimal|mariadb-crud|mariadb-auth|mariadb-business] [--web-port <port>] [--host-port <port>] [--db-host-port <port>]\n  zelyra init [directory] [--mariadb] [--template minimal|mariadb-crud|mariadb-auth|mariadb-business] [--web-port <port>] [--host-port <port>] [--db-host-port <port>]\n  zelyra setup [directory] [--database|--schema|--all] [--host-port <port>] [--db-host-port <port>]\n  zelyra setup [directory] --web [--port <port>]\n  zelyra check <file.zyl> [--format human|json]\n  zelyra fmt <file.zyl> [--check]\n  zelyra impact <file.zyl> [--format human|json]\n  zelyra edit --format=json [--apply] <change.json>\n  zelyra context <file.zyl> [--format human|json]\n  zelyra config <file.zyl> [--format human|json]\n  zelyra build <file.zyl>\n  zelyra run <file.zyl> [--entry <function> [--entry-args <JSON-array>]] [--backend ast|mir|bytecode] [--optimize-mir] [--max-steps <n>]\n  zelyra test [path] [--filter <substring>] [--format human|json]\n  zelyra serve <file.zyl> [address]\n  zelyra routes <entry.zyl> [--format human|json]\n  zelyra reflect <entry.zyl> [--format=json|human]\n  zelyra editor [directory] [--port <port>] [--no-open]\n  zelyra import laravel analyze <project> --report <file> [--inspect-database]\n  zelyra import laravel generate <project> --output <new-directory> (--table <name>... | --all-supported)\n  zelyra module init <directory> --name <package-name> [--version <semver>]\n  zelyra module plan <entry.zyl> <module.zyl|resource-id>\n  zelyra module bundle <entry.zyl> <module.zyl|resource-id> --output <dir> [--docker --compiler-ref <40-character-commit>]\n  zelyra package lock [entry.zyl] [--check|--update]\n  zelyra doctor [file.zyl] [--port <port>] [--json]\n  zelyra verify <file.zyl> [--json] [--smt-solver <path> [--smt-solver-arg <arg>...]] [--smt-solver-version <version>] [--smt-timeout-ms <1..60000>]\n  zelyra privacy <map|export-plan|erase-plan> <file.zyl> [--format human|json|md]\n  zelyra privacy setup-ledger <file.zyl>\n  zelyra doc <file.zyl> [--openapi|--typescript|--states|--workflows]\n  zelyra auth hash-password [--stdin]\n  zelyra auth role <grant|revoke> <file.zyl> <user-id> <role>\n  zelyra auth role-permission <grant|revoke> <file.zyl> <role> <permission>\n  zelyra audit inspect <file.zyl> [--limit <n>]\n  zelyra audit export <file.zyl> [--limit <n>] [--format json|csv]\n  zelyra audit verify <file.zyl>\n  zelyra audit prune <file.zyl> --before <timestamp> [--confirm]\n  zelyra form validate <file.zyl> <FormName> [field=value ...]\n  zelyra outbox <setup|list|requeue|run> [file.zyl] [options]\n  zelyra task <list|run> <main.zyl> [command] [options]\n  zelyra schedule <list|export> <main.zyl> [options]\n  zelyra service <install|change|status|restart|remove> [--port <port>]\n  zelyra db <create|setup|bootstrap|inspect|map|plan|apply|history> <file.zyl>\n  zelyra files cleanup|backup|restore [main.zyl] [options]\n  zelyra files transfers <setup|list|recover> [main.zyl] [options]\n\nSchnelleinstieg\n  Geführtes Rechnungstutorial:\n    zelyra --tutorial invoice                 Erstellt Projekt, Datenbank und Schema, startet die Anwendung und öffnet den Browser.\n    Die ausgegebene Anwendungsadresse manuell öffnen, falls kein Browser startet.\n    zelyra editor invoice-tutorial            Öffnet Studio für das Tutorialprojekt.\n  Kleines eigenes Projekt:\n    zelyra init ./mein-projekt                Erstellt ein minimales Projekt ohne Datenbank.\n    cd mein-projekt && zelyra run main.zyl    Startet das Programm direkt.\n    zelyra editor                              Startet Studio im aktuellen Ordner und öffnet den Standardbrowser.\n\nWichtige Befehle\n  init/new  Projektgerüst erstellen; init ist der kurze Einstieg, new bietet Vorlagen und Optionen.\n  check     Datei oder Projekt auf Syntax- und Compilerfehler prüfen.\n  run       Ein Zelyra-Programm direkt ausführen.\n  serve     Eine Webanwendung lokal starten.\n  setup     MariaDB-Projekt vorbereiten; `--all` startet Stack und Schema sichtbar. `.` bedeutet aktuelles Verzeichnis, `./test_a` einen Unterordner.\n  db plan   Schemaänderungen zuerst nur anzeigen; db apply setzt einen geprüften Plan um.\n  db create Gibt CREATE-SQL aus; `db setup` richtet das MariaDB-Schema ein.\n  files     Alte, nicht referenzierte Uploads standardmäßig nur vorschauen; Löschen erfordert Wartungsfenster-Bestätigung.\n  files transfers  Transfer-Journal einrichten, prüfen und unterbrochene Transfers wiederaufnehmen.\n  privacy setup-ledger  Privacy-Ledger-Tabellen in der konfigurierten Projektdatenbank einrichten.\n  outbox    Transaktionale Ereignisse einrichten, prüfen und mit Handlern verarbeiten.\n  task      Native Command-Definitionen anzeigen und compilergeprüft ausführen.\n  schedule  Native Zeitpläne anzeigen oder als Cron-Vorschau ausgeben.\n  service   Linux-systemd-Benutzerdienst mit festem Port installieren und verwalten.\n  routes    `zelyra routes main.zyl` listet deklarierte Seiten, APIs und erzeugte Ressourcenrouten; `--format json` liefert maschinenlesbare Ausgabe.\n  reflect   Prüft das Projekt und exportiert Symbole, Schema, Routen, APIs, Forms und Contracts als versioniertes JSON.\n  editor    Startet den lokalen Studio-Server und öffnet den Standardbrowser; ohne Argument gilt der aktuelle Ordner. `--no-open` überspringt den Browserstart.\n  module init Erstellt ein lokales, offline nutzbares Paketgerüst.\n  uninstall Entfernt nach Bestätigung die aktive Binärdatei; paketverwaltete Installationen werden mit dem Paketmanager entfernt.\n\nGetting started\n  Guided invoice tutorial:\n    zelyra --tutorial invoice                 Creates the project, database, and schema, starts the app, and opens the browser.\n    Open the printed application URL manually if no browser starts.\n    zelyra editor invoice-tutorial            Opens Studio for the tutorial project.\n  Small project of your own:\n    zelyra init ./my-project                  Creates a minimal project without a database.\n    cd my-project && zelyra run main.zyl      Runs the program directly.\n    zelyra editor                              Starts Studio in the current folder and opens the default browser.\n\nKey commands\n  init/new  Create a project; init is the short path, new offers templates and options.\n  check     Check a file or project for syntax and compiler errors.\n  run       Execute a Zelyra program directly.\n  console   Evaluate Zelyra expressions interactively; database writes roll back by default.\n  serve     Start a web application locally.\n  setup     Prepare a MariaDB project; `--all` visibly starts the stack and applies the schema. `.` is the current folder, `./test_a` a subfolder.\n  db plan   Preview schema changes; db apply applies a reviewed plan.\n  db create Emit CREATE SQL; `db setup` initializes the MariaDB database and schema.\n  files     Preview old unreferenced uploads by default; deletion requires maintenance-window acknowledgement.\n  files transfers  Set up the transfer journal, inspect it, and recover interrupted transfers.\n  privacy setup-ledger  Initialize privacy ledger tables in the configured project database.\n  outbox    Set up, inspect, and process transactional events with explicit handlers.\n  task      List and run native, compiler-checked command declarations.\n  schedule  List native schedules or print a cron preview.\n  service   Install and manage a Linux systemd user service with a fixed port.\n  routes    `zelyra routes main.zyl` lists declared pages, APIs, and generated resource routes; use `--format json` for machine-readable output.\n  editor    Start the local Studio server and open the default browser; defaults to the current folder. Use `--no-open` to skip browser launch.\n  module init Create a local package starter without network or build scripts.\n  uninstall Remove the active executable after confirmation; use its package manager for managed installs.\n\nColor: set ZELYRA_COLOR=always|never|auto; NO_COLOR disables automatic ANSI output. Key help headings and commands use a terminal-safe palette.", env!("CARGO_PKG_VERSION"))));
}

fn version_command() -> ExitCode {
    println!(
        "{}",
        terminal::success(&format!("zelyra {}", env!("CARGO_PKG_VERSION")))
    );
    ExitCode::SUCCESS
}

const MACHINE_SCHEMA_VERSION: &str = "1";

use diagnostic_language::ErrorLanguage;

struct JsonDiagnosticCollector {
    path: String,
    source: String,
    diagnostics: Vec<Value>,
}

thread_local! {
    static JSON_DIAGNOSTICS: RefCell<Option<JsonDiagnosticCollector>> = const { RefCell::new(None) };
    static PROJECT_SOURCES: RefCell<Vec<project::ProjectSource>> = const { RefCell::new(Vec::new()) };
    static PROJECT_MODULES: RefCell<Vec<project::ProjectModule>> = const { RefCell::new(Vec::new()) };
    static ERROR_LANGUAGE: std::cell::Cell<ErrorLanguage> = const { std::cell::Cell::new(ErrorLanguage::English) };
}

fn set_error_language(language: ErrorLanguage) {
    ERROR_LANGUAGE.with(|selected| selected.set(language));
}

fn database_usage() {
    eprintln!(
        "Usage:\n  zelyra db create <file.zyl>\n  zelyra db setup <file.zyl>\n  zelyra db check <file.zyl>\n  zelyra db bootstrap <file.zyl>\n  zelyra db inspect <file.zyl>\n  zelyra db map <file.zyl> [--format=text|json]\n  zelyra db plan <file.zyl> [--format=text|json] [--zero-downtime]\n  zelyra db apply <file.zyl> [--plan-id <sha256:...>] [--allow-risky]\n  zelyra db apply <file.zyl> --zero-downtime --phase <expand|backfill|contract> --plan-id <sha256:...> [--confirm-contract]\n  zelyra db history <file.zyl> [--format=text|json]\n  zelyra db console [file.zyl]\n  zelyra db query <file.zyl> <SQL> [--format table|json|csv] [--tenant <id>] [--limit <n>] [--allow-mutation]\n\n`db create` prints checked CREATE SQL and does not connect to or create a database. `db setup` applies declared schemas idempotently on MariaDB, PostgreSQL, and SQLite.\n`db check` diagnoses configuration, connection, authentication, database existence, schema permissions, and initialization without changing the database.\nFor a generated local MariaDB project, `zelyra setup <directory> --all` starts its Docker stack and applies the schema.\nUse a plan id from `db plan --format=json` to refuse applying a plan if the database schema changed after review.\n`db plan --zero-downtime` emits a versioned, read-only expand/backfill/contract plan. Apply one phase at a time with the reviewed plan id; backfill runs at most 100 batches of 500 rows per invocation and can be resumed. Contract requires `--confirm-contract`. Unsupported schema changes fail closed. Row counts and lock duration are not estimated.\nThe read-only database map groups declared tables by source module and reports live tables without a declaration; module ownership is advisory.\nMariaDB and MySQL schema migrations are journaled; use `db history` to inspect progress and interrupted runs.\n`db console` starts the host database client with project credentials supplied through environment variables, never command-line password arguments. `db query` uses a database-enforced read-only transaction by default; `--allow-mutation` permits transactional INSERT, UPDATE, DELETE, and REPLACE. DDL and administrative SQL are rejected because some engines commit DDL implicitly. `--tenant` binds an explicit `:tenant_id` parameter and does not add row filters.\n--allow-destructive remains available for DESTRUCTIVE plans only.\nA project database uses ZELYRA_DATABASE_<NAME>_URL (for example ZELYRA_DATABASE_MAIN_URL); DATABASE_URL remains a compatibility fallback. Project `.env` values load automatically, with process environment taking precedence."
    );
}

const DEFAULT_WEB_PORT: u16 = 3000;
const DEFAULT_DATABASE_HOST_PORT: u16 = 3306;
const DEFAULT_SETUP_WEB_PORT: u16 = 3030;
const PROJECT_THEME_CSS_FILE: &str = "zelyra.theme.css";
const PROJECT_THEME_CSS_MAX_BYTES: u64 = 128 * 1024;
const PROJECT_UI_CSS_MAX_BYTES: u64 = 512 * 1024;
const PROJECT_LOCALE_DIRECTORY: &str = "locales";
const PROJECT_LOCALE_MAX_BYTES: u64 = 256 * 1024;

struct ProjectOptions {
    allow_current_directory: bool,
    with_mariadb: bool,
    crud_template: bool,
    auth_template: bool,
    business_template: bool,
    canonical_layout: bool,
    strict_architecture: bool,
    web_port: u16,
    host_port: u16,
    database_host_port: u16,
    host_port_given: bool,
    database_host_port_given: bool,
}

#[derive(Default)]
struct SetupOptions {
    host_port: Option<u16>,
    database_host_port: Option<u16>,
}

struct LocalEnvSetup {
    created: bool,
    port_notes: Vec<String>,
}

fn parse_web_port(value: &str) -> Result<u16, String> {
    parse_port(value, "web")
}

fn parse_database_host_port(value: &str) -> Result<u16, String> {
    parse_port(value, "database host")
}

fn parse_port(value: &str, label: &str) -> Result<u16, String> {
    let port = value
        .parse::<u16>()
        .map_err(|_| format!("{label} port `{value}` must be an integer between 1 and 65535"))?;
    if port == 0 {
        return Err(format!("{label} port must be between 1 and 65535"));
    }
    Ok(port)
}

fn port_is_available(port: u16) -> bool {
    TcpListener::bind(("127.0.0.1", port)).is_ok()
}

fn find_free_port(start: u16, reserved: &[u16]) -> Option<u16> {
    (start..=u16::MAX).find(|port| !reserved.contains(port) && port_is_available(*port))
}

fn resolve_host_port(
    requested: u16,
    explicitly_given: bool,
    label: &str,
    auto_select: bool,
    reserved: &[u16],
) -> Result<(u16, Option<String>), String> {
    if !explicitly_given && !auto_select {
        return Ok((requested, None));
    }
    if port_is_available(requested) && !reserved.contains(&requested) {
        return Ok((requested, None));
    }
    if explicitly_given {
        return Err(format!(
            "{label} port {requested} is already in use; choose a different port"
        ));
    }
    let selected = find_free_port(requested.saturating_add(1), reserved).ok_or_else(|| {
        format!("could not find a free {label} port after {requested}; choose a port explicitly")
    })?;
    Ok((
        selected,
        Some(format!(
            "{label} port {requested} is unavailable; selected free port {selected}"
        )),
    ))
}

fn resolve_project_host_ports(
    path: &str,
    options: &ProjectOptions,
) -> Result<(u16, u16, Vec<String>), String> {
    if !options.with_mariadb {
        return Ok((options.host_port, options.database_host_port, Vec::new()));
    }
    let env_exists = std::path::Path::new(path).join(".env").is_file();
    let auto_select = !env_exists;
    let (host_port, host_note) = resolve_host_port(
        options.host_port,
        options.host_port_given,
        "web host",
        auto_select,
        &[],
    )?;
    let (database_host_port, database_note) = resolve_host_port(
        options.database_host_port,
        options.database_host_port_given,
        "MariaDB host",
        auto_select,
        &[host_port],
    )?;
    let notes = [host_note, database_note].into_iter().flatten().collect();
    Ok((host_port, database_host_port, notes))
}

fn generate_local_secret() -> Result<String, String> {
    let mut bytes = [0_u8; 24];
    OsRng
        .try_fill_bytes(&mut bytes)
        .map_err(|error| format!("cannot generate a local secret: {error}"))?;
    let mut secret = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        write!(&mut secret, "{byte:02x}").expect("writing to a String cannot fail");
    }
    Ok(secret)
}

fn isolate_invoice_tutorial_compose_project(directory: &std::path::Path) -> Result<(), String> {
    let compose_file = directory.join("docker-compose.mariadb.yml");
    let contents = fs::read_to_string(&compose_file)
        .map_err(|error| format!("cannot read `{}`: {error}", compose_file.display()))?;
    if contents.lines().any(|line| line.starts_with("name:")) {
        return Ok(());
    }
    let identifier = generate_local_secret()?;
    let project_name = format!("zelyra-invoice-{}", &identifier[..32]);
    let updated = format!("name: {project_name}\n\n{contents}");
    fs::write(&compose_file, updated)
        .map_err(|error| format!("cannot update `{}`: {error}", compose_file.display()))
}

fn invoice_tutorial_project(directory: &std::path::Path) -> bool {
    fs::read_to_string(directory.join("zelyra.tutorial"))
        .is_ok_and(|marker| marker.trim() == "invoice-v1")
}

fn compose_file_has_project_name(directory: &std::path::Path) -> bool {
    fs::read_to_string(directory.join("docker-compose.mariadb.yml"))
        .is_ok_and(|contents| contents.lines().any(|line| line.starts_with("name:")))
}

fn is_database_auth_rejection(details: &str) -> bool {
    let details = details.to_ascii_lowercase();
    details.contains("error 1045") || details.contains("access denied for user")
}

fn invoice_tutorial_database_recovery_required(directory: &std::path::Path, details: &str) -> bool {
    invoice_tutorial_project(directory)
        && !compose_file_has_project_name(directory)
        && is_database_auth_rejection(details)
}

fn mariadb_env_template(web_port: u16, host_port: u16, database_host_port: u16) -> String {
    format!(
        r#"# Zelyra local MariaDB configuration.
# This file is safe to edit locally but must never be committed.
#
# The active values below configure the generated MariaDB Compose project and
# the default German, guided Zelyra experience. Change language to `en` or
# level to `work` for the concise English work interface.
# The database host port is active so the CLI and Compose always use the
# selected port together.
ZELYRA_DB_HOST_PORT={database_host_port}
ZELYRA_LANGUAGE=de
ZELYRA_LEVEL=learn
ZELYRA_ALLOWED_HOSTS=localhost,127.0.0.1,[::1]
ZELYRA_UI_STYLESHEET=zelyra
ZELYRA_DB_CONNECT_TIMEOUT_SECS=10
ZELYRA_DB_QUERY_TIMEOUT_SECS=30
ZELYRA_DB_POOL_MAX_SIZE=8
ZELYRA_DB_POOL_WAIT_TIMEOUT_SECS=10
# Local Docker MariaDB uses an isolated bridge network. For a remote database,
# use `required` and configure a trusted CA if it is not in the built-in roots.
ZELYRA_DB_TLS_MODE=disabled
# Optional absolute CA path, readable inside the Zelyra container/process.
# ZELYRA_DB_TLS_CA_CERT_FILE=
# Optional transactional application email. Grant the Email capability and
# allow this exact host in [network].allowed_hosts. For local development,
# use a loopback SMTP test sink; never point local tests at real recipients.
# ZELYRA_SMTP_HOST=127.0.0.1
# ZELYRA_SMTP_PORT=1025
# ZELYRA_SMTP_SECURITY=local_plaintext
# ZELYRA_SMTP_FROM=Zelyra <no-reply@example.test>
# ZELYRA_SMTP_USERNAME=
# ZELYRA_SMTP_PASSWORD=
# For operator-owned SMTP accounts per tenant, copy
# secrets/mail-accounts.example.toml to secrets/mail-accounts.toml, set mode 0600,
# and use only ZELYRA_MAIL_ACCOUNTS_FILE (do not combine with ZELYRA_SMTP_*).
# ZELYRA_MAIL_ACCOUNTS_FILE=secrets/mail-accounts.toml
# Queue with mail_queue and deliver only through an explicit outbox worker.
# See https://github.com/sf1976/zelyra/blob/main/docs/mail.en.md
# Optional shared private S3-compatible FileRef storage. Local storage remains
# the default. Keep access secrets in this ignored .env file or a secret store;
# never put them in zelyra.toml, source code, or a request.
# ZELYRA_STORAGE_BACKEND=s3
# ZELYRA_STORAGE_S3_ENDPOINT=https://s3.eu-central-1.amazonaws.com
# ZELYRA_STORAGE_S3_REGION=eu-central-1
# ZELYRA_STORAGE_S3_BUCKET=company-private-files
# ZELYRA_STORAGE_S3_ACCESS_KEY_ID=
# ZELYRA_STORAGE_S3_SECRET_ACCESS_KEY=
# ZELYRA_STORAGE_S3_PREFIX=zelyra
# Private/ULA self-hosted endpoints require explicit opt-in; link-local remains blocked.
# ZELYRA_STORAGE_S3_ALLOW_PRIVATE_ENDPOINT=false
# Plain HTTP is permitted only for an explicitly enabled loopback test service.
# ZELYRA_STORAGE_S3_ALLOW_LOCAL_HTTP=false
# Optional private CA path; for Compose, mount it read-only into the container.
# ZELYRA_STORAGE_S3_CA_CERT=/run/secrets/s3-ca.pem
# For separate operator-owned tenant accounts, copy
# secrets/storage-accounts.example.toml to storage-accounts.toml, set its mode
# to 0600, and use backend=tenant_accounts. In Compose, keep the file in ./secrets.
# ZELYRA_STORAGE_BACKEND=tenant_accounts
# ZELYRA_STORAGE_ACCOUNTS_FILE=secrets/storage-accounts.toml
# Optional password recovery mail delivery. Configure these values only when
# auth declares a reset_tokens table; credentials remain local secrets.
# ZELYRA_PUBLIC_BASE_URL=https://app.example.test
# ZELYRA_RESET_DELIVERY_KEY=replace-with-64-hex-characters
# Optional multi-factor-authentication encryption key. Generate 32 random
# bytes as 64 hexadecimal characters and keep the same secret for every app
# instance. Do not use the example text as a real key.
# ZELYRA_MFA_ENCRYPTION_KEY=
# Optional local bearer-token protection for routes that use the local auth
# integration. Set a private value and the exact comma-separated permissions.
# ZELYRA_AUTH_TOKEN=
# ZELYRA_AUTH_PERMISSIONS=customers.view,customers.edit
ZELYRA_DATABASE_MAIN_URL=mariadb://zelyra:change-me@127.0.0.1:${{ZELYRA_DB_HOST_PORT:-3306}}/zelyra_app
# Compatibility fallback used by CRUD routes and tools that do not select a named database.
DATABASE_URL=mariadb://zelyra:change-me@127.0.0.1:${{ZELYRA_DB_HOST_PORT:-3306}}/zelyra_app
MARIADB_DATABASE=zelyra_app
MARIADB_USER=zelyra
MARIADB_PASSWORD=change-me
MARIADB_ROOT_PASSWORD=change-me-root

# Optional web port overrides. The generated Compose file already contains
# the selected defaults below, so these lines can remain commented out.
# ZELYRA_WEB_PORT={web_port}
# ZELYRA_HOST_PORT={host_port}

# Optional public hostnames or IP addresses, comma-separated. Add the host
# used in your browser when serving through a LAN address or reverse proxy.
# ZELYRA_ALLOWED_HOSTS=localhost,127.0.0.1,[::1],app.example.com

# Optional feature switches. They default to true and are normally not needed.
# ZELYRA_FEATURE_WEB=true
# ZELYRA_FEATURE_API=true
# ZELYRA_FEATURE_CRUD=true
# ZELYRA_FEATURE_AUTH=true
# ZELYRA_FEATURE_AUDIT=true

# Optional local request protection and application settings.
# ZELYRA_MODE=development

# Optional native Commands and schedules. First declare `command` and
# `schedule` in main.zyl, then review the compiler-checked schedule and export
# a cron preview. The deploy directory must exist before export.
# zelyra check main.zyl
# zelyra task list main.zyl
# zelyra schedule list main.zyl
# mkdir -p deploy
# zelyra schedule export main.zyl --format cron --output deploy/zelyra.cron
# Review deploy/zelyra.cron, then add its appropriate lines with `crontab -e`.
# This preview does not install or enable a cron job automatically.
# See https://github.com/sf1976/zelyra/blob/main/docs/tasks.de.md

# Optional CORS settings belong in zelyra.toml and should only be enabled with
# an explicit project decision. Do not put production secrets in this file.
"#
    )
}

fn template_port(template: &str, key: &str, fallback: u16) -> u16 {
    template
        .lines()
        .map(str::trim)
        .map(|line| line.strip_prefix('#').unwrap_or(line).trim())
        .find_map(|line| {
            line.strip_prefix(&format!("{key}="))
                .and_then(|value| parse_port(value.trim(), key).ok())
        })
        .unwrap_or(fallback)
}

fn replace_template_env_assignment(template: &str, key: &str, value: u16, active: bool) -> String {
    let mut replaced = false;
    let mut lines = template
        .lines()
        .map(|line| {
            let trimmed = line.trim_start();
            let setting = trimmed.strip_prefix('#').unwrap_or(trimmed).trim_start();
            if setting.starts_with(&format!("{key}=")) {
                replaced = true;
                let indentation = &line[..line.len() - trimmed.len()];
                if active {
                    format!("{indentation}{key}={value}")
                } else {
                    format!("{indentation}# {key}={value}")
                }
            } else {
                line.to_owned()
            }
        })
        .collect::<Vec<_>>();
    if !replaced {
        lines.push(if active {
            format!("{key}={value}")
        } else {
            format!("# {key}={value}")
        });
    }
    lines.join("\n") + "\n"
}

fn prepared_local_env_template(
    directory: &std::path::Path,
    options: &SetupOptions,
) -> Result<(String, Vec<String>), String> {
    let mut template = local_mariadb_template(directory)?;
    let requested_host_port = options
        .host_port
        .unwrap_or_else(|| template_port(&template, "ZELYRA_HOST_PORT", DEFAULT_WEB_PORT));
    let template_database_host_port =
        template_port(&template, "ZELYRA_DB_HOST_PORT", DEFAULT_DATABASE_HOST_PORT);
    let requested_database_host_port = options
        .database_host_port
        .unwrap_or(template_database_host_port);
    let (host_port, host_note) = resolve_host_port(
        requested_host_port,
        options.host_port.is_some(),
        "web host",
        true,
        &[],
    )?;
    let (database_host_port, database_note) = resolve_host_port(
        requested_database_host_port,
        options.database_host_port.is_some(),
        "MariaDB host",
        true,
        &[host_port],
    )?;
    if database_host_port != template_database_host_port
        && !template.contains("${ZELYRA_DB_HOST_PORT")
    {
        return Err(
            "cannot safely select a MariaDB port because the database URL does not use ${ZELYRA_DB_HOST_PORT:-...}; update the template explicitly or choose a matching free port"
                .into(),
        );
    }
    if options.host_port.is_some() || host_port != requested_host_port {
        template = replace_template_env_assignment(&template, "ZELYRA_HOST_PORT", host_port, true);
    }
    template =
        replace_template_env_assignment(&template, "ZELYRA_DB_HOST_PORT", database_host_port, true);
    Ok((
        template,
        [host_note, database_note].into_iter().flatten().collect(),
    ))
}

fn render_local_env(template: &str) -> Result<String, String> {
    let database_password = generate_local_secret()?;
    let root_password = generate_local_secret()?;
    Ok(template
        .replace(
            "ZELYRA_DATABASE_MAIN_URL=mariadb://zelyra:change-me@127.0.0.1:${ZELYRA_DB_HOST_PORT:-3306}/zelyra_app",
            &format!(
                "ZELYRA_DATABASE_MAIN_URL=mariadb://zelyra:{database_password}@127.0.0.1:${{ZELYRA_DB_HOST_PORT:-3306}}/zelyra_app"
            ),
        )
        .replace(
            "DATABASE_URL=mariadb://zelyra:change-me@127.0.0.1:${ZELYRA_DB_HOST_PORT:-3306}/zelyra_app",
            &format!(
                "DATABASE_URL=mariadb://zelyra:{database_password}@127.0.0.1:${{ZELYRA_DB_HOST_PORT:-3306}}/zelyra_app"
            ),
        )
        .replace(
            "MARIADB_PASSWORD=change-me",
            &format!("MARIADB_PASSWORD={database_password}"),
        )
        .replace(
            "MARIADB_ROOT_PASSWORD=change-me-root",
            &format!("MARIADB_ROOT_PASSWORD={root_password}"),
        ))
}

fn protect_env_file(_path: &std::path::Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut permissions = fs::metadata(_path)
            .map_err(|error| format!("cannot inspect `{}`: {error}", _path.display()))?
            .permissions();
        permissions.set_mode(0o600);
        fs::set_permissions(_path, permissions)
            .map_err(|error| format!("cannot protect `{}`: {error}", _path.display()))?;
    }
    Ok(())
}

fn write_local_env_file(path: &std::path::Path, template: &str) -> Result<bool, String> {
    let contents = render_local_env(template)?;
    write_protected_env_file(path, &contents)
}

fn write_protected_env_file(path: &std::path::Path, contents: &str) -> Result<bool, String> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = match options.open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => return Ok(false),
        Err(error) => return Err(format!("cannot create `{}`: {error}", path.display())),
    };
    if let Err(error) = file.write_all(contents.as_bytes()) {
        let _ = fs::remove_file(path);
        return Err(format!("cannot write `{}`: {error}", path.display()));
    }
    drop(file);
    protect_env_file(path)?;
    Ok(true)
}

fn local_mariadb_template(directory: &std::path::Path) -> Result<String, String> {
    let example_file = directory.join(".env.example");
    if example_file.is_file() {
        return fs::read_to_string(&example_file)
            .map_err(|error| format!("cannot read `{}`: {error}", example_file.display()));
    }
    let config_file = directory.join("zelyra.toml");
    let is_mariadb_project = fs::read_to_string(&config_file)
        .ok()
        .is_some_and(|config| config.contains("engine = \"mariadb\""));
    if !is_mariadb_project {
        return Err(format!(
            "`{}` is not configured for MariaDB. A project created with `zelyra init` runs without setup; to use MariaDB, create a project with `zelyra init <directory> --mariadb` or `zelyra new <directory> --mariadb`",
            directory.display()
        ));
    }
    Ok(mariadb_env_template(
        DEFAULT_WEB_PORT,
        DEFAULT_WEB_PORT,
        DEFAULT_DATABASE_HOST_PORT,
    ))
}

fn setup_directory(path: &str) -> Result<PathBuf, String> {
    let current = std::env::current_dir().ok();
    setup_directory_from(path, current.as_deref())
}

fn setup_directory_from(
    path: &str,
    current_directory: Option<&std::path::Path>,
) -> Result<PathBuf, String> {
    let directory = std::path::Path::new(path);
    if directory.is_dir() {
        return Ok(directory.to_path_buf());
    }

    // A leading slash is often added accidentally when a relative directory
    // name is copied into the command. Keep absolute-path semantics, but point
    // out the likely relative path when it exists from the current directory.
    if directory.is_absolute() {
        if let Ok(relative) = directory.strip_prefix(std::path::Path::new("/")) {
            let candidate = current_directory.map(|current| current.join(relative));
            if candidate.is_some_and(|candidate| candidate.is_dir()) {
                let suggestion = format!("./{}", relative.display());
                return Err(format!(
                    "project directory `{path}` does not exist; `{suggestion}` exists in the current directory, so use `zelyra setup {suggestion}` if that is the intended project"
                ));
            }
        }
    }

    Err(format!("project directory `{path}` does not exist"))
}

fn ensure_local_env_file(
    directory: &std::path::Path,
    options: &SetupOptions,
) -> Result<LocalEnvSetup, String> {
    let env_file = directory.join(".env");
    if env_file.exists() {
        if options.host_port.is_some() || options.database_host_port.is_some() {
            return Err(
                "an existing .env is never changed; update its ZELYRA_HOST_PORT or ZELYRA_DB_HOST_PORT manually"
                    .into(),
            );
        }
        return Ok(LocalEnvSetup {
            created: false,
            port_notes: Vec::new(),
        });
    }
    let (template, port_notes) = prepared_local_env_template(directory, options)?;
    let created = write_local_env_file(&env_file, &template)?;
    Ok(LocalEnvSetup {
        created,
        port_notes,
    })
}

fn setup_project(path: &str, options: &SetupOptions) -> ExitCode {
    let directory = match setup_directory(path) {
        Ok(directory) => directory,
        Err(error) => {
            eprintln!("error[E-SETUP-001]: {error}");
            return ExitCode::from(1);
        }
    };
    let env_file = directory.join(".env");
    let existed = env_file.exists();
    let setup = match ensure_local_env_file(&directory, options) {
        Ok(setup) => setup,
        Err(error) => {
            eprintln!("error[E-SETUP-001]: {error}");
            return ExitCode::from(1);
        }
    };
    for note in setup.port_notes {
        println!("note: {note}");
    }
    if existed {
        println!("kept existing {}", env_file.display());
        println!("no credentials were changed or printed");
        return ExitCode::SUCCESS;
    }
    if !setup.created {
        eprintln!(
            "error[E-SETUP-002]: could not create {}",
            env_file.display()
        );
        return ExitCode::from(1);
    }
    println!(
        "created {} with local MariaDB credentials",
        env_file.display()
    );
    println!("credentials were generated locally and are not shown");
    print_compose_start_hint();
    if cfg!(windows) {
        println!("then load .env in your shell and run: zelyra db setup main.zyl");
    } else {
        println!("then run: zelyra db setup main.zyl");
    }
    ExitCode::SUCCESS
}

fn create_project(path: &str, options: ProjectOptions) -> ExitCode {
    create_project_with_setup_hint(path, options, true)
}

#[derive(Clone, Copy)]
struct ExistingProjectFiles {
    config: bool,
    main: bool,
    env: bool,
    env_example: bool,
}

#[derive(Clone, Copy)]
struct InitializedDatabaseConfig<'a> {
    engine: &'a str,
    host: &'a str,
    port: u16,
    database_name: &'a str,
    username: &'a str,
    password: &'a str,
    existing_files: ExistingProjectFiles,
}

fn configure_initialized_database(
    path: &Path,
    config: &InitializedDatabaseConfig<'_>,
) -> Result<(), String> {
    let InitializedDatabaseConfig {
        engine,
        host,
        port,
        database_name,
        username,
        password,
        existing_files,
    } = *config;
    let ExistingProjectFiles {
        config: had_config,
        main: had_main,
        env: had_env,
        env_example: had_example,
    } = existing_files;
    if !matches!(engine, "mariadb" | "postgres") {
        return Err("database engine must be mariadb or postgres".to_owned());
    }
    if database_name.is_empty()
        || !database_name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'$'))
    {
        return Err(
            "database name may contain only ASCII letters, digits, `_`, `-`, and `$`".to_owned(),
        );
    }
    let default_port = if engine == "postgres" { 5432 } else { 3306 };
    if port == 0 {
        return Err(format!(
            "database port must be between 1 and 65535 (default {default_port})"
        ));
    }
    let scheme = if engine == "postgres" {
        "postgresql"
    } else {
        "mariadb"
    };
    let mut url = url::Url::parse(&format!("{scheme}://{host}:{port}/"))
        .map_err(|_| "database host is not a valid hostname or IP address".to_owned())?;
    url.set_username(username)
        .map_err(|()| "database username cannot be encoded".to_owned())?;
    url.set_password(Some(password))
        .map_err(|()| "database password cannot be encoded".to_owned())?;
    url.set_path(&format!("/{database_name}"));
    let database_url = url.to_string();
    let env_path = path.join(".env");
    let existing_env = if had_env {
        let contents = fs::read_to_string(&env_path)
            .map_err(|error| format!("cannot read `{}`: {error}", env_path.display()))?;
        parse_env_source(&contents, &env_path.display().to_string())?
    } else {
        BTreeMap::new()
    };
    if existing_env.contains_key("ZELYRA_DATABASE_MAIN_URL") {
        return Err(
            "the existing `.env` already defines ZELYRA_DATABASE_MAIN_URL; refusing to replace it"
                .to_owned(),
        );
    }

    if !had_config {
        let config_path = path.join("zelyra.toml");
        let config = fs::read_to_string(&config_path)
            .map_err(|error| format!("cannot read `{}`: {error}", config_path.display()))?;
        let updated = config.replacen(
            "[capabilities]",
            &format!("[database.main]\nengine = \"{engine}\"\n\n[capabilities]"),
            1,
        );
        if updated == config {
            return Err("generated zelyra.toml has no capabilities section to anchor the database configuration".to_owned());
        }
        fs::write(&config_path, updated)
            .map_err(|error| format!("cannot update `{}`: {error}", config_path.display()))?;
    }
    if !had_main {
        let main_path = path.join("main.zyl");
        let source = fs::read_to_string(&main_path)
            .map_err(|error| format!("cannot read `{}`: {error}", main_path.display()))?;
        fs::write(
            &main_path,
            format!("database main {{\n    engine: {engine}\n}}\n\n{source}"),
        )
        .map_err(|error| format!("cannot update `{}`: {error}", main_path.display()))?;
    }

    if !had_env {
        let contents =
            format!("ZELYRA_DATABASE_MAIN_URL={database_url}\nDATABASE_URL={database_url}\n");
        fs::write(&env_path, contents)
            .map_err(|error| format!("cannot write `{}`: {error}", env_path.display()))?;
    } else {
        let existing = fs::read_to_string(&env_path)
            .map_err(|error| format!("cannot read `{}`: {error}", env_path.display()))?;
        let mut additions = String::new();
        for key in ["ZELYRA_DATABASE_MAIN_URL", "DATABASE_URL"] {
            if !existing_env.contains_key(key) {
                additions.push_str(&format!("{key}={database_url}\n"));
            }
        }
        if !additions.is_empty() {
            let mut file = fs::OpenOptions::new()
                .append(true)
                .open(&env_path)
                .map_err(|error| format!("cannot append `{}`: {error}", env_path.display()))?;
            if !existing.is_empty() && !existing.ends_with('\n') {
                file.write_all(b"\n")
                    .map_err(|error| format!("cannot append `{}`: {error}", env_path.display()))?;
            }
            file.write_all(additions.as_bytes())
                .map_err(|error| format!("cannot append `{}`: {error}", env_path.display()))?;
        }
    }
    protect_env_file(&env_path)?;
    if !had_example {
        let placeholder = format!(
            "ZELYRA_DATABASE_MAIN_URL={scheme}://<user>:<password>@<host>:<port>/<database>\nDATABASE_URL={scheme}://<user>:<password>@<host>:<port>/<database>\n"
        );
        fs::write(path.join(".env.example"), placeholder).map_err(|error| {
            format!(
                "cannot write `{}`: {error}",
                path.join(".env.example").display()
            )
        })?;
    }
    let gitignore_path = path.join(".gitignore");
    if let Ok(existing) = fs::read_to_string(&gitignore_path) {
        if !existing.lines().any(|line| line.trim() == ".env") {
            let mut updated = existing;
            if !updated.is_empty() && !updated.ends_with('\n') {
                updated.push('\n');
            }
            updated.push_str(".env\n");
            fs::write(&gitignore_path, updated).map_err(|error| {
                format!("cannot update `{}`: {error}", gitignore_path.display())
            })?;
        }
    }
    Ok(())
}

fn create_project_with_setup_hint(
    path: &str,
    mut options: ProjectOptions,
    print_setup_hint: bool,
) -> ExitCode {
    let directory = std::path::Path::new(path);
    if directory.exists() && !options.allow_current_directory {
        eprintln!("error[E-INIT-001]: directory `{path}` already exists");
        return ExitCode::from(1);
    }
    let (host_port, database_host_port, port_notes) =
        match resolve_project_host_ports(path, &options) {
            Ok(ports) => ports,
            Err(error) => {
                eprintln!("error[E-INIT-005]: {error}");
                return ExitCode::from(2);
            }
        };
    options.host_port = host_port;
    options.database_host_port = database_host_port;
    for note in port_notes {
        println!("note: {note}");
    }
    if let Err(error) = fs::create_dir_all(directory) {
        eprintln!("error[E-INIT-002]: cannot create `{path}`: {error}");
        return ExitCode::from(1);
    }
    let database_section = if options.with_mariadb {
        "[database.main]\nengine = \"mariadb\"\n"
    } else {
        ""
    };
    let project_config = format!(
        r#"[project]
name = "zelyra-app"
version = "{version}"
zelyra = "0.1"
{layout_line}

{database_section}

[capabilities]
database = true
network = false
email = false
console = false
"#,
        version = env!("CARGO_PKG_VERSION"),
        database_section = database_section,
        layout_line = if options.canonical_layout && options.strict_architecture {
            "layout = \"standard\"\nstrict_architecture = true"
        } else if options.canonical_layout {
            "layout = \"standard\""
        } else {
            ""
        }
    );
    let main_template = if options.business_template {
        MARIADB_BUSINESS_TEMPLATE
    } else if options.crud_template {
        MARIADB_CRUD_TEMPLATE
    } else if options.auth_template {
        MARIADB_AUTH_TEMPLATE
    } else if options.with_mariadb {
        MARIADB_MINIMAL_TEMPLATE
    } else {
        r#"fn main() {
    print("Hello from Zelyra")
}
"#
    };
    let preserve_existing_main =
        options.allow_current_directory && directory.join("main.zyl").is_file();
    let main_source = if options.canonical_layout && !preserve_existing_main {
        "import \"routes::web\" as web\nimport \"schema::tables\" as schema\nimport \"domain::dashboard::actions\" as dashboard\n\nfn main() {\n    print(dashboard::welcome_message())\n}\n".to_owned()
    } else if options.with_mariadb {
        let source = main_template.replacen(MARIADB_DATABASE_DECLARATION, "", 1);
        format!("import \"src/database.zyl\" as storage\n\n{source}")
    } else {
        main_template.to_owned()
    };
    let mut files = vec![
        ("zelyra.toml", project_config.to_owned()),
        ("main.zyl", main_source),
        // This directory is the optional, path-bounded static document root.
        // Apache/Nginx may still serve it directly and proxy app routes.
        ("public/.keep", String::new()),
        ("secrets/.keep", String::new()),
        (
            "secrets/storage-accounts.example.toml",
            "# Copy to storage-accounts.toml and set ZELYRA_STORAGE_BACKEND=tenant_accounts.\n# Keep real credentials in the ignored storage-accounts.toml file.\n\n[[accounts]]\ntenant_id = 7\nbackend = \"s3\"\nendpoint = \"https://s3.eu-central-1.amazonaws.com\"\nregion = \"eu-central-1\"\nbucket = \"company-private-files\"\naccess_key_id = \"replace-with-operator-key\"\nsecret_access_key = \"replace-with-operator-secret\"\nprefix = \"tenant-7\"\nallow_private_endpoint = false\nallow_local_http = false\n# ca_certificate = \"secrets/s3-ca.pem\"\n\n# Local accounts are also supported:\n# [[accounts]]\n# tenant_id = 8\n# backend = \"local\"\n# root = \"storage/tenant-8\"\n\n# SFTP accounts require a verified SHA-256 host-key pin:\n# [[accounts]]\n# tenant_id = 9\n# backend = \"sftp\"\n# root = \"/srv/zelyra\"\n# sftp_host = \"sftp.internal.example\"\n# sftp_port = 22\n# sftp_username = \"tenant-nine\"\n# sftp_password = \"replace-with-operator-secret\"\n# sftp_host_key_sha256 = \"SHA256:replace-with-verified-fingerprint\"\n
# WebDAV uses HTTPS with a server-owned account; local HTTP is for loopback tests only:
# [[accounts]]
# tenant_id = 10
# backend = \"webdav\"
# root = \"/zelyra\"
# webdav_endpoint = \"https://webdav.internal.example/dav/\"
# webdav_username = \"tenant-ten\"
# webdav_password = \"replace-with-operator-secret\"
# webdav_allow_local_http = false
#
# FTPS uses explicit TLS and certificate verification:
# [[accounts]]
# tenant_id = 12
# backend = \"ftps\"
# root = \"/zelyra\"
# ftps_host = \"ftps.internal.example\"
# ftps_port = 21
# ftps_username = \"tenant-twelve\"
# ftps_password = \"replace-with-operator-secret\"
# ftps_ca_certificate = \"secrets/ftps-ca.pem\"

# Insecure legacy FTP is disabled unless this explicit environment opt-in is set.
# It transmits credentials and file data without encryption; use only on a trusted isolated network.
# ZELYRA_STORAGE_ALLOW_INSECURE_FTP=true
# [[accounts]]
# tenant_id = 13
# backend = \"ftp\"
# root = \"/zelyra\"
# ftp_host = \"legacy-ftp.internal.example\"
# ftp_port = 21
# ftp_username = \"tenant-thirteen\"
# ftp_password = \"replace-with-operator-secret\"

# Optional rclone remote (disabled until this explicit operator grant is true):
# ZELYRA_STORAGE_RCLONE_ENABLED=true
# [[accounts]]
# tenant_id = 14
# backend = \"rclone\"
# provider_label = \"gdrive\"
# location = \"eu\"
# operator = \"Google Drive\"
# quota_bytes = 10737418240
# active = true
# root = \"zelyra\"
# rclone_program = \"/usr/bin/rclone\"
# rclone_config_file = \"/run/zelyra-secrets/rclone.conf\"
# rclone_remote = \"gdrive-private\"
#
# Microsoft OneDrive / SharePoint via rclone (operator-owned rclone.conf):
# [[accounts]]
# tenant_id = 15
# backend = \"rclone\"
# provider_label = \"onedrive\"
# location = \"eu\"
# operator = \"Microsoft\"
# quota_bytes = 10737418240
# active = true
# root = \"zelyra\"
# rclone_program = \"/usr/bin/rclone\"
# rclone_config_file = \"/run/zelyra-secrets/rclone.conf\"
# rclone_remote = \"onedrive-private\"
#
# Wasabi S3-compatible object storage (replace with your Wasabi region/bucket/keys):
# [[accounts]]
# tenant_id = 16
# backend = \"s3\"
# provider_label = \"wasabi\"
# location = \"eu-central-1\"
# operator = \"Wasabi\"
# quota_bytes = 10737418240
# active = true
# endpoint = \"https://s3.eu-central-1.wasabisys.com\"
# region = \"eu-central-1\"
# bucket = \"company-wasabi-files\"
# access_key_id = \"replace-with-wasabi-key\"
# secret_access_key = \"replace-with-wasabi-secret\"
# prefix = \"tenant-16\"
# allow_private_endpoint = false
# allow_local_http = false
".to_owned(),
        ),
        (
            "secrets/mail-accounts.example.toml",
            "# Copy to mail-accounts.toml and set ZELYRA_MAIL_ACCOUNTS_FILE.\n# Protect the real file with mode 0600; never commit it.\n# account_id defaults to \"default\" for backward compatibility.\n\n[[accounts]]\ntenant_id = 7\naccount_id = \"default\"\nprovider = \"smtp\"\nhost = \"smtp.example.test\"\nsecurity = \"starttls\"\n# port defaults to 587 for starttls, 465 for implicit_tls, and 25 for local_plaintext.\nusername = \"tenant-seven-user\"\npassword = \"replace-with-operator-secret\"\nfrom = \"Business <mail@example.test>\"\n# In Compose, mount private CA files under ./secrets and use /run/zelyra-secrets/...\n# ca_certificate = \"/run/zelyra-secrets/smtp-ca.pem\"\n\n[[accounts]]\ntenant_id = 7\naccount_id = \"billing\"\nprovider = \"smtp\"\nhost = \"smtp-billing.example.test\"\nsecurity = \"starttls\"\nusername = \"tenant-seven-billing\"\npassword = \"replace-with-operator-secret\"\nfrom = \"Billing <billing@example.test>\"\n\n# API accounts use fixed HTTPS endpoints. Add api.mailjet.com or\n# mandrillapp.com to the project's explicit Network allow-list.\n[[accounts]]\ntenant_id = 8\naccount_id = \"transactional\"\nprovider = \"mailjet\"\napi_key = \"replace-with-mailjet-public-key\"\napi_secret = \"replace-with-mailjet-private-key\"\nfrom = \"Business <mail@example.test>\"\n\n[[accounts]]\ntenant_id = 9\nprovider = \"mandrill\"\napi_key = \"replace-with-mailchimp-transactional-api-key\"\nfrom = \"Business <mail@example.test>\"\n".to_owned(),
        ),
        // Keep the conventional module source directory present so the
        // generated Dockerfile can copy it even for a fresh single-file app.
        ("src/.keep", String::new()),
        (PROJECT_THEME_CSS_FILE, PROJECT_THEME_TEMPLATE.to_owned()),
        ("locales/de.json", "{}\n".to_owned()),
        ("locales/en.json", "{}\n".to_owned()),
        ("README.md", "# Zelyra project\n\nRun `zelyra check main.zyl` and `zelyra run main.zyl` to get started.\n\nProject-local settings belong in `.env`; keep that file private. See `.env.example` for available settings.\n".to_owned()),
    ];
    if options.canonical_layout {
        let (schema_source, route_source, domain_actions) = if options.with_mariadb
            && !preserve_existing_main
        {
            match canonical_template_modules(main_template) {
                Ok(modules) => (modules.schema, modules.routes, modules.domain_actions),
                Err(message) => {
                    eprintln!("error[E-INIT-007]: cannot prepare canonical template: {message}");
                    return ExitCode::from(2);
                }
            }
        } else {
            (
                "// Declarative table definitions for this project.\n".to_owned(),
                "page \"/\" {\n    html {\n        <main class=\"z-container\">\n            <h1>Welcome to your Zelyra project</h1>\n            <p>Start building a business application with typed Zelyra modules.</p>\n        </main>\n    }\n}\n".to_owned(),
                None,
            )
        };
        files.extend([
            ("schema/tables.zyl", schema_source),
            ("domain/dashboard/actions.zyl", "pub fn welcome_message() -> String {\n    return \"Welcome to your Zelyra project\"\n}\n".to_owned()),
            ("routes/web.zyl", route_source),
            ("assets/.keep", String::new()),
        ]);
        if let Some(actions_source) = domain_actions {
            files.push(("domain/actions.zyl", actions_source));
        }
    }
    if options.with_mariadb && !options.canonical_layout && !preserve_existing_main {
        files.push(("src/database.zyl", MARIADB_DATABASE_MODULE.to_owned()));
    }
    if options.crud_template {
        files.push((
            "machine-management-demo.sql",
            MACHINE_MANAGEMENT_DEMO_DATA.to_owned(),
        ));
    }
    if options.with_mariadb {
        let env_value = |name: &str| format!("{}{{{name}}}", '$');
        let web_port_value = format!("{}{{ZELYRA_WEB_PORT:-{}}}", '$', options.web_port);
        let host_port_value = format!("{}{{ZELYRA_HOST_PORT:-{}}}", '$', options.host_port);
        let database_host_port_value = format!(
            "{}{{ZELYRA_DB_HOST_PORT:-{}}}",
            '$', options.database_host_port
        );
        files.extend([
            (
                ".env.example",
                mariadb_env_template(
                    options.web_port,
                    options.host_port,
                    options.database_host_port,
                ),
            ),
            (
                "docker-compose.mariadb.yml",
                r#"services:
  mariadb:
    image: mariadb:11
    restart: unless-stopped
    environment:
      MARIADB_DATABASE: __MARIADB_DATABASE__
      MARIADB_USER: __MARIADB_USER__
      MARIADB_PASSWORD: __MARIADB_PASSWORD__
      MARIADB_ROOT_PASSWORD: __MARIADB_ROOT_PASSWORD__
    ports:
      - "127.0.0.1:__DATABASE_HOST_PORT__:3306"
    volumes:
      - zelyra_mariadb_data:/var/lib/mysql
    healthcheck:
      test: ["CMD", "healthcheck.sh", "--connect", "--innodb_initialized"]
      interval: 5s
      timeout: 5s
      retries: 20

  web:
    build:
      context: .
      args:
        ZELYRA_REF: ${ZELYRA_REF:-__ZELYRA_DEFAULT_REF__}
    command: ["zelyra", "serve", "main.zyl", "0.0.0.0:__WEB_PORT__"]
    environment:
      ZELYRA_DATABASE_MAIN_URL: mariadb://__MARIADB_USER__:__MARIADB_PASSWORD__@mariadb:3306/__MARIADB_DATABASE__
      DATABASE_URL: mariadb://__MARIADB_USER__:__MARIADB_PASSWORD__@mariadb:3306/__MARIADB_DATABASE__
      ZELYRA_LANGUAGE: __ZELYRA_LANGUAGE__
      ZELYRA_LEVEL: __ZELYRA_LEVEL__
      ZELYRA_ALLOWED_HOSTS: "__ZELYRA_ALLOWED_HOSTS__"
      ZELYRA_UI_STYLESHEET: ${ZELYRA_UI_STYLESHEET:-zelyra}
      ZELYRA_DB_CONNECT_TIMEOUT_SECS: ${ZELYRA_DB_CONNECT_TIMEOUT_SECS:-10}
      ZELYRA_DB_QUERY_TIMEOUT_SECS: ${ZELYRA_DB_QUERY_TIMEOUT_SECS:-30}
      ZELYRA_DB_POOL_MAX_SIZE: ${ZELYRA_DB_POOL_MAX_SIZE:-8}
      ZELYRA_DB_POOL_WAIT_TIMEOUT_SECS: ${ZELYRA_DB_POOL_WAIT_TIMEOUT_SECS:-10}
      ZELYRA_DB_TLS_MODE: ${ZELYRA_DB_TLS_MODE:-disabled}
      ZELYRA_DB_TLS_CA_CERT_FILE: ${ZELYRA_DB_TLS_CA_CERT_FILE:-}
      ZELYRA_FEATURE_WEB: ${ZELYRA_FEATURE_WEB:-true}
      ZELYRA_FEATURE_API: ${ZELYRA_FEATURE_API:-true}
      ZELYRA_FEATURE_CRUD: ${ZELYRA_FEATURE_CRUD:-true}
      ZELYRA_FEATURE_AUTH: ${ZELYRA_FEATURE_AUTH:-true}
      ZELYRA_FEATURE_AUDIT: ${ZELYRA_FEATURE_AUDIT:-true}
      ZELYRA_AUTH_TOKEN: ${ZELYRA_AUTH_TOKEN:-}
      ZELYRA_AUTH_PERMISSIONS: ${ZELYRA_AUTH_PERMISSIONS:-}
      ZELYRA_MFA_ENCRYPTION_KEY: ${ZELYRA_MFA_ENCRYPTION_KEY:-}
      ZELYRA_PUBLIC_BASE_URL: ${ZELYRA_PUBLIC_BASE_URL:-}
      ZELYRA_SMTP_HOST: ${ZELYRA_SMTP_HOST:-}
      ZELYRA_SMTP_PORT: ${ZELYRA_SMTP_PORT:-}
      ZELYRA_SMTP_SECURITY: ${ZELYRA_SMTP_SECURITY:-}
      ZELYRA_SMTP_FROM: ${ZELYRA_SMTP_FROM:-}
      ZELYRA_SMTP_USERNAME: ${ZELYRA_SMTP_USERNAME:-}
      ZELYRA_SMTP_PASSWORD: ${ZELYRA_SMTP_PASSWORD:-}
      ZELYRA_MAIL_ACCOUNTS_FILE: ${ZELYRA_MAIL_ACCOUNTS_FILE:+/run/zelyra-secrets/mail-accounts.toml}
      ZELYRA_STORAGE_BACKEND: ${ZELYRA_STORAGE_BACKEND:-local}
      ZELYRA_STORAGE_ACCOUNTS_FILE: ${ZELYRA_STORAGE_ACCOUNTS_FILE:+/run/zelyra-secrets/storage-accounts.toml}
      ZELYRA_STORAGE_S3_ENDPOINT: ${ZELYRA_STORAGE_S3_ENDPOINT:-}
      ZELYRA_STORAGE_S3_REGION: ${ZELYRA_STORAGE_S3_REGION:-}
      ZELYRA_STORAGE_S3_BUCKET: ${ZELYRA_STORAGE_S3_BUCKET:-}
      ZELYRA_STORAGE_S3_ACCESS_KEY_ID: ${ZELYRA_STORAGE_S3_ACCESS_KEY_ID:-}
      ZELYRA_STORAGE_S3_SECRET_ACCESS_KEY: ${ZELYRA_STORAGE_S3_SECRET_ACCESS_KEY:-}
      ZELYRA_STORAGE_S3_PREFIX: ${ZELYRA_STORAGE_S3_PREFIX:-}
      ZELYRA_STORAGE_S3_ALLOW_PRIVATE_ENDPOINT: ${ZELYRA_STORAGE_S3_ALLOW_PRIVATE_ENDPOINT:-}
      ZELYRA_STORAGE_S3_ALLOW_LOCAL_HTTP: ${ZELYRA_STORAGE_S3_ALLOW_LOCAL_HTTP:-}
      ZELYRA_STORAGE_S3_CA_CERT: ${ZELYRA_STORAGE_S3_CA_CERT:-}
      ZELYRA_RESET_DELIVERY_KEY: ${ZELYRA_RESET_DELIVERY_KEY:-}
    depends_on:
      mariadb:
        condition: service_healthy
    ports:
      - "127.0.0.1:__HOST_PORT__:__WEB_PORT__"
    volumes:
      - ./secrets:/run/zelyra-secrets:ro

volumes:
  zelyra_mariadb_data:
"#
                .replace("__MARIADB_DATABASE__", &env_value("MARIADB_DATABASE"))
                .replace("__MARIADB_USER__", &env_value("MARIADB_USER"))
                .replace("__MARIADB_PASSWORD__", &env_value("MARIADB_PASSWORD"))
                .replace("__MARIADB_ROOT_PASSWORD__", &env_value("MARIADB_ROOT_PASSWORD"))
                .replace(
                    "__ZELYRA_LANGUAGE__",
                    &format!("{}{{ZELYRA_LANGUAGE:-de}}", '$'),
                )
                .replace("__ZELYRA_LEVEL__", &format!("{}{{ZELYRA_LEVEL:-learn}}", '$'))
                .replace(
                    "__ZELYRA_ALLOWED_HOSTS__",
                    &format!(
                        "{}{{ZELYRA_ALLOWED_HOSTS:-localhost,127.0.0.1,[::1]}}",
                        '$'
                    ),
                )
                .replace("__WEB_PORT__", &web_port_value)
                .replace("__HOST_PORT__", &host_port_value)
                .replace("__DATABASE_HOST_PORT__", &database_host_port_value)
                .replace(
                    "__ZELYRA_DEFAULT_REF__",
                    &format!("v{}", env!("CARGO_PKG_VERSION")),
                ),
            ),
            (
                "Dockerfile",
                r#"FROM rust:1-bookworm AS build
ARG ZELYRA_REF=__ZELYRA_DEFAULT_REF__
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates git \
    && rm -rf /var/lib/apt/lists/*
RUN git init /zelyra \
    && git -C /zelyra remote add origin https://github.com/sf1976/zelyra.git \
    && git -C /zelyra fetch --depth=1 origin "$ZELYRA_REF" \
    && git -C /zelyra checkout --detach FETCH_HEAD
RUN cargo install --locked --path /zelyra/cli --root /out

FROM debian:bookworm-slim
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates mariadb-client \
    && rm -rf /var/lib/apt/lists/*
COPY --from=build /out/bin/zelyra /usr/local/bin/zelyra
COPY . ./
EXPOSE __WEB_PORT__
CMD ["zelyra", "serve", "main.zyl", "0.0.0.0:__WEB_PORT__"]
"#
                .replace("__ZELYRA_REF__", &env_value("ZELYRA_REF"))
                .replace(
                    "__ZELYRA_DEFAULT_REF__",
                    &format!("v{}", env!("CARGO_PKG_VERSION")),
                )
                .replace("__WEB_PORT__", &options.web_port.to_string()),
            ),
            (
                ".dockerignore",
                ".git\ntarget\n.env\n.env.*\nsecrets/*.toml\n*.sqlite3\n*.db\n*.pem\n*.key\n*.p12\n*.pfx\n".to_owned(),
            ),
            (
                ".gitignore",
                ".env\ntarget/\n.zelyra/schedules.cron\nsecrets/*.toml\n!secrets/*.example.toml\n".to_owned(),
            ),
        ]);
    } else {
        files.extend([
            (
                ".env.example",
                "# Copy settings here when the project needs them.\n# DATABASE_URL=mariadb://<user>:<password>@127.0.0.1:3306/<database>\n# For tenant-bound application email, copy secrets/mail-accounts.example.toml\n# to secrets/mail-accounts.toml, set mode 0600, then set this path.\n# ZELYRA_MAIL_ACCOUNTS_FILE=secrets/mail-accounts.toml\n".to_owned(),
            ),
            (".gitignore", ".env\ntarget/\n.zelyra/schedules.cron\nsecrets/*.toml\n!secrets/*.example.toml\n".to_owned()),
        ]);
    }
    for (name, contents) in files {
        let file = directory.join(name);
        if file.exists() && options.allow_current_directory {
            continue;
        }
        if let Some(parent) = file.parent() {
            if let Err(error) = fs::create_dir_all(parent) {
                eprintln!(
                    "error[E-INIT-003]: cannot create `{}`: {error}",
                    parent.display()
                );
                return ExitCode::from(1);
            }
        }
        let contents = contents.to_owned();
        if let Err(error) = fs::write(&file, contents) {
            eprintln!(
                "error[E-INIT-003]: cannot write `{}`: {error}",
                file.display()
            );
            return ExitCode::from(1);
        }
    }
    if !options.with_mariadb {
        let env_file = directory.join(".env");
        if !env_file.exists() {
            if let Err(error) = write_protected_env_file(&env_file, "") {
                eprintln!("error[E-INIT-004]: {error}");
                return ExitCode::from(1);
            }
        }
    }
    println!(
        "{}",
        terminal::success(&format!(
            "created Zelyra project in {}",
            directory.display()
        ))
    );
    if options.with_mariadb {
        println!(
            "application URL after startup: http://127.0.0.1:{}",
            options.host_port
        );
        let env_file = directory.join(".env");
        let env_example = directory.join(".env.example");
        match write_local_env_file(
            &env_file,
            &mariadb_env_template(
                options.web_port,
                options.host_port,
                options.database_host_port,
            ),
        ) {
            Ok(true) => println!("created protected {}", env_file.display()),
            Ok(false) => println!("kept existing {}", env_file.display()),
            Err(error) => {
                eprintln!("error[E-INIT-004]: {error}");
                return ExitCode::from(1);
            }
        }
        if print_setup_hint {
            println!("reference template: {}", env_example.display());
            println!("then start MariaDB with:");
            print_compose_start_hint();
            if cfg!(windows) {
                println!("then load .env in your shell and run: zelyra db setup main.zyl");
            } else {
                println!("then run: zelyra db setup main.zyl");
            }
        }
    } else {
        println!("next: cd {} && zelyra run main.zyl", path);
    }
    ExitCode::SUCCESS
}

fn begin_json_diagnostics(path: &str, source: &str) {
    JSON_DIAGNOSTICS.with(|collector| {
        *collector.borrow_mut() = Some(JsonDiagnosticCollector {
            path: context_entry(path),
            source: source.into(),
            diagnostics: Vec::new(),
        });
    });
}

fn finish_json_diagnostics() -> Vec<Value> {
    JSON_DIAGNOSTICS.with(|collector| {
        collector
            .borrow_mut()
            .take()
            .map_or_else(Vec::new, |collector| collector.diagnostics)
    })
}

fn source_offset(source: &str, line: usize, column: usize) -> usize {
    if line == 0 {
        return 0;
    }
    let mut current_line = 1;
    let mut offset = 0;
    for line_text in source.split_inclusive('\n') {
        if current_line == line {
            return offset
                + column
                    .saturating_sub(1)
                    .min(line_text.trim_end_matches('\n').len());
        }
        offset += line_text.len();
        current_line += 1;
    }
    if current_line == line {
        offset
            + column
                .saturating_sub(1)
                .min(source.len().saturating_sub(offset))
    } else {
        source.len()
    }
}

fn point_span(source: &str, line: usize, column: usize) -> zelyra_ast::Span {
    let start_offset = source_offset(source, line, column);
    let end = if start_offset < source.len() {
        start_offset
            + source[start_offset..]
                .chars()
                .next()
                .map_or(1, char::len_utf8)
    } else {
        start_offset
    };
    zelyra_ast::Span::new(start_offset, end, line, column)
}

fn span_value(source: &str, span: zelyra_ast::Span) -> Value {
    let (end_line, end_column) = source_position(source, span.end);
    json!({
        "start": { "offset": span.start, "line": span.line, "column": span.column },
        "end": { "offset": span.end, "line": end_line, "column": end_column }
    })
}

fn diagnostic_with_span(path: &str, code: &str, message: &str, span: zelyra_ast::Span) {
    let language = ERROR_LANGUAGE.with(std::cell::Cell::get);
    let source_message = message;
    let localized = diagnostic_language::translate(language, code, message);
    let message = localized.as_ref();
    let remedy = diagnostic_language::remedy(language, code, source_message);
    let source =
        PROJECT_SOURCES.with(|sources| sources.borrow().get(span.source_id as usize).cloned());
    let captured = JSON_DIAGNOSTICS.with(|collector| {
        let mut collector = collector.borrow_mut();
        let Some(collector) = collector.as_mut() else {
            return false;
        };
        let file = if span.source_id == 0 && !collector.path.is_empty() {
            collector.path.clone()
        } else {
            source
                .as_ref()
                .map_or_else(|| path.to_owned(), |source| source.path.clone())
        };
        let source_text = source
            .as_ref()
            .map_or(collector.source.as_str(), |source| source.text.as_str());
        let mut diagnostic = json!({
            "code": code,
            "severity": "error",
            "message": message,
            "file": file,
            "span": span_value(source_text, span)
        });
        if let Some(remedy) = &remedy {
            diagnostic["remedy"] = Value::String(remedy.to_string());
        }
        collector.diagnostics.push(diagnostic);
        true
    });
    if !captured {
        eprintln!(
            "error[{code}]: {message}\n\n --> {}:{}:{}",
            source.as_ref().map_or(path, |source| source.path.as_str()),
            span.line,
            span.column
        );
        if let Some(remedy) = remedy {
            eprintln!(
                "\n{}: {}",
                if language == ErrorLanguage::German {
                    "Lösung"
                } else {
                    "Solution"
                },
                remedy
            );
        }
    }
}

fn diagnostic(path: &str, code: &str, message: &str, line: usize, column: usize) {
    let span = JSON_DIAGNOSTICS.with(|collector| {
        collector
            .borrow()
            .as_ref()
            .map(|collector| point_span(&collector.source, line, column))
    });
    diagnostic_with_span(
        path,
        code,
        message,
        span.unwrap_or_else(|| zelyra_ast::Span::new(0, 0, line, column)),
    );
}

fn machine_document(
    command: &str,
    success: bool,
    diagnostics: Vec<Value>,
    fields: impl IntoIterator<Item = (String, Value)>,
) -> Value {
    let mut document = Map::new();
    document.insert(
        "schema_version".into(),
        Value::String(MACHINE_SCHEMA_VERSION.into()),
    );
    document.insert("command".into(), Value::String(command.into()));
    document.insert("success".into(), Value::Bool(success));
    document.insert("diagnostics".into(), Value::Array(diagnostics));
    for (key, value) in fields {
        document.insert(key, value);
    }
    Value::Object(document)
}

fn print_machine_document(document: &Value) {
    println!(
        "{}",
        serde_json::to_string_pretty(document).expect("machine document must be serializable")
    );
}

fn load(path: &str) -> Result<zelyra_ast::Program, ()> {
    let source = match fs::read_to_string(path) {
        Ok(source) => source,
        Err(error) => {
            diagnostic(
                path,
                "E-IO-001",
                &format!("cannot read `{path}`: {error}"),
                1,
                1,
            );
            return Err(());
        }
    };
    parse_source(path, &source)
}

fn parse_source(path: &str, source: &str) -> Result<zelyra_ast::Program, ()> {
    let tokens = match lex(source) {
        Ok(tokens) => tokens,
        Err(error) => {
            diagnostic_with_span(path, "E-LEX-001", &error.message, error.span);
            return Err(());
        }
    };
    match parse(&tokens) {
        Ok(program) => Ok(program),
        Err(error) => {
            diagnostic_with_span(path, "E-PARSE-001", &error.message, error.span);
            Err(())
        }
    }
}

fn load_project(path: &str) -> Result<project::LoadedProject, ()> {
    load_project_with(project::load(path))
}

fn load_project_with_entry_source(path: &str, source: &str) -> Result<project::LoadedProject, ()> {
    load_project_with(project::load_with_entry_source(path, source))
}

fn load_project_with(
    loaded: Result<project::LoadedProject, project::ProjectError>,
) -> Result<project::LoadedProject, ()> {
    PROJECT_SOURCES.with(|sources| sources.borrow_mut().clear());
    PROJECT_MODULES.with(|modules| modules.borrow_mut().clear());
    let loaded = match loaded {
        Ok(loaded) => loaded,
        Err(error) => {
            PROJECT_SOURCES.with(|sources| *sources.borrow_mut() = error.sources.to_vec());
            diagnostic_with_span(&error.path, error.code, &error.message, error.span);
            return Err(());
        }
    };
    PROJECT_SOURCES.with(|sources| *sources.borrow_mut() = loaded.sources.clone());
    PROJECT_MODULES.with(|modules| *modules.borrow_mut() = loaded.modules.clone());
    Ok(loaded)
}

fn validate(path: &str) -> Result<zelyra_ast::Program, ()> {
    let loaded = load_project(path)?;
    validate_loaded_project(path, loaded)
}

fn validate_execution_settings(path: &str) -> Result<(), ()> {
    if let Err((code, message)) = module_cli::validate_execution_settings(path) {
        diagnostic(path, code, &message, 1, 1);
        return Err(());
    }
    Ok(())
}

fn validate_candidate(path: &str, source: &str) -> Result<zelyra_ast::Program, ()> {
    let loaded = load_project_with_entry_source(path, source)?;
    validate_loaded_project(path, loaded)
}

fn validate_loaded_project(
    path: &str,
    loaded: project::LoadedProject,
) -> Result<zelyra_ast::Program, ()> {
    if let Err(error) = project_layout::validate(path) {
        diagnostic(
            &error.path,
            error.code,
            &error.message,
            error.line,
            error.column,
        );
        return Err(());
    }
    if let Err(issues) = architecture::validate_project_modules(
        path,
        &loaded.modules,
        &loaded.program,
        &loaded.sources,
    ) {
        for issue in issues {
            if let Some(span) = issue.span {
                diagnostic_with_span(&issue.path, issue.code, &issue.message, span);
            } else {
                diagnostic(&issue.path, issue.code, &issue.message, 1, 1);
            }
        }
        return Err(());
    }
    let package_root = Path::new(path)
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let packages = match packages::PackageGraph::load(package_root) {
        Ok(packages) => packages,
        Err(error) => {
            diagnostic(path, "E-PKG-001", &error.message, 1, 1);
            return Err(());
        }
    };
    if let Err(error) =
        module_settings::validate_usage(&loaded.program, &loaded.sources, packages.as_ref())
    {
        diagnostic_with_span(&error.path, error.code, &error.message, error.span);
        return Err(());
    }
    let table_dependencies_valid = validate_module_table_dependencies(path, &loaded);
    let database_dependencies_valid = validate_module_database_dependencies(path, &loaded);
    if !table_dependencies_valid || !database_dependencies_valid {
        return Err(());
    }
    let source = loaded
        .sources
        .first()
        .map_or_else(String::new, |source| source.text.clone());
    validate_program(path, &source, loaded.program)
}

fn validate_module_table_dependencies(path: &str, loaded: &project::LoadedProject) -> bool {
    let module_imports = loaded
        .modules
        .iter()
        .map(|module| {
            (
                module.path.as_str(),
                module
                    .imports
                    .iter()
                    .map(|import| import.path.as_str())
                    .collect::<Vec<_>>(),
            )
        })
        .collect::<HashMap<_, _>>();
    let source_paths = loaded
        .sources
        .iter()
        .enumerate()
        .map(|(id, source)| (source.path.as_str(), id as u32))
        .collect::<HashMap<_, _>>();

    let mut table_owners = HashMap::new();
    let mut table_definitions = HashMap::new();
    let mut duplicate_tables = HashSet::new();
    for table in &loaded.program.tables {
        let Some(owner) = loaded
            .sources
            .get(table.span.source_id as usize)
            .map(|source| source.path.as_str())
        else {
            continue;
        };
        if table_owners.insert(table.name.as_str(), owner).is_some() {
            duplicate_tables.insert(table.name.as_str());
        }
        table_definitions.insert(table.name.as_str(), table);
    }

    let impact = build_impact_with_sources(&loaded.program, &loaded.sources, "");
    let mut violations = BTreeMap::<(String, String), (zelyra_ast::Span, BTreeSet<String>)>::new();
    let mut access_violations =
        BTreeMap::<(String, String), (zelyra_ast::Span, BTreeSet<String>)>::new();
    for reference in impact
        .get("references")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let Some(table_name) = reference
            .get("to")
            .and_then(Value::as_str)
            .and_then(|target| target.strip_prefix("table:"))
        else {
            continue;
        };
        if duplicate_tables.contains(table_name) {
            continue;
        }
        let Some(span_value) = reference.get("span") else {
            continue;
        };
        let Some(source_path) = span_value.get("file").and_then(Value::as_str) else {
            continue;
        };
        let Some(owner_path) = table_owners.get(table_name).copied() else {
            continue;
        };
        let kind = reference
            .get("kind")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let from = reference
            .get("from")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let access_mode = match kind {
            "sql_table" | "page_data_sql" => Some(
                reference
                    .get("access")
                    .and_then(Value::as_str)
                    .unwrap_or("unknown"),
            ),
            "auth_table" => Some("read_write"),
            "table" if from.starts_with("crud:") || from.starts_with("form:") => Some("read_write"),
            "table" if from.starts_with("tableview:") => Some(
                reference
                    .get("access")
                    .and_then(Value::as_str)
                    .unwrap_or("unknown"),
            ),
            _ => None,
        };
        if source_path == owner_path {
            continue;
        }
        let mut pending = vec![source_path];
        let mut visited = HashSet::new();
        let mut reaches_owner = false;
        while let Some(module_path) = pending.pop() {
            if !visited.insert(module_path) {
                continue;
            }
            if module_path == owner_path {
                reaches_owner = true;
                break;
            }
            pending.extend(
                module_imports
                    .get(module_path)
                    .into_iter()
                    .flatten()
                    .copied(),
            );
        }
        let Some(source_id) = source_paths.get(source_path).copied() else {
            continue;
        };
        let start = span_value
            .pointer("/start/offset")
            .and_then(Value::as_u64)
            .unwrap_or_default() as usize;
        let end = span_value
            .pointer("/end/offset")
            .and_then(Value::as_u64)
            .unwrap_or(start as u64) as usize;
        let line = span_value
            .pointer("/start/line")
            .and_then(Value::as_u64)
            .unwrap_or(1) as usize;
        let column = span_value
            .pointer("/start/column")
            .and_then(Value::as_u64)
            .unwrap_or(1) as usize;
        let span = zelyra_ast::Span::new(start, end, line, column).with_source_id(source_id);
        if reaches_owner {
            if let Some(mode) = access_mode {
                let granted = table_definitions
                    .get(table_name)
                    .is_some_and(|table| table_access_granted(table, source_path, mode));
                if !granted {
                    let key = (source_path.to_owned(), table_name.to_owned());
                    let entry = access_violations
                        .entry(key)
                        .or_insert_with(|| (span, BTreeSet::new()));
                    entry.1.insert(mode.to_owned());
                }
            }
            continue;
        }

        let key = (source_path.to_owned(), table_name.to_owned());
        let entry = violations
            .entry(key)
            .or_insert_with(|| (span, BTreeSet::new()));
        if let Some(access) = reference.get("access").and_then(Value::as_str) {
            entry.1.insert(access.to_owned());
        }
    }

    for ((source_path, table_name), (span, accesses)) in &violations {
        let owner_path = table_owners[table_name.as_str()];
        let access = if accesses.is_empty() {
            String::new()
        } else {
            format!(
                " ({})",
                accesses.iter().cloned().collect::<Vec<_>>().join(", ")
            )
        };
        diagnostic_with_span(
            path,
            "E-MOD-019",
            &format!(
                "module `{source_path}` references table `{table_name}`{access}, owned by `{owner_path}`, but that module is not in its import dependency graph; import the table-owning module explicitly"
            ),
            *span,
        );
    }
    for ((source_path, table_name), (span, accesses)) in &access_violations {
        let owner_path = table_owners[table_name.as_str()];
        let access = accesses.iter().cloned().collect::<Vec<_>>().join(", ");
        diagnostic_with_span(
            path,
            "E-MOD-021",
            &format!(
                "module `{source_path}` attempts {access} access to table `{table_name}`, owned by `{owner_path}`, without a matching table access grant; add the module path to the appropriate `access` list or expose a public operation from the owning module"
            ),
            *span,
        );
    }
    violations.is_empty() && access_violations.is_empty()
}

fn validate_module_database_dependencies(path: &str, loaded: &project::LoadedProject) -> bool {
    if loaded.program.databases.len() != 1 {
        return true;
    }
    let database = &loaded.program.databases[0];
    let owners = module_declaration_owners(&loaded.program);
    let database_node = format!("database:{}", database.name);
    let Some(database_module) = owners.get(&database_node) else {
        return true;
    };
    let import_graph = loaded
        .modules
        .iter()
        .map(|module| {
            (
                module.path.as_str(),
                module
                    .imports
                    .iter()
                    .map(|import| import.path.as_str())
                    .collect::<Vec<_>>(),
            )
        })
        .collect::<HashMap<_, _>>();
    let source_ids = loaded
        .sources
        .iter()
        .enumerate()
        .map(|(id, source)| (source.path.as_str(), id as u32))
        .collect::<HashMap<_, _>>();
    let mut valid = true;

    for module in &loaded.modules {
        if module.path == *database_module
            || !module_uses_database(&loaded.program, &module.path, &owners)
        {
            continue;
        }

        let mut pending = vec![module.path.as_str()];
        let mut visited = HashSet::new();
        let imports_database = loop {
            let Some(current) = pending.pop() else {
                break false;
            };
            if !visited.insert(current) {
                continue;
            }
            if current == database_module {
                break true;
            }
            pending.extend(import_graph.get(current).into_iter().flatten().copied());
        };
        if imports_database {
            continue;
        }

        valid = false;
        let span = source_ids
            .get(module.path.as_str())
            .copied()
            .map(|source_id| zelyra_ast::Span::new(0, 0, 1, 1).with_source_id(source_id))
            .unwrap_or_default();
        let entry_is_database_module = loaded
            .sources
            .first()
            .is_some_and(|entry| entry.path == *database_module);
        let hint = if entry_is_database_module {
            format!(
                "move `database {}` from the entry module into an importable source module",
                database.name
            )
        } else {
            format!("import `{database_module}` directly or through another module")
        };
        diagnostic_with_span(
            path,
            "E-MOD-022",
            &format!(
                "module `{}` uses the project database but its import graph does not include the database provider module `{database_module}`; {hint}",
                module.path
            ),
            span,
        );
    }

    valid
}

fn table_access_granted(table: &zelyra_ast::TableDef, module: &str, mode: &str) -> bool {
    let read = table.access.read.iter().any(|grant| grant == module);
    let write = table.access.write.iter().any(|grant| grant == module);
    let read_write = table.access.read_write.iter().any(|grant| grant == module);
    match mode {
        "read" => read || read_write,
        "write" => write || read_write,
        "read_write" => read_write || (read && write),
        // An unknown SQL access mode must never inherit separate read or write
        // grants; only the explicit combined grant is broad enough.
        "unknown" => read_write,
        _ => false,
    }
}

fn validate_program(
    path: &str,
    source: &str,
    program: zelyra_ast::Program,
) -> Result<zelyra_ast::Program, ()> {
    if !reject_typed_holes(source, path, &program) {
        return Err(());
    }
    validate_project_features(path, &program)?;
    if let Err(errors) = lower(&program) {
        for error in errors {
            diagnostic_with_span(path, "E-NAME-001", &error.message, error.span);
        }
        return Err(());
    }
    if !program.functions.is_empty() || !program.types.is_empty() {
        if let Err(errors) = check(&program) {
            for error in errors {
                diagnostic_with_span(path, error.code, &error.message, error.span);
            }
            return Err(());
        }
    }
    if validate_capabilities(path, &program).is_err() {
        return Err(());
    }
    if let Err(error) = project_filesystem_policy(path) {
        diagnostic(path, "E-FS-002", &error, 1, 1);
        return Err(());
    }
    if let Err(error) = project_network_policy(path) {
        diagnostic(path, "E-NET-002", &error, 1, 1);
        return Err(());
    }
    if let Err(error) = project_process_policy(path) {
        diagnostic(path, "E-PROC-002", &error, 1, 1);
        return Err(());
    }
    if let Err(error) = project_cors_policy(path) {
        diagnostic(path, "E-WEB-004", &error, 1, 1);
        return Err(());
    }
    if let Err(errors) = check_apis(&program) {
        for error in errors {
            diagnostic_with_span(path, "E-API-001", &error.message, error.span);
        }
        return Err(());
    }
    if let Err(errors) = check_privacy(&program) {
        for error in errors {
            diagnostic_with_span(path, error.code, &error.message, error.span);
        }
        return Err(());
    }
    if !route_cli::validate_no_collisions(path, &program) {
        return Err(());
    }
    if !validate_views(path, &program) {
        return Err(());
    }
    if !validate_page_inputs(path, &program) {
        return Err(());
    }
    if !validate_page_data(path, &program) {
        return Err(());
    }
    if !validate_components(path, &program) {
        return Err(());
    }
    if !validate_form_properties(path, &program) {
        return Err(());
    }
    let schema = match build_schema(&program) {
        Ok(schema) => schema,
        Err(errors) => {
            for error in errors {
                diagnostic_with_span(path, "E-DB-001", &error.message, error.span);
            }
            return Err(());
        }
    };
    {
        if !validate_auth(path, &program, &schema) {
            return Err(());
        }
        if !validate_cruds(path, &program, &schema) {
            return Err(());
        }
        if !validate_typed_crud_actions(path, &program) {
            return Err(());
        }
        if !validate_tenant_access_boundaries(path, &program, &schema) {
            return Err(());
        }
        if !validate_tableviews(path, &program, &schema) {
            return Err(());
        }
        if let Err(errors) = check_sql_program(&program, &schema) {
            for error in errors {
                diagnostic_with_span(path, "E-SQL-004", &error.message, error.span);
            }
            return Err(());
        }
        if let Err(errors) = check_form_program(&program, &schema) {
            for error in errors {
                diagnostic_with_span(path, "E-FORM-001", &error.message, error.span);
            }
            return Err(());
        }
    }
    Ok(program)
}

fn validate_typed_crud_actions(path: &str, program: &zelyra_ast::Program) -> bool {
    let mut valid = true;
    for action in program.forms.iter().flat_map(|form| form.actions.iter()) {
        if action.guard.is_some() {
            diagnostic_with_span(
                path,
                "E-FORM-002",
                "action guards are supported only inside CRUD actions",
                action.span,
            );
            valid = false;
        }
        if action.execute_body.is_none() && !action.capabilities.is_empty() {
            diagnostic_with_span(
                path,
                "E-FORM-002",
                "`uses` is only valid on a form action with an `execute` block",
                action.span,
            );
            valid = false;
        }
    }

    for crud in &program.cruds {
        for action in &crud.actions {
            if action.execute_body.is_none()
                && action.guard.is_none()
                && !action.capabilities.is_empty()
            {
                diagnostic_with_span(
                    path,
                    "E-CRUD-009",
                    "`uses` is only valid on a CRUD action with an `execute` block",
                    action.span,
                );
                valid = false;
            }
        }
    }
    // Keep synthetic declarations in the same order as WebApp's runtime
    // lowering so collision resolution yields identical wrapper names.
    let (checked_program, _) = zelyra_ast::lower_table_validation_functions_owned(program.clone());
    let (checked_program, _) =
        zelyra_ast::lower_state_transition_guard_functions_owned(checked_program);
    let (checked_program, _) = zelyra_ast::lower_crud_policy_functions_owned(checked_program);
    let (checked_program, crud_mappings) =
        zelyra_ast::lower_crud_action_functions_owned(checked_program);
    let (checked_program, form_mappings) =
        zelyra_ast::lower_form_action_functions_owned(checked_program);
    if crud_mappings.is_empty() && form_mappings.is_empty() {
        return valid;
    }
    if let Err(errors) = check(&checked_program) {
        for error in errors {
            diagnostic_with_span(path, error.code, &error.message, error.span);
        }
        valid = false;
    }
    let grants = match project_capability_grants(path) {
        Ok(grants) => grants,
        Err(error) => {
            diagnostic(path, "E-CAP-002", &error, 1, 1);
            return false;
        }
    };
    if let Err(errors) = check_capabilities_with_grants(&checked_program, grants.as_ref()) {
        for error in errors {
            diagnostic_with_span(path, "E-CAP-001", &error.message, error.span);
        }
        valid = false;
    }
    valid
}

fn reject_typed_holes(source: &str, path: &str, program: &zelyra_ast::Program) -> bool {
    let holes = collect_typed_holes(program);
    for hole in &holes {
        let expected = hole
            .expected_type
            .as_ref()
            .map_or_else(|| "unknown".to_owned(), ToString::to_string);
        let values = if hole.visible_values.is_empty() {
            "none".to_owned()
        } else {
            hole.visible_values.join(", ")
        };
        let functions = if hole.visible_functions.is_empty() {
            "none".to_owned()
        } else {
            hole.visible_functions.join(", ")
        };
        let capabilities = if hole.capabilities.is_empty() {
            "none".to_owned()
        } else {
            hole.capabilities.join(", ")
        };
        let contracts = if hole.contract_spans.is_empty() {
            "none".to_owned()
        } else {
            hole.contract_spans
                .iter()
                .filter_map(|span| {
                    source_text_for_span(source, *span)
                        .get(span.start..span.end)
                        .map(str::to_owned)
                })
                .map(|contract| contract.replace(['\n', '\r'], " "))
                .collect::<Vec<_>>()
                .join("; ")
        };
        let message = format!(
            "typed hole `_` is incomplete and cannot be built; expected type: {expected}; visible values: {values}; visible functions: {functions}; capabilities: {capabilities}; contract obligations: {contracts}"
        );
        diagnostic_with_span(path, "E-HOLE-001", &message, hole.span);
    }
    holes.is_empty()
}

fn source_text_for_span(fallback: &str, span: zelyra_ast::Span) -> String {
    PROJECT_SOURCES.with(|sources| {
        sources
            .borrow()
            .get(span.source_id as usize)
            .map_or_else(|| fallback.to_owned(), |source| source.text.clone())
    })
}

fn validate_views(path: &str, program: &zelyra_ast::Program) -> bool {
    let mut valid = true;
    let mut names = HashSet::new();
    for view in &program.views {
        if !names.insert(view.name.as_str()) {
            diagnostic_with_span(
                path,
                "E-VIEW-001",
                &format!("duplicate view definition `{}`", view.name),
                view.span,
            );
            valid = false;
        }
        let mut prop_names = HashSet::new();
        for prop in &view.props {
            if !prop_names.insert(prop.name.as_str()) {
                diagnostic_with_span(
                    path,
                    "E-VIEW-005",
                    &format!("duplicate property `{}` in view `{}`", prop.name, view.name),
                    prop.span,
                );
                valid = false;
            }
        }
        let view_bindings = view
            .props
            .iter()
            .map(|prop| (prop.name.clone(), prop.ty.clone()))
            .collect::<HashMap<_, _>>();
        if !view.props.is_empty() {
            valid &= validate_template_expressions(
                path,
                &view.html,
                program,
                &view_bindings,
                view.span.line,
                view.span.column,
            );
        }
        let slots = match view_template_slot_invocations(&view.html) {
            Ok(slots) => slots,
            Err(message) => {
                diagnostic_with_span(
                    path,
                    "E-VIEW-028",
                    &format!("view `{}` has invalid slots: {message}", view.name),
                    view.span,
                );
                valid = false;
                Vec::new()
            }
        };
        let default_slots = slots.iter().filter(|slot| slot.name.is_none()).count();
        if default_slots != 1 {
            diagnostic_with_span(
                path,
                "E-VIEW-002",
                &format!(
                    "view `{}` must contain exactly one default `<slot />` content slot (found {default_slots})",
                    view.name,
                ),
                view.span,
            );
            valid = false;
        }
        let mut named_slots = HashSet::new();
        for slot in slots.iter().filter_map(|slot| slot.name.as_deref()) {
            if !named_slots.insert(slot) {
                diagnostic_with_span(
                    path,
                    "E-VIEW-028",
                    &format!(
                        "view `{}` declares named slot `{slot}` more than once",
                        view.name
                    ),
                    view.span,
                );
                valid = false;
            }
        }
    }
    for page in &program.pages {
        if let Some(view_name) = &page.view {
            let Some(view) = program.views.iter().find(|view| view.name == *view_name) else {
                diagnostic(
                    path,
                    "E-VIEW-003",
                    &format!("page `{}` refers to unknown view `{view_name}`", page.path),
                    page.span.line,
                    page.span.column,
                );
                valid = false;
                continue;
            };
            if let Err(message) = validate_view_content_slots(view, &page.html) {
                diagnostic(
                    path,
                    "E-VIEW-029",
                    &format!(
                        "page `{}` has invalid slots for view `{view_name}`: {message}",
                        page.path
                    ),
                    page.span.line,
                    page.span.column,
                );
                valid = false;
            }
            let bindings = page_template_bindings(
                &page.path,
                &page.data,
                &page.inputs,
                page.page_size,
                !page.sort.is_empty(),
                !page.search.is_empty(),
                &page.filters,
            );
            valid &= validate_view_properties(
                path,
                program,
                view,
                &page.view_props,
                &bindings,
                page.span,
            );
        } else {
            if !page.view_props.is_empty() {
                diagnostic_with_span(
                    path,
                    "E-VIEW-039",
                    "page view properties require a `view: ...` declaration",
                    page.span,
                );
                valid = false;
            }
            match page_layout_slot_invocations(&page.html) {
                Ok(slots) if !slots.is_empty() => {
                    diagnostic(
                        path,
                        "E-VIEW-029",
                        "page content slots require a `view: ...` layout",
                        page.span.line,
                        page.span.column,
                    );
                    valid = false;
                }
                Ok(_) => {}
                Err(message) => {
                    diagnostic(
                        path,
                        "E-VIEW-029",
                        &format!("page `{}` has invalid slots: {message}", page.path),
                        page.span.line,
                        page.span.column,
                    );
                    valid = false;
                }
            }
        }
    }
    for crud in &program.cruds {
        if let Some(layout) = &crud.layout {
            if let Some(view) = program.views.iter().find(|view| view.name == *layout) {
                if view
                    .props
                    .iter()
                    .any(|prop| !matches!(prop.ty, Type::Option(_)))
                {
                    diagnostic_with_span(
                        path,
                        "E-VIEW-039",
                        &format!("view layout `{layout}` has required properties; CRUD layouts can only use optional view properties"),
                        crud.span,
                    );
                    valid = false;
                }
                if let Err((slot_index, message)) =
                    validate_crud_layout_slots(view, &crud.layout_slots)
                {
                    let span = crud
                        .layout_slots
                        .get(slot_index)
                        .map(|slot| slot.span)
                        .unwrap_or(crud.span);
                    diagnostic(
                        path,
                        "E-VIEW-031",
                        &format!(
                            "CRUD `{}` has invalid content for layout `{layout}`: {message}",
                            crud.name
                        ),
                        span.line,
                        span.column,
                    );
                    valid = false;
                }
            } else {
                diagnostic(
                    path,
                    "E-VIEW-030",
                    &format!(
                        "CRUD `{}` refers to unknown view layout `{layout}`",
                        crud.name
                    ),
                    crud.span.line,
                    crud.span.column,
                );
                valid = false;
            }
        } else if !crud.layout_slots.is_empty() {
            let slot = &crud.layout_slots[0];
            diagnostic(
                path,
                "E-VIEW-031",
                &format!(
                    "CRUD `{}` supplies layout slots but has no `layout: ...` reference",
                    crud.name
                ),
                slot.span.line,
                slot.span.column,
            );
            valid = false;
        }
    }
    for tableview in &program.tableviews {
        if let Some(layout) = &tableview.layout {
            if let Some(view) = program.views.iter().find(|view| view.name == *layout) {
                if view
                    .props
                    .iter()
                    .any(|prop| !matches!(prop.ty, Type::Option(_)))
                {
                    diagnostic_with_span(
                        path,
                        "E-VIEW-039",
                        &format!("view layout `{layout}` has required properties; TableView layouts can only use optional view properties"),
                        tableview.span,
                    );
                    valid = false;
                }
            } else {
                diagnostic(
                    path,
                    "E-VIEW-030",
                    &format!(
                        "tableview `{}` refers to unknown view layout `{layout}`",
                        tableview.name
                    ),
                    tableview.span.line,
                    tableview.span.column,
                );
                valid = false;
            }
        }
    }
    valid
}

fn validate_view_properties(
    path: &str,
    program: &zelyra_ast::Program,
    view: &zelyra_ast::ViewDef,
    supplied: &[zelyra_ast::PageViewProp],
    bindings: &HashMap<String, Type>,
    fallback_span: zelyra_ast::Span,
) -> bool {
    let mut valid = true;
    let mut supplied_names = HashSet::new();
    for value in supplied {
        if !supplied_names.insert(value.name.as_str()) {
            diagnostic_with_span(
                path,
                "E-VIEW-039",
                &format!("view property `{}` is supplied more than once", value.name),
                value.span,
            );
            valid = false;
            continue;
        }
        let Some(prop) = view.props.iter().find(|prop| prop.name == value.name) else {
            diagnostic_with_span(
                path,
                "E-VIEW-039",
                &format!("view `{}` has no property `{}`", view.name, value.name),
                value.span,
            );
            valid = false;
            continue;
        };
        let dynamic_type_error = value
            .value
            .strip_prefix('{')
            .and_then(|value| value.strip_suffix('}'))
            .map(str::trim)
            .and_then(|expression| resolve_template_type(expression, bindings, program).ok())
            .filter(|actual| !template_type_compatible(&prop.ty, actual));
        if dynamic_type_error.is_some() || !component_prop_accepts(program, prop, &value.value) {
            diagnostic_with_span(
                path,
                "E-VIEW-039",
                &format!(
                    "value `{}` is incompatible with view property `{}` of type {}",
                    value.value, prop.name, prop.ty
                ),
                value.span,
            );
            valid = false;
        }
    }
    for prop in &view.props {
        if !matches!(prop.ty, Type::Option(_)) && !supplied_names.contains(prop.name.as_str()) {
            diagnostic_with_span(
                path,
                "E-VIEW-039",
                &format!(
                    "page using view `{}` is missing required property `{}`",
                    view.name, prop.name
                ),
                fallback_span,
            );
            valid = false;
        }
    }
    valid
}

fn page_public_token_route(
    program: &zelyra_ast::Program,
    page: &zelyra_ast::PageDef,
) -> Option<zelyra_web::RoutePublicToken> {
    let token = page.public_token.as_ref()?;
    let table = program
        .tables
        .iter()
        .find(|table| table.name == token.table)?;
    let physical = |name: &str| {
        table
            .columns
            .iter()
            .find(|column| column.name == name)
            .map(|column| {
                column
                    .storage_name
                    .clone()
                    .unwrap_or_else(|| column.name.clone())
            })
    };
    let id = table.columns.iter().find(|column| column.primary_key)?;
    let tenant = table.tenant_scope.as_ref()?;
    let mut placeholders = page.path.split('{').skip(1);
    let path_parameter = placeholders.next()?.split_once('}')?.0;
    if placeholders.next().is_some() {
        return None;
    }
    Some(zelyra_web::RoutePublicToken {
        table: table.name.clone(),
        id_column: physical(&id.name)?,
        tenant_column: physical(&tenant.column)?,
        hash_column: physical(&token.hash_field)?,
        viewed_column: token.viewed_field.as_deref().and_then(physical),
        path_parameter: path_parameter.to_owned(),
    })
}

fn page_public_token_integer_type(ty: &Type, program: &zelyra_ast::Program) -> bool {
    match ty {
        Type::Int | Type::UInt => true,
        Type::Named(name) if name == "Id" => true,
        Type::Named(name) => program
            .types
            .iter()
            .find(|alias| alias.name == *name)
            .is_some_and(|alias| page_public_token_integer_type(&alias.target, program)),
        _ => false,
    }
}

fn validate_page_data(path: &str, program: &zelyra_ast::Program) -> bool {
    let mut valid = true;
    for page in &program.pages {
        if let Some(token) = &page.public_token {
            let fail = |code: &str, message: &str, span: zelyra_ast::Span| {
                diagnostic(path, code, message, span.line, span.column);
            };
            let table = program
                .tables
                .iter()
                .find(|table| table.name == token.table);
            let target_ok =
                table.is_some_and(|table| {
                    let id = table.columns.iter().find(|column| column.primary_key);
                    let tenant = table.tenant_scope.as_ref();
                    let hash = table
                        .columns
                        .iter()
                        .find(|column| column.name == token.hash_field);
                    let viewed = token
                        .viewed_field
                        .as_ref()
                        .map(|name| table.columns.iter().find(|column| column.name == *name));
                    id.is_some_and(|column| page_public_token_integer_type(&column.ty, program))
                        && tenant.is_some_and(|scope| {
                            table.columns.iter().any(|column| {
                                column.name == scope.column
                                    && page_public_token_integer_type(&column.ty, program)
                            })
                        }) && hash.is_some_and(|column| {
                        (column.ty == Type::String
                            || matches!(&column.ty, Type::Option(inner) if **inner == Type::String))
                            && column.length == Some(64)
                            && column.unique
                    }) && viewed.is_none_or(|column| {
                        column.is_some_and(|column| {
                            matches!(&column.ty, Type::Option(inner) if **inner == Type::Timestamp)
                        })
                    })
                });
            if !target_ok {
                fail(
                    "E-VIEW-046",
                    "public_token requires a tenant-scoped table with an integer primary key, an integer tenant key, a unique String(64) hash field, and an optional Timestamp viewed field",
                    token.span,
                );
                valid = false;
            }
            let token_params =
                page_template_bindings(&page.path, &[], &[], None, false, false, &[]);
            let token_names = token_params.keys().collect::<Vec<_>>();
            if token_names.len() != 1 {
                fail(
                    "E-VIEW-047",
                    "public_token page route must declare exactly one path parameter",
                    token.span,
                );
                valid = false;
            }
            if page.requires_auth {
                fail(
                    "E-VIEW-048",
                    "public_token pages cannot require an authenticated session",
                    token.span,
                );
                valid = false;
            }
            if !page.permissions.is_empty() {
                fail(
                    "E-VIEW-048",
                    "public_token pages cannot require authenticated permissions",
                    token.span,
                );
                valid = false;
            }
            if page.data.is_empty() {
                fail(
                    "E-VIEW-049",
                    "public_token pages require typed page data queries",
                    token.span,
                );
                valid = false;
            }
            if page.session_user_id {
                fail(
                    "E-VIEW-050",
                    "public_token pages cannot use authenticated session identity",
                    token.span,
                );
                valid = false;
            }
            if page
                .inputs
                .iter()
                .any(|input| input.name == "public_record_id" || input.name == "public_tenant_id")
                || token_params.contains_key("public_record_id")
                || token_params.contains_key("public_tenant_id")
            {
                fail("E-VIEW-051", "public_token parameters `public_record_id` and `public_tenant_id` are reserved", token.span);
                valid = false;
            }
            for data in &page.data {
                let parameters =
                    zelyra_database::named_parameter_names(&data.query).unwrap_or_default();
                if !parameters.iter().any(|name| name == "public_record_id")
                    || !parameters.iter().any(|name| name == "public_tenant_id")
                {
                    fail("E-VIEW-052", "every public_token page query must be a SELECT bounded by :public_record_id and :public_tenant_id", data.span);
                    valid = false;
                }
            }
        }
        if page.session_user_id && !page.requires_auth {
            diagnostic(
                path,
                "E-VIEW-043",
                "page session identity requires `requires auth`",
                page.span.line,
                page.span.column,
            );
            valid = false;
        }
        if page.session_user_id && page.data.is_empty() {
            diagnostic(
                path,
                "E-VIEW-044",
                "page session identity requires at least one typed page data query",
                page.span.line,
                page.span.column,
            );
            valid = false;
        }
        if let Some(content_type) = &page.content_type {
            if let Err(message) = zelyra_web::validate_page_content_type(content_type) {
                diagnostic(
                    path,
                    "E-VIEW-038",
                    &format!("invalid page content type: {message}"),
                    page.span.line,
                    page.span.column,
                );
                valid = false;
            }
            if !content_type.to_ascii_lowercase().starts_with("text/html")
                && (template_has_translation_reference(&page.html, program)
                    || page.view.as_deref().is_some_and(|view_name| {
                        program
                            .views
                            .iter()
                            .find(|view| view.name == view_name)
                            .is_some_and(|view| {
                                template_has_translation_reference(&view.html, program)
                            })
                    }))
            {
                diagnostic(
                    path,
                    "E-VIEW-042",
                    "view translation references require an HTML page response",
                    page.span.line,
                    page.span.column,
                );
                valid = false;
            }
        }
        if page.page_size.is_some()
            && !page
                .data
                .iter()
                .any(|data| matches!(data.result_type, Type::Array(_)))
        {
            diagnostic(
                path,
                "E-VIEW-021",
                "`paginated` requires at least one page collection loaded with an array result type",
                page.span.line,
                page.span.column,
            );
            valid = false;
        }
        let route_names = page_template_bindings(
            &page.path,
            &[],
            &page.inputs,
            page.page_size,
            !page.sort.is_empty(),
            !page.search.is_empty(),
            &page.filters,
        );
        let mut names = HashSet::new();
        for data in &page.data {
            if !names.insert(data.name.as_str()) {
                diagnostic(
                    path,
                    "E-VIEW-016",
                    &format!("page data `{}` is declared more than once", data.name),
                    data.span.line,
                    data.span.column,
                );
                valid = false;
            }
            if route_names.contains_key(&data.name) {
                diagnostic(
                    path,
                    "E-VIEW-016",
                    &format!(
                        "page data `{}` conflicts with a route parameter or page input",
                        data.name
                    ),
                    data.span.line,
                    data.span.column,
                );
                valid = false;
            }
            if !page_data_type_supported(program, &data.result_type) {
                diagnostic(
                    path,
                    "E-VIEW-017",
                    &format!(
                        "page data `{}` must load a named record or table value, found `{}`",
                        data.name, data.result_type
                    ),
                    data.span.line,
                    data.span.column,
                );
                valid = false;
            }
        }
        if !page.sort.is_empty() {
            let collection_data = page
                .data
                .iter()
                .filter(|data| matches!(data.result_type, Type::Array(_)))
                .collect::<Vec<_>>();
            if collection_data.is_empty() {
                diagnostic(
                    path,
                    "E-VIEW-022",
                    "page `sort` requires at least one collection loaded with an array result type",
                    page.span.line,
                    page.span.column,
                );
                valid = false;
            } else {
                let mut sort_fields = HashSet::new();
                for field in &page.sort {
                    if !sort_fields.insert(field.as_str()) {
                        diagnostic(
                            path,
                            "E-VIEW-022",
                            &format!("page sort field `{field}` is declared more than once"),
                            page.span.line,
                            page.span.column,
                        );
                        valid = false;
                    }
                    if !collection_data.iter().all(|data| {
                        page_collection_fields(program, &data.result_type)
                            .is_some_and(|fields| fields.iter().any(|candidate| candidate == field))
                    }) {
                        diagnostic(
                            path,
                            "E-VIEW-023",
                            &format!(
                                "page sort field `{field}` does not exist in every collection result type"
                            ),
                            page.span.line,
                            page.span.column,
                        );
                        valid = false;
                    }
                }
            }
        }
        if !page.search.is_empty() {
            let collection_data = page
                .data
                .iter()
                .filter(|data| matches!(data.result_type, Type::Array(_)))
                .collect::<Vec<_>>();
            if collection_data.is_empty() {
                diagnostic(
                    path,
                    "E-VIEW-024",
                    "page `search` requires at least one collection loaded with an array result type",
                    page.span.line,
                    page.span.column,
                );
                valid = false;
            } else {
                let mut search_fields = HashSet::new();
                for field in &page.search {
                    if !search_fields.insert(field.as_str()) {
                        diagnostic(
                            path,
                            "E-VIEW-024",
                            &format!("page search field `{field}` is declared more than once"),
                            page.span.line,
                            page.span.column,
                        );
                        valid = false;
                    }
                    if !collection_data.iter().all(|data| {
                        page_collection_fields(program, &data.result_type)
                            .is_some_and(|fields| fields.iter().any(|candidate| candidate == field))
                    }) {
                        diagnostic(
                            path,
                            "E-VIEW-025",
                            &format!(
                                "page search field `{field}` does not exist in every collection result type"
                            ),
                            page.span.line,
                            page.span.column,
                        );
                        valid = false;
                    }
                }
            }
        }
        if !page.filters.is_empty() {
            let collection_data = page
                .data
                .iter()
                .filter(|data| matches!(data.result_type, Type::Array(_)))
                .collect::<Vec<_>>();
            if collection_data.is_empty() {
                diagnostic(
                    path,
                    "E-VIEW-026",
                    "page `filter` requires at least one collection loaded with an array result type",
                    page.span.line,
                    page.span.column,
                );
                valid = false;
            } else {
                let mut filter_fields = HashSet::new();
                for field in &page.filters {
                    if !filter_fields.insert(field.as_str()) {
                        diagnostic(
                            path,
                            "E-VIEW-026",
                            &format!("page filter field `{field}` is declared more than once"),
                            page.span.line,
                            page.span.column,
                        );
                        valid = false;
                    }
                    if !collection_data.iter().all(|data| {
                        page_collection_fields(program, &data.result_type)
                            .is_some_and(|fields| fields.iter().any(|candidate| candidate == field))
                    }) {
                        diagnostic(
                            path,
                            "E-VIEW-027",
                            &format!(
                                "page filter field `{field}` does not exist in every collection result type"
                            ),
                            page.span.line,
                            page.span.column,
                        );
                        valid = false;
                    }
                }
            }
        }
    }
    valid
}

fn validate_page_inputs(path: &str, program: &zelyra_ast::Program) -> bool {
    let mut valid = true;
    for page in &program.pages {
        let route_names =
            page_template_bindings(&page.path, &[], &[], page.page_size, false, false, &[]);
        if page.session_user_id && route_names.contains_key("user_id") {
            diagnostic(
                path,
                "E-VIEW-045",
                "page route parameter `user_id` conflicts with the authenticated session identity",
                page.span.line,
                page.span.column,
            );
            valid = false;
        }
        if page.public_token.is_some()
            && (route_names.contains_key("public_record_id")
                || route_names.contains_key("public_tenant_id"))
        {
            diagnostic(
                path,
                "E-VIEW-051",
                "page route parameters `public_record_id` and `public_tenant_id` are reserved",
                page.span.line,
                page.span.column,
            );
            valid = false;
        }
        let mut names = HashSet::new();
        for input in &page.inputs {
            if page.session_user_id && input.name == "user_id" {
                diagnostic(
                    path,
                    "E-VIEW-045",
                    "page input `user_id` conflicts with the authenticated session identity",
                    input.span.line,
                    input.span.column,
                );
                valid = false;
            }
            if !names.insert(input.name.as_str()) {
                diagnostic(
                    path,
                    "E-VIEW-019",
                    &format!("page input `{}` is declared more than once", input.name),
                    input.span.line,
                    input.span.column,
                );
                valid = false;
            }
            if route_names.contains_key(&input.name) {
                diagnostic(
                    path,
                    "E-VIEW-019",
                    &format!(
                        "page input `{}` conflicts with a route parameter",
                        input.name
                    ),
                    input.span.line,
                    input.span.column,
                );
                valid = false;
            }
            if page.page_size.is_some() && input.name == "page" {
                diagnostic(
                    path,
                    "E-VIEW-019",
                    "page input `page` is reserved by `paginated`",
                    input.span.line,
                    input.span.column,
                );
                valid = false;
            }
            if page.page_size.is_some()
                && matches!(
                    input.name.as_str(),
                    "zelyra_page_limit" | "zelyra_page_offset"
                )
            {
                diagnostic(
                    path,
                    "E-VIEW-019",
                    &format!(
                        "page input `{}` is reserved for pagination internals",
                        input.name
                    ),
                    input.span.line,
                    input.span.column,
                );
                valid = false;
            }
            if page.page_size.is_some() && matches!(input.name.as_str(), "total" | "pages") {
                diagnostic(
                    path,
                    "E-VIEW-019",
                    &format!("page input `{}` is reserved by `paginated`", input.name),
                    input.span.line,
                    input.span.column,
                );
                valid = false;
            }
            if !page.sort.is_empty() && matches!(input.name.as_str(), "sort" | "order") {
                diagnostic(
                    path,
                    "E-VIEW-019",
                    &format!("page input `{}` is reserved by `sort`", input.name),
                    input.span.line,
                    input.span.column,
                );
                valid = false;
            }
            if !page.search.is_empty() && input.name == "search" {
                diagnostic(
                    path,
                    "E-VIEW-019",
                    "page input `search` is reserved by `search`",
                    input.span.line,
                    input.span.column,
                );
                valid = false;
            }
            if !page.search.is_empty() && input.name == "zelyra_page_search" {
                diagnostic(
                    path,
                    "E-VIEW-019",
                    "page input `zelyra_page_search` is reserved for search internals",
                    input.span.line,
                    input.span.column,
                );
                valid = false;
            }
            if !page.filters.is_empty()
                && page.filters.iter().any(|field| {
                    input.name == format!("filter_{field}")
                        || input.name == format!("filter_{field}__operator")
                })
            {
                diagnostic(
                    path,
                    "E-VIEW-019",
                    &format!("page input `{}` is reserved by `filter`", input.name),
                    input.span.line,
                    input.span.column,
                );
                valid = false;
            }
            if !page_input_type_supported(&input.ty) {
                diagnostic(
                    path,
                    "E-VIEW-020",
                    &format!(
                        "page input `{}` must use a scalar or optional scalar type, found `{}`",
                        input.name, input.ty
                    ),
                    input.span.line,
                    input.span.column,
                );
                valid = false;
            }
        }
    }
    valid
}

fn page_input_type_supported(ty: &Type) -> bool {
    let ty = match ty {
        Type::Option(inner) => inner.as_ref(),
        other => other,
    };
    matches!(
        ty,
        Type::Int
            | Type::UInt
            | Type::Float
            | Type::Decimal
            | Type::Bool
            | Type::String
            | Type::Char
            | Type::Bytes
            | Type::Timestamp
            | Type::Date
            | Type::Time
            | Type::Duration
            | Type::Named(_)
    )
}

fn page_data_type_supported(program: &zelyra_ast::Program, ty: &Type) -> bool {
    let ty = match ty {
        Type::Array(inner) | Type::Option(inner) => inner.as_ref(),
        other => other,
    };
    let Type::Named(name) = ty else {
        return false;
    };
    program.records.iter().any(|record| record.name == *name)
        || program.tables.iter().any(|table| {
            table.name == *name || singular_type_name(&table.name).as_deref() == Some(name)
        })
}

fn page_collection_fields(program: &zelyra_ast::Program, ty: &Type) -> Option<Vec<String>> {
    let Type::Array(inner) = ty else {
        return None;
    };
    let Type::Named(name) = inner.as_ref() else {
        return None;
    };
    if let Some(record) = program.records.iter().find(|record| record.name == *name) {
        return Some(
            record
                .fields
                .iter()
                .map(|field| field.name.clone())
                .collect(),
        );
    }
    program
        .tables
        .iter()
        .find(|table| {
            table.name == *name || singular_type_name(&table.name).as_deref() == Some(name)
        })
        .map(|table| {
            table
                .columns
                .iter()
                .map(|column| column.name.clone())
                .collect()
        })
}

fn page_collection_field_type(
    program: &zelyra_ast::Program,
    ty: &Type,
    field_name: &str,
) -> Option<Type> {
    let Type::Array(inner) = ty else {
        return None;
    };
    let Type::Named(name) = inner.as_ref() else {
        return None;
    };
    if let Some(record) = program.records.iter().find(|record| record.name == *name) {
        return record
            .fields
            .iter()
            .find(|field| field.name == field_name)
            .map(|field| field.ty.clone());
    }
    program
        .tables
        .iter()
        .find(|table| {
            table.name == *name || singular_type_name(&table.name).as_deref() == Some(name)
        })
        .and_then(|table| {
            table
                .columns
                .iter()
                .find(|column| column.name == field_name)
                .map(|column| column.ty.clone())
        })
}

fn page_filter_kind(
    program: &zelyra_ast::Program,
    result_type: &Type,
    field_name: &str,
) -> TableViewFilterKind {
    page_collection_field_type(program, result_type, field_name)
        .map(|ty| tableview_type_filter_kind(&ty))
        .unwrap_or(TableViewFilterKind::Other)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OutputFormat {
    Human,
    Json,
}

fn parse_output_format(value: &str) -> Option<OutputFormat> {
    match value {
        "human" => Some(OutputFormat::Human),
        "json" => Some(OutputFormat::Json),
        _ => None,
    }
}

fn check_command(mut arguments: impl Iterator<Item = String>) -> ExitCode {
    let Some(path) = arguments.next() else {
        usage();
        return ExitCode::from(2);
    };
    let mut format = OutputFormat::Human;
    while let Some(argument) = arguments.next() {
        if argument == "--format=json" {
            format = OutputFormat::Json;
        } else if argument == "--format=human" {
            format = OutputFormat::Human;
        } else if argument.starts_with("--format=") {
            eprintln!("error[E-CLI-001]: format must be `human` or `json`");
            return ExitCode::from(2);
        } else if argument == "--format" {
            format = match arguments.next().as_deref().and_then(parse_output_format) {
                Some(format) => format,
                None => {
                    eprintln!("error[E-CLI-001]: format must be `human` or `json`");
                    return ExitCode::from(2);
                }
            };
        } else {
            eprintln!("error[E-CLI-001]: unknown check option `{argument}`");
            return ExitCode::from(2);
        }
    }
    if format == OutputFormat::Human {
        return if validate(&path).is_ok() {
            println!("{}", terminal::success(&format!("ok: {path}")));
            ExitCode::SUCCESS
        } else {
            ExitCode::from(1)
        };
    }
    let source = fs::read_to_string(&path).unwrap_or_default();
    begin_json_diagnostics(&path, &source);
    let success = validate(&path).is_ok();
    let diagnostics = finish_json_diagnostics();
    print_machine_document(&machine_document(
        "check",
        success,
        diagnostics,
        std::iter::empty(),
    ));
    if success {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

fn fmt_command(arguments: impl Iterator<Item = String>) -> ExitCode {
    let mut path = None;
    let mut check_only = false;
    for argument in arguments {
        if argument == "--check" && !check_only {
            check_only = true;
        } else if !argument.starts_with('-') && path.is_none() {
            path = Some(argument);
        } else {
            usage();
            return ExitCode::from(2);
        }
    }
    let Some(path) = path else {
        usage();
        return ExitCode::from(2);
    };
    let source = match fs::read_to_string(&path) {
        Ok(source) => source,
        Err(error) => {
            diagnostic(
                &path,
                "E-IO-001",
                &format!("cannot read `{path}`: {error}"),
                1,
                1,
            );
            return ExitCode::from(1);
        }
    };
    let tokens = match lex(&source) {
        Ok(tokens) => tokens,
        Err(error) => {
            diagnostic_with_span(&path, "E-LEX-001", &error.message, error.span);
            return ExitCode::from(1);
        }
    };
    if let Err(error) = parse(&tokens) {
        diagnostic_with_span(&path, "E-PARSE-001", &error.message, error.span);
        return ExitCode::from(1);
    }
    let formatted = format_source(&source, &tokens);
    if check_only {
        if source == formatted {
            println!("{}", terminal::success(&format!("ok: {path}")));
            ExitCode::SUCCESS
        } else {
            eprintln!("would reformat: {path}");
            ExitCode::from(1)
        }
    } else if source == formatted {
        println!("already formatted: {path}");
        ExitCode::SUCCESS
    } else {
        match fs::write(&path, formatted) {
            Ok(()) => {
                println!("formatted: {path}");
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("error[E-FMT-001]: cannot write `{path}`: {error}");
                ExitCode::from(1)
            }
        }
    }
}

fn impact_command(mut arguments: impl Iterator<Item = String>) -> ExitCode {
    let Some(path) = arguments.next() else {
        usage();
        return ExitCode::from(2);
    };
    let mut format = OutputFormat::Human;
    let mut focus = None;
    while let Some(argument) = arguments.next() {
        if argument == "--format=json" {
            format = OutputFormat::Json;
        } else if argument == "--format=human" {
            format = OutputFormat::Human;
        } else if let Some(value) = argument.strip_prefix("--symbol=") {
            if value.is_empty() || focus.replace(value.to_owned()).is_some() {
                eprintln!("error[E-CLI-001]: impact accepts one non-empty `--symbol` value");
                return ExitCode::from(2);
            }
        } else if argument == "--symbol" {
            let Some(value) = arguments
                .next()
                .filter(|value| !value.is_empty() && !value.starts_with('-'))
            else {
                eprintln!("error[E-CLI-001]: `--symbol` requires a non-empty value");
                return ExitCode::from(2);
            };
            if focus.replace(value).is_some() {
                eprintln!("error[E-CLI-001]: impact accepts one `--symbol` value");
                return ExitCode::from(2);
            }
        } else if argument == "--format" {
            format = match arguments.next().as_deref().and_then(parse_output_format) {
                Some(format) => format,
                None => {
                    eprintln!("error[E-CLI-001]: format must be `human` or `json`");
                    return ExitCode::from(2);
                }
            };
        } else {
            eprintln!("error[E-CLI-001]: unknown impact option `{argument}`");
            return ExitCode::from(2);
        }
    }
    if format == OutputFormat::Json {
        let source = fs::read_to_string(&path).unwrap_or_default();
        begin_json_diagnostics(&path, &source);
        let project = load_project(&path);
        let mut success = project.is_ok();
        let impact = if let Ok(project) = project.as_ref() {
            let fallback_source = project
                .sources
                .first()
                .map_or(source.as_str(), |source| source.text.as_str());
            let full_impact = build_impact_with_modules(
                &project.program,
                &project.sources,
                &project.modules,
                fallback_source,
            );
            match focus.as_deref() {
                Some(query) => match focus_impact(&full_impact, query) {
                    Ok(focused) => focused,
                    Err(error) => {
                        diagnostic(&path, "E-IMPACT-001", &error, 1, 1);
                        success = false;
                        json!({})
                    }
                },
                None => full_impact,
            }
        } else {
            json!({})
        };
        let diagnostics = finish_json_diagnostics();
        print_machine_document(&machine_document(
            "impact",
            success,
            diagnostics,
            [("entry".to_owned(), Value::String(context_entry(&path)))]
                .into_iter()
                .chain([("impact".to_owned(), impact)]),
        ));
        return if success {
            ExitCode::SUCCESS
        } else {
            ExitCode::from(1)
        };
    }
    let project = match load_project(&path) {
        Ok(project) => project,
        Err(()) => return ExitCode::from(1),
    };
    let source = fs::read_to_string(&path).unwrap_or_default();
    let fallback_source = project
        .sources
        .first()
        .map_or(source.as_str(), |source| source.text.as_str());
    let impact = build_impact_with_modules(
        &project.program,
        &project.sources,
        &project.modules,
        fallback_source,
    );
    let impact = match focus.as_deref() {
        Some(query) => match focus_impact(&impact, query) {
            Ok(focused) => focused,
            Err(error) => {
                eprintln!("error[E-IMPACT-001]: {error}");
                return ExitCode::from(1);
            }
        },
        None => impact,
    };
    println!("impact: {path}");
    if let Some(query) = focus {
        println!("  focus: {query}");
        println!(
            "  references: {}",
            impact["references"].as_array().map_or(0, Vec::len)
        );
        println!(
            "  related: {}",
            impact["related"].as_array().map_or(0, Vec::len)
        );
        return ExitCode::SUCCESS;
    }
    for category in [
        "tables",
        "sql",
        "references",
        "forms",
        "crud",
        "views",
        "apis",
        "permissions",
        "contracts",
        "emails",
        "jobs",
        "tests",
    ] {
        let count = impact[category].as_array().map_or(0, Vec::len);
        println!("  {category}: {count}");
    }
    println!("  schema_changes: source-only");
    ExitCode::SUCCESS
}

fn edit_command(arguments: impl Iterator<Item = String>) -> ExitCode {
    let mut request_path = None;
    let mut json_format = false;
    let mut apply_requested = false;
    for argument in arguments {
        if argument == "--format=json" {
            json_format = true;
        } else if argument == "--apply" {
            apply_requested = true;
        } else if argument == "--format" {
            eprintln!("error[E-CLI-001]: edit requires `--format=json`");
            return ExitCode::from(2);
        } else if argument.starts_with('-') {
            eprintln!("error[E-CLI-001]: unknown edit option `{argument}`");
            return ExitCode::from(2);
        } else if request_path.replace(argument).is_some() {
            eprintln!("error[E-CLI-001]: edit accepts one change request");
            return ExitCode::from(2);
        }
    }
    let Some(request_path) = request_path else {
        usage();
        return ExitCode::from(2);
    };
    if !json_format {
        eprintln!("error[E-CLI-001]: edit requires `--format=json`");
        return ExitCode::from(2);
    }

    let request_source = match fs::read_to_string(&request_path) {
        Ok(source) => source,
        Err(error) => {
            return edit_error_document(
                &request_path,
                "E-IO-001",
                &format!("cannot read `{request_path}`: {error}"),
            )
        }
    };
    let request: Value = match zelyra_ast::json::parse(&request_source) {
        Ok(request) => request,
        Err(error) => {
            return edit_error_document(
                &request_path,
                "E-EDIT-001",
                &format!("invalid edit request JSON: {error}"),
            )
        }
    };
    if let Err(error) = edit::validate_request(&request) {
        return edit_error_document(&request_path, "E-EDIT-001", &error);
    }
    let entry = match edit::request_entry(&request) {
        Ok(entry) => entry,
        Err(error) => return edit_error_document(&request_path, "E-EDIT-001", &error),
    };
    let (entry, entry_display) = match edit::resolve_entry(&entry) {
        Ok(entry) => entry,
        Err(error) => return edit_error_document(&entry, "E-EDIT-005", &error),
    };
    let source = match fs::read_to_string(&entry) {
        Ok(source) => source,
        Err(error) => {
            return edit_error_document(
                &entry,
                "E-IO-001",
                &format!("cannot read `{entry}`: {error}"),
            )
        }
    };

    begin_json_diagnostics(&entry, &source);
    let mut success = false;
    let mut preview = json!({"available": false});
    let current_fingerprint = edit::source_fingerprint(&source);
    let expected_fingerprint = request
        .get("expected_source_fingerprint")
        .and_then(Value::as_str);
    if apply_requested && expected_fingerprint != Some(current_fingerprint.as_str()) {
        diagnostic(
            &entry,
            "E-EDIT-004",
            "--apply requires a matching `expected_source_fingerprint`; run a preview first",
            1,
            1,
        );
    } else {
        match lex(&source) {
            Ok(tokens) => match parse(&tokens) {
                Ok(program) => {
                    if validate_candidate(&entry, &source).is_ok() {
                        match edit::preview(&program, &source, &tokens, &request) {
                            Ok(result) => {
                                let candidate_source = result.source.clone();
                                let _ = finish_json_diagnostics();
                                begin_json_diagnostics(&entry, &candidate_source);
                                if validate_candidate(&entry, &candidate_source).is_ok() {
                                    let applied = if apply_requested {
                                        match edit::apply_atomically(&entry, &result.source) {
                                            Ok(()) => true,
                                            Err(error) => {
                                                diagnostic(&entry, "E-EDIT-003", &error, 1, 1);
                                                false
                                            }
                                        }
                                    } else {
                                        false
                                    };
                                    success = !apply_requested || applied;
                                    let affected_effects = edit::affected_function_effects(
                                        &program,
                                        &result.operations,
                                        &result.changes,
                                    );
                                    preview = json!({
                                        "available": true,
                                        "apply_requested": apply_requested,
                                        "applied": applied,
                                        "entry": entry_display.clone(),
                                        "affected_files": [entry_display.clone()],
                                        "affected_effects": affected_effects,
                                        "source_fingerprint": current_fingerprint,
                                        "operations": result.operations,
                                        "changes": result.changes,
                                        "changed_tokens": result.changed_tokens,
                                        "before_bytes": source.len(),
                                        "after_bytes": result.source.len()
                                    });
                                }
                            }
                            Err(error) => diagnostic(&entry, "E-EDIT-001", &error, 1, 1),
                        }
                    }
                }
                Err(error) => {
                    diagnostic_with_span(&entry, "E-PARSE-001", &error.message, error.span)
                }
            },
            Err(error) => diagnostic_with_span(&entry, "E-LEX-001", &error.message, error.span),
        }
    }
    let diagnostics = finish_json_diagnostics();
    print_machine_document(&machine_document(
        "edit",
        success,
        diagnostics,
        [
            ("request".into(), Value::String(request_path)),
            ("entry".into(), Value::String(entry_display)),
            ("preview".into(), preview),
        ],
    ));
    if success {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

fn edit_error_document(path: &str, code: &str, message: &str) -> ExitCode {
    begin_json_diagnostics(path, "");
    diagnostic(path, code, message, 1, 1);
    let diagnostics = finish_json_diagnostics();
    print_machine_document(&machine_document(
        "edit",
        false,
        diagnostics,
        [("request".into(), Value::String(path.into()))],
    ));
    ExitCode::from(1)
}

fn feature_settings_json(features: &ProjectFeatures) -> Value {
    Value::Object(
        features
            .iter()
            .map(|(name, setting)| {
                (
                    name.clone(),
                    json!({
                        "enabled": setting.enabled,
                        "source": setting.source
                    }),
                )
            })
            .collect(),
    )
}

fn config_command(mut arguments: impl Iterator<Item = String>) -> ExitCode {
    let Some(path) = arguments.next() else {
        usage();
        return ExitCode::from(2);
    };
    let mut format = OutputFormat::Human;
    while let Some(argument) = arguments.next() {
        if argument == "--format=json" {
            format = OutputFormat::Json;
        } else if argument == "--format=human" {
            format = OutputFormat::Human;
        } else if argument.starts_with("--format=") {
            eprintln!("error[E-CLI-001]: format must be `human` or `json`");
            return ExitCode::from(2);
        } else if argument == "--format" {
            format = match arguments.next().as_deref().and_then(parse_output_format) {
                Some(format) => format,
                None => {
                    eprintln!("error[E-CLI-001]: format must be `human` or `json`");
                    return ExitCode::from(2);
                }
            };
        } else {
            eprintln!("error[E-CLI-001]: unknown config option `{argument}`");
            return ExitCode::from(2);
        }
    }

    let config_path = project_config_path(&path).ok().flatten();
    let env_file = config_path
        .as_ref()
        .and_then(|path| path.parent())
        .map(|path| path.join(".env"))
        .filter(|path| path.is_file())
        .is_some();
    let result = project_features(&path);
    if format == OutputFormat::Human {
        let features = match result {
            Ok(features) => features,
            Err(error) => {
                eprintln!("error[E-FEATURE-002]: {error}");
                return ExitCode::from(1);
            }
        };
        println!(
            "configuration: {}",
            if config_path.is_some() {
                "zelyra.toml"
            } else {
                "defaults"
            }
        );
        println!(
            "environment file: {}",
            if env_file {
                "loaded (feature flags only)"
            } else {
                "not present"
            }
        );
        for (name, setting) in features {
            println!(
                "  {name}: {} ({})",
                if setting.enabled {
                    "enabled"
                } else {
                    "disabled"
                },
                setting.source
            );
        }
        return ExitCode::SUCCESS;
    }

    begin_json_diagnostics(&path, "");
    let (success, features) = match result {
        Ok(features) => (true, feature_settings_json(&features)),
        Err(error) => {
            diagnostic(&path, "E-FEATURE-002", &error, 1, 1);
            (false, Value::Object(Map::new()))
        }
    };
    let diagnostics = finish_json_diagnostics();
    print_machine_document(&machine_document(
        "config",
        success,
        diagnostics,
        [
            (
                "project".into(),
                json!({
                    "name": project_name(&path),
                    "config_file": config_path.as_ref().map(|_| "zelyra.toml"),
                    "env_file_present": env_file,
                    "secrets": "not displayed"
                }),
            ),
            ("features".into(), features),
        ],
    ));
    if success {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    }
}

struct ComponentInvocation {
    name: String,
    attributes: String,
    body: Option<String>,
    start: usize,
    end: usize,
}

fn component_invocations(html: &str) -> Result<Vec<ComponentInvocation>, String> {
    let mut invocations = Vec::new();
    let mut search_from = 0;
    while let Some(relative_start) = html[search_from..].find('<') {
        let start = search_from + relative_start;
        let after_open = &html[start + 1..];
        let Some(first) = after_open.chars().next() else {
            break;
        };
        if !first.is_ascii_uppercase() {
            search_from = start + 1;
            continue;
        }
        let name_length = after_open
            .chars()
            .take_while(|character| character.is_ascii_alphanumeric() || *character == '_')
            .map(char::len_utf8)
            .sum::<usize>();
        let name = after_open[..name_length].to_owned();
        let after_name = start + 1 + name_length;
        let Some(relative_tag_end) = html[after_name..].find('>') else {
            return Err(format!(
                "component `<{name}>` has an unterminated opening tag"
            ));
        };
        let tag_end = after_name + relative_tag_end;
        let tag_content = &html[after_name..tag_end];
        if tag_content.trim_end().ends_with('/') {
            let attributes = tag_content.trim_end().trim_end_matches('/').trim_end();
            let end = tag_end + 1;
            invocations.push(ComponentInvocation {
                name,
                attributes: attributes.to_owned(),
                body: None,
                start,
                end,
            });
            search_from = end;
        } else {
            let closing = format!("</{name}>");
            let body_start = tag_end + 1;
            let Some(relative_closing_start) = html[body_start..].find(&closing) else {
                return Err(format!("component `<{name}>` is missing `{closing}`"));
            };
            let closing_start = body_start + relative_closing_start;
            let end = closing_start + closing.len();
            invocations.push(ComponentInvocation {
                name,
                attributes: tag_content.to_owned(),
                body: Some(html[body_start..closing_start].to_owned()),
                start,
                end,
            });
            search_from = end;
        }
    }
    Ok(invocations)
}

fn component_attributes(attributes: &str) -> Result<HashMap<String, String>, String> {
    let mut values = HashMap::new();
    let bytes = attributes.as_bytes();
    let mut position = 0;
    while position < bytes.len() {
        while bytes.get(position).is_some_and(u8::is_ascii_whitespace) {
            position += 1;
        }
        if position == bytes.len() {
            break;
        }
        let name_start = position;
        while bytes
            .get(position)
            .is_some_and(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
        {
            position += 1;
        }
        if name_start == position {
            return Err("component properties require a name".into());
        }
        let name = attributes[name_start..position].to_owned();
        while bytes.get(position).is_some_and(u8::is_ascii_whitespace) {
            position += 1;
        }
        if bytes.get(position) != Some(&b'=') {
            return Err(format!("component property `{name}` requires `=`"));
        }
        position += 1;
        while bytes.get(position).is_some_and(u8::is_ascii_whitespace) {
            position += 1;
        }
        if bytes.get(position) != Some(&b'"') {
            return Err(format!(
                "component property `{name}` must use a quoted value"
            ));
        }
        position += 1;
        let value_start = position;
        while bytes.get(position).is_some_and(|byte| *byte != b'"') {
            position += 1;
        }
        if position == bytes.len() {
            return Err(format!(
                "component property `{name}` has an unterminated value"
            ));
        }
        let value = attributes[value_start..position].to_owned();
        position += 1;
        if values.insert(name.clone(), value).is_some() {
            return Err(format!(
                "component property `{name}` is specified more than once"
            ));
        }
    }
    Ok(values)
}

struct SlotInvocation {
    name: Option<String>,
    body: Option<String>,
    start: usize,
    end: usize,
}

fn slot_invocations(html: &str) -> Result<Vec<SlotInvocation>, String> {
    let mut slots = Vec::new();
    let mut search_from = 0;
    while let Some(relative_start) = html[search_from..].find("<slot") {
        let start = search_from + relative_start;
        let after_name = start + "<slot".len();
        if html
            .as_bytes()
            .get(after_name)
            .is_some_and(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
        {
            search_from = after_name;
            continue;
        }
        let Some(relative_tag_end) = html[after_name..].find('>') else {
            return Err("slot has an unterminated opening tag".into());
        };
        let tag_end = after_name + relative_tag_end;
        let tag_content = &html[after_name..tag_end];
        let self_closing = tag_content.trim_end().ends_with('/');
        let attributes = if self_closing {
            tag_content.trim_end().trim_end_matches('/').trim_end()
        } else {
            tag_content
        };
        let attributes = component_attributes(attributes)
            .map_err(|error| format!("invalid slot declaration: {error}"))?;
        if attributes.keys().any(|name| name != "name") {
            return Err("slot supports only the `name` attribute".into());
        }
        let name = attributes.get("name").cloned();
        if self_closing {
            let end = tag_end + 1;
            slots.push(SlotInvocation {
                name,
                body: None,
                start,
                end,
            });
            search_from = end;
        } else {
            let Some(name) = name else {
                return Err("content slot blocks require a `name` attribute".into());
            };
            let body_start = tag_end + 1;
            let closing = "</slot>";
            let Some(relative_closing_start) = html[body_start..].find(closing) else {
                return Err("slot is missing `</slot>`".into());
            };
            let closing_start = body_start + relative_closing_start;
            let end = closing_start + closing.len();
            slots.push(SlotInvocation {
                name: Some(name),
                body: Some(html[body_start..closing_start].to_owned()),
                start,
                end,
            });
            search_from = end;
        }
    }
    Ok(slots)
}

fn declared_component_slots(
    component: &zelyra_ast::ComponentDef,
) -> Result<(bool, HashSet<String>), String> {
    let mut has_default = false;
    let mut named = HashSet::new();
    for slot in slot_invocations(&component.html)? {
        if let Some(name) = slot.name {
            if !named.insert(name) {
                return Err("component declares the same named slot more than once".into());
            }
        } else if has_default {
            return Err("component declares the default slot more than once".into());
        } else {
            has_default = true;
        }
    }
    Ok((has_default, named))
}

fn split_component_body(body: &str) -> Result<(String, HashMap<String, String>), String> {
    let slots = component_body_slot_invocations(body)?;
    let mut named = HashMap::new();
    let mut default_body = body.to_owned();
    for slot in slots.into_iter().rev() {
        let Some(name) = slot.name else {
            // An unnamed `<slot />` in a component's body is a structural
            // placeholder when that component is used as a view layout. The
            // view composer fills it with the page body before expansion.
            if slot.body.is_none() {
                continue;
            }
            return Err("component content slots require a `name` attribute".into());
        };
        let Some(slot_body) = slot.body else {
            return Err("component content slots must use opening and closing tags".into());
        };
        if named.insert(name, slot_body).is_some() {
            return Err("the same named slot is provided more than once".into());
        }
        default_body.replace_range(slot.start..slot.end, "");
    }
    Ok((default_body, named))
}

fn component_body_slot_invocations(body: &str) -> Result<Vec<SlotInvocation>, String> {
    let component_ranges = component_invocations(body)?
        .into_iter()
        .map(|component| component.start..component.end)
        .collect::<Vec<_>>();
    Ok(slot_invocations(body)?
        .into_iter()
        .filter(|slot| {
            !component_ranges
                .iter()
                .any(|range| range.start <= slot.start && slot.end <= range.end)
        })
        .collect())
}

fn declared_view_slots(view: &zelyra_ast::ViewDef) -> Result<(bool, HashSet<String>), String> {
    let mut has_default = false;
    let mut named = HashSet::new();
    for slot in view_template_slot_invocations(&view.html)? {
        if let Some(name) = slot.name {
            if !named.insert(name) {
                return Err("view declares the same named slot more than once".into());
            }
        } else if has_default {
            return Err("view declares the default slot more than once".into());
        } else {
            has_default = true;
        }
    }
    Ok((has_default, named))
}

fn split_view_content(body: &str) -> Result<(String, HashMap<String, String>), String> {
    let slots = page_layout_slot_invocations(body)?;
    let mut named = HashMap::new();
    let mut default_body = body.to_owned();
    for slot in slots.into_iter().rev() {
        let Some(slot_body) = slot.body else {
            return Err("view content slots must use opening and closing tags".into());
        };
        let Some(name) = slot.name else {
            return Err("view content slots require a `name` attribute".into());
        };
        if named.insert(name, slot_body).is_some() {
            return Err("the same named view slot is provided more than once".into());
        }
        default_body.replace_range(slot.start..slot.end, "");
    }
    Ok((default_body, named))
}

fn page_layout_slot_invocations(html: &str) -> Result<Vec<SlotInvocation>, String> {
    let component_ranges = component_invocations(html)?
        .into_iter()
        .map(|component| component.start..component.end)
        .collect::<Vec<_>>();
    Ok(slot_invocations(html)?
        .into_iter()
        .filter(|slot| {
            !component_ranges
                .iter()
                .any(|range| range.start <= slot.start && slot.end <= range.end)
        })
        .collect())
}

// Named slots inside a component invocation belong to that component. A view
// may place its one default content slot inside its layout component so the
// page body is inserted before component expansion.
fn view_template_slot_invocations(html: &str) -> Result<Vec<SlotInvocation>, String> {
    let component_ranges = component_invocations(html)?
        .into_iter()
        .map(|component| component.start..component.end)
        .collect::<Vec<_>>();
    Ok(slot_invocations(html)?
        .into_iter()
        .filter(|slot| {
            slot.name.is_none()
                || !component_ranges
                    .iter()
                    .any(|range| range.start <= slot.start && slot.end <= range.end)
        })
        .collect())
}

fn validate_view_content_slots(view: &zelyra_ast::ViewDef, body: &str) -> Result<(), String> {
    let (_, declared_named) = declared_view_slots(view)?;
    let (_, supplied_named) = split_view_content(body)?;
    for name in supplied_named.keys() {
        if !declared_named.contains(name) {
            return Err(format!("view has no named slot `{name}`"));
        }
    }
    Ok(())
}

fn validate_crud_layout_slots(
    view: &zelyra_ast::ViewDef,
    supplied_slots: &[zelyra_ast::CrudLayoutSlotDef],
) -> Result<(), (usize, String)> {
    let (_, declared_slots) = declared_view_slots(view).map_err(|message| (0, message))?;
    let mut supplied_names = HashSet::new();
    for (index, slot) in supplied_slots.iter().enumerate() {
        if !declared_slots.contains(&slot.name) {
            return Err((index, format!("view has no named slot `{}`", slot.name)));
        }
        if !supplied_names.insert(slot.name.as_str()) {
            return Err((
                index,
                format!("named slot `{}` is supplied more than once", slot.name),
            ));
        }
    }
    Ok(())
}

const UI_SEMANTIC_APPEARANCES: &[&str] = &["default", "success", "warning", "danger"];
const UI_FORM_WIDGETS: &[&str] = &[
    "text", "email", "number", "url", "checkbox", "date", "time", "password",
];

fn component_prop_enum<'a>(
    program: &'a zelyra_ast::Program,
    ty: &Type,
) -> Option<&'a zelyra_ast::EnumDef> {
    let ty = match ty {
        Type::Option(inner) => inner.as_ref(),
        other => other,
    };
    let Type::Named(name) = ty else {
        return None;
    };
    program
        .enums
        .iter()
        .find(|definition| &definition.name == name)
}

fn component_prop_accepts(
    program: &zelyra_ast::Program,
    prop: &zelyra_ast::ComponentProp,
    value: &str,
) -> bool {
    if value.starts_with('{') && value.ends_with('}') {
        return value.len() > 2;
    }
    match &prop.ty {
        Type::Option(inner) => component_prop_accepts(
            program,
            &zelyra_ast::ComponentProp {
                name: prop.name.clone(),
                ty: (**inner).clone(),
                span: prop.span,
            },
            value,
        ),
        Type::Int => value.parse::<i64>().is_ok(),
        Type::UInt => value.parse::<u64>().is_ok(),
        Type::Float => value.parse::<f64>().is_ok_and(|value| value.is_finite()),
        Type::Decimal => zelyra_ast::decimal::parse_scaled(value, 9).is_some(),
        Type::Bool => matches!(value, "true" | "false"),
        Type::Named(_) => component_prop_enum(program, &prop.ty).is_none_or(|definition| {
            definition.variants.iter().any(|variant| variant == value)
                && definition
                    .variant_payloads
                    .iter()
                    .find(|(variant, _)| variant == value)
                    .is_none_or(|(_, payload)| payload.is_empty())
        }),
        _ => true,
    }
}

fn validate_form_properties(path: &str, program: &zelyra_ast::Program) -> bool {
    let mut valid = true;
    for form in &program.forms {
        for field in &form.fields {
            if let Some(widget) = field.widget.as_deref() {
                if !UI_FORM_WIDGETS.contains(&widget) {
                    diagnostic_with_span(
                        path,
                        "E-FORM-006",
                        &format!(
                            "field `{}` widget must be one of: {}",
                            field.name,
                            UI_FORM_WIDGETS.join(", ")
                        ),
                        field.span,
                    );
                    valid = false;
                }
            }
            if let Some(appearance) = field.appearance.as_deref() {
                if !UI_SEMANTIC_APPEARANCES.contains(&appearance) {
                    diagnostic_with_span(
                        path,
                        "E-FORM-005",
                        &format!(
                            "field `{}` appearance must be one of: {}",
                            field.name,
                            UI_SEMANTIC_APPEARANCES.join(", ")
                        ),
                        field.span,
                    );
                    valid = false;
                }
            }
        }
        for action in &form.actions {
            if let Some(target) = action.redirect.as_deref() {
                if !valid_local_redirect_target(target) {
                    diagnostic_with_span(
                        path,
                        "E-FORM-007",
                        &format!(
                            "form action `{}` redirect must be a local absolute path without control characters or backslashes",
                            action.name
                        ),
                        action.span,
                    );
                    valid = false;
                }
            }
        }
    }
    valid
}

fn valid_local_redirect_target(target: &str) -> bool {
    target.starts_with('/')
        && !target.starts_with("//")
        && !target.contains('\\')
        && !target.chars().any(char::is_control)
}

fn template_expressions(html: &str) -> Result<Vec<String>, String> {
    let mut expressions = Vec::new();
    let mut rest = html;
    while let Some(open) = rest.find('{') {
        let after_open = &rest[open + 1..];
        let Some(close) = after_open.find('}') else {
            return Err("view interpolation has an unterminated `{`".into());
        };
        let expression = after_open[..close].trim();
        if expression.is_empty() {
            return Err("view interpolation cannot be empty".into());
        }
        expressions.push(expression.to_owned());
        rest = &after_open[close + 1..];
    }
    Ok(expressions)
}

fn template_has_translation_reference(template: &str, program: &zelyra_ast::Program) -> bool {
    template_tree_has_translation_reference(template, program, &mut HashSet::new())
}

fn template_tree_has_translation_reference(
    template: &str,
    program: &zelyra_ast::Program,
    visited_components: &mut HashSet<String>,
) -> bool {
    if template_expressions(template).is_ok_and(|expressions| {
        expressions
            .iter()
            .any(|expression| template_translation_key(expression).is_some())
    }) {
        return true;
    }
    component_invocations(template).is_ok_and(|invocations| {
        invocations.iter().any(|invocation| {
            program
                .components
                .iter()
                .find(|component| component.name == invocation.name)
                .is_some_and(|component| {
                    visited_components.insert(component.name.clone())
                        && template_tree_has_translation_reference(
                            &component.html,
                            program,
                            visited_components,
                        )
                })
        })
    })
}

fn is_template_identifier(expression: &str) -> bool {
    !expression.is_empty()
        && expression.chars().enumerate().all(|(index, character)| {
            if index == 0 {
                character.is_ascii_alphabetic() || character == '_'
            } else {
                character.is_ascii_alphanumeric() || character == '_'
            }
        })
}

fn is_template_expression(expression: &str) -> bool {
    if let Some(key) = template_translation_key(expression) {
        return valid_template_translation_key(key);
    }
    expression
        .strip_prefix("url_encode:")
        .or_else(|| expression.strip_prefix("render_markdown:"))
        .unwrap_or(expression)
        .split('.')
        .all(is_template_identifier)
}

fn template_translation_key(expression: &str) -> Option<&str> {
    expression
        .strip_prefix("t(\"")
        .or_else(|| expression.strip_prefix("i18n(\""))
        .and_then(|key| key.strip_suffix("\")"))
}

fn valid_template_translation_key(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= 128
        && key
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
}

fn template_interpolation_is_in_html_tag(html: &str, open: usize) -> bool {
    let before = &html[..open];
    match (before.rfind('<'), before.rfind('>')) {
        (Some(open_tag), Some(close_tag)) => open_tag > close_tag,
        (Some(_), None) => true,
        _ => false,
    }
}

struct TemplateForBlock {
    start: usize,
    end: usize,
    item: String,
    collection: String,
    body: String,
}

fn next_template_for_block(template: &str) -> Option<Result<TemplateForBlock, String>> {
    let mut search_from = 0;
    while let Some(relative_start) = template[search_from..].find("for ") {
        let start = search_from + relative_start;
        let line_start = template[..start].rfind('\n').map_or(0, |index| index + 1);
        if !template[line_start..start].trim().is_empty() {
            search_from = start + 4;
            continue;
        }
        let Some(relative_open) = template[start..].find('{') else {
            return Some(Err("view `for` block is missing `{`".into()));
        };
        let open = start + relative_open;
        let header = template[start + 4..open].trim();
        let parts = header.split_whitespace().collect::<Vec<_>>();
        if parts.len() != 3
            || parts[1] != "in"
            || !is_template_identifier(parts[0])
            || !is_template_identifier(parts[2])
        {
            return Some(Err(
                "view `for` block must use `for item in collection { ... }`".into(),
            ));
        }
        let mut depth = 1;
        let mut position = open + 1;
        while position < template.len() {
            match template.as_bytes()[position] {
                b'{' => depth += 1,
                b'}' => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(Ok(TemplateForBlock {
                            start,
                            end: position + 1,
                            item: parts[0].into(),
                            collection: parts[2].into(),
                            body: template[open + 1..position].into(),
                        }));
                    }
                }
                _ => {}
            }
            position += 1;
        }
        return Some(Err("view `for` block is unterminated".into()));
    }
    None
}

fn resolve_template_type(
    expression: &str,
    bindings: &HashMap<String, Type>,
    program: &zelyra_ast::Program,
) -> Result<Type, String> {
    let mut parts = expression.split('.');
    let root = parts.next().unwrap_or_default();
    let Some(mut ty) = bindings.get(root).cloned() else {
        return Err(format!("unknown view value `{root}`"));
    };
    for field in parts {
        ty = template_field_type(program, &ty, field)?;
    }
    Ok(ty)
}

fn template_field_type(
    program: &zelyra_ast::Program,
    ty: &Type,
    field: &str,
) -> Result<Type, String> {
    let ty = match ty {
        Type::Option(_) => {
            return Err(format!(
                "field `{field}` requires explicit handling of an optional value"
            ));
        }
        Type::Named(name) => {
            if let Some(definition) = program
                .types
                .iter()
                .find(|definition| definition.name == *name)
            {
                return template_field_type(program, &definition.target, field);
            }
            ty
        }
        _ => ty,
    };
    if let Type::Named(name) = ty {
        if let Some(record) = program.records.iter().find(|record| record.name == *name) {
            return record
                .fields
                .iter()
                .find(|candidate| candidate.name == field)
                .map(|candidate| candidate.ty.clone())
                .ok_or_else(|| format!("field `{field}` does not exist on `{name}`"));
        }
        if let Some(table) = program.tables.iter().find(|table| {
            table.name == *name || singular_type_name(&table.name).as_deref() == Some(name)
        }) {
            return table
                .columns
                .iter()
                .find(|candidate| candidate.name == field)
                .map(|candidate| candidate.ty.clone())
                .ok_or_else(|| format!("field `{field}` does not exist on `{name}`"));
        }
    }
    Err(format!("type `{ty}` has no field `{field}`"))
}

fn template_type_compatible(expected: &Type, actual: &Type) -> bool {
    expected == actual
        || matches!(expected, Type::Option(inner) if template_type_compatible(inner, actual))
}

fn validate_template_expressions(
    path: &str,
    html: &str,
    program: &zelyra_ast::Program,
    bindings: &HashMap<String, Type>,
    line: usize,
    column: usize,
) -> bool {
    if let Some(block) = next_template_for_block(html) {
        let block = match block {
            Ok(block) => block,
            Err(message) => {
                diagnostic(path, "E-VIEW-018", &message, line, column);
                return false;
            }
        };
        let mut valid = validate_template_interpolations(
            path,
            &html[..block.start],
            program,
            bindings,
            line,
            column,
        );
        let Some(collection_type) = bindings.get(&block.collection) else {
            diagnostic(
                path,
                "E-VIEW-018",
                &format!("unknown view collection `{}`", block.collection),
                line,
                column,
            );
            return false;
        };
        let Type::Array(item_type) = collection_type else {
            diagnostic(
                path,
                "E-VIEW-018",
                &format!(
                    "view loop source `{}` must have an array type",
                    block.collection
                ),
                line,
                column,
            );
            return false;
        };
        if bindings.contains_key(&block.item) {
            diagnostic(
                path,
                "E-VIEW-018",
                &format!(
                    "view loop variable `{}` conflicts with an existing value",
                    block.item
                ),
                line,
                column,
            );
            return false;
        }
        let mut loop_bindings = bindings.clone();
        loop_bindings.insert(block.item, (**item_type).clone());
        valid &=
            validate_template_expressions(path, &block.body, program, &loop_bindings, line, column);
        valid &= validate_template_expressions(
            path,
            &html[block.end..],
            program,
            bindings,
            line,
            column,
        );
        return valid;
    }
    validate_template_interpolations(path, html, program, bindings, line, column)
}

fn validate_template_interpolations(
    path: &str,
    html: &str,
    program: &zelyra_ast::Program,
    bindings: &HashMap<String, Type>,
    line: usize,
    column: usize,
) -> bool {
    let expressions = match template_expressions(html) {
        Ok(expressions) => expressions,
        Err(message) => {
            diagnostic(path, "E-VIEW-013", &message, line, column);
            return false;
        }
    };
    let mut valid = true;
    let mut expression_search_from = 0;
    for expression in expressions {
        let placeholder = format!("{{{expression}}}");
        let expression_start = html[expression_search_from..]
            .find(&placeholder)
            .map(|offset| expression_search_from + offset)
            .unwrap_or(expression_search_from);
        expression_search_from = expression_start.saturating_add(placeholder.len());
        if let Some(key) = template_translation_key(&expression) {
            if !valid_template_translation_key(key) {
                diagnostic(
                    path,
                    "E-VIEW-041",
                    "translation reference must use a non-empty key of at most 128 ASCII letters, digits, dots, underscores, or hyphens",
                    line,
                    column,
                );
                valid = false;
            }
            continue;
        }
        if !is_template_expression(&expression) {
            diagnostic(
                path,
                "E-VIEW-014",
                &format!(
                    "view expression must contain identifiers separated by `.`, found `{{{expression}}}`"
                ),
                line,
                column,
            );
            valid = false;
            continue;
        }
        let url_encoded = expression.starts_with("url_encode:");
        let markdown_rendered = expression.starts_with("render_markdown:");
        if markdown_rendered && template_interpolation_is_in_html_tag(html, expression_start) {
            diagnostic(
                path,
                "E-VIEW-040",
                "render_markdown interpolation is only allowed in HTML content, not in an attribute",
                line,
                column,
            );
            valid = false;
            continue;
        }
        let type_expression = expression
            .strip_prefix("url_encode:")
            .or_else(|| expression.strip_prefix("render_markdown:"))
            .unwrap_or(&expression);
        match resolve_template_type(type_expression, bindings, program) {
            Err(message) => {
                let code = if type_expression.contains('.') {
                    "E-VIEW-016"
                } else {
                    "E-VIEW-015"
                };
                diagnostic(path, code, &message, line, column);
                valid = false;
            }
            Ok(ty) if url_encoded && !template_value_is_text(&ty) => {
                diagnostic(
                    path,
                    "E-VIEW-034",
                    &format!("url_encode requires a text value, found `{ty}`"),
                    line,
                    column,
                );
                valid = false;
            }
            Ok(ty) if markdown_rendered && !template_value_is_text(&ty) => {
                diagnostic(
                    path,
                    "E-VIEW-040",
                    &format!("render_markdown requires a text value, found `{ty}`"),
                    line,
                    column,
                );
                valid = false;
            }
            Ok(_) => {}
        }
    }
    valid
}

fn template_value_is_text(ty: &Type) -> bool {
    match ty {
        Type::String => true,
        Type::Named(name) => matches!(name.as_str(), "Email" | "Url"),
        _ => false,
    }
}

fn validate_component_template(
    path: &str,
    program: &zelyra_ast::Program,
    html: &str,
    line: usize,
    column: usize,
    bindings: &HashMap<String, Type>,
) -> bool {
    validate_component_template_with_expression_check(
        path, program, html, line, column, bindings, true,
    )
}

fn validate_component_template_with_expression_check(
    path: &str,
    program: &zelyra_ast::Program,
    html: &str,
    line: usize,
    column: usize,
    bindings: &HashMap<String, Type>,
    check_expressions: bool,
) -> bool {
    let mut valid = !check_expressions
        || validate_template_expressions(path, html, program, bindings, line, column);
    let invocations = match component_invocations(html) {
        Ok(invocations) => invocations,
        Err(message) => {
            diagnostic(path, "E-VIEW-006", &message, line, column);
            return false;
        }
    };
    for invocation in invocations {
        let ComponentInvocation {
            name,
            attributes,
            body,
            ..
        } = invocation;
        let Some(component) = program
            .components
            .iter()
            .find(|component| component.name == name)
        else {
            diagnostic(
                path,
                "E-VIEW-007",
                &format!("unknown view component `{name}`"),
                line,
                column,
            );
            valid = false;
            continue;
        };
        let attributes = match component_attributes(&attributes) {
            Ok(attributes) => attributes,
            Err(message) => {
                diagnostic(path, "E-VIEW-006", &message, line, column);
                valid = false;
                continue;
            }
        };
        let (has_default_slot, named_slots) = match declared_component_slots(component) {
            Ok(slots) => slots,
            Err(message) => {
                diagnostic(path, "E-VIEW-011", &message, line, column);
                valid = false;
                (false, HashSet::new())
            }
        };
        if let Some(body) = body.as_deref() {
            let (default_body, supplied_named_slots) = match split_component_body(body) {
                Ok(slots) => slots,
                Err(message) => {
                    diagnostic(path, "E-VIEW-012", &message, line, column);
                    valid = false;
                    (body.to_owned(), HashMap::new())
                }
            };
            if !default_body.trim().is_empty() && !has_default_slot {
                diagnostic(
                    path,
                    "E-VIEW-011",
                    &format!("component `{name}` receives content but has no `<slot />`"),
                    line,
                    column,
                );
                valid = false;
            }
            for slot_name in supplied_named_slots.keys() {
                if !named_slots.contains(slot_name) {
                    diagnostic(
                        path,
                        "E-VIEW-012",
                        &format!("component `{name}` has no named slot `{slot_name}`"),
                        line,
                        column,
                    );
                    valid = false;
                }
            }
            valid &= validate_component_template(path, program, body, line, column, bindings);
        }
        for attribute in attributes.keys() {
            if !component.props.iter().any(|prop| prop.name == *attribute) {
                diagnostic(
                    path,
                    "E-VIEW-008",
                    &format!("component `{name}` has no property `{attribute}`"),
                    line,
                    column,
                );
                valid = false;
            }
        }
        for prop in &component.props {
            let Some(value) = attributes.get(&prop.name) else {
                if !matches!(prop.ty, Type::Option(_)) {
                    diagnostic(
                        path,
                        "E-VIEW-009",
                        &format!(
                            "component `{name}` is missing required property `{}`",
                            prop.name
                        ),
                        line,
                        column,
                    );
                    valid = false;
                }
                continue;
            };
            let dynamic_type_error = value
                .strip_prefix('{')
                .and_then(|value| value.strip_suffix('}'))
                .map(str::trim)
                .and_then(|expression| resolve_template_type(expression, bindings, program).ok())
                .filter(|actual| !template_type_compatible(&prop.ty, actual));
            let enum_variants = component_prop_enum(program, &prop.ty);
            let invalid_enum_variant = !value.starts_with('{')
                && enum_variants.is_some_and(|definition| {
                    !definition.variants.iter().any(|variant| variant == value)
                        || definition
                            .variant_payloads
                            .iter()
                            .find(|(variant, _)| variant == value)
                            .is_some_and(|(_, payload)| !payload.is_empty())
                });
            if invalid_enum_variant {
                let variants = enum_variants
                    .map(|definition| definition.variants.join(", "))
                    .unwrap_or_default();
                diagnostic(
                    path,
                    "E-VIEW-017",
                    &format!(
                        "component property `{}` must be one of: {variants}",
                        prop.name
                    ),
                    line,
                    column,
                );
                valid = false;
            } else if dynamic_type_error.is_some() || !component_prop_accepts(program, prop, value)
            {
                diagnostic(
                    path,
                    "E-VIEW-010",
                    &format!(
                        "value `{value}` is incompatible with component property `{}` of type {}",
                        prop.name, prop.ty
                    ),
                    line,
                    column,
                );
                valid = false;
            }
        }
    }
    valid
}

fn validate_components(path: &str, program: &zelyra_ast::Program) -> bool {
    let mut valid = true;
    let mut names = HashSet::new();
    for component in &program.components {
        if !component
            .name
            .chars()
            .next()
            .is_some_and(|character| character.is_ascii_uppercase())
        {
            diagnostic_with_span(
                path,
                "E-VIEW-004",
                &format!(
                    "view component `{}` must start with an uppercase letter",
                    component.name
                ),
                component.span,
            );
            valid = false;
        }
        if !names.insert(component.name.as_str()) {
            diagnostic_with_span(
                path,
                "E-VIEW-005",
                &format!("duplicate view component `{}`", component.name),
                component.span,
            );
            valid = false;
        }
        if let Err(message) = declared_component_slots(component) {
            diagnostic_with_span(
                path,
                "E-VIEW-011",
                &format!("component `{}`: {message}", component.name),
                component.span,
            );
            valid = false;
        }
        let mut props = HashSet::new();
        for prop in &component.props {
            if !props.insert(prop.name.as_str()) {
                diagnostic_with_span(
                    path,
                    "E-VIEW-005",
                    &format!(
                        "duplicate property `{}` in component `{}`",
                        prop.name, component.name
                    ),
                    prop.span,
                );
                valid = false;
            }
        }
        valid &= validate_component_template(
            path,
            program,
            &component.html,
            component.span.line,
            component.span.column,
            &component
                .props
                .iter()
                .map(|prop| (prop.name.clone(), prop.ty.clone()))
                .collect(),
        );
    }
    for view in &program.views {
        let bindings = view
            .props
            .iter()
            .map(|prop| (prop.name.clone(), prop.ty.clone()))
            .collect::<HashMap<_, _>>();
        valid &= validate_component_template_with_expression_check(
            path,
            program,
            &view.html,
            view.span.line,
            view.span.column,
            &bindings,
            false,
        );
    }
    for page in &program.pages {
        let bindings = page_template_bindings(
            &page.path,
            &page.data,
            &page.inputs,
            page.page_size,
            !page.sort.is_empty(),
            !page.search.is_empty(),
            &page.filters,
        );
        valid &= validate_component_template(
            path,
            program,
            &page.html,
            page.span.line,
            page.span.column,
            &bindings,
        );
    }
    for crud in &program.cruds {
        if let Some(table) = program.tables.iter().find(|table| table.name == crud.table) {
            for (is_edit, page) in [(false, &crud.view.create), (true, &crud.view.edit)] {
                let Some(table_name) = table
                    .columns
                    .first()
                    .map(|_| singular_type_name(&table.name).unwrap_or_else(|| table.name.clone()))
                else {
                    continue;
                };
                let mut bindings =
                    HashMap::from([("values".to_owned(), Type::Named(table_name.clone()))]);
                let mut allowed = HashSet::new();
                for column in &table.columns {
                    let excluded = column.primary_key
                        || column.auto
                        || crud.tenant_column.as_deref() == Some(column.name.as_str())
                        || crud.recipient_column.as_deref() == Some(column.name.as_str())
                        || crud.unread_column.as_deref() == Some(column.name.as_str())
                        || crud.expires_column.as_deref() == Some(column.name.as_str())
                        || crud
                            .soft_delete
                            .as_ref()
                            .is_some_and(|soft| soft.column == column.name)
                        || (crud.table == "invoices" && column.name == "invoice_number")
                        || ["password", "secret", "token", "hash"]
                            .iter()
                            .any(|part| column.name.to_ascii_lowercase().contains(part));
                    let selected =
                        crud.view.fields.is_empty() || crud.view.fields.contains(&column.name);
                    if !excluded && selected {
                        allowed.insert(column.name.clone());
                    }
                }
                if is_edit {
                    bindings.insert("record".to_owned(), Type::Named(table_name));
                }
                for (slot_name, html) in [
                    ("before_form", page.before_form.as_deref()),
                    ("after_form", page.after_form.as_deref()),
                ] {
                    let Some(html) = html else { continue };
                    valid &= validate_component_template(
                        path,
                        program,
                        html,
                        page.span.line,
                        page.span.column,
                        &bindings,
                    );
                    if is_edit {
                        valid &= validate_record_template_fields(path, html, &allowed, page.span);
                    }
                    valid &= validate_record_template_fields_for_root(
                        path, html, "values", &allowed, page.span,
                    );
                    let expanded = expand_view_components(program, html.to_owned());
                    if html_contains_element(&expanded, "form") {
                        diagnostic_with_span(path, "E-CRUD-016", &format!("CRUD {slot_name} content must not contain a form; the generated form is managed by CRUD"), page.span);
                        valid = false;
                    }
                }
                for field in &page.field_content {
                    if !allowed.contains(&field.field) {
                        diagnostic_with_span(path, "E-CRUD-018", &format!("field content refers to `{}`, which is not an available generated form field", field.field), field.span);
                        valid = false;
                    }
                    valid &= validate_component_template(
                        path,
                        program,
                        &field.html,
                        field.span.line,
                        field.span.column,
                        &bindings,
                    );
                    if is_edit {
                        valid &= validate_record_template_fields(
                            path,
                            &field.html,
                            &allowed,
                            field.span,
                        );
                    }
                    valid &= validate_record_template_fields_for_root(
                        path,
                        &field.html,
                        "values",
                        &allowed,
                        field.span,
                    );
                    if html_contains_element(
                        &expand_view_components(program, field.html.clone()),
                        "form",
                    ) {
                        diagnostic_with_span(
                            path,
                            "E-CRUD-016",
                            "CRUD field content must not contain a form",
                            field.span,
                        );
                        valid = false;
                    }
                    if html_contains_form_submit_button(&expand_view_components(
                        program,
                        field.html.clone(),
                    )) {
                        diagnostic_with_span(
                            path,
                            "E-CRUD-019",
                            "button in CRUD field content must use type=\"button\"; the generated submit button is managed by CRUD",
                            field.span,
                        );
                        valid = false;
                    }
                }
            }
            if let Some(layout_name) = &crud.layout {
                if let Some(layout) = program.views.iter().find(|view| view.name == *layout_name) {
                    valid &= validate_component_template(
                        path,
                        program,
                        &layout.html,
                        layout.span.line,
                        layout.span.column,
                        &HashMap::new(),
                    );
                }
                for slot in &crud.layout_slots {
                    valid &= validate_component_template(
                        path,
                        program,
                        &slot.html,
                        slot.span.line,
                        slot.span.column,
                        &HashMap::new(),
                    );
                }
            }
        }
    }
    for tableview in &program.tableviews {
        for (slot_name, html) in [
            ("before_content", tableview.view.before_content.as_deref()),
            ("after_content", tableview.view.after_content.as_deref()),
        ] {
            if let Some(html) = html {
                valid &= validate_component_template(
                    path,
                    program,
                    html,
                    tableview.span.line,
                    tableview.span.column,
                    &HashMap::new(),
                );
                if html_contains_element(&expand_view_components(program, html.to_owned()), "form")
                {
                    diagnostic_with_span(
                        path,
                        "E-VIEW-035",
                        &format!("tableview {slot_name} content must not contain a form"),
                        tableview.span,
                    );
                    valid = false;
                }
            }
        }
        if let Some(actions) = &tableview.view.row_actions {
            let row_type = match &tableview.result_type {
                Type::Array(inner) => (**inner).clone(),
                other => other.clone(),
            };
            let bindings = HashMap::from([(actions.item.clone(), row_type)]);
            valid &= validate_component_template(
                path,
                program,
                &actions.html,
                actions.span.line,
                actions.span.column,
                &bindings,
            );
            let available = tableview
                .columns
                .iter()
                .chain(tableview.view.row_fields.iter())
                .cloned()
                .collect::<HashSet<_>>();
            valid &= validate_record_template_fields_for_root(
                path,
                &actions.html,
                &actions.item,
                &available,
                actions.span,
            );
            if html_contains_element(
                &expand_view_components(program, actions.html.clone()),
                "form",
            ) {
                diagnostic_with_span(
                    path,
                    "E-VIEW-035",
                    "tableview row_actions content must not contain a form",
                    actions.span,
                );
                valid = false;
            }
            let operation_templates = [
                ("edit", actions.edit_html.as_deref()),
                ("delete", actions.delete_html.as_deref()),
            ];
            if actions.edit_html.is_some() || actions.delete_html.is_some() {
                let Some(model_name) = actions.crud_model.as_deref() else {
                    diagnostic_with_span(
                        path,
                        "E-VIEW-037",
                        "operation-scoped TableView row actions require `crud: Model`",
                        actions.span,
                    );
                    valid = false;
                    continue;
                };
                let Some(crud) = program.cruds.iter().find(|crud| crud.name == model_name) else {
                    diagnostic_with_span(
                        path,
                        "E-VIEW-037",
                        &format!(
                            "TableView row actions reference unknown CRUD model `{model_name}`"
                        ),
                        actions.span,
                    );
                    valid = false;
                    continue;
                };
                let result_model = match &tableview.result_type {
                    Type::Array(inner) => inner.as_ref(),
                    other => other,
                };
                if !matches!(result_model, Type::Named(name) if name == model_name) {
                    diagnostic_with_span(
                        path,
                        "E-VIEW-037",
                        &format!("policy-scoped row actions require result type `{model_name}[]`"),
                        actions.span,
                    );
                    valid = false;
                }
                let available = tableview
                    .columns
                    .iter()
                    .chain(tableview.view.row_fields.iter())
                    .cloned()
                    .collect::<HashSet<_>>();
                if let Some(table) = program.tables.iter().find(|table| table.name == crud.table) {
                    for column in &table.columns {
                        if !available.contains(&column.name) {
                            diagnostic_with_span(
                                path,
                                "E-VIEW-037",
                                &format!("policy-scoped row actions must select `{}` in columns or row_fields", column.name),
                                actions.span,
                            );
                            valid = false;
                        }
                    }
                } else {
                    diagnostic_with_span(
                        path,
                        "E-VIEW-037",
                        &format!("CRUD model `{model_name}` has no table definition"),
                        actions.span,
                    );
                    valid = false;
                }
            }
            for (operation, html) in operation_templates {
                let Some(html) = html else { continue };
                valid &= validate_component_template(
                    path,
                    program,
                    html,
                    actions.span.line,
                    actions.span.column,
                    &bindings,
                );
                valid &= validate_record_template_fields_for_root(
                    path,
                    html,
                    &actions.item,
                    &available,
                    actions.span,
                );
                if html_contains_element(&expand_view_components(program, html.to_owned()), "form")
                {
                    diagnostic_with_span(
                        path,
                        "E-VIEW-035",
                        &format!(
                            "tableview `{operation}` row action content must not contain a form"
                        ),
                        actions.span,
                    );
                    valid = false;
                }
            }
        }
        if let Some(result_fields) = tableview_template_fields(&tableview.result_type, program) {
            let mut selected = tableview.columns.iter().cloned().collect::<HashSet<_>>();
            for field in &tableview.view.row_fields {
                if selected.contains(field) {
                    diagnostic_with_span(
                        path,
                        "E-VIEW-036",
                        &format!("tableview row field `{field}` is already a displayed column"),
                        tableview.span,
                    );
                    valid = false;
                } else if !result_fields.contains(&field.as_str()) {
                    diagnostic_with_span(
                        path,
                        "E-VIEW-036",
                        &format!("tableview row field `{field}` does not exist in its result type"),
                        tableview.span,
                    );
                    valid = false;
                } else {
                    selected.insert(field.clone());
                }
            }
            for content in &tableview.view.column_content {
                if !tableview.columns.contains(&content.column) {
                    diagnostic_with_span(
                        path,
                        "E-VIEW-036",
                        &format!(
                            "tableview column content targets undeclared display column `{}`",
                            content.column
                        ),
                        content.span,
                    );
                    valid = false;
                }
                let row_type = match &tableview.result_type {
                    Type::Array(inner) | Type::Option(inner) => (**inner).clone(),
                    other => other.clone(),
                };
                let bindings = HashMap::from([(content.item.clone(), row_type)]);
                valid &= validate_component_template(
                    path,
                    program,
                    &content.html,
                    content.span.line,
                    content.span.column,
                    &bindings,
                );
                valid &= validate_record_template_fields_for_root(
                    path,
                    &content.html,
                    &content.item,
                    &selected,
                    content.span,
                );
                if html_contains_element(
                    &expand_view_components(program, content.html.clone()),
                    "form",
                ) {
                    diagnostic_with_span(
                        path,
                        "E-VIEW-035",
                        "tableview column_content must not contain a form",
                        content.span,
                    );
                    valid = false;
                }
            }
        } else if !tableview.view.row_fields.is_empty() || !tableview.view.column_content.is_empty()
        {
            diagnostic_with_span(
                path,
                "E-VIEW-036",
                "tableview row fields and column content require a named result record",
                tableview.span,
            );
            valid = false;
        }
        if let Some(layout_name) = &tableview.layout {
            if let Some(layout) = program.views.iter().find(|view| view.name == *layout_name) {
                valid &= validate_component_template(
                    path,
                    program,
                    &layout.html,
                    layout.span.line,
                    layout.span.column,
                    &HashMap::new(),
                );
            }
        }
    }
    if let Some(cycle) = component_dependency_cycle(program) {
        let component = cycle.first().and_then(|name| {
            program
                .components
                .iter()
                .find(|component| component.name == *name)
        });
        if let Some(component) = component {
            diagnostic_with_span(
                path,
                "E-VIEW-019",
                &format!(
                    "recursive component expansion is not supported: {}",
                    cycle.join(" -> ")
                ),
                component.span,
            );
        }
        valid = false;
    }
    valid
}

fn validate_record_template_fields(
    path: &str,
    html: &str,
    allowed: &HashSet<String>,
    span: zelyra_ast::Span,
) -> bool {
    validate_record_template_fields_for_root(path, html, "record", allowed, span)
}

fn validate_record_template_fields_for_root(
    path: &str,
    html: &str,
    root: &str,
    allowed: &HashSet<String>,
    span: zelyra_ast::Span,
) -> bool {
    let expressions = match template_expressions(html) {
        Ok(values) => values,
        Err(_) => return false,
    };
    let mut valid = true;
    for expression in expressions {
        let Some(field) = expression.strip_prefix(&format!("{root}.")) else {
            continue;
        };
        if field.contains('.') || !allowed.contains(field) {
            diagnostic_with_span(
                path,
                "E-CRUD-017",
                &format!("`{expression}` is not available in this generated-page context"),
                span,
            );
            valid = false;
        }
    }
    valid
}

fn html_contains_element(html: &str, expected: &str) -> bool {
    let bytes = html.as_bytes();
    let mut cursor = 0;
    while cursor < bytes.len() {
        let Some(relative) = bytes[cursor..].iter().position(|byte| *byte == b'<') else {
            break;
        };
        cursor += relative + 1;
        if bytes.get(cursor) == Some(&b'!') || bytes.get(cursor) == Some(&b'?') {
            continue;
        }
        if bytes.get(cursor) == Some(&b'/') {
            cursor += 1;
        }
        let start = cursor;
        while bytes
            .get(cursor)
            .is_some_and(|byte| byte.is_ascii_alphanumeric() || *byte == b'-')
        {
            cursor += 1;
        }
        if start < cursor && html[start..cursor].eq_ignore_ascii_case(expected) {
            return true;
        }
    }
    false
}

fn html_contains_form_submit_button(html: &str) -> bool {
    let bytes = html.as_bytes();
    let mut cursor = 0;
    while cursor < bytes.len() {
        let Some(relative) = bytes[cursor..].iter().position(|byte| *byte == b'<') else {
            break;
        };
        cursor += relative + 1;
        let name_start = cursor;
        while bytes
            .get(cursor)
            .is_some_and(|byte| byte.is_ascii_alphanumeric() || *byte == b'-')
        {
            cursor += 1;
        }
        if name_start == cursor {
            continue;
        }
        let is_button = html[name_start..cursor].eq_ignore_ascii_case("button");
        let attributes_start = cursor;
        let mut quote = None;
        while let Some(byte) = bytes.get(cursor).copied() {
            if let Some(quote_byte) = quote {
                if byte == quote_byte {
                    quote = None;
                }
            } else if matches!(byte, b'\'' | b'"') {
                quote = Some(byte);
            } else if byte == b'>' {
                break;
            }
            cursor += 1;
        }
        if bytes.get(cursor).copied() != Some(b'>') {
            break;
        }
        if is_button {
            let explicit_button_type =
                html_has_explicit_button_type(&html[attributes_start..cursor]);
            if !explicit_button_type {
                return true;
            }
        }
        cursor += 1;
    }
    false
}

fn html_has_explicit_button_type(attributes: &str) -> bool {
    let bytes = attributes.as_bytes();
    let mut cursor = 0;
    while cursor < bytes.len() {
        while bytes.get(cursor).is_some_and(u8::is_ascii_whitespace)
            || bytes.get(cursor) == Some(&b'/')
        {
            cursor += 1;
        }
        let start = cursor;
        while bytes
            .get(cursor)
            .is_some_and(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b':'))
        {
            cursor += 1;
        }
        if start == cursor {
            cursor += 1;
            continue;
        }
        let name = attributes[start..cursor].to_ascii_lowercase();
        while bytes.get(cursor).is_some_and(u8::is_ascii_whitespace) {
            cursor += 1;
        }
        if bytes.get(cursor) != Some(&b'=') {
            continue;
        }
        cursor += 1;
        while bytes.get(cursor).is_some_and(u8::is_ascii_whitespace) {
            cursor += 1;
        }
        let value = if bytes
            .get(cursor)
            .is_some_and(|byte| matches!(byte, b'\'' | b'"'))
        {
            let quote = bytes[cursor];
            cursor += 1;
            let start = cursor;
            while bytes.get(cursor).is_some_and(|byte| *byte != quote) {
                cursor += 1;
            }
            let value = &attributes[start..cursor];
            cursor += usize::from(bytes.get(cursor) == Some(&quote));
            value
        } else {
            let start = cursor;
            while bytes
                .get(cursor)
                .is_some_and(|byte| !byte.is_ascii_whitespace())
            {
                cursor += 1;
            }
            &attributes[start..cursor]
        };
        if name == "type" {
            return value.eq_ignore_ascii_case("button");
        }
    }
    false
}

fn component_dependency_cycle(program: &zelyra_ast::Program) -> Option<Vec<String>> {
    fn visit(
        name: &str,
        graph: &HashMap<String, Vec<String>>,
        active: &mut Vec<String>,
        complete: &mut HashSet<String>,
    ) -> Option<Vec<String>> {
        if let Some(cycle_start) = active.iter().position(|entry| entry == name) {
            let mut cycle = active[cycle_start..].to_vec();
            cycle.push(name.to_owned());
            return Some(cycle);
        }
        if complete.contains(name) {
            return None;
        }
        active.push(name.to_owned());
        if let Some(children) = graph.get(name) {
            for child in children {
                if let Some(cycle) = visit(child, graph, active, complete) {
                    return Some(cycle);
                }
            }
        }
        active.pop();
        complete.insert(name.to_owned());
        None
    }

    let component_names = program
        .components
        .iter()
        .map(|component| component.name.clone())
        .collect::<HashSet<_>>();
    let mut graph = HashMap::new();
    for component in &program.components {
        let mut references = Vec::new();
        let mut pending = vec![component.html.clone()];
        while let Some(template) = pending.pop() {
            let Ok(invocations) = component_invocations(&template) else {
                continue;
            };
            for invocation in invocations {
                if component_names.contains(&invocation.name) {
                    references.push(invocation.name);
                }
                if let Some(body) = invocation.body {
                    pending.push(body);
                }
            }
        }
        references.sort();
        references.dedup();
        graph.insert(component.name.clone(), references);
    }

    let mut names = component_names.into_iter().collect::<Vec<_>>();
    names.sort();
    let mut active = Vec::new();
    let mut complete = HashSet::new();
    for name in names {
        if let Some(cycle) = visit(&name, &graph, &mut active, &mut complete) {
            return Some(cycle);
        }
    }
    None
}

fn page_template_bindings(
    path: &str,
    data: &[zelyra_ast::PageDataDef],
    inputs: &[zelyra_ast::PageInputDef],
    page_size: Option<u32>,
    sort_enabled: bool,
    search_enabled: bool,
    filter_names: &[String],
) -> HashMap<String, Type> {
    let mut bindings = path
        .split('/')
        .filter_map(|segment| {
            segment
                .strip_prefix('{')
                .and_then(|segment| segment.strip_suffix('}'))
                .filter(|name| is_template_identifier(name))
                .map(|name| (name.to_owned(), Type::String))
        })
        .collect::<HashMap<_, _>>();
    for input in inputs {
        bindings.insert(input.name.clone(), input.ty.clone());
    }
    if page_size.is_some() {
        bindings.insert("page".into(), Type::UInt);
        bindings.insert("total".into(), Type::UInt);
        bindings.insert("pages".into(), Type::UInt);
    }
    if sort_enabled {
        bindings.insert("sort".into(), Type::String);
        bindings.insert("order".into(), Type::String);
    }
    if search_enabled {
        bindings.insert("search".into(), Type::String);
    }
    for filter_name in filter_names {
        bindings.insert(format!("filter_{filter_name}"), Type::String);
        bindings.insert(format!("filter_{filter_name}__operator"), Type::String);
    }
    for data in data {
        bindings.insert(data.name.clone(), data.result_type.clone());
    }
    bindings
}

#[derive(Default)]
struct VerifyOptions {
    json: bool,
    solver: Option<PathBuf>,
    solver_arguments: Vec<String>,
    solver_version: Option<String>,
    timeout_ms: Option<u64>,
}

fn verify_command(path: &str, options: VerifyOptions) -> ExitCode {
    let program = match validate(path) {
        Ok(program) => program,
        Err(()) => return ExitCode::from(1),
    };
    let source = match fs::read_to_string(path) {
        Ok(source) => source,
        Err(error) => {
            eprintln!("error[E-IO-001]: cannot read `{path}`: {error}");
            return ExitCode::from(1);
        }
    };
    let results = verify_program(&program);
    let failed = results
        .iter()
        .any(|result| result.status == VerificationStatus::Failed);
    let smt_reports = options.solver.as_ref().map(|solver| {
        let solver_name = solver
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("configured-solver");
        let solver_version = options
            .solver_version
            .as_deref()
            .unwrap_or("not supplied");
        let timeout_ms = options.timeout_ms.unwrap_or(1_000);
        program
            .functions
            .iter()
            .filter(|function| !function.requires.is_empty())
            .filter_map(|function| {
                let (status, evidence_class, detail) = match
                    zelyra_runtime::translate_smt_preconditions(function)
                {
                    zelyra_runtime::SmtTranslation::NoContracts => return None,
                    zelyra_runtime::SmtTranslation::Unsupported(reason) => (
                        "UNSUPPORTED",
                        "UNVERIFIED",
                        format!("unsupported SMT input: {reason}"),
                    ),
                    zelyra_runtime::SmtTranslation::Query(query) => {
                        let run = smt_cli::run_solver(
                            solver,
                            &options.solver_arguments,
                            std::time::Duration::from_millis(timeout_ms),
                            &query,
                        );
                        (
                            run.status.as_str(),
                            run.status.evidence_class(),
                            run.detail.to_owned(),
                        )
                    }
                };
                Some(json!({
                    "function": function.name,
                    "status": status,
                    "evidence_class": evidence_class,
                    "message": detail,
                    "solver": {
                        "name": solver_name,
                        "version": solver_version,
                        "timeout_ms": timeout_ms
                    },
                    "trust_assumption": "The configured solver and its execution environment are trusted; solver answers are not independently proof-checked."
                }))
            })
            .collect::<Vec<_>>()
    });
    if options.json {
        let verification =
            serde_json::from_str::<Value>(&format_verification_json(path, &source, &results))
                .expect("verification JSON formatter must emit valid JSON");
        if let Some(smt_reports) = smt_reports {
            println!(
                "{}",
                json!({
                    "schema_version": 1,
                    "verification": verification,
                    "smt_preconditions": smt_reports
                })
            );
        } else {
            println!("{}", verification);
        }
    } else {
        for result in &results {
            println!("{}", format_verification_result(path, &source, result));
        }
        if let Some(smt_reports) = smt_reports {
            for report in smt_reports {
                println!(
                    "SMT preconditions [{}] {}: {} ({})",
                    report["evidence_class"].as_str().unwrap_or("UNVERIFIED"),
                    report["function"].as_str().unwrap_or("<unknown>"),
                    report["status"].as_str().unwrap_or("UNVERIFIED"),
                    report["message"].as_str().unwrap_or("no solver result")
                );
            }
        }
    }
    if failed {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}

struct DoctorCheck {
    name: &'static str,
    category: &'static str,
    status: &'static str,
    message: String,
}

fn read_env_value(path: &str, key: &str) -> Result<Option<String>, String> {
    let source =
        fs::read_to_string(path).map_err(|error| format!("cannot read `{path}`: {error}"))?;
    Ok(parse_env_source(&source, path)?.remove(key))
}

fn parse_env_source(source: &str, source_name: &str) -> Result<BTreeMap<String, String>, String> {
    let mut values = BTreeMap::new();
    for (index, raw_line) in source.lines().enumerate() {
        let line_number = index + 1;
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line = line.strip_prefix("export ").unwrap_or(line);
        let Some((raw_name, raw_value)) = line.split_once('=') else {
            return Err(format!(
                "invalid environment assignment in `{source_name}` at line {line_number}"
            ));
        };
        let name = raw_name.trim();
        if name.is_empty()
            || !name.bytes().enumerate().all(|(position, byte)| {
                byte == b'_'
                    || byte.is_ascii_alphanumeric() && (position > 0 || !byte.is_ascii_digit())
            })
        {
            return Err(format!(
                "invalid environment variable name in `{source_name}` at line {line_number}"
            ));
        }
        let value = parse_env_value(raw_value.trim())
            .map_err(|()| format!("unclosed quote in `{source_name}` at line {line_number}"))?;
        if value.contains('\0') {
            return Err(format!(
                "invalid NUL byte in environment file `{source_name}` at line {line_number}"
            ));
        }
        values.insert(name.to_owned(), value);
    }
    Ok(values)
}

fn parse_env_value(value: &str) -> Result<String, ()> {
    if let Some(quoted) = value.strip_prefix('\'') {
        let end = quoted.find('\'').ok_or(())?;
        if !quoted[end + 1..].trim().is_empty() && !quoted[end + 1..].trim_start().starts_with('#')
        {
            return Err(());
        }
        return Ok(quoted[..end].to_owned());
    }
    if let Some(quoted) = value.strip_prefix('"') {
        let mut output = String::new();
        let mut escaped = false;
        let mut closing = None;
        for (index, character) in quoted.char_indices() {
            if escaped {
                output.push(match character {
                    'n' => '\n',
                    'r' => '\r',
                    't' => '\t',
                    other => other,
                });
                escaped = false;
            } else if character == '\\' {
                escaped = true;
            } else if character == '"' {
                closing = Some(index + character.len_utf8());
                break;
            } else {
                output.push(character);
            }
        }
        let closing = closing.ok_or(())?;
        if !quoted[closing..].trim().is_empty() && !quoted[closing..].trim_start().starts_with('#')
        {
            return Err(());
        }
        return Ok(output);
    }
    let comment = value
        .char_indices()
        .find(|(index, character)| {
            *character == '#' && (*index == 0 || value[..*index].ends_with(char::is_whitespace))
        })
        .map(|(index, _)| index)
        .unwrap_or(value.len());
    Ok(value[..comment].trim_end().to_owned())
}

fn project_directory_from(path: &Path) -> Option<PathBuf> {
    let mut directory = if path.is_file() {
        path.parent()?.to_path_buf()
    } else if path.is_dir() {
        path.to_path_buf()
    } else {
        path.parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .map(Path::to_path_buf)
            .unwrap_or_else(|| path.to_path_buf())
    };
    loop {
        if directory.join("zelyra.toml").is_file() || directory.join(".env").is_file() {
            return Some(directory);
        }
        if !directory.pop() {
            return None;
        }
    }
}

fn load_project_environment(command: &str, arguments: &[String]) -> Result<(), String> {
    if !matches!(
        command,
        "run" | "db" | "test" | "check" | "build" | "serve" | "doctor"
    ) {
        return Ok(());
    }
    if command == "doctor"
        && arguments
            .iter()
            .any(|argument| argument == "--env-file" || argument.starts_with("--env-file="))
    {
        return Ok(());
    }
    let current =
        env::current_dir().map_err(|error| format!("cannot locate project directory: {error}"))?;
    let requested = arguments
        .iter()
        .filter(|argument| !argument.starts_with('-'))
        .map(PathBuf::from)
        .map(|path| {
            if path.is_absolute() {
                path
            } else {
                current.join(path)
            }
        })
        .find(|path| path.exists())
        .unwrap_or_else(|| current.clone());
    let Some(directory) = project_directory_from(&requested) else {
        return Ok(());
    };
    let env_path = directory.join(".env");
    if !env_path.is_file() {
        return Ok(());
    }
    let source = fs::read_to_string(&env_path).map_err(|error| {
        format!(
            "cannot read project environment file `{}`: {error}",
            env_path.display()
        )
    })?;
    let has_process_database_url = env::var_os("DATABASE_URL").is_some();
    let mut application_values = BTreeMap::new();
    for (name, value) in parse_env_source(&source, &env_path.display().to_string())? {
        // Metrics is deliberately process-only: a project file must never
        // expose a local observability endpoint by changing the serve policy.
        if name == "ZELYRA_METRICS" {
            continue;
        }
        if env::var_os(&name).is_some()
            || (has_process_database_url && is_database_url_environment_key(&name))
        {
            continue;
        }
        let value = if is_database_url_environment_key(&name) {
            expand_project_database_url(&directory, &value)?
        } else {
            value
        };
        if name.starts_with("ZELYRA_") || name == "DATABASE_URL" {
            env::set_var(name, value);
        } else {
            application_values.insert(name, value);
        }
    }
    zelyra_runtime::set_host_project_environment(application_values).map_err(str::to_owned)
}

fn is_database_url_environment_key(name: &str) -> bool {
    name == "DATABASE_URL" || (name.starts_with("ZELYRA_DATABASE_") && name.ends_with("_URL"))
}

fn database_url_environment_name(database_name: &str) -> String {
    let normalized = database_name
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() {
                character.to_ascii_uppercase()
            } else {
                '_'
            }
        })
        .collect::<String>();
    format!("ZELYRA_DATABASE_{normalized}_URL")
}

fn database_url_from_environment(database_name: Option<&str>) -> Option<String> {
    database_name
        .map(database_url_environment_name)
        .and_then(|name| env::var(name).ok())
        .or_else(|| env::var("DATABASE_URL").ok())
}

fn database_url_from_program(program: &zelyra_ast::Program) -> Option<String> {
    database_url_from_environment(
        program
            .databases
            .first()
            .map(|database| database.name.as_str()),
    )
}

fn database_url_from_schema(schema: &Schema) -> Option<String> {
    database_url_from_environment(
        schema
            .database
            .as_ref()
            .map(|database| database.name.as_str()),
    )
}

fn database_url_from_env_file(
    path: &str,
    database_name: Option<&str>,
) -> Result<Option<(String, String)>, String> {
    let value = if let Some(database_name) = database_name {
        let environment_name = database_url_environment_name(database_name);
        if let Some(url) = read_env_value(path, &environment_name)? {
            Some((url, environment_name))
        } else {
            read_env_value(path, "DATABASE_URL")?.map(|url| (url, "DATABASE_URL".to_owned()))
        }
    } else {
        read_env_value(path, "DATABASE_URL")?.map(|url| (url, "DATABASE_URL".to_owned()))
    };
    value
        .map(|(url, key)| expand_database_url_from_env_file(path, &url).map(|url| (url, key)))
        .transpose()
}

fn project_ui_setting(path: &str, key: &str, default: &str) -> Result<String, String> {
    if let Ok(value) = env::var(key) {
        return Ok(value);
    }
    let source_path = std::path::Path::new(path);
    let project_directory = source_path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| std::path::Path::new("."));
    let env_path = project_directory.join(".env");
    if !env_path.is_file() {
        return Ok(default.to_owned());
    }
    let env_path_string = env_path.to_string_lossy();
    Ok(read_env_value(&env_path_string, key)?.unwrap_or_else(|| default.to_owned()))
}

fn project_ui_settings(path: &str) -> Result<(UiLanguage, UiLevel), String> {
    let language = project_ui_setting(path, "ZELYRA_LANGUAGE", "en")?;
    let language = UiLanguage::parse(&language.to_ascii_lowercase())
        .ok_or_else(|| "ZELYRA_LANGUAGE must be `en` or `de`".to_owned())?;
    let level = project_ui_setting(path, "ZELYRA_LEVEL", "work")?;
    let level = UiLevel::parse(&level.to_ascii_lowercase())
        .ok_or_else(|| "ZELYRA_LEVEL must be `learn` or `work`".to_owned())?;
    Ok((language, level))
}

fn project_ui_stylesheet_css(path: &str) -> Result<Option<String>, String> {
    let configured = project_ui_setting(path, "ZELYRA_UI_STYLESHEET", "zelyra")?;
    match configured.trim() {
        "zelyra" => Ok(None),
        "tabler" => Ok(Some(format!(
            "{TABLER_CORE_CSS}\n{TABLER_UI_COMPATIBILITY_CSS}"
        ))),
        relative_path => load_project_stylesheet(path, relative_path).map(Some),
    }
}

fn load_project_stylesheet(project_path: &str, relative_path: &str) -> Result<String, String> {
    use std::path::Component;

    if relative_path.is_empty()
        || relative_path.contains(['\\', ':', '\0'])
        || relative_path.starts_with(['/', '~'])
        || relative_path.contains("//")
    {
        return Err(
            "ZELYRA_UI_STYLESHEET must be `zelyra`, `tabler`, or a project-relative `.css` file"
                .into(),
        );
    }
    let requested = std::path::Path::new(relative_path);
    if requested
        .extension()
        .is_none_or(|extension| extension != "css")
    {
        return Err("a replacement ZELYRA_UI_STYLESHEET path must end in `.css`".into());
    }
    let mut components = Vec::new();
    for component in requested.components() {
        match component {
            Component::Normal(value) => components.push(value),
            _ => {
                return Err(
                    "ZELYRA_UI_STYLESHEET cannot contain absolute paths or `.`/`..` path segments"
                        .into(),
                )
            }
        }
    }
    if components.is_empty() {
        return Err("ZELYRA_UI_STYLESHEET must name a project-relative CSS file".into());
    }

    let source_path = std::path::Path::new(project_path);
    let project_directory = source_path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| std::path::Path::new("."));
    let mut resolved = project_directory.to_path_buf();
    for (index, component) in components.iter().enumerate() {
        resolved.push(component);
        let metadata = fs::symlink_metadata(&resolved)
            .map_err(|_| format!("cannot inspect replacement stylesheet `{relative_path}`"))?;
        if metadata.file_type().is_symlink() {
            return Err(format!(
                "replacement stylesheet `{relative_path}` cannot use symbolic links"
            ));
        }
        let is_last = index + 1 == components.len();
        if (!is_last && !metadata.is_dir()) || (is_last && !metadata.is_file()) {
            return Err(format!(
                "replacement stylesheet `{relative_path}` must resolve to a regular project file"
            ));
        }
        if is_last && metadata.len() > PROJECT_UI_CSS_MAX_BYTES {
            return Err(format!(
                "replacement stylesheet `{relative_path}` exceeds the 512 KiB limit"
            ));
        }
    }

    let mut bytes = Vec::new();
    fs::File::open(&resolved)
        .map_err(|_| format!("cannot read replacement stylesheet `{relative_path}`"))?
        .take(PROJECT_UI_CSS_MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| format!("cannot read replacement stylesheet `{relative_path}`"))?;
    if bytes.len() as u64 > PROJECT_UI_CSS_MAX_BYTES {
        return Err(format!(
            "replacement stylesheet `{relative_path}` exceeds the 512 KiB limit"
        ));
    }
    String::from_utf8(bytes)
        .map_err(|_| format!("replacement stylesheet `{relative_path}` must contain UTF-8 text"))
}

fn project_allowed_hosts(path: &str) -> Result<Vec<String>, String> {
    let configured = project_ui_setting(path, "ZELYRA_ALLOWED_HOSTS", "localhost,127.0.0.1,[::1]")?;
    let hosts = configured
        .split(',')
        .map(str::trim)
        .map(str::to_owned)
        .collect::<Vec<_>>();
    if hosts.is_empty() || hosts.iter().any(String::is_empty) {
        return Err(
            "ZELYRA_ALLOWED_HOSTS must contain comma-separated, non-empty hostnames or IP addresses".into(),
        );
    }
    Ok(hosts)
}

fn project_theme_css(path: &str) -> Result<Option<String>, String> {
    let source_path = std::path::Path::new(path);
    let project_directory = source_path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| std::path::Path::new("."));
    let theme_path = project_directory.join(PROJECT_THEME_CSS_FILE);
    let metadata = match fs::symlink_metadata(&theme_path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(format!("cannot inspect `{PROJECT_THEME_CSS_FILE}`")),
    };
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return Err(format!(
            "`{PROJECT_THEME_CSS_FILE}` must be a regular project file, not a symbolic link"
        ));
    }
    if metadata.len() > PROJECT_THEME_CSS_MAX_BYTES {
        return Err(format!(
            "`{PROJECT_THEME_CSS_FILE}` exceeds the 128 KiB size limit"
        ));
    }

    let file = fs::File::open(&theme_path)
        .map_err(|_| format!("cannot read `{PROJECT_THEME_CSS_FILE}`"))?;
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    file.take(PROJECT_THEME_CSS_MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| format!("cannot read `{PROJECT_THEME_CSS_FILE}`"))?;
    if bytes.len() as u64 > PROJECT_THEME_CSS_MAX_BYTES {
        return Err(format!(
            "`{PROJECT_THEME_CSS_FILE}` exceeds the 128 KiB size limit"
        ));
    }
    let css = String::from_utf8(bytes)
        .map_err(|_| format!("`{PROJECT_THEME_CSS_FILE}` must contain UTF-8 text"))?;
    Ok(Some(css.replace("/* zelyra:tabler */", "")))
}

fn project_ui_catalogs(path: &str) -> Result<ProjectUiCatalogs, String> {
    let source_path = std::path::Path::new(path);
    let project_directory = source_path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| std::path::Path::new("."));
    let locale_directory = project_directory.join(PROJECT_LOCALE_DIRECTORY);
    let directory_metadata = match fs::symlink_metadata(&locale_directory) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(ProjectUiCatalogs::default());
        }
        Err(_) => return Err("cannot inspect project locale directory".to_owned()),
    };
    if directory_metadata.file_type().is_symlink() || !directory_metadata.is_dir() {
        return Err("project `locales` must be a regular directory and not a symbolic link".into());
    }

    let mut catalogs = ProjectUiCatalogs::default();
    for language in [UiLanguage::German, UiLanguage::English] {
        let file_name = format!("{}.json", language.code());
        let display_name = format!("{PROJECT_LOCALE_DIRECTORY}/{file_name}");
        let catalog_path = locale_directory.join(&file_name);
        let metadata = match fs::symlink_metadata(&catalog_path) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(_) => return Err(format!("cannot inspect `{display_name}`")),
        };
        if metadata.file_type().is_symlink() || !metadata.is_file() {
            return Err(format!(
                "`{display_name}` must be a regular file, not a symbolic link"
            ));
        }
        if metadata.len() > PROJECT_LOCALE_MAX_BYTES {
            return Err(format!("`{display_name}` exceeds the 256 KiB size limit"));
        }

        let file =
            fs::File::open(&catalog_path).map_err(|_| format!("cannot read `{display_name}`"))?;
        let mut bytes = Vec::with_capacity(metadata.len() as usize);
        file.take(PROJECT_LOCALE_MAX_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| format!("cannot read `{display_name}`"))?;
        if bytes.len() as u64 > PROJECT_LOCALE_MAX_BYTES {
            return Err(format!("`{display_name}` exceeds the 256 KiB size limit"));
        }
        let source = String::from_utf8(bytes)
            .map_err(|_| format!("`{display_name}` must contain UTF-8 text"))?;
        catalogs
            .set_json(language, &source)
            .map_err(|error| format!("invalid `{display_name}`: {error}"))?;
    }
    Ok(catalogs)
}

fn project_uses_reserved_theme_route(program: &zelyra_ast::Program) -> bool {
    program
        .pages
        .iter()
        .any(|page| zelyra_web::route_pattern_matches_path(&page.path, PROJECT_THEME_CSS_PATH))
        || program
            .apis
            .iter()
            .any(|api| zelyra_web::route_pattern_matches_path(&api.path, PROJECT_THEME_CSS_PATH))
        || program.auth.iter().any(|auth| {
            auth.admin_path.as_deref().is_some_and(|path| {
                zelyra_web::route_pattern_matches_path(path, PROJECT_THEME_CSS_PATH)
            })
        })
}

fn project_uses_reserved_ui_asset_route(program: &zelyra_ast::Program) -> Option<&'static str> {
    let reserved_paths = [
        zelyra_web::ZELYRA_UI_CSS_PATH,
        zelyra_web::ZELYRA_UI_JS_PATH,
        zelyra_web::PROJECT_UI_CSS_PATH,
    ];
    reserved_paths.into_iter().find(|reserved_path| {
        program
            .pages
            .iter()
            .any(|page| zelyra_web::route_pattern_matches_path(&page.path, reserved_path))
            || program
                .apis
                .iter()
                .any(|api| zelyra_web::route_pattern_matches_path(&api.path, reserved_path))
            || program.auth.iter().any(|auth| {
                auth.admin_path
                    .as_deref()
                    .is_some_and(|path| zelyra_web::route_pattern_matches_path(path, reserved_path))
            })
    })
}

fn project_uses_reserved_module_settings_route(program: &zelyra_ast::Program) -> bool {
    let path = zelyra_web::MODULE_SETTINGS_PATH;
    program
        .pages
        .iter()
        .any(|page| zelyra_web::route_pattern_matches_path(&page.path, path))
        || program
            .apis
            .iter()
            .any(|api| zelyra_web::route_pattern_matches_path(&api.path, path))
        || program.auth.iter().any(|auth| {
            auth.admin_path
                .as_deref()
                .is_some_and(|route| zelyra_web::route_pattern_matches_path(route, path))
        })
}

fn project_uses_reserved_health_route(program: &zelyra_ast::Program) -> bool {
    project_uses_reserved_route(program, zelyra_web::HEALTH_LIVENESS_PATH)
        || project_uses_reserved_route(program, zelyra_web::METRICS_PATH)
}

fn project_uses_reserved_route(program: &zelyra_ast::Program, reserved_path: &str) -> bool {
    program
        .pages
        .iter()
        .any(|page| zelyra_web::route_pattern_matches_path(&page.path, reserved_path))
        || program.forms.iter().any(|form| {
            let path = form
                .path
                .clone()
                .unwrap_or_else(|| format!("/forms/{}", form.name));
            zelyra_web::route_pattern_matches_path(&path, reserved_path)
        })
        || program
            .apis
            .iter()
            .any(|api| zelyra_web::route_pattern_matches_path(&api.path, reserved_path))
        || program.auth.iter().any(|auth| {
            auth.admin_path
                .as_deref()
                .is_some_and(|path| zelyra_web::route_pattern_matches_path(path, reserved_path))
        })
        || program.cruds.iter().any(|crud| {
            let base = format!("/{}", crud.table);
            [
                base.clone(),
                format!("{base}/new"),
                format!("{base}/{{id}}"),
                format!("{base}/{{id}}/edit"),
                format!("{base}/{{id}}/delete"),
                format!("{base}/{{id}}/restore"),
            ]
            .iter()
            .any(|pattern| zelyra_web::route_pattern_matches_path(pattern, reserved_path))
                || crud.actions.iter().any(|action| {
                    let pattern = format!("{base}/{{id}}/{}", action.name);
                    zelyra_web::route_pattern_matches_path(&pattern, reserved_path)
                })
        })
}

fn project_uses_reserved_schedule_probe_route(program: &zelyra_ast::Program) -> bool {
    let reserved_path = zelyra_web::SCHEDULE_PROBE_PATH;
    program
        .pages
        .iter()
        .any(|page| zelyra_web::route_pattern_matches_path(&page.path, reserved_path))
        || program
            .apis
            .iter()
            .any(|api| zelyra_web::route_pattern_matches_path(&api.path, reserved_path))
        || program.auth.iter().any(|auth| {
            auth.admin_path
                .as_deref()
                .is_some_and(|path| zelyra_web::route_pattern_matches_path(path, reserved_path))
        })
        || program.cruds.iter().any(|crud| {
            let base = format!("/{}", crud.table);
            [
                base.clone(),
                format!("{base}/new"),
                format!("{base}/{{id}}"),
                format!("{base}/{{id}}/edit"),
                format!("{base}/{{id}}/delete"),
                format!("{base}/{{id}}/restore"),
            ]
            .iter()
            .any(|pattern| zelyra_web::route_pattern_matches_path(pattern, reserved_path))
                || crud.actions.iter().any(|action| {
                    zelyra_web::route_pattern_matches_path(
                        &format!("{base}/{{id}}/{}", action.name),
                        reserved_path,
                    )
                })
        })
}

fn project_uses_reserved_account_sessions_route(program: &zelyra_ast::Program) -> bool {
    !program.auth.is_empty()
        && (program.pages.iter().any(|page| {
            zelyra_web::route_pattern_matches_path(&page.path, zelyra_web::ACCOUNT_SESSIONS_PATH)
        }) || program.apis.iter().any(|api| {
            zelyra_web::route_pattern_matches_path(&api.path, zelyra_web::ACCOUNT_SESSIONS_PATH)
        }) || program.cruds.iter().any(|crud| {
            let base = format!("/{}", crud.table);
            [
                base.clone(),
                format!("{base}/new"),
                format!("{base}/{{id}}"),
                format!("{base}/{{id}}/edit"),
                format!("{base}/{{id}}/delete"),
                format!("{base}/{{id}}/restore"),
            ]
            .iter()
            .any(|pattern| {
                zelyra_web::route_pattern_matches_path(pattern, zelyra_web::ACCOUNT_SESSIONS_PATH)
            }) || crud.actions.iter().any(|action| {
                let pattern = format!("{base}/{{id}}/{}", action.name);
                zelyra_web::route_pattern_matches_path(&pattern, zelyra_web::ACCOUNT_SESSIONS_PATH)
            })
        }) || program.auth.iter().any(|auth| {
            auth.admin_path.as_deref().is_some_and(|path| {
                zelyra_web::route_pattern_matches_path(path, zelyra_web::ACCOUNT_SESSIONS_PATH)
            })
        }))
}

fn project_uses_reserved_mfa_route(program: &zelyra_ast::Program) -> bool {
    let reserved_paths = [
        zelyra_web::LOGIN_MFA_PATH,
        zelyra_web::ACCOUNT_SECURITY_PATH,
    ];
    !program.auth.is_empty()
        && program.auth.iter().any(|auth| auth.mfa_table.is_some())
        && reserved_paths.iter().any(|reserved_path| {
            program
                .pages
                .iter()
                .any(|page| zelyra_web::route_pattern_matches_path(&page.path, reserved_path))
                || program
                    .apis
                    .iter()
                    .any(|api| zelyra_web::route_pattern_matches_path(&api.path, reserved_path))
                || program.cruds.iter().any(|crud| {
                    let base = format!("/{}", crud.table);
                    [
                        base.clone(),
                        format!("{base}/new"),
                        format!("{base}/{{id}}"),
                        format!("{base}/{{id}}/edit"),
                        format!("{base}/{{id}}/delete"),
                        format!("{base}/{{id}}/restore"),
                    ]
                    .iter()
                    .any(|pattern| zelyra_web::route_pattern_matches_path(pattern, reserved_path))
                        || crud.actions.iter().any(|action| {
                            let pattern = format!("{base}/{{id}}/{}", action.name);
                            zelyra_web::route_pattern_matches_path(&pattern, reserved_path)
                        })
                })
                || program.auth.iter().any(|auth| {
                    auth.admin_path.as_deref().is_some_and(|path| {
                        zelyra_web::route_pattern_matches_path(path, reserved_path)
                    })
                })
        })
}

fn docker_compose_check() -> DoctorCheck {
    if let Some(command) = detect_docker_compose() {
        return DoctorCheck {
            name: "docker_compose",
            category: "tooling",
            status: "pass",
            message: format!("{} is available", command.label()),
        };
    }
    DoctorCheck {
        name: "docker_compose",
        category: "tooling",
        status: "warn",
        message: format!(
            "{} The generated MariaDB stack cannot be started until Docker Compose is available.",
            docker_compose_install_hint()
        ),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DockerComposeCommand {
    Plugin,
    Standalone,
}

impl DockerComposeCommand {
    fn label(self) -> &'static str {
        match self {
            Self::Plugin => "docker compose",
            Self::Standalone => "docker-compose",
        }
    }
}

fn detect_docker_compose() -> Option<DockerComposeCommand> {
    let plugin = Command::new("docker")
        .args(["compose", "version", "--short"])
        .output()
        .ok()
        .is_some_and(|output| {
            output.status.success() && supported_compose_version(&compose_version_output(&output))
        });
    if plugin {
        return Some(DockerComposeCommand::Plugin);
    }
    let standalone = Command::new("docker-compose")
        .args(["version", "--short"])
        .output()
        .ok()
        .is_some_and(|output| {
            output.status.success() && supported_compose_version(&compose_version_output(&output))
        });
    standalone.then_some(DockerComposeCommand::Standalone)
}

fn ensure_docker_compose(
    allow_install_prompt: bool,
) -> Result<Option<DockerComposeCommand>, String> {
    if let Some(command) = detect_docker_compose() {
        return Ok(Some(command));
    }
    if !allow_install_prompt || !std::io::stdin().is_terminal() {
        return Ok(None);
    }

    println!("Docker Compose v2 is required. No system package will be changed without your confirmation.");
    print!(
        "Docker Compose v2 is missing. Install it now using the detected package manager? [y/N] "
    );
    let _ = std::io::stdout().flush();
    let mut answer = String::new();
    std::io::stdin()
        .read_line(&mut answer)
        .map_err(|error| format!("could not read the installation choice: {error}"))?;
    if !matches!(
        answer.trim().to_ascii_lowercase().as_str(),
        "y" | "yes" | "j" | "ja"
    ) {
        return Ok(None);
    }

    let Some((program, args, requires_sudo)) = compose_package_install_command() else {
        return Err(format!(
            "automatic Compose installation is not supported by the detected package manager; follow the official instructions, then retry\n{}",
            docker_compose_install_hint()
        ));
    };
    let (program, args) = if requires_sudo && !is_effective_root() {
        let Some(sudo) = find_executable("sudo") else {
            return Err(format!(
                "`sudo` is required to install Docker Compose; install it manually, then retry\n{}",
                docker_compose_install_hint()
            ));
        };
        let mut sudo_args = vec![program];
        sudo_args.extend(args);
        (sudo, sudo_args)
    } else {
        (program, args)
    };
    println!("Installing Docker Compose v2. The package manager may request administrator authentication.");
    if program.ends_with("apt-get") || args.first().is_some_and(|arg| arg == "apt-get") {
        let update = if program.ends_with("apt-get") {
            Command::new(&program).arg("update").status()
        } else {
            Command::new(&program).arg("apt-get").arg("update").status()
        };
        let update_status = update.map_err(|error| {
            format!(
                "could not refresh package indexes: {error}\n{}",
                docker_compose_install_hint()
            )
        })?;
        if !update_status.success() {
            return Err(format!(
                "could not refresh package indexes ({update_status}); review the package-manager output\n{}",
                docker_compose_install_hint()
            ));
        }
    }
    let status = Command::new(&program)
        .args(&args)
        .status()
        .map_err(|error| {
            format!(
                "could not start the Compose installation command: {error}\n{}",
                docker_compose_install_hint()
            )
        })?;
    if !status.success() {
        return Err(format!(
            "Docker Compose installation failed with {status}; review the package-manager output and retry\n{}",
            docker_compose_install_hint()
        ));
    }
    detect_docker_compose().map(Some).ok_or_else(|| {
        format!(
            "the package installation completed, but Docker Compose v2 is still not available; verify with `docker compose version`\n{}",
            docker_compose_install_hint()
        )
    })
}

fn compose_package_install_command() -> Option<(String, Vec<String>, bool)> {
    let available = [
        "apt-get", "dnf", "yum", "pacman", "zypper", "brew", "winget",
    ]
    .into_iter()
    .filter(|name| find_executable(name).is_some())
    .collect::<HashSet<_>>();
    compose_package_install_command_for(
        if cfg!(target_os = "linux") {
            "linux"
        } else if cfg!(target_os = "macos") {
            "macos"
        } else if cfg!(target_os = "windows") {
            "windows"
        } else {
            "unknown"
        },
        &available,
    )
}

fn compose_package_install_command_for(
    operating_system: &str,
    available: &HashSet<&str>,
) -> Option<(String, Vec<String>, bool)> {
    let (program, args, requires_sudo) = match operating_system {
        "linux" if available.contains("apt-get") => (
            "apt-get",
            vec!["install", "-y", "docker-compose-plugin"],
            true,
        ),
        "linux" if available.contains("dnf") => {
            ("dnf", vec!["install", "-y", "docker-compose-plugin"], true)
        }
        "linux" if available.contains("yum") => {
            ("yum", vec!["install", "-y", "docker-compose-plugin"], true)
        }
        "linux" if available.contains("pacman") => {
            ("pacman", vec!["-S", "--needed", "docker-compose"], true)
        }
        "linux" if available.contains("zypper") => (
            "zypper",
            vec!["--non-interactive", "install", "docker-compose"],
            true,
        ),
        "macos" if available.contains("brew") => ("brew", vec!["install", "docker-compose"], false),
        "windows" if available.contains("winget") => (
            "winget",
            vec!["install", "--id", "Docker.DockerDesktop", "--exact"],
            false,
        ),
        _ => return None,
    };
    Some((
        program.into(),
        args.into_iter().map(String::from).collect(),
        requires_sudo,
    ))
}

fn find_executable(name: &str) -> Option<String> {
    let path = env::var_os("PATH")?;
    env::split_paths(&path)
        .map(|directory| directory.join(name))
        .find(|candidate| candidate.is_file())
        .map(|candidate| candidate.to_string_lossy().into_owned())
}

fn is_effective_root() -> bool {
    cfg!(unix)
        && Command::new("id")
            .arg("-u")
            .output()
            .ok()
            .is_some_and(|output| {
                output.status.success() && String::from_utf8_lossy(&output.stdout).trim() == "0"
            })
}

fn compose_version_output(output: &Output) -> String {
    format!(
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

fn supported_compose_version(version: &str) -> bool {
    version.split_whitespace().rev().any(|token| {
        let token = token.trim_matches(|character: char| {
            !character.is_ascii_alphanumeric() && !matches!(character, '.' | '-' | '+')
        });
        let token = token.trim_start_matches('v');
        let clean_token = token.split('~').next().unwrap_or(token);
        let normalized = if clean_token.matches('.').count() == 1 {
            format!("{clean_token}.0")
        } else {
            clean_token.to_owned()
        };
        semver::Version::parse(&normalized).is_ok_and(|version| version.major >= 2)
            || token
                .split('.')
                .next()
                .and_then(|major| major.parse::<u64>().ok())
                .is_some_and(|major| major >= 2)
    })
}

fn docker_compose_install_hint() -> String {
    let (platform, url) = if cfg!(target_os = "linux") {
        ("Linux", "https://docs.docker.com/engine/install/")
    } else if cfg!(target_os = "windows") {
        (
            "Windows",
            "https://docs.docker.com/desktop/setup/install/windows-install/",
        )
    } else if cfg!(target_os = "macos") {
        (
            "macOS",
            "https://docs.docker.com/desktop/setup/install/mac-install/",
        )
    } else {
        (
            "your operating system",
            "https://docs.docker.com/engine/install/",
        )
    };
    format!(
        "Docker Compose v2 or newer is required. Python docker-compose v1 is unsupported and can fail with ContainerConfig on current Docker engines. Install or update the Docker Compose plugin for {platform} from:\n{url}\nInteractive MariaDB setup (`zelyra setup --database`, `--schema`, or `--all`) asks whether to install it through a supported package manager. The browser setup shows these instructions without running system package commands. After installation, verify with `docker compose version`, then run this step again."
    )
}

fn print_compose_start_hint() {
    match ensure_docker_compose(true) {
        Ok(Some(command)) => println!(
            "  {} --env-file .env -f docker-compose.mariadb.yml up -d --build",
            command.label()
        ),
        Ok(None) => println!("{}", docker_compose_install_hint()),
        Err(error) => println!("{error}\n{}", docker_compose_install_hint()),
    }
}

fn compose_command(directory: &std::path::Path, command: DockerComposeCommand) -> Command {
    let mut process = match command {
        DockerComposeCommand::Plugin => {
            let mut process = Command::new("docker");
            process.arg("compose");
            process
        }
        DockerComposeCommand::Standalone => Command::new("docker-compose"),
    };
    process
        .current_dir(directory)
        .args(["--env-file", ".env", "-f", "docker-compose.mariadb.yml"]);
    process
}

fn forward_child_output(mut reader: impl Read, to_stderr: bool) -> Vec<u8> {
    let mut captured = Vec::new();
    let mut buffer = [0_u8; 8192];
    loop {
        let count = match reader.read(&mut buffer) {
            Ok(0) | Err(_) => break,
            Ok(count) => count,
        };
        captured.extend_from_slice(&buffer[..count]);
        if to_stderr {
            let mut output = std::io::stderr().lock();
            let _ = output.write_all(&buffer[..count]);
            let _ = output.flush();
        } else {
            let mut output = std::io::stdout().lock();
            let _ = output.write_all(&buffer[..count]);
            let _ = output.flush();
        }
    }
    captured
}

fn wait_with_live_output(mut child: Child) -> Result<Output, String> {
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| "could not read Docker Compose output".to_owned())?;
    let stderr = child
        .stderr
        .take()
        .ok_or_else(|| "could not read Docker Compose errors".to_owned())?;
    let stdout_thread = std::thread::spawn(move || forward_child_output(stdout, false));
    let stderr_thread = std::thread::spawn(move || forward_child_output(stderr, true));
    let status = child
        .wait()
        .map_err(|error| format!("could not wait for Docker Compose: {error}"))?;
    let stdout = stdout_thread
        .join()
        .map_err(|_| "could not collect Docker Compose output".to_owned())?;
    let stderr = stderr_thread
        .join()
        .map_err(|_| "could not collect Docker Compose errors".to_owned())?;
    Ok(Output {
        status,
        stdout,
        stderr,
    })
}

fn compose_start_failure_message(command: DockerComposeCommand, details: &str) -> String {
    let details = details.to_ascii_lowercase();
    if details.contains("containerconfig") {
        format!(
            "Docker Compose is incompatible with this Docker engine (ContainerConfig). {}",
            docker_compose_install_hint()
        )
    } else if details.lines().any(|line| {
        line.contains("permission denied")
            && (line.contains("docker.sock") || line.contains("docker daemon socket"))
    }) {
        "Docker access was denied. On Linux, add the current user to the `docker` group with `sudo usermod -aG docker $USER`, then either fully sign out and sign in again or run these commands in the current terminal:\n  newgrp docker\n  id -nG\n  docker ps\nRetry setup when `docker` appears in the group list and `docker ps` succeeds. Opening another terminal window alone may not refresh group membership. Alternatively follow your distribution's Docker setup instructions.".into()
    } else if details.contains("address already in use")
        || details.contains("port is already allocated")
        || details.contains("failed to bind")
    {
        "a published web or MariaDB port is already in use. For a newly created .env, run `zelyra setup` to select free defaults; for an existing .env, choose free ZELYRA_HOST_PORT and ZELYRA_DB_HOST_PORT values, then retry.".into()
    } else {
        format!(
            "{} could not start the generated MariaDB application. Inspect the stack with `{} --env-file .env -f docker-compose.mariadb.yml logs`.",
            command.label(),
            command.label()
        )
    }
}

const COMPOSE_PORT_RETRIES: usize = 8;

fn compose_conflict_port(
    details: &str,
    database_port: u16,
    web_port: u16,
) -> Option<(&'static str, u16)> {
    let lowered = details.to_ascii_lowercase();
    if !(lowered.contains("address already in use")
        || lowered.contains("port is already allocated")
        || lowered.contains("failed to bind"))
    {
        return None;
    }
    let ports = details
        .split(|character: char| !character.is_ascii_digit())
        .filter_map(|part| part.parse::<u16>().ok())
        .collect::<BTreeSet<_>>();
    if ports.contains(&database_port) {
        Some(("ZELYRA_DB_HOST_PORT", database_port))
    } else if ports.contains(&web_port) {
        Some(("ZELYRA_HOST_PORT", web_port))
    } else {
        None
    }
}

fn update_database_urls_for_host_port(
    contents: &str,
    old_port: u16,
    new_port: u16,
) -> (String, bool) {
    let mut found_matching_url = false;
    let updated = contents
        .lines()
        .map(|line| {
            let trimmed = line.trim();
            let assignment = trimmed.strip_prefix("export ").unwrap_or(trimmed);
            let Some((key, raw_value)) = assignment.split_once('=') else {
                return line.to_owned();
            };
            let key = key.trim();
            if key != "DATABASE_URL"
                && !(key.starts_with("ZELYRA_DATABASE_") && key.ends_with("_URL"))
            {
                return line.to_owned();
            }
            let raw_value = raw_value.trim();
            let quote = raw_value
                .chars()
                .next()
                .filter(|quote| matches!(quote, '\'' | '"'));
            let value = quote.map_or(raw_value, |quote| {
                raw_value
                    .strip_prefix(quote)
                    .and_then(|value| value.strip_suffix(quote))
                    .unwrap_or(raw_value)
            });
            if value.contains("${ZELYRA_DB_HOST_PORT") {
                found_matching_url = true;
                return line.to_owned();
            }
            let Ok(mut url) = url::Url::parse(value) else {
                return line.to_owned();
            };
            if !matches!(url.scheme(), "mariadb" | "mysql")
                || !matches!(url.host_str(), Some("localhost" | "127.0.0.1"))
                || url.port().unwrap_or(3306) != old_port
            {
                return line.to_owned();
            }
            if url.set_port(Some(new_port)).is_err() {
                return line.to_owned();
            }
            found_matching_url = true;
            let prefix_len = line.len() - line.trim_start().len();
            let prefix = &line[..prefix_len];
            let export = if assignment.starts_with("export ") {
                "export "
            } else {
                ""
            };
            let rendered_value =
                quote.map_or_else(|| url.to_string(), |quote| format!("{quote}{}{quote}", url));
            format!("{prefix}{export}{}{rendered_value}", key.trim())
        })
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";
    (updated, found_matching_url)
}

fn update_local_compose_port(
    directory: &std::path::Path,
    key: &str,
    old_port: u16,
    new_port: u16,
) -> Result<(), String> {
    if env::var_os(key).is_some() {
        return Err(format!(
            "the configured {key} environment variable overrides .env; change or unset it before retrying the automatic port selection"
        ));
    }
    let env_path = directory.join(".env");
    let contents = fs::read_to_string(&env_path)
        .map_err(|error| format!("could not read `{}`: {error}", env_path.display()))?;
    let contents = if key == "ZELYRA_DB_HOST_PORT" {
        let (updated, url_updated) =
            update_database_urls_for_host_port(&contents, old_port, new_port);
        if !url_updated {
            return Err(
                "cannot safely change the MariaDB port because the project .env has no local database URL that matches it; update the URL and port together".into(),
            );
        }
        updated
    } else {
        contents
    };
    let updated = replace_template_env_assignment(&contents, key, new_port, true);
    fs::write(&env_path, updated)
        .map_err(|error| format!("could not update `{}`: {error}", env_path.display()))?;
    protect_env_file(&env_path)
}

fn compose_up_with_port_fallback(
    directory: &std::path::Path,
    command: DockerComposeCommand,
    args: &[&str],
) -> Result<(), String> {
    for attempt in 0..=COMPOSE_PORT_RETRIES {
        let child = compose_command(directory, command)
            .args(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| format!("could not start {}: {error}", command.label()))?;
        let output = wait_with_live_output(child)?;
        if output.status.success() {
            return Ok(());
        }
        let details = format!(
            "{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        let database_port = project_database_host_port(directory)?
            .parse::<u16>()
            .map_err(|_| "the configured MariaDB host port is invalid".to_owned())?;
        let web_url = project_web_url(directory)?;
        let web_port = url::Url::parse(&web_url)
            .ok()
            .and_then(|url| url.port())
            .unwrap_or(DEFAULT_WEB_PORT);
        let Some((key, current_port)) = compose_conflict_port(&details, database_port, web_port)
        else {
            return Err(compose_start_failure_message(command, &details));
        };
        if attempt == COMPOSE_PORT_RETRIES {
            return Err(format!(
                "Docker Compose still reported a port conflict after {COMPOSE_PORT_RETRIES} automatic retries; last attempted {key} value was {current_port}. Choose another port and retry."
            ));
        }
        if env::var_os(key).is_some() {
            return Err(format!(
                "Docker Compose reported that {key} port {current_port} is occupied, but the process environment overrides the project .env. Change or unset {key} and retry."
            ));
        }
        let reserved = if key == "ZELYRA_DB_HOST_PORT" {
            vec![web_port]
        } else {
            vec![database_port]
        };
        let next = find_free_port(current_port.saturating_add(1), &reserved).ok_or_else(|| {
            format!("could not find a free port after {current_port}; choose a port explicitly")
        })?;
        update_local_compose_port(directory, key, current_port, next)?;
        eprintln!(
            "Docker Compose could not bind {key} port {current_port}; retrying with free port {next}."
        );
    }
    unreachable!("the bounded Compose retry loop returns on success or its final attempt")
}

fn start_mariadb_compose(
    directory: &std::path::Path,
    database_only: bool,
    allow_install_prompt: bool,
) -> Result<String, String> {
    if !directory.join("docker-compose.mariadb.yml").is_file() {
        return Err(
            "docker-compose.mariadb.yml is missing; use `zelyra init --mariadb` first".into(),
        );
    }
    let Some(command) = ensure_docker_compose(allow_install_prompt)? else {
        return Err(docker_compose_install_hint());
    };
    let args = if database_only {
        vec!["up", "-d", "mariadb"]
    } else {
        vec!["up", "-d", "--build", "web"]
    };
    compose_up_with_port_fallback(directory, command, &args)?;
    Ok(format!(
        "{} were started with {}",
        if database_only {
            "MariaDB services"
        } else {
            "MariaDB and the application"
        },
        command.label()
    ))
}

fn database_url_for_project(
    directory: &std::path::Path,
    database_name: Option<&str>,
) -> Result<Option<String>, String> {
    let project_directory =
        project_directory_from(directory).unwrap_or_else(|| directory.to_path_buf());
    let env_path = project_directory.join(".env");
    let from_environment = database_url_from_environment(database_name);
    let from_file = if from_environment.is_none() && env_path.is_file() {
        database_url_from_env_file(&env_path.to_string_lossy(), database_name)?.map(|(url, _)| url)
    } else {
        None
    };
    let Some(url) = from_environment.or(from_file) else {
        return Ok(None);
    };
    Ok(Some(expand_project_database_url(&project_directory, &url)?))
}

fn database_url_from_project_file(
    directory: &std::path::Path,
    database_name: Option<&str>,
) -> Result<Option<String>, String> {
    let env_path = directory.join(".env");
    if !env_path.is_file() {
        return Ok(None);
    }
    let Some((url, _)) = database_url_from_env_file(&env_path.to_string_lossy(), database_name)?
    else {
        return Ok(None);
    };
    Ok(Some(expand_project_database_url(directory, &url)?))
}

fn expand_project_database_url(directory: &std::path::Path, url: &str) -> Result<String, String> {
    if !url.contains("${ZELYRA_DB_HOST_PORT") {
        return Ok(url.to_owned());
    }
    let port = project_database_host_port(directory)?;
    Ok(expand_database_host_port(url, &port))
}

fn expand_database_url_from_env_file(path: &str, url: &str) -> Result<String, String> {
    if !url.contains("${ZELYRA_DB_HOST_PORT") {
        return Ok(url.to_owned());
    }
    let process_port = env::var("ZELYRA_DB_HOST_PORT").ok();
    let file_port = if process_port.is_none() {
        read_env_value(path, "ZELYRA_DB_HOST_PORT")?
    } else {
        None
    };
    let port = resolve_database_host_port(process_port, file_port);
    Ok(expand_database_host_port(url, &port))
}

fn project_file_database_url_for_compose(
    directory: &std::path::Path,
    database_name: Option<&str>,
    has_process_database_url_override: bool,
) -> Result<Option<String>, String> {
    if has_process_database_url_override {
        return Ok(None);
    }
    database_url_from_project_file(directory, database_name)
}

fn project_database_host_port(directory: &std::path::Path) -> Result<String, String> {
    let env_path = directory.join(".env");
    let process_port = env::var("ZELYRA_DB_HOST_PORT").ok();
    let file_port = if process_port.is_none() && env_path.is_file() {
        read_env_value(&env_path.to_string_lossy(), "ZELYRA_DB_HOST_PORT")?
    } else {
        None
    };
    Ok(resolve_database_host_port(process_port, file_port))
}

fn resolve_database_host_port(process_port: Option<String>, file_port: Option<String>) -> String {
    match process_port {
        Some(port) if port.is_empty() => DEFAULT_DATABASE_HOST_PORT.to_string(),
        Some(port) => port,
        None => file_port
            .filter(|port| !port.trim().is_empty())
            .map(|port| port.trim().to_owned())
            .unwrap_or_else(|| DEFAULT_DATABASE_HOST_PORT.to_string()),
    }
}

fn is_project_mariadb_compose_target(database_url: &str, project_host_port: &str) -> bool {
    let Ok(url) = url::Url::parse(database_url) else {
        return false;
    };
    let Ok(project_host_port) = project_host_port.parse::<u16>() else {
        return false;
    };
    if !matches!(url.scheme(), "mariadb" | "mysql")
        || !matches!(url.host_str(), Some("localhost" | "127.0.0.1"))
    {
        return false;
    }
    url.port().unwrap_or(3306) == project_host_port
}

fn project_compose_database_url<'a>(
    active_database_url: Option<&'a str>,
    project_file_database_url: Option<&'a str>,
    project_host_port: &str,
    has_process_database_url_override: bool,
) -> Option<&'a str> {
    if has_process_database_url_override {
        return None;
    }
    let project_file_database_url = project_file_database_url?;
    (active_database_url == Some(project_file_database_url)
        && is_project_mariadb_compose_target(project_file_database_url, project_host_port))
    .then_some(project_file_database_url)
}

fn expanded_database_url(directory: &std::path::Path) -> Result<String, String> {
    let database_name = directory
        .join("main.zyl")
        .to_str()
        .and_then(|path| load_project(path).ok())
        .and_then(|project| {
            project
                .program
                .databases
                .first()
                .map(|database| database.name.clone())
        });
    database_url_for_project(directory, database_name.as_deref())?
        .ok_or_else(|| "`.env` does not define the project database URL or DATABASE_URL".to_owned())
}

fn seed_invoice_tutorial_database(directory: &std::path::Path) -> Result<bool, String> {
    let marker = directory.join("zelyra.tutorial");
    if !marker.is_file()
        || fs::read_to_string(&marker)
            .map_err(|error| format!("could not read `{}`: {error}", marker.display()))?
            .trim()
            != "invoice-v1"
    {
        return Ok(false);
    }
    let entry = directory.join("main.zyl");
    let schema = database_cli::load_schema(&entry.to_string_lossy())
        .map_err(|_| "the invoice tutorial database declaration is invalid".to_owned())?;
    let database_name = schema
        .database
        .as_ref()
        .map(|database| database.name.as_str());
    if database_url_from_environment(database_name).is_some()
        || !directory.join("docker-compose.mariadb.yml").is_file()
    {
        return Ok(false);
    }
    let project_url = database_url_from_project_file(directory, database_name)?;
    let project_port = project_database_host_port(directory)?;
    let Some(database_url) = project_compose_database_url(
        project_url.as_deref(),
        project_url.as_deref(),
        &project_port,
        false,
    ) else {
        return Ok(false);
    };
    let seed_path = directory.join("invoice-tutorial.seed.sql");
    let seed_sql = fs::read_to_string(&seed_path)
        .map_err(|error| format!("could not read `{}`: {error}", seed_path.display()))?;
    query_mariadb(database_url, &seed_sql).map_err(|_| {
        "the invoice tutorial sample data could not be loaded; verify the local MariaDB connection and schema".to_owned()
    })?;
    Ok(true)
}

fn expand_database_host_port(url: &str, port: &str) -> String {
    let Some((scheme, remainder)) = url.split_once("://") else {
        return url.to_owned();
    };
    if !matches!(scheme, "mariadb" | "mysql") || parse_database_host_port(port).is_err() {
        return url.to_owned();
    }
    let Some((authority, database)) = remainder.split_once('/') else {
        return url.to_owned();
    };
    for placeholder in [":${ZELYRA_DB_HOST_PORT:-3306}", ":${ZELYRA_DB_HOST_PORT}"] {
        if let Some(host) = authority.strip_suffix(placeholder) {
            return format!("{scheme}://{host}:{port}/{database}");
        }
    }
    url.to_owned()
}

fn schema_setup_error_is_transient(details: &str) -> bool {
    let details = details.to_ascii_lowercase();
    if details.contains("error[e-db-004]") {
        return false;
    }
    [
        "connection refused",
        "connectionrefused",
        "connection reset",
        "connectionreset",
        "server disconnected",
        "connection closed",
        "unexpected eof",
        "error connecting to server",
        "can't connect to server",
        "could not connect to server",
        "network is unreachable",
        "name or service not known",
        "temporary failure in name resolution",
        "timed out",
        "timeout while connecting",
        "server has gone away",
        "access denied",
        "error 1045",
        "unknown database",
        "error 1049",
        "host is not allowed to connect",
        "error 1130",
        "server is starting up",
        "wsrep has not yet prepared node",
    ]
    .iter()
    .any(|marker| details.contains(marker))
}

fn project_web_url(directory: &std::path::Path) -> Result<String, String> {
    let env_path = directory.join(".env");
    let env_path_string = env_path.to_string_lossy();
    project_web_url_with_host_port(
        directory,
        env::var("ZELYRA_HOST_PORT").ok().as_deref(),
        &env_path_string,
    )
}

fn project_web_url_with_host_port(
    directory: &std::path::Path,
    host_port_override: Option<&str>,
    env_path: &str,
) -> Result<String, String> {
    let port = match host_port_override.map(str::to_owned) {
        Some(value) => Some(value),
        None => read_env_value(env_path, "ZELYRA_HOST_PORT")?,
    };
    let port = match port {
        Some(value) => parse_web_port(&value)?,
        None => {
            let template = local_mariadb_template(directory)?;
            template_port(&template, "ZELYRA_HOST_PORT", DEFAULT_WEB_PORT)
        }
    };
    Ok(format!("http://127.0.0.1:{port}"))
}

fn run_local_schema_setup(directory: &std::path::Path, database_url: &str) -> Result<(), String> {
    let executable = editor::zelyra_executable().map_err(|(_, error)| error)?;
    let database_name = directory
        .join("main.zyl")
        .to_str()
        .and_then(|path| database_cli::load_schema(path).ok())
        .and_then(|schema| schema.database.map(|database| database.name));
    let mut command = Command::new(executable);
    command
        .current_dir(directory)
        .args(["db", "setup", "main.zyl"])
        .env("DATABASE_URL", database_url)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(database_name) = database_name {
        command.env(database_url_environment_name(&database_name), database_url);
    }
    for attempt in 0..30 {
        let output = command
            .output()
            .map_err(|error| format!("could not run schema setup: {error}"))?;
        if output.status.success() {
            return Ok(());
        }
        let details = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        if !schema_setup_error_is_transient(&details) {
            return Err(format!(
                "schema setup stopped on a non-retryable error; no schema change was applied automatically:\n{}",
                details.trim()
            ));
        }
        if attempt == 29 {
            return Err(format!(
                "schema setup did not succeed after waiting for MariaDB; last attempt: {}",
                details.trim()
            ));
        }
        std::thread::sleep(std::time::Duration::from_secs(1));
    }
    unreachable!("the local schema setup retry loop returns on its final attempt")
}

fn container_schema_setup_args() -> Vec<&'static str> {
    vec![
        "run",
        "--rm",
        "--no-deps",
        "-T",
        "web",
        "zelyra",
        "db",
        "apply",
        "main.zyl",
    ]
}

fn run_container_schema_setup(
    directory: &std::path::Path,
    allow_install_prompt: bool,
) -> Result<(), String> {
    let Some(command) = ensure_docker_compose(allow_install_prompt)? else {
        return Err(docker_compose_install_hint());
    };
    let build = compose_command(directory, command)
        .args(["build", "web"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("could not build the schema/application image: {error}"))?;
    let output = wait_with_live_output(build)?;
    if !output.status.success() {
        return Err(
            "could not build the schema/application image; no schema command was started".into(),
        );
    }
    eprint!("Waiting for MariaDB and applying the project schema");
    let _ = std::io::stderr().flush();
    for attempt in 0..20 {
        let output = compose_command(directory, command)
            .args(container_schema_setup_args())
            .stdin(Stdio::null())
            .output()
            .map_err(|error| {
                format!("could not run schema setup in the application container: {error}")
            })?;
        if output.status.success() {
            eprintln!(" done");
            return Ok(());
        }
        let details = format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        if !schema_setup_error_is_transient(&details) {
            eprintln!();
            if details.contains("error[E-DB-004]") {
                return Err(format!(
                    "schema setup stopped because a change requires explicit review; inspect `zelyra db plan main.zyl` and apply approved changes with `zelyra db apply main.zyl --allow-risky`. No change was applied automatically.\n{}",
                    details.trim()
                ));
            }
            return Err(format!(
                "schema setup stopped on a non-retryable error; no change was applied automatically:\n{}",
                details.trim()
            ));
        }
        if attempt == 19 {
            eprintln!();
            return Err(format!(
                "schema setup did not succeed after waiting for MariaDB; last attempt: {}",
                details.trim()
            ));
        }
        eprint!(".");
        let _ = std::io::stderr().flush();
        std::thread::sleep(std::time::Duration::from_secs(1));
    }
    unreachable!("the schema setup retry loop returns on its final attempt")
}

fn setup_action(
    path: &str,
    action: &str,
    options: &SetupOptions,
    allow_install_prompt: bool,
) -> Result<String, String> {
    let directory = setup_directory(path)?;
    let setup = ensure_local_env_file(&directory, options)?;
    let mut messages = setup
        .port_notes
        .into_iter()
        .map(|note| format!("note: {note}"))
        .collect::<Vec<_>>();
    messages.push(if setup.created {
        "created protected .env".to_owned()
    } else {
        "kept existing .env; credentials were not changed".to_owned()
    });
    if matches!(action, "database" | "schema" | "all") {
        messages.push(start_mariadb_compose(
            &directory,
            true,
            allow_install_prompt,
        )?);
    }
    if matches!(action, "schema" | "all") {
        let schema_result = if directory.join("docker-compose.mariadb.yml").is_file() {
            run_container_schema_setup(&directory, allow_install_prompt)
        } else {
            let database_url = expanded_database_url(&directory)?;
            run_local_schema_setup(&directory, &database_url)
        };
        match schema_result {
            Ok(()) => {}
            Err(error) if invoice_tutorial_database_recovery_required(&directory, &error) => {
                isolate_invoice_tutorial_compose_project(&directory)?;
                let restarted = start_mariadb_compose(&directory, true, allow_install_prompt).map_err(|retry_error| {
                    let web_url = project_web_url(&directory).unwrap_or_else(|_| "unknown".into());
                    format!(
                        "the existing invoice tutorial database rejected its credentials; its volume was preserved, but an isolated tutorial database could not be started: {retry_error}\napplication URL: {web_url}"
                    )
                })?;
                messages.push(format!(
                    "note: the previous invoice tutorial database volume was preserved; an isolated database was started ({restarted})"
                ));
                run_container_schema_setup(&directory, allow_install_prompt).map_err(|retry_error| {
                    let web_url = project_web_url(&directory).unwrap_or_else(|_| "unknown".into());
                    format!(
                        "schema setup also failed with a fresh isolated invoice tutorial database: {retry_error}\napplication URL: {web_url}"
                    )
                })?;
            }
            Err(error) => {
                let web_url = project_web_url(&directory).unwrap_or_else(|_| "unknown".into());
                return Err(format!("{error}\napplication URL: {web_url}"));
            }
        }
        messages.push("database schema setup completed".into());
        let entry_path = directory.join("main.zyl");
        match task_cli::setup_declared_schedules(&entry_path, true) {
            Ok(schedule_messages) => messages.extend(schedule_messages),
            Err(error) => {
                return Err(format!(
                    "schedule preparation failed after schema setup: {error}"
                ));
            }
        }
        if seed_invoice_tutorial_database(&directory)? {
            messages.push("invoice tutorial sample data loaded (repeatable)".into());
        }
    }
    if action == "all" {
        let started =
            start_mariadb_compose(&directory, false, allow_install_prompt).map_err(|error| {
                let web_url = project_web_url(&directory).unwrap_or_else(|_| "unknown".into());
                format!("{error}\napplication URL after startup: {web_url}")
            })?;
        let web_url = project_web_url(&directory)?;
        messages.push(started);
        messages.push(format!("open: {web_url}"));
    }
    Ok(messages.join("\n"))
}

struct SetupWebState {
    directory: PathBuf,
    token: String,
    message: String,
}

fn setup_web_token(
    request: &zelyra_web::Request,
    input: Option<&HashMap<String, String>>,
) -> Option<String> {
    if let Some(input) = input.and_then(|values| values.get("token")) {
        return Some(input.clone());
    }
    request
        .target
        .split_once('?')
        .and_then(|(_, query)| parse_urlencoded(query).ok())
        .and_then(|values| values.get("token").cloned())
}

fn setup_web_html(state: &SetupWebState) -> String {
    let directory = &state.directory;
    let env_status = if directory.join(".env").is_file() {
        "bereit"
    } else {
        "nicht angelegt"
    };
    let compose_status = if directory.join("docker-compose.mariadb.yml").is_file() {
        match detect_docker_compose() {
            Some(command) => format!("{} available", command.label()),
            None => docker_compose_install_hint(),
        }
    } else {
        "kein MariaDB-Compose-Projekt erkannt".into()
    };
    let project_status = if directory.join("main.zyl").is_file() {
        "main.zyl gefunden"
    } else {
        "main.zyl fehlt"
    };
    let message = if state.message.is_empty() {
        String::new()
    } else {
        format!(
            "<section><strong>Status</strong><pre>{}</pre></section>",
            html_escape(&state.message)
        )
    };
    format!(
        "<!doctype html><html lang=\"de\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\"><title>Zelyra Setup</title><style>body{{font-family:system-ui,sans-serif;max-width:800px;margin:3rem auto;padding:0 1rem;color:#17202a;background:#f6f8fa}}main{{background:white;padding:2rem;border-radius:12px;box-shadow:0 4px 24px #0001}}button{{margin:.4rem .4rem .4rem 0;padding:.7rem 1rem;border:0;border-radius:7px;background:#1769aa;color:white;cursor:pointer}}section{{margin:1rem 0;padding:1rem;background:#eef6ff;border-left:4px solid #2675d8}}pre{{white-space:pre-wrap}}</style></head><body><main><h1>Zelyra Setup</h1><p>Lokaler Installationsassistent für <code>{directory}</code>.</p><p><small>Der Server bindet nur an 127.0.0.1. Docker selbst wird nicht mit Root-Rechten installiert.</small></p>{message}<h2>Prüfung</h2><ul><li>{project_status}</li><li>.env: {env_status}</li><li>Compose: {compose_status}</li></ul><h2>Aktionen</h2><form method=\"post\" action=\"/\"><input type=\"hidden\" name=\"token\" value=\"{token}\"><button name=\"action\" value=\"prepare\">Konfiguration vorbereiten</button><button name=\"action\" value=\"database\">MariaDB und Anwendung starten</button><button name=\"action\" value=\"schema\">Datenbankschema einrichten</button><button name=\"action\" value=\"all\">Alles ausführen</button></form><p><small>Fehlt Compose, zeigt dieser Assistent die Installationsanleitung. Im Konsolenbefehl zelyra setup --all kann die Installation nach ausdrücklicher Bestätigung über einen unterstützten Paketmanager gestartet werden. Zugangsdaten werden niemals angezeigt.</small></p></main></body></html>",
        directory = html_escape(&directory.display().to_string()),
        project_status = html_escape(project_status),
        env_status = html_escape(env_status),
        compose_status = html_escape(&compose_status),
        message = message,
        token = html_escape(&state.token),
    )
}

fn setup_web_response(
    state: &Arc<Mutex<SetupWebState>>,
    request: &zelyra_web::Request,
) -> Response {
    let input = if request.method == "POST" {
        match parse_urlencoded(&request.body) {
            Ok(values) => Some(values),
            Err(error) => {
                return Response::html(
                    400,
                    format!(
                        "<h1>400 Bad Request</h1><p>{}</p>",
                        html_escape(&error.message)
                    ),
                )
            }
        }
    } else {
        None
    };
    let Ok(mut state) = state.lock() else {
        return Response::html(500, "<h1>500 Internal Server Error</h1>");
    };
    if setup_web_token(request, input.as_ref()) != Some(state.token.clone()) {
        return Response::html(403, "<h1>403 Forbidden</h1><p>Invalid setup token.</p>");
    }
    if request.method == "POST" {
        let action = input
            .as_ref()
            .and_then(|values| values.get("action"))
            .map(String::as_str)
            .unwrap_or("prepare");
        state.message = match action {
            "prepare" | "database" | "schema" | "all" => setup_action(
                state.directory.to_str().unwrap_or("."),
                action,
                &SetupOptions::default(),
                false,
            )
            .unwrap_or_else(|error| format!("Fehler: {error}")),
            _ => "Fehler: unbekannte Setup-Aktion".into(),
        };
    }
    Response::html(200, setup_web_html(&state))
}

fn setup_web_command(path: &str, port: u16, port_given: bool) -> ExitCode {
    let directory = match setup_directory(path) {
        Ok(directory) => directory,
        Err(error) => {
            eprintln!("error[E-SETUP-001]: {error}");
            return ExitCode::from(1);
        }
    };
    let (port, port_note) = match resolve_host_port(port, port_given, "setup web", true, &[]) {
        Ok(result) => result,
        Err(error) => {
            eprintln!("error[E-SETUP-WEB-001]: {error}");
            return ExitCode::from(2);
        }
    };
    if let Some(note) = port_note {
        println!("note: {note}");
    }
    let Ok(token) = generate_local_secret() else {
        eprintln!("error[E-SETUP-WEB-001]: cannot create a secure setup token");
        return ExitCode::from(1);
    };
    let address = format!("127.0.0.1:{port}");
    let state = Arc::new(Mutex::new(SetupWebState {
        directory: directory.to_path_buf(),
        token: token.clone(),
        message: String::new(),
    }));
    let get_state = Arc::clone(&state);
    let post_state = Arc::clone(&state);
    let routes = vec![
        ApiRoute::new("GET", "/", move |request, _| {
            setup_web_response(&get_state, request)
        }),
        ApiRoute::new("POST", "/", move |request, _| {
            setup_web_response(&post_state, request)
        }),
    ];
    println!("Zelyra setup web is running on http://{address}/");
    println!("open: http://{address}/?token={token}");
    println!("stop with Ctrl+C");
    match serve_app(
        WebApp::new(Vec::new(), Vec::new()).with_apis(routes),
        &address,
    ) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!(
                "error[E-SETUP-WEB-002]: cannot start setup web server on {address}: {error}"
            );
            ExitCode::from(1)
        }
    }
}

fn format_doctor_json(path: &str, checks: &[DoctorCheck]) -> String {
    let failed = checks.iter().any(|check| check.status == "fail");
    let warnings = checks.iter().filter(|check| check.status == "warn").count();
    let checks = checks
        .iter()
        .map(|check| {
            serde_json::json!({
                "name": check.name,
                "category": check.category,
                "status": check.status,
                "message": check.message,
            })
        })
        .collect::<Vec<_>>();
    serde_json::json!({
        "version": env!("CARGO_PKG_VERSION"),
        "project": path,
        "status": if failed { "failed" } else { "ready" },
        "warnings": warnings,
        "checks": checks,
    })
    .to_string()
}

fn doctor_database_category(message: &str) -> &'static str {
    let message = message.to_ascii_lowercase();
    if message.contains("access denied")
        || message.contains("authentication failed")
        || message.contains("rejected authentication")
        || message.contains("password authentication failed")
        || message.contains("no pg_hba.conf entry")
    {
        "authentication"
    } else if message.contains("timed out")
        || message.contains("timeout")
        || message.contains("time out")
        || message.contains("query execution was interrupted")
        || message.contains("max_statement_time")
    {
        "timeout"
    } else if message.contains("database_url is not set")
        || message.contains("must use mariadb://")
        || message.contains("must include a database name")
        || message.contains("must include user and host")
        || message.contains("contains an empty user")
        || message.contains("unknown database")
        || (message.contains("database ") && message.contains(" does not exist"))
        || message.contains("configuration is invalid")
    {
        "configuration"
    } else if message.contains("could not start mariadb")
        || message.contains("could not start psql")
        || message.contains("could not start sqlite")
        || message.contains("no such file or directory")
        || message.contains("client is unavailable")
    {
        "tooling"
    } else if message.contains("could not connect")
        || message.contains("can't connect")
        || message.contains("cannot connect")
        || message.contains("connection refused")
        || message.contains("connection reset")
        || message.contains("server has gone away")
        || message.contains("certificate")
        || message.contains("tls")
        || message.contains("ssl")
    {
        "connectivity"
    } else {
        "schema"
    }
}

fn doctor_database_failure_message(category: &str) -> &'static str {
    match category {
        "authentication" => "database rejected authentication; check the configured user and grants",
        "timeout" => "database check timed out; check server responsiveness and configured timeouts",
        "configuration" => "database configuration is invalid or the configured database is unavailable",
        "tooling" => "database client is unavailable; install the client required by this backend",
        "connectivity" => "could not connect securely to the database; check host, port, TLS, and server status",
        _ => "could not inspect the database schema; check schema compatibility and metadata permissions",
    }
}

fn doctor_command(mut args: impl Iterator<Item = String>) -> ExitCode {
    let mut path = "main.zyl".to_owned();
    let mut path_given = false;
    let mut port = DEFAULT_WEB_PORT;
    let mut env_file = None;
    let mut json = false;
    while let Some(argument) = args.next() {
        if argument == "--json" {
            json = true;
        } else if argument == "--port" {
            let Some(value) = args.next() else {
                usage();
                return ExitCode::from(2);
            };
            port = match parse_web_port(&value) {
                Ok(port) => port,
                Err(error) => {
                    eprintln!("error[E-DOCTOR-001]: {error}");
                    return ExitCode::from(2);
                }
            };
        } else if argument == "--env-file" {
            let Some(value) = args.next() else {
                usage();
                return ExitCode::from(2);
            };
            env_file = Some(value);
        } else if argument.starts_with('-') || path_given {
            usage();
            return ExitCode::from(2);
        } else {
            path = argument;
            path_given = true;
        }
    }

    env_file = doctor_environment_file(&path, env_file);

    let mut checks = Vec::new();
    let program = if fs::metadata(&path).is_ok() {
        checks.push(DoctorCheck {
            name: "project_file",
            category: "configuration",
            status: "pass",
            message: format!("{path} exists"),
        });
        match validate(&path) {
            Ok(program) => {
                checks.push(DoctorCheck {
                    name: "static_checks",
                    category: "project",
                    status: "pass",
                    message: "source, types, APIs, SQL, and forms are valid".into(),
                });
                Some(program)
            }
            Err(()) => {
                checks.push(DoctorCheck {
                    name: "static_checks",
                    category: "project",
                    status: "fail",
                    message: "see diagnostics above".into(),
                });
                None
            }
        }
    } else {
        checks.push(DoctorCheck {
            name: "project_file",
            category: "configuration",
            status: "fail",
            message: format!("`{path}` does not exist"),
        });
        None
    };

    let file_database_url = if let Some(env_file) = env_file.as_deref() {
        let database_name = program
            .as_ref()
            .and_then(|program| program.databases.first())
            .map(|database| database.name.as_str());
        match database_url_from_env_file(env_file, database_name) {
            Ok(Some((url, key))) => {
                checks.push(DoctorCheck {
                    name: "env_file",
                    category: "configuration",
                    status: "pass",
                    message: format!("loaded {key} from {env_file} without exposing credentials"),
                });
                Some(url)
            }
            Ok(None) => {
                let expected_key = database_name
                    .map(database_url_environment_name)
                    .unwrap_or_else(|| "DATABASE_URL".to_owned());
                checks.push(DoctorCheck {
                    name: "env_file",
                    category: "configuration",
                    status: "warn",
                    message: format!("{env_file} does not define {expected_key} or DATABASE_URL"),
                });
                None
            }
            Err(error) => {
                checks.push(DoctorCheck {
                    name: "env_file",
                    category: "configuration",
                    status: "fail",
                    message: error,
                });
                None
            }
        }
    } else {
        None
    };

    match Command::new("cargo").arg("--version").output() {
        Ok(output) if output.status.success() => checks.push(DoctorCheck {
            name: "rust_toolchain",
            category: "tooling",
            status: "pass",
            message: String::from_utf8_lossy(&output.stdout).trim().to_owned(),
        }),
        _ => checks.push(DoctorCheck {
            name: "rust_toolchain",
            category: "tooling",
            status: "warn",
            message: "cargo is unavailable".into(),
        }),
    }

    if let Some(program) = &program {
        match build_schema(program) {
            Ok(schema) => {
                let backend = schema.backend();
                match database_url_from_program(program).or(file_database_url) {
                    Some(url) => match inspect_for_backend(backend, &url) {
                        Ok(current) => checks.push(DoctorCheck {
                            name: "database",
                            category: "schema",
                            status: "pass",
                            message: format!(
                                "{}: {}",
                                backend.name(),
                                current.summary().replace('\n', ", ")
                            ),
                        }),
                        Err(error) => {
                            let category = doctor_database_category(&error.message);
                            checks.push(DoctorCheck {
                                name: "database",
                                category,
                                status: "fail",
                                message: format!(
                                    "{}: {}",
                                    backend.name(),
                                    doctor_database_failure_message(category)
                                ),
                            });
                        }
                    },
                    None => checks.push(DoctorCheck {
                        name: "database",
                        category: "configuration",
                        status: "warn",
                        message: format!("{}: DATABASE_URL is not set", backend.name()),
                    }),
                }
            }
            Err(errors) => checks.push(DoctorCheck {
                name: "schema",
                category: "schema",
                status: "fail",
                message: errors
                    .iter()
                    .map(|error| error.message.as_str())
                    .collect::<Vec<_>>()
                    .join("; "),
            }),
        }
    }

    checks.push(docker_compose_check());

    checks.push(doctor_web_port_check(port));

    let failed = checks.iter().any(|check| check.status == "fail");
    if json {
        println!("{}", format_doctor_json(&path, &checks));
    } else {
        println!("Zelyra doctor {}", env!("CARGO_PKG_VERSION"));
        for check in &checks {
            let label = match check.status {
                "pass" => "PASS",
                "warn" => "WARN",
                _ => "FAIL",
            };
            println!("  [{label}] {}: {}", check.name, check.message);
        }
        let warnings = checks.iter().filter(|check| check.status == "warn").count();
        println!(
            "Doctor result: {} ({warnings} warning(s))",
            if failed { "failed" } else { "ready" }
        );
    }
    if failed {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}

fn doctor_environment_file(source_path: &str, requested: Option<String>) -> Option<String> {
    if requested.is_some() {
        return requested;
    }
    let source_path = std::path::Path::new(source_path);
    let project_directory = source_path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| std::path::Path::new("."));
    let default_env_file = project_directory.join(".env");
    default_env_file
        .is_file()
        .then(|| default_env_file.to_string_lossy().into_owned())
}

fn doc_command(mut args: impl Iterator<Item = String>) -> ExitCode {
    let Some(path) = args.next() else {
        usage();
        return ExitCode::from(2);
    };
    let format = match args.next() {
        None => "openapi",
        Some(flag) if flag == "--openapi" => "openapi",
        Some(flag) if flag == "--typescript" => "typescript",
        Some(flag) if flag == "--states" => "states",
        Some(flag) if flag == "--workflows" => "workflows",
        Some(_) => {
            usage();
            return ExitCode::from(2);
        }
    };
    if args.next().is_some() {
        usage();
        return ExitCode::from(2);
    }
    let program = match load_project(&path) {
        Ok(project) => project.program,
        Err(()) => return ExitCode::from(1),
    };
    if format == "typescript" {
        println!("{}", docs::format_typescript_client(&program));
    } else if format == "states" {
        println!("{}", docs::format_state_diagrams(&program));
    } else if format == "workflows" {
        println!("{}", docs::format_workflow_diagrams(&program));
    } else {
        println!("{}", docs::format_openapi(&program));
    }
    ExitCode::SUCCESS
}

fn singular_type_name(table: &str) -> Option<String> {
    let singular = if let Some(stem) = table.strip_suffix("ies") {
        format!("{stem}y")
    } else if let Some(stem) = table.strip_suffix('s') {
        stem.to_owned()
    } else {
        table.to_owned()
    };
    let mut chars = singular.chars();
    let first = chars.next()?.to_ascii_uppercase();
    Some(std::iter::once(first).chain(chars).collect())
}

fn format_verification_result(path: &str, source: &str, result: &VerificationResult) -> String {
    let (source_path, source_text) = verification_source(path, source, result.span);
    let (end_line, end_column) = source_position(&source_text, result.span.end);
    let header = format!(
        "{} [{}]: {}.{}[{}] ({}:{}:{}-{}:{})\n  = {}",
        result.status,
        result.status.code(),
        result.function,
        result.kind,
        result.index,
        source_path,
        result.span.line,
        result.span.column,
        end_line,
        end_column,
        result.message
    );
    match format_source_excerpt(&source_text, result.span) {
        Some(excerpt) => {
            let counterexample = result
                .counterexample
                .as_ref()
                .map(|values| format!("\n  = Counterexample: {}", format_counterexample(values)))
                .unwrap_or_default();
            format!("{header}{counterexample}\n{excerpt}")
        }
        None => match &result.counterexample {
            Some(values) => format!(
                "{header}\n  = Counterexample: {}",
                format_counterexample(values)
            ),
            None => header,
        },
    }
}

fn format_verification_json(path: &str, source: &str, results: &[VerificationResult]) -> String {
    let entries = results
        .iter()
        .map(|result| {
            let (source_path, source_text) = verification_source(path, source, result.span);
            let (end_line, end_column) = source_position(&source_text, result.span.end);
            let counterexample = result
                .counterexample
                .as_ref()
                .map(|values| format_counterexample_json(values))
                .unwrap_or_else(|| "null".into());
            format!(
                "{{\"status\":\"{}\",\"evidence_class\":\"{}\",\"code\":\"{}\",\"message\":\"{}\",\"function\":\"{}\",\"kind\":\"{}\",\"index\":{},\"counterexample\":{},\"location\":{{\"file\":\"{}\",\"start\":{{\"line\":{},\"column\":{}}},\"end\":{{\"line\":{},\"column\":{}}}}}}}",
                result.status,
                result.evidence_class().as_str(),
                result.status.code(),
                json_escape(&result.message),
                json_escape(&result.function),
                result.kind,
                result.index,
                counterexample,
                json_escape(&source_path),
                result.span.line,
                result.span.column,
                end_line,
                end_column
            )
        })
        .collect::<Vec<_>>();
    format!("[{}]", entries.join(","))
}

fn verification_source(path: &str, source: &str, span: zelyra_ast::Span) -> (String, String) {
    if span.source_id == 0 {
        return (path.into(), source.into());
    }
    PROJECT_SOURCES.with(|sources| {
        sources
            .borrow()
            .get(span.source_id as usize)
            .map(|source| (source.path.clone(), source.text.clone()))
            .unwrap_or_else(|| (path.into(), source.into()))
    })
}

fn format_counterexample(values: &[(String, i64)]) -> String {
    values
        .iter()
        .map(|(name, value)| format!("{name} = {value}"))
        .collect::<Vec<_>>()
        .join(", ")
}

fn format_counterexample_json(values: &[(String, i64)]) -> String {
    let entries = values
        .iter()
        .map(|(name, value)| format!("\"{}\":{}", json_escape(name), value))
        .collect::<Vec<_>>();
    format!("{{{}}}", entries.join(","))
}

fn json_escape(value: &str) -> String {
    value
        .chars()
        .flat_map(|character| match character {
            '"' => "\\\"".chars().collect::<Vec<_>>(),
            '\\' => "\\\\".chars().collect::<Vec<_>>(),
            '\n' => "\\n".chars().collect::<Vec<_>>(),
            '\r' => "\\r".chars().collect::<Vec<_>>(),
            '\t' => "\\t".chars().collect::<Vec<_>>(),
            character if character.is_control() => {
                format!("\\u{:04x}", character as u32).chars().collect()
            }
            character => vec![character],
        })
        .collect()
}

fn format_source_excerpt(source: &str, span: zelyra_ast::Span) -> Option<String> {
    let source_line = source
        .split('\n')
        .nth(span.line.checked_sub(1)?)?
        .trim_end_matches('\r');
    let start = span.column.checked_sub(1)?.min(source_line.len());
    let (end_line, end_column) = source_position(source, span.end);
    let width = if end_line == span.line {
        end_column
            .saturating_sub(span.column)
            .max(1)
            .min(source_line.len().saturating_sub(start).max(1))
    } else {
        source_line.len().saturating_sub(start).max(1)
    };
    let line_number = span.line.to_string();
    let padding = " ".repeat(line_number.len());
    let marker = format!("{}{}", " ".repeat(start), "^".repeat(width));
    Some(format!(
        "  {padding} |\n  {line_number} | {source_line}\n  {padding} | {marker}"
    ))
}

fn source_position(source: &str, offset: usize) -> (usize, usize) {
    let mut line = 1;
    let mut column = 1;
    let end = offset.min(source.len());
    for byte in &source.as_bytes()[..end] {
        if *byte == b'\n' {
            line += 1;
            column = 1;
        } else {
            column += 1;
        }
    }
    (line, column)
}

fn validate_capabilities(path: &str, program: &zelyra_ast::Program) -> Result<(), ()> {
    let grants = match project_capability_grants(path) {
        Ok(grants) => grants,
        Err(error) => {
            diagnostic(path, "E-CAP-002", &error, 1, 1);
            return Err(());
        }
    };
    if let Err(errors) = check_capabilities_with_grants(program, grants.as_ref()) {
        for error in errors {
            diagnostic_with_span(path, "E-CAP-001", &error.message, error.span);
        }
        return Err(());
    }
    if grants
        .as_ref()
        .is_some_and(|grants| !grants.contains("Database"))
        && program.pages.iter().any(|page| !page.data.is_empty())
    {
        if let Some(data) = program.pages.iter().flat_map(|page| &page.data).next() {
            diagnostic(
                path,
                "E-CAP-001",
                "page data loading requires the `Database` capability",
                data.span.line,
                data.span.column,
            );
        }
        return Err(());
    }
    Ok(())
}

fn project_config_path(path: &str) -> Result<Option<PathBuf>, String> {
    let source_path =
        fs::canonicalize(path).map_err(|error| format!("cannot locate source: {error}"))?;
    let mut directory = source_path
        .parent()
        .ok_or_else(|| "source has no parent directory".to_owned())?;
    Ok(loop {
        let candidate = directory.join("zelyra.toml");
        if candidate.is_file() {
            break Some(candidate);
        }
        let Some(parent) = directory.parent() else {
            break None;
        };
        if parent == directory {
            break None;
        }
        directory = parent;
    })
}

const PROJECT_FEATURES: [&str; 5] = ["web", "api", "crud", "auth", "audit"];

#[derive(Clone, Debug, PartialEq, Eq)]
struct FeatureSetting {
    enabled: bool,
    source: String,
}

type ProjectFeatures = BTreeMap<String, FeatureSetting>;

fn parse_bool_setting(value: &str, setting: &str) -> Result<bool, String> {
    match value.trim().trim_matches('"') {
        "true" => Ok(true),
        "false" => Ok(false),
        value => Err(format!(
            "feature setting `{setting}` must be true or false, found `{value}`"
        )),
    }
}

fn parse_feature_section(contents: &str) -> Result<BTreeMap<String, bool>, String> {
    let mut values = BTreeMap::new();
    let mut in_features = false;
    for (line_index, raw_line) in contents.lines().enumerate() {
        let line = raw_line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            in_features = line == "[features]";
            continue;
        }
        if !in_features {
            continue;
        }
        let Some((raw_key, raw_value)) = line.split_once('=') else {
            return Err(format!(
                "invalid feature setting on line {}",
                line_index + 1
            ));
        };
        let key = raw_key.trim().to_ascii_lowercase();
        if !PROJECT_FEATURES.contains(&key.as_str()) {
            return Err(format!("unknown feature setting `{key}`"));
        }
        if values.contains_key(&key) {
            return Err(format!(
                "feature setting `{key}` is configured more than once"
            ));
        }
        values.insert(key.clone(), parse_bool_setting(raw_value, &key)?);
    }
    Ok(values)
}

fn parse_env_feature_overrides(contents: &str) -> Result<BTreeMap<String, bool>, String> {
    let mut values = BTreeMap::new();
    for (line_index, raw_line) in contents.lines().enumerate() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line = line.strip_prefix("export ").unwrap_or(line);
        let Some((raw_key, raw_value)) = line.split_once('=') else {
            continue;
        };
        let key = raw_key.trim();
        let Some(feature) = key.strip_prefix("ZELYRA_FEATURE_") else {
            continue;
        };
        let feature = feature.to_ascii_lowercase();
        if !PROJECT_FEATURES.contains(&feature.as_str()) {
            return Err(format!(
                "unknown ZELYRA_FEATURE_ setting `{}` on line {}",
                feature,
                line_index + 1
            ));
        }
        if values.contains_key(&feature) {
            return Err(format!(
                "environment feature `{feature}` is configured more than once"
            ));
        }
        values.insert(
            feature.clone(),
            parse_bool_setting(
                raw_value.split('#').next().unwrap_or(raw_value),
                &format!("ZELYRA_FEATURE_{}", feature.to_ascii_uppercase()),
            )?,
        );
    }
    Ok(values)
}

fn feature_defaults() -> ProjectFeatures {
    PROJECT_FEATURES
        .into_iter()
        .map(|feature| {
            (
                feature.to_owned(),
                FeatureSetting {
                    enabled: true,
                    source: "default".into(),
                },
            )
        })
        .collect()
}

fn apply_feature_values(
    features: &mut ProjectFeatures,
    values: BTreeMap<String, bool>,
    source: &str,
) {
    for (feature, enabled) in values {
        if let Some(setting) = features.get_mut(&feature) {
            setting.enabled = enabled;
            setting.source = source.to_owned();
        }
    }
}

fn project_features(path: &str) -> Result<ProjectFeatures, String> {
    let mut features = feature_defaults();
    let config_path = project_config_path(path)?;
    if let Some(config_path) = &config_path {
        let contents = fs::read_to_string(config_path)
            .map_err(|error| format!("cannot read {}: {error}", config_path.display()))?;
        apply_feature_values(
            &mut features,
            parse_feature_section(&contents)?,
            "zelyra.toml",
        );

        let env_path = config_path
            .parent()
            .ok_or_else(|| "project configuration has no parent directory".to_owned())?
            .join(".env");
        if env_path.is_file() {
            let env_contents = fs::read_to_string(&env_path)
                .map_err(|error| format!("cannot read {}: {error}", env_path.display()))?;
            apply_feature_values(
                &mut features,
                parse_env_feature_overrides(&env_contents)?,
                ".env",
            );
        }
    }
    for feature in PROJECT_FEATURES {
        let variable = format!("ZELYRA_FEATURE_{}", feature.to_ascii_uppercase());
        if let Ok(value) = env::var(&variable) {
            let mut override_value = BTreeMap::new();
            override_value.insert(feature.to_owned(), parse_bool_setting(&value, &variable)?);
            apply_feature_values(&mut features, override_value, "environment");
        }
    }
    Ok(features)
}

const LANGUAGE_COMPATIBILITY_LINE: &str = "0.1";

fn project_language_line(path: &str) -> Result<Option<String>, String> {
    let Some(config_path) = project_config_path(path)? else {
        return Ok(None);
    };
    let contents = fs::read_to_string(&config_path)
        .map_err(|error| format!("cannot read {}: {error}", config_path.display()))?;
    let mut in_project = false;
    let mut language_line = None;
    for (line_index, raw_line) in contents.lines().enumerate() {
        let line = strip_toml_comment(raw_line).trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            in_project = line == "[project]";
            continue;
        }
        if !in_project {
            continue;
        }
        let Some((key, raw_value)) = line.split_once('=') else {
            continue;
        };
        if key.trim() != "zelyra" {
            continue;
        }
        if language_line.is_some() {
            return Err(format!(
                "language compatibility line is configured more than once on line {}",
                line_index + 1
            ));
        }
        let value = raw_value.trim();
        let Some(value) = value
            .strip_prefix('"')
            .and_then(|value| value.strip_suffix('"'))
            .or_else(|| {
                raw_value
                    .trim()
                    .strip_prefix('\'')
                    .and_then(|value| value.strip_suffix('\''))
            })
        else {
            return Err(format!(
                "language compatibility line on line {} must be a quoted string",
                line_index + 1
            ));
        };
        language_line = Some(value.to_owned());
    }
    Ok(language_line)
}

fn strip_toml_comment(line: &str) -> &str {
    let mut quote = None;
    let mut escaped = false;
    for (index, character) in line.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match (quote, character) {
            (Some('"'), '\\') => escaped = true,
            (Some(current), value) if current == value => quote = None,
            (None, '"' | '\'') => quote = Some(character),
            (None, '#') => return &line[..index],
            _ => {}
        }
    }
    line
}

fn validate_language_compatibility(path: &str) -> Result<(), String> {
    let language_line = project_language_line(path)?.unwrap_or_else(|| {
        // Projects predating the explicit declaration continue on the original line.
        LANGUAGE_COMPATIBILITY_LINE.to_owned()
    });
    if language_line == LANGUAGE_COMPATIBILITY_LINE {
        Ok(())
    } else {
        Err(format!(
            "project requests language compatibility line `{language_line}`, but this compiler supports `{LANGUAGE_COMPATIBILITY_LINE}`"
        ))
    }
}

fn feature_enabled(features: &ProjectFeatures, feature: &str) -> bool {
    features.get(feature).is_none_or(|setting| setting.enabled)
}

fn validate_project_features(path: &str, program: &zelyra_ast::Program) -> Result<(), ()> {
    if let Err(error) = validate_language_compatibility(path) {
        diagnostic(path, "E-LANG-001", &error, 1, 1);
        return Err(());
    }
    if project_uses_reserved_health_route(program) {
        diagnostic(
            path,
            "E-WEB-005",
            "route conflicts with reserved Zelyra system endpoints `/__zelyra/health/live` or `/__zelyra/metrics`",
            1,
            1,
        );
        return Err(());
    }
    if project_uses_reserved_schedule_probe_route(program) {
        diagnostic(
            path,
            "E-WEB-005",
            &format!(
                "route `{}` is reserved for authenticated scheduler probes",
                zelyra_web::SCHEDULE_PROBE_PATH
            ),
            1,
            1,
        );
        return Err(());
    }
    let features = match project_features(path) {
        Ok(features) => features,
        Err(error) => {
            diagnostic(path, "E-FEATURE-002", &error, 1, 1);
            return Err(());
        }
    };
    let public_calendar_booking = match calendar_public_booking::project_enabled(path) {
        Ok(enabled) => enabled,
        Err(error) => {
            diagnostic(path, "E-CALENDAR-005", &error, 1, 1);
            return Err(());
        }
    };
    let public_calendar_cancellation = match calendar_public_booking::cancellation_enabled(path) {
        Ok(enabled) => enabled,
        Err(error) => {
            diagnostic(path, "E-CALENDAR-005", &error, 1, 1);
            return Err(());
        }
    };
    if public_calendar_cancellation
        && (!feature_enabled(&features, "api") || !feature_enabled(&features, "web"))
    {
        diagnostic(
            path,
            "E-FEATURE-001",
            "public calendar cancellation requires the API and web features",
            1,
            1,
        );
        return Err(());
    }
    if public_calendar_cancellation && !calendar_public_booking::compatible_cancellation(program) {
        diagnostic(
            path,
            "E-CALENDAR-005",
            "public cancellation requires the native cancellation token table and handler contract",
            1,
            1,
        );
        return Err(());
    }
    if public_calendar_cancellation
        && project_uses_reserved_route(program, calendar_public_booking::CANCEL_PATH)
    {
        diagnostic(
            path,
            "E-WEB-005",
            "route conflicts with the enabled public calendar cancellation endpoint",
            1,
            1,
        );
        return Err(());
    }
    let public_calendar_rescheduling = match calendar_public_booking::rescheduling_enabled(path) {
        Ok(enabled) => enabled,
        Err(error) => {
            diagnostic(path, "E-CALENDAR-005", &error, 1, 1);
            return Err(());
        }
    };
    if public_calendar_rescheduling
        && (!feature_enabled(&features, "api") || !feature_enabled(&features, "web"))
    {
        diagnostic(
            path,
            "E-FEATURE-001",
            "public calendar rescheduling requires the API and web features",
            1,
            1,
        );
        return Err(());
    }
    if public_calendar_rescheduling && !calendar_public_booking::compatible_rescheduling(program) {
        diagnostic(
            path,
            "E-CALENDAR-005",
            "public rescheduling requires the native rescheduling token table and handler contract",
            1,
            1,
        );
        return Err(());
    }
    if public_calendar_rescheduling
        && project_uses_reserved_route(program, calendar_public_booking::RESCHEDULE_PATH)
    {
        diagnostic(
            path,
            "E-WEB-005",
            "route conflicts with the enabled public calendar rescheduling endpoint",
            1,
            1,
        );
        return Err(());
    }
    let public_calendar_feed = match calendar_public_booking::feed_enabled(path) {
        Ok(enabled) => enabled,
        Err(error) => {
            diagnostic(path, "E-CALENDAR-005", &error, 1, 1);
            return Err(());
        }
    };
    if public_calendar_feed
        && (!feature_enabled(&features, "api") || !feature_enabled(&features, "web"))
    {
        diagnostic(
            path,
            "E-FEATURE-001",
            "public calendar feed requires the API and web features",
            1,
            1,
        );
        return Err(());
    }
    if public_calendar_feed && !calendar_public_booking::compatible_feed(program) {
        diagnostic(
            path,
            "E-CALENDAR-005",
            "public feed requires the native feed token table and handler contract",
            1,
            1,
        );
        return Err(());
    }
    if public_calendar_feed
        && project_uses_reserved_route(program, calendar_public_booking::FEED_PATH)
    {
        diagnostic(
            path,
            "E-WEB-005",
            "route conflicts with the enabled public calendar feed endpoint",
            1,
            1,
        );
        return Err(());
    }
    if public_calendar_booking
        && (!feature_enabled(&features, "api") || !feature_enabled(&features, "web"))
    {
        diagnostic(
            path,
            "E-FEATURE-001",
            "public calendar booking requires the API and web features",
            1,
            1,
        );
        return Err(());
    }
    if public_calendar_booking && !calendar_public_booking::compatible_program(program) {
        diagnostic(
            path,
            "E-CALENDAR-005",
            "public booking requires the native booking token table and handler contract",
            1,
            1,
        );
        return Err(());
    }
    if public_calendar_booking
        && (project_uses_reserved_route(program, calendar_public_booking::PATH)
            || project_uses_reserved_route(program, calendar_public_booking::SLOTS_PATH))
    {
        diagnostic(
            path,
            "E-WEB-005",
            "route conflicts with the enabled public calendar booking or slot endpoint",
            1,
            1,
        );
        return Err(());
    }
    if (public_calendar_booking || public_calendar_cancellation || public_calendar_rescheduling)
        && (project_uses_reserved_route(program, calendar_public_booking::PUBLIC_UI_PATH)
            || project_uses_reserved_route(program, calendar_public_booking::PUBLIC_UI_SCRIPT_PATH))
    {
        diagnostic(
            path,
            "E-WEB-005",
            "route conflicts with the enabled public calendar interaction page or script",
            1,
            1,
        );
        return Err(());
    }
    if calendar_admin::compatible_program(program)
        && !program.auth.is_empty()
        && [
            calendar_admin::MANAGE_UI_PATH,
            calendar_admin::MANAGE_UI_SCRIPT_PATH,
            calendar_admin::MANAGE_SCHEDULE_PATH,
            calendar_admin::MANAGE_TOKENS_UI_PATH,
            calendar_admin::MANAGE_TOKENS_SCRIPT_PATH,
            calendar_admin::MANAGE_TOKENS_PATH,
        ]
        .iter()
        .any(|reserved| project_uses_reserved_route(program, reserved))
    {
        diagnostic(
            path,
            "E-CALENDAR-006",
            "route conflicts with authenticated calendar schedule or token administration",
            1,
            1,
        );
        return Err(());
    }
    let web_used = !program.pages.is_empty()
        || !program.forms.is_empty()
        || !program.tableviews.is_empty()
        || !program.cruds.is_empty()
        || !program.apis.is_empty()
        || !program.auth.is_empty();
    if !feature_enabled(&features, "web") && web_used {
        diagnostic(
            path,
            "E-FEATURE-001",
            "the `web` feature is disabled, but this program declares web resources",
            1,
            1,
        );
        return Err(());
    }
    if !feature_enabled(&features, "api") && !program.apis.is_empty() {
        diagnostic(
            path,
            "E-FEATURE-001",
            "the `api` feature is disabled, but this program declares an API",
            1,
            1,
        );
        return Err(());
    }
    if !feature_enabled(&features, "crud") && !program.cruds.is_empty() {
        diagnostic(
            path,
            "E-FEATURE-001",
            "the `crud` feature is disabled, but this program declares CRUD resources",
            1,
            1,
        );
        return Err(());
    }
    if !feature_enabled(&features, "auth") && !program.auth.is_empty() {
        diagnostic(
            path,
            "E-FEATURE-001",
            "the `auth` feature is disabled, but this program declares authentication",
            1,
            1,
        );
        return Err(());
    }
    if !feature_enabled(&features, "audit")
        && program
            .auth
            .iter()
            .any(|auth| auth.audit_table.is_some() || auth.audit_chain)
    {
        diagnostic(
            path,
            "E-FEATURE-001",
            "the `audit` feature is disabled, but audit logging is configured",
            1,
            1,
        );
        return Err(());
    }
    Ok(())
}

fn database_runtime_capability_granted(grants: Option<&HashSet<String>>) -> bool {
    grants.is_none_or(|grants| {
        grants.contains("Database")
            || grants.contains("Database(read)")
            || grants.contains("Database(write)")
    })
}

fn project_capability_grants(path: &str) -> Result<Option<HashSet<String>>, String> {
    let Some(config_path) = project_config_path(path)? else {
        return Ok(None);
    };
    let contents = fs::read_to_string(&config_path)
        .map_err(|error| format!("cannot read {}: {error}", config_path.display()))?;
    let mut grants = HashSet::new();
    let mut seen = HashSet::new();
    let mut in_capabilities = false;
    for (line_index, raw_line) in contents.lines().enumerate() {
        let line = raw_line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            in_capabilities = line == "[capabilities]";
            continue;
        }
        if !in_capabilities {
            continue;
        }
        let Some((raw_key, raw_value)) = line.split_once('=') else {
            return Err(format!(
                "invalid capability setting on line {}",
                line_index + 1
            ));
        };
        let key = raw_key.trim().to_ascii_lowercase();
        let capability = match key.as_str() {
            "database_read" => "Database(read)",
            "database_write" => "Database(write)",
            _ => KNOWN_CAPABILITIES
                .iter()
                .copied()
                .find(|capability| capability.to_ascii_lowercase() == key)
                .ok_or_else(|| format!("unknown capability setting `{key}`"))?,
        };
        if !seen.insert(capability) {
            return Err(format!("capability `{key}` is configured more than once"));
        }
        match raw_value.trim() {
            "true" => {
                grants.insert(capability.to_owned());
            }
            "false" => {}
            value => {
                return Err(format!(
                    "capability `{key}` must be true or false, found `{value}`"
                ));
            }
        }
    }
    Ok(Some(grants))
}

fn parse_string_array(value: &str) -> Result<Vec<String>, String> {
    let value = value.trim();
    if !value.starts_with('[') || !value.ends_with(']') {
        return Err("value must be a TOML string array".into());
    }
    let inner = value[1..value.len() - 1].trim();
    if inner.is_empty() {
        return Ok(Vec::new());
    }
    inner
        .split(',')
        .map(|item| {
            let item = item.trim();
            let Some(item) = item
                .strip_prefix('"')
                .and_then(|item| item.strip_suffix('"'))
            else {
                return Err("string arrays must contain quoted strings".into());
            };
            Ok(item.replace("\\\\", "\\").replace("\\\"", "\""))
        })
        .collect()
}

fn project_filesystem_policy(path: &str) -> Result<Option<FileSystemPolicy>, String> {
    let Some(config_path) = project_config_path(path)? else {
        return Ok(None);
    };
    let contents = fs::read_to_string(&config_path)
        .map_err(|error| format!("cannot read {}: {error}", config_path.display()))?;
    let mut read_roots = None;
    let mut write_roots = None;
    let mut seen = HashSet::new();
    let mut in_filesystem = false;
    for (line_index, raw_line) in contents.lines().enumerate() {
        let line = raw_line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            in_filesystem = line == "[filesystem]";
            continue;
        }
        if !in_filesystem {
            continue;
        }
        let Some((raw_key, raw_value)) = line.split_once('=') else {
            return Err(format!(
                "invalid filesystem setting on line {}",
                line_index + 1
            ));
        };
        let key = raw_key.trim();
        if !seen.insert(key) {
            return Err(format!(
                "filesystem setting {key} is configured more than once"
            ));
        }
        match key {
            "read_roots" => read_roots = Some(parse_string_array(raw_value)?),
            "write_roots" => write_roots = Some(parse_string_array(raw_value)?),
            _ => return Err(format!("unknown filesystem setting {key}")),
        }
    }
    let base_dir = config_path
        .parent()
        .ok_or_else(|| "project configuration has no parent directory".to_owned())?
        .to_path_buf();
    let canonical_root = |root: &str| {
        let candidate = if PathBuf::from(root).is_absolute() {
            PathBuf::from(root)
        } else {
            base_dir.join(root)
        };
        let canonical = fs::canonicalize(&candidate).map_err(|error| {
            format!(
                "filesystem root {} is not accessible: {error}",
                candidate.display()
            )
        })?;
        if !canonical.is_dir() {
            return Err(format!(
                "filesystem root {} is not a directory",
                candidate.display()
            ));
        }
        Ok(canonical)
    };
    let read_roots = read_roots
        .unwrap_or_else(|| vec![".".into()])
        .iter()
        .map(String::as_str)
        .map(canonical_root)
        .collect::<Result<Vec<_>, _>>()?;
    let write_roots = write_roots
        .unwrap_or_default()
        .iter()
        .map(String::as_str)
        .map(canonical_root)
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Some(FileSystemPolicy {
        base_dir,
        read_roots,
        write_roots,
    }))
}

fn project_network_policy(path: &str) -> Result<Option<NetworkPolicy>, String> {
    let Some(config_path) = project_config_path(path)? else {
        return Ok(None);
    };
    let contents = fs::read_to_string(&config_path)
        .map_err(|error| format!("cannot read {}: {error}", config_path.display()))?;
    let mut allowed_hosts = None;
    let mut timeout_ms = 5_000;
    let mut max_response_bytes = 1_048_576;
    let mut seen = HashSet::new();
    let mut in_network = false;
    for (line_index, raw_line) in contents.lines().enumerate() {
        let line = raw_line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            in_network = line == "[network]";
            continue;
        }
        if !in_network {
            continue;
        }
        let Some((raw_key, raw_value)) = line.split_once('=') else {
            return Err(format!(
                "invalid network setting on line {}",
                line_index + 1
            ));
        };
        let key = raw_key.trim();
        if !seen.insert(key) {
            return Err(format!(
                "network setting {key} is configured more than once"
            ));
        }
        match key {
            "allowed_hosts" => allowed_hosts = Some(parse_string_array(raw_value)?),
            "timeout_ms" => {
                timeout_ms = raw_value.trim().parse().map_err(|_| {
                    "network setting timeout_ms must be a positive integer".to_owned()
                })?;
                if timeout_ms == 0 {
                    return Err("network setting timeout_ms must be positive".into());
                }
            }
            "max_response_bytes" => {
                max_response_bytes = raw_value.trim().parse().map_err(|_| {
                    "network setting max_response_bytes must be a positive integer".to_owned()
                })?;
                if max_response_bytes == 0 {
                    return Err("network setting max_response_bytes must be positive".into());
                }
            }
            _ => return Err(format!("unknown network setting {key}")),
        }
    }
    let allowed_hosts = allowed_hosts.unwrap_or_default();
    if allowed_hosts.iter().any(|host| host == "*") && allowed_hosts.len() != 1 {
        return Err("network allowed_hosts wildcard must be the sole entry".into());
    }
    Ok(Some(NetworkPolicy {
        allowed_hosts,
        timeout_ms,
        max_response_bytes,
    }))
}

fn project_runtime_policy(path: &str) -> Result<Option<RuntimePolicy>, String> {
    let filesystem = project_filesystem_policy(path)?;
    let network = project_network_policy(path)?;
    let process = project_process_policy(path)?;
    let mail = project_mail_policy(path)?;
    let limits = project_runtime_limits(path)?;
    let step_budget = limits.max_steps;
    let max_stack_depth = limits.max_stack_depth;
    let sources = PROJECT_SOURCES.with(|sources| sources.borrow().clone());
    let package_settings = module_settings::resolve_runtime_settings(path, &sources)?;
    if filesystem.is_none()
        && network.is_none()
        && process.is_none()
        && mail.is_none()
        && step_budget.is_none()
        && max_stack_depth.is_none()
        && package_settings.is_none()
    {
        Ok(None)
    } else {
        Ok(Some(RuntimePolicy {
            filesystem,
            network,
            process,
            mail,
            step_budget,
            max_stack_depth,
            package_settings,
        }))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct ProjectRuntimeLimits {
    max_steps: Option<usize>,
    max_stack_depth: Option<usize>,
    scheduler_job_timeout_seconds: Option<u64>,
}

fn project_runtime_limits(path: &str) -> Result<ProjectRuntimeLimits, String> {
    let Some(config_path) = project_config_path(path)? else {
        return Ok(ProjectRuntimeLimits::default());
    };
    let contents = fs::read_to_string(&config_path)
        .map_err(|error| format!("cannot read {}: {error}", config_path.display()))?;
    let mut in_runtime = false;
    let mut max_steps = None;
    let mut max_stack_depth = None;
    let mut scheduler_job_timeout_seconds = None;
    for (line_index, raw_line) in contents.lines().enumerate() {
        let line = raw_line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            in_runtime = line == "[runtime]";
            continue;
        }
        if !in_runtime {
            continue;
        }
        let Some((raw_key, raw_value)) = line.split_once('=') else {
            return Err(format!(
                "invalid runtime setting on line {}",
                line_index + 1
            ));
        };
        let key = raw_key.trim();
        match key {
            "max_stack_depth" => {
                if max_stack_depth.is_some() {
                    return Err(
                        "runtime setting max_stack_depth is configured more than once".into(),
                    );
                }
                let depth = raw_value.trim().parse::<usize>().map_err(|_| {
                    format!("runtime max_stack_depth must be an integer from 1 through {MAX_CONFIGURED_FUNCTION_CALL_DEPTH}")
                })?;
                if !(1..=MAX_CONFIGURED_FUNCTION_CALL_DEPTH).contains(&depth) {
                    return Err(format!("runtime max_stack_depth must be from 1 through {MAX_CONFIGURED_FUNCTION_CALL_DEPTH}"));
                }
                max_stack_depth = Some(depth);
            }
            "max_steps" => {
                if max_steps.is_some() {
                    return Err("runtime setting max_steps is configured more than once".into());
                }
                let steps = raw_value
                    .trim()
                    .parse::<usize>()
                    .ok()
                    .filter(|steps| *steps > 0)
                    .ok_or_else(|| "runtime max_steps must be a positive integer".to_owned())?;
                max_steps = Some(steps);
            }
            "scheduler_job_timeout_seconds" => {
                if scheduler_job_timeout_seconds.is_some() {
                    return Err("runtime setting scheduler_job_timeout_seconds is configured more than once".into());
                }
                let timeout = raw_value
                    .trim()
                    .parse::<u64>()
                    .ok()
                    .filter(|seconds| (1..=86_400).contains(seconds))
                    .ok_or_else(|| "runtime scheduler_job_timeout_seconds must be an integer from 1 through 86400".to_owned())?;
                scheduler_job_timeout_seconds = Some(timeout);
            }
            _ => return Err(format!("unknown runtime setting {key}")),
        }
    }
    Ok(ProjectRuntimeLimits {
        max_steps,
        max_stack_depth,
        scheduler_job_timeout_seconds,
    })
}

fn project_mail_policy(path: &str) -> Result<Option<MailPolicy>, String> {
    let accounts_file = project_optional_setting(path, "ZELYRA_MAIL_ACCOUNTS_FILE")?;
    let host = project_optional_setting(path, "ZELYRA_SMTP_HOST")?;
    let raw_port = project_optional_setting(path, "ZELYRA_SMTP_PORT")?;
    let security = project_optional_setting(path, "ZELYRA_SMTP_SECURITY")?;
    let username = project_optional_setting(path, "ZELYRA_SMTP_USERNAME")?;
    let password = project_optional_setting(path, "ZELYRA_SMTP_PASSWORD")?;
    let ca_certificate_path = project_optional_setting(path, "ZELYRA_SMTP_CA_CERT")?;
    let from = project_optional_setting(path, "ZELYRA_SMTP_FROM")?;
    if let Some(accounts_file) = accounts_file {
        if [
            host.as_ref(),
            raw_port.as_ref(),
            security.as_ref(),
            username.as_ref(),
            password.as_ref(),
            ca_certificate_path.as_ref(),
            from.as_ref(),
        ]
        .into_iter()
        .any(|value| value.is_some())
        {
            return Err(
                "ZELYRA_MAIL_ACCOUNTS_FILE cannot be combined with ZELYRA_SMTP_* settings".into(),
            );
        }
        let mut document = read_tenant_mail_accounts(path, &accounts_file)?;
        if document.accounts.is_empty() || document.accounts.len() > 1_000 {
            return Err("mail accounts file must contain between 1 and 1000 SMTP accounts".into());
        }
        let mut tenant_accounts = HashMap::new();
        for mut account in document.accounts.drain(..) {
            if account.tenant_id <= 0 {
                return Err("mail account tenant_id must be a positive integer".into());
            }
            let from = account.from.take().unwrap_or_default();
            if from.trim().is_empty() {
                return Err(format!(
                    "tenant {} mail account requires a non-empty from address",
                    account.tenant_id
                ));
            }
            let account_id = account
                .account_id
                .take()
                .unwrap_or_else(|| "default".into());
            if !zelyra_runtime::is_safe_email_account_id(&account_id) {
                return Err(format!(
                    "tenant {} mail account ID must be a safe token of at most 64 ASCII letters, digits, `_`, or `-`",
                    account.tenant_id
                ));
            }
            let provider = account.provider.take().unwrap_or_else(|| "smtp".into());
            let (
                host,
                port,
                security,
                username,
                password,
                ca_certificate_pem,
                mandrill_webhook_url,
                mandrill_webhook_key,
            ) = match provider.as_str() {
                "smtp" => {
                    let host = account.host.take().unwrap_or_default();
                    if host.trim().is_empty() {
                        return Err(format!(
                            "tenant {} SMTP account requires a non-empty host",
                            account.tenant_id
                        ));
                    }
                    if account.api_key.is_some()
                        || account.api_secret.is_some()
                        || account.mandrill_webhook_url.is_some()
                        || account.mandrill_webhook_key.is_some()
                    {
                        return Err(
                            "SMTP accounts cannot set API credentials or webhook settings".into(),
                        );
                    }
                    if account.username.is_some() != account.password.is_some() {
                        return Err(format!(
                            "tenant {} SMTP account username and password must be set together",
                            account.tenant_id
                        ));
                    }
                    let security = account
                        .security
                        .take()
                        .unwrap_or_else(|| "implicit_tls".into());
                    let default_port = match security.as_str() {
                        "implicit_tls" => 465,
                        "starttls" => 587,
                        "local_plaintext" => 25,
                        _ => {
                            return Err(format!(
                                    "tenant {} SMTP security must be implicit_tls, starttls, or local_plaintext",
                                    account.tenant_id
                                ));
                        }
                    };
                    let port = account.port.take().unwrap_or(default_port);
                    if port == 0 {
                        return Err(format!(
                            "tenant {} SMTP port must be between 1 and 65535",
                            account.tenant_id
                        ));
                    }
                    let ca_certificate_pem = account
                        .ca_certificate
                        .take()
                        .map(|certificate_path| {
                            project_smtp_ca_certificate(
                                path,
                                certificate_path.to_string_lossy().as_ref(),
                            )
                        })
                        .transpose()?;
                    (
                        host,
                        port,
                        security,
                        account.username.take(),
                        account.password.take(),
                        ca_certificate_pem,
                        None,
                        None,
                    )
                }
                "mailjet" | "mandrill" => {
                    if account.host.is_some()
                        || account.port.is_some()
                        || account.security.is_some()
                        || account.username.is_some()
                        || account.password.is_some()
                        || account.ca_certificate.is_some()
                    {
                        return Err(format!(
                                "tenant {} API mail accounts use fixed HTTPS endpoints; remove SMTP host, port, security, username, password, and CA fields",
                                account.tenant_id
                            ));
                    }
                    if account.api_key.as_deref().is_none_or(str::is_empty) {
                        return Err("API mail account requires api_key".into());
                    }
                    let api_key = account.api_key.take().expect("validated API key");
                    let mut mandrill_webhook_url = None;
                    let mut mandrill_webhook_key = None;
                    let (host, security, username, password) = if provider == "mailjet" {
                        if account.mandrill_webhook_url.is_some()
                            || account.mandrill_webhook_key.is_some()
                        {
                            return Err(
                                "Mailjet accounts cannot set Mandrill webhook settings".into()
                            );
                        }
                        if account.api_secret.as_deref().is_none_or(str::is_empty) {
                            return Err("Mailjet account requires api_secret".into());
                        }
                        let api_secret = account
                            .api_secret
                            .take()
                            .expect("validated Mailjet API secret");
                        (
                            "api.mailjet.com".to_owned(),
                            "mailjet_api".to_owned(),
                            Some(api_key),
                            Some(api_secret),
                        )
                    } else {
                        if account.api_secret.is_some() {
                            return Err("Mailchimp Transactional uses api_key only".into());
                        }
                        let webhook_url = account.mandrill_webhook_url.take();
                        let webhook_key = account.mandrill_webhook_key.take();
                        if webhook_url.is_some() != webhook_key.is_some() {
                            return Err(
                                "Mandrill webhook_url and webhook_key must be set together".into(),
                            );
                        }
                        if let Some(url) = webhook_url.as_deref() {
                            validate_mandrill_webhook_url(url)?;
                            if webhook_key
                                .as_deref()
                                .is_none_or(|key| key.trim().is_empty() || key.len() > 512)
                            {
                                return Err(
                                    "Mandrill webhook_key must contain 1 to 512 bytes".into()
                                );
                            }
                        }
                        mandrill_webhook_url = webhook_url;
                        mandrill_webhook_key = webhook_key;
                        (
                            "mandrillapp.com".to_owned(),
                            "mandrill_api".to_owned(),
                            None,
                            Some(api_key),
                        )
                    };
                    (
                        host,
                        443,
                        security,
                        username,
                        password,
                        None,
                        mandrill_webhook_url,
                        mandrill_webhook_key,
                    )
                }
                _ => {
                    return Err(format!(
                        "tenant {} mail provider must be smtp, mailjet, or mandrill",
                        account.tenant_id
                    ));
                }
            };
            let tenant_id = account.tenant_id;
            let mail_account = MailAccount {
                host,
                port,
                security,
                username,
                password,
                ca_certificate_pem,
                from,
                mandrill_webhook_url,
                mandrill_webhook_key,
            };
            if tenant_accounts
                .entry(tenant_id)
                .or_insert_with(HashMap::new)
                .insert(account_id.clone(), mail_account)
                .is_some()
            {
                return Err(format!(
                    "mail accounts file contains duplicate account ID `{account_id}` for tenant {tenant_id}"
                ));
            }
        }
        return Ok(Some(MailPolicy {
            host: None,
            port: None,
            security: None,
            username: None,
            password: None,
            ca_certificate_pem: None,
            from: None,
            tenant_accounts,
        }));
    }
    if [
        host.as_ref(),
        raw_port.as_ref(),
        security.as_ref(),
        username.as_ref(),
        password.as_ref(),
        ca_certificate_path.as_ref(),
        from.as_ref(),
    ]
    .into_iter()
    .all(|value| value.is_none())
    {
        return Ok(None);
    }
    let host = host.ok_or("ZELYRA_SMTP_HOST is required when SMTP mail is configured")?;
    let from = from.ok_or("ZELYRA_SMTP_FROM is required when SMTP mail is configured")?;
    if username.is_some() != password.is_some() {
        return Err("ZELYRA_SMTP_USERNAME and ZELYRA_SMTP_PASSWORD must be set together".into());
    }
    let security = security.unwrap_or_else(|| "implicit_tls".into());
    let default_port = match security.as_str() {
        "implicit_tls" => 465,
        "starttls" => 587,
        "local_plaintext" => 25,
        _ => {
            return Err(
                "ZELYRA_SMTP_SECURITY must be implicit_tls, starttls, or local_plaintext".into(),
            )
        }
    };
    let port = raw_port
        .map(|value| {
            value
                .parse::<u16>()
                .ok()
                .filter(|port| *port > 0)
                .ok_or_else(|| "ZELYRA_SMTP_PORT must be between 1 and 65535".to_owned())
        })
        .transpose()?
        .unwrap_or(default_port);
    let ca_certificate_pem = ca_certificate_path
        .as_deref()
        .map(|certificate_path| project_smtp_ca_certificate(path, certificate_path))
        .transpose()?;
    Ok(Some(MailPolicy {
        host: Some(host),
        port: Some(port),
        security: Some(security),
        username,
        password,
        ca_certificate_pem,
        from: Some(from),
        tenant_accounts: HashMap::new(),
    }))
}

const MAX_TENANT_MAIL_CONFIG_BYTES: u64 = 64 * 1024;

fn validate_mandrill_webhook_url(value: &str) -> Result<(), String> {
    let url = url::Url::parse(value)
        .map_err(|_| "Mandrill webhook_url must be a valid HTTPS URL".to_owned())?;
    if value.len() > 2_048
        || url.scheme() != "https"
        || url.host_str().is_none_or(str::is_empty)
        || !url.username().is_empty()
        || url.password().is_some()
        || url.fragment().is_some()
        || url.path() != "/__zelyra/mail/webhooks/mandrill"
    {
        return Err(
            "Mandrill webhook_url must be HTTPS, contain no credentials or fragment, and use /__zelyra/mail/webhooks/mandrill".into(),
        );
    }
    Ok(())
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct TenantMailAccountsDocument {
    accounts: Vec<TenantMailAccountConfig>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct TenantMailAccountConfig {
    tenant_id: i64,
    account_id: Option<String>,
    provider: Option<String>,
    host: Option<String>,
    port: Option<u16>,
    security: Option<String>,
    username: Option<String>,
    password: Option<String>,
    api_key: Option<String>,
    api_secret: Option<String>,
    mandrill_webhook_url: Option<String>,
    mandrill_webhook_key: Option<String>,
    ca_certificate: Option<PathBuf>,
    from: Option<String>,
}

impl Drop for TenantMailAccountConfig {
    fn drop(&mut self) {
        self.username.zeroize();
        self.password.zeroize();
        self.api_key.zeroize();
        self.api_secret.zeroize();
        self.mandrill_webhook_key.zeroize();
    }
}

fn read_tenant_mail_accounts(
    entry_path: &str,
    configured_path: &str,
) -> Result<TenantMailAccountsDocument, String> {
    let configured_path = PathBuf::from(configured_path);
    let project_directory = Path::new(entry_path)
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let path = if configured_path.is_absolute() {
        configured_path
    } else {
        project_directory.join(configured_path)
    };
    let metadata = fs::symlink_metadata(&path)
        .map_err(|_| "cannot inspect tenant mail accounts file".to_owned())?;
    if !metadata.file_type().is_file() || metadata.len() > MAX_TENANT_MAIL_CONFIG_BYTES {
        return Err(
            "tenant mail accounts file must be a regular file no larger than 64 KiB".into(),
        );
    }
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW);
    }
    let file = options
        .open(&path)
        .map_err(|_| "cannot open tenant mail accounts file".to_owned())?;
    let opened_metadata = file
        .metadata()
        .map_err(|_| "cannot inspect tenant mail accounts file".to_owned())?;
    if !opened_metadata.is_file() || opened_metadata.len() > MAX_TENANT_MAIL_CONFIG_BYTES {
        return Err(
            "tenant mail accounts file must be a regular file no larger than 64 KiB".into(),
        );
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if opened_metadata.permissions().mode() & 0o077 != 0 {
            return Err("tenant mail accounts file permissions must be 0600 or stricter".into());
        }
    }
    let mut bytes = Zeroizing::new(Vec::with_capacity(opened_metadata.len() as usize));
    file.take(MAX_TENANT_MAIL_CONFIG_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "cannot read tenant mail accounts file".to_owned())?;
    if bytes.len() as u64 > MAX_TENANT_MAIL_CONFIG_BYTES {
        return Err("tenant mail accounts file exceeds 64 KiB".into());
    }
    let source = std::str::from_utf8(&bytes)
        .map_err(|_| "tenant mail accounts file must be UTF-8 TOML".to_owned())?;
    toml::from_str(source).map_err(|_| "tenant mail accounts file is invalid TOML".to_owned())
}

fn project_smtp_ca_certificate(entry_path: &str, configured_path: &str) -> Result<Vec<u8>, String> {
    const MAX_SMTP_CA_CERTIFICATE_BYTES: u64 = 128 * 1024;
    let configured_path = std::path::PathBuf::from(configured_path);
    let project_directory = std::path::Path::new(entry_path)
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| std::path::Path::new("."));
    let certificate_path = if configured_path.is_absolute() {
        configured_path
    } else {
        project_directory.join(configured_path)
    };
    let metadata = fs::symlink_metadata(&certificate_path).map_err(|error| {
        format!(
            "cannot inspect ZELYRA_SMTP_CA_CERT file {}: {error}",
            certificate_path.display()
        )
    })?;
    if metadata.file_type().is_symlink()
        || !metadata.is_file()
        || metadata.len() == 0
        || metadata.len() > MAX_SMTP_CA_CERTIFICATE_BYTES
    {
        return Err(
            "ZELYRA_SMTP_CA_CERT must name a regular PEM file no larger than 128 KiB".into(),
        );
    }
    let contents = fs::read(&certificate_path).map_err(|error| {
        format!(
            "cannot read ZELYRA_SMTP_CA_CERT file {}: {error}",
            certificate_path.display()
        )
    })?;
    zelyra_mail::validate_ca_certificate(&contents)
        .map_err(|_| "ZELYRA_SMTP_CA_CERT must contain a valid PEM certificate".to_owned())?;
    Ok(contents)
}

fn project_cors_policy(path: &str) -> Result<Option<CorsPolicy>, String> {
    let Some(config_path) = project_config_path(path)? else {
        return Ok(None);
    };
    let contents = fs::read_to_string(&config_path)
        .map_err(|error| format!("cannot read {}: {error}", config_path.display()))?;
    let mut allowed_origins = None;
    let mut allow_credentials = false;
    let mut seen = HashSet::new();
    let mut in_web = false;
    for (line_index, raw_line) in contents.lines().enumerate() {
        let line = raw_line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            in_web = line == "[web]";
            continue;
        }
        if !in_web {
            continue;
        }
        let Some((raw_key, raw_value)) = line.split_once('=') else {
            return Err(format!("invalid web setting on line {}", line_index + 1));
        };
        let key = raw_key.trim();
        if !seen.insert(key) {
            return Err(format!("web setting {key} is configured more than once"));
        }
        match key {
            "allowed_origins" => allowed_origins = Some(parse_string_array(raw_value)?),
            "allow_credentials" => {
                allow_credentials = match raw_value.trim() {
                    "true" => true,
                    "false" => false,
                    value => {
                        return Err(format!(
                            "web setting allow_credentials must be true or false, found `{value}`"
                        ));
                    }
                };
            }
            _ => return Err(format!("unknown web setting {key}")),
        }
    }
    let Some(allowed_origins) = allowed_origins else {
        return Ok(None);
    };
    CorsPolicy::new(allowed_origins, allow_credentials)
        .map(Some)
        .map_err(|error| error.message)
}

fn project_process_policy(path: &str) -> Result<Option<ProcessPolicy>, String> {
    let Some(config_path) = project_config_path(path)? else {
        return Ok(None);
    };
    let contents = fs::read_to_string(&config_path)
        .map_err(|error| format!("cannot read {}: {error}", config_path.display()))?;
    let mut allowed_commands = None;
    let mut timeout_ms = 5_000;
    let mut max_output_bytes = 1_048_576;
    let mut seen = HashSet::new();
    let mut in_process = false;
    for (line_index, raw_line) in contents.lines().enumerate() {
        let line = raw_line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            in_process = line == "[process]";
            continue;
        }
        if !in_process {
            continue;
        }
        let Some((raw_key, raw_value)) = line.split_once('=') else {
            return Err(format!(
                "invalid process setting on line {}",
                line_index + 1
            ));
        };
        let key = raw_key.trim();
        if !seen.insert(key) {
            return Err(format!(
                "process setting {key} is configured more than once"
            ));
        }
        match key {
            "allowed_commands" => allowed_commands = Some(parse_string_array(raw_value)?),
            "timeout_ms" => {
                timeout_ms = raw_value.trim().parse().map_err(|_| {
                    "process setting timeout_ms must be a positive integer".to_owned()
                })?;
                if timeout_ms == 0 {
                    return Err("process setting timeout_ms must be positive".into());
                }
            }
            "max_output_bytes" => {
                max_output_bytes = raw_value.trim().parse().map_err(|_| {
                    "process setting max_output_bytes must be a positive integer".to_owned()
                })?;
                if max_output_bytes == 0 {
                    return Err("process setting max_output_bytes must be positive".into());
                }
            }
            _ => return Err(format!("unknown process setting {key}")),
        }
    }
    Ok(Some(ProcessPolicy {
        allowed_commands: allowed_commands.unwrap_or_default(),
        timeout_ms,
        max_output_bytes,
    }))
}

fn validate_auth(path: &str, program: &zelyra_ast::Program, schema: &Schema) -> bool {
    let mut valid = true;
    let mut names = HashSet::new();
    for auth in &program.auth {
        valid &= auth_reset_limits::validate(path, auth, schema);
        valid &= auth_permission_schema::validate(path, auth, schema);
        if !names.insert(auth.name.clone()) {
            diagnostic(
                path,
                "E-AUTH-002",
                &format!("duplicate authentication definition {}", auth.name),
                auth.span.line,
                auth.span.column,
            );
            valid = false;
        }
        if !schema.tables.iter().any(|table| table.name == auth.table) {
            diagnostic(
                path,
                "E-AUTH-001",
                &format!("authentication refers to unknown user table {}", auth.table),
                auth.span.line,
                auth.span.column,
            );
            valid = false;
            continue;
        }
        let Some(table) = schema.tables.iter().find(|table| table.name == auth.table) else {
            continue;
        };
        for required_column in ["id", "email", "password_hash"] {
            if !table
                .columns
                .iter()
                .any(|column| column.name == required_column)
            {
                diagnostic(
                    path,
                    "E-AUTH-004",
                    &format!(
                        "authentication table {} requires column {}",
                        auth.table, required_column
                    ),
                    auth.span.line,
                    auth.span.column,
                );
                valid = false;
            }
        }
        if let Some(enabled_column) = auth.login_enabled_column.as_deref() {
            match table
                .columns
                .iter()
                .find(|column| column.name == enabled_column)
            {
                Some(column)
                    if !column.nullable
                        && (column.sql_type.to_ascii_uppercase().contains("BOOL")
                            || column.sql_type.to_ascii_uppercase().contains("TINYINT")) => {}
                _ => {
                    diagnostic_with_span(
                        path,
                        "E-AUTH-004",
                        &format!(
                            "authentication login_enabled column `{}.{enabled_column}` must be a required boolean",
                            auth.table
                        ),
                        auth.span,
                    );
                    valid = false;
                }
            }
        }
        if let Some(membership_table_name) = &auth.membership_table {
            if membership_table_name == &auth.table
                || auth.session_table.as_ref() == Some(membership_table_name)
            {
                diagnostic_with_span(
                    path,
                    "E-TENANT-001",
                    "tenant memberships must use a dedicated table separate from users and sessions",
                    auth.span,
                );
                valid = false;
            }
            if !matches!(schema.backend(), Backend::MariaDb | Backend::Postgres) {
                diagnostic_with_span(
                    path,
                    "E-TENANT-001",
                    "tenant memberships require MariaDB or PostgreSQL runtime",
                    auth.span,
                );
                valid = false;
            }
            if auth.session_table.is_none() {
                diagnostic_with_span(
                    path,
                    "E-TENANT-001",
                    "tenant memberships require database-backed authentication sessions",
                    auth.span,
                );
                valid = false;
            }
            let Some(membership_table) = schema
                .tables
                .iter()
                .find(|candidate| candidate.name == *membership_table_name)
            else {
                diagnostic_with_span(
                    path,
                    "E-TENANT-001",
                    &format!("unknown tenant membership table `{membership_table_name}`"),
                    auth.span,
                );
                valid = false;
                continue;
            };
            for required_column in ["user_id", "tenant_id"] {
                if !membership_table
                    .columns
                    .iter()
                    .any(|column| column.name == required_column)
                {
                    diagnostic_with_span(
                        path,
                        "E-TENANT-001",
                        &format!(
                            "tenant membership table `{membership_table_name}` requires column `{required_column}`"
                        ),
                        auth.span,
                    );
                    valid = false;
                }
            }
            for numeric_column in ["user_id", "tenant_id"] {
                if let Some(column) = membership_table
                    .columns
                    .iter()
                    .find(|column| column.name == numeric_column)
                {
                    if !tenant_sql_type_is_integer(&column.sql_type) || column.nullable {
                        diagnostic_with_span(
                            path,
                            "E-TENANT-001",
                            &format!(
                                "tenant membership column `{membership_table_name}.{numeric_column}` must be a non-null integer"
                            ),
                            auth.span,
                        );
                        valid = false;
                    }
                }
            }
            if let Some(column) = membership_table
                .columns
                .iter()
                .find(|column| column.name == "active")
            {
                let sql_type = column.sql_type.to_ascii_uppercase();
                if column.nullable || !(sql_type.contains("BOOL") || sql_type.contains("TINYINT")) {
                    diagnostic_with_span(
                        path,
                        "E-TENANT-001",
                        &format!(
                            "tenant membership column `{membership_table_name}.active` must be a non-null boolean"
                        ),
                        auth.span,
                    );
                    valid = false;
                }
            }
        }
        if let Some(grants_table_name) = auth.delegated_access_table.as_deref() {
            if auth.membership_table.is_none() {
                diagnostic_with_span(
                    path,
                    "E-TENANT-001",
                    "delegated tenant access requires a configured memberships table",
                    auth.span,
                );
                valid = false;
            }
            if grants_table_name == auth.table
                || auth.session_table.as_deref() == Some(grants_table_name)
                || auth.membership_table.as_deref() == Some(grants_table_name)
            {
                diagnostic_with_span(
                    path,
                    "E-TENANT-001",
                    "delegated tenant access must use a dedicated grants table",
                    auth.span,
                );
                valid = false;
            }
            let Some(grants_table) = schema
                .tables
                .iter()
                .find(|candidate| candidate.name == grants_table_name)
            else {
                diagnostic_with_span(
                    path,
                    "E-TENANT-001",
                    &format!("unknown delegated access table `{grants_table_name}`"),
                    auth.span,
                );
                valid = false;
                continue;
            };
            for required_column in [
                "tenant_id",
                "grantee_tenant_id",
                "permission",
                "active",
                "expires_at",
            ] {
                if !grants_table
                    .columns
                    .iter()
                    .any(|column| column.name == required_column)
                {
                    diagnostic_with_span(
                        path,
                        "E-TENANT-001",
                        &format!(
                            "delegated access table `{grants_table_name}` requires column `{required_column}`"
                        ),
                        auth.span,
                    );
                    valid = false;
                }
            }
            for numeric_column in ["tenant_id", "grantee_tenant_id"] {
                if let Some(column) = grants_table
                    .columns
                    .iter()
                    .find(|column| column.name == numeric_column)
                {
                    if !tenant_sql_type_is_integer(&column.sql_type) || column.nullable {
                        diagnostic_with_span(
                            path,
                            "E-TENANT-001",
                            &format!(
                                "delegated access column `{grants_table_name}.{numeric_column}` must be a non-null integer"
                            ),
                            auth.span,
                        );
                        valid = false;
                    }
                }
            }
            if let Some(column) = grants_table
                .columns
                .iter()
                .find(|column| column.name == "active")
            {
                let sql_type = column.sql_type.to_ascii_uppercase();
                if column.nullable || !(sql_type.contains("BOOL") || sql_type.contains("TINYINT")) {
                    diagnostic_with_span(
                        path,
                        "E-TENANT-001",
                        &format!(
                            "delegated access column `{grants_table_name}.active` must be a non-null boolean"
                        ),
                        auth.span,
                    );
                    valid = false;
                }
            }
            if let Some(column) = grants_table
                .columns
                .iter()
                .find(|column| column.name == "permission")
            {
                let sql_type = column.sql_type.to_ascii_uppercase();
                if column.nullable
                    || !(sql_type.contains("CHAR")
                        || sql_type.contains("TEXT")
                        || sql_type.contains("CLOB"))
                {
                    diagnostic_with_span(
                        path,
                        "E-TENANT-001",
                        &format!(
                            "delegated access column `{grants_table_name}.permission` must be a non-null string"
                        ),
                        auth.span,
                    );
                    valid = false;
                }
            }
            if let Some(column) = grants_table
                .columns
                .iter()
                .find(|column| column.name == "expires_at")
            {
                let sql_type = column.sql_type.to_ascii_uppercase();
                if column.nullable
                    || !(sql_type.contains("TIMESTAMP") || sql_type.starts_with("DATETIME"))
                {
                    diagnostic_with_span(
                        path,
                        "E-TENANT-001",
                        &format!(
                            "delegated access column `{grants_table_name}.expires_at` must be a non-null timestamp"
                        ),
                        auth.span,
                    );
                    valid = false;
                }
            }
        }
        match (
            auth.tenant_owner_table.as_deref(),
            auth.tenant_owner_column.as_deref(),
        ) {
            (Some(owner_table_name), Some(owner_column_name)) => {
                if owner_table_name == auth.table
                    || auth.session_table.as_deref() == Some(owner_table_name)
                    || auth.membership_table.as_deref() == Some(owner_table_name)
                {
                    diagnostic_with_span(
                        path,
                        "E-TENANT-001",
                        "tenant ownership must refer to a separate tenant table",
                        auth.span,
                    );
                    valid = false;
                    continue;
                }
                if auth.session_table.is_none() {
                    diagnostic_with_span(
                        path,
                        "E-TENANT-001",
                        "tenant ownership requires database-backed authentication sessions",
                        auth.span,
                    );
                    valid = false;
                }
                let Some(owner_table) = schema
                    .tables
                    .iter()
                    .find(|candidate| candidate.name == owner_table_name)
                else {
                    diagnostic_with_span(
                        path,
                        "E-TENANT-001",
                        &format!("unknown tenant owner table `{owner_table_name}`"),
                        auth.span,
                    );
                    valid = false;
                    continue;
                };
                let owner_column = owner_table
                    .columns
                    .iter()
                    .find(|column| column.name == owner_column_name);
                let valid_owner_reference = owner_column.is_some_and(|column| {
                    tenant_sql_type_is_integer(&column.sql_type)
                        && owner_table.foreign_keys.iter().any(|foreign_key| {
                            foreign_key.column == owner_column_name
                                && foreign_key.referenced_table == auth.table
                                && foreign_key.referenced_column == "id"
                        })
                });
                if !valid_owner_reference {
                    diagnostic_with_span(
                        path,
                        "E-TENANT-001",
                        &format!(
                            "tenant owner `{owner_table_name}.{owner_column_name}` must be an integer foreign key to `{}.id`",
                            auth.table
                        ),
                        auth.span,
                    );
                    valid = false;
                }
            }
            (None, None) => {}
            _ => {
                diagnostic_with_span(
                    path,
                    "E-TENANT-001",
                    "tenant_owner must include both a table and owner column",
                    auth.span,
                );
                valid = false;
            }
        }
        if let Some(session_table_name) = &auth.session_table {
            let Some(session_table) = schema
                .tables
                .iter()
                .find(|candidate| candidate.name == *session_table_name)
            else {
                diagnostic(
                    path,
                    "E-AUTH-005",
                    &format!(
                        "authentication refers to unknown session table {}",
                        session_table_name
                    ),
                    auth.span.line,
                    auth.span.column,
                );
                valid = false;
                continue;
            };
            for required_column in ["user_id", "token_hash", "expires_at"] {
                if !session_table
                    .columns
                    .iter()
                    .any(|column| column.name == required_column)
                {
                    diagnostic(
                        path,
                        "E-AUTH-006",
                        &format!(
                            "authentication session table {} requires column {}",
                            session_table_name, required_column
                        ),
                        auth.span.line,
                        auth.span.column,
                    );
                    valid = false;
                }
            }
        }
        if auth.mfa_table.is_some() || auth.mfa_recovery_table.is_some() {
            if schema.backend() != Backend::MariaDb {
                diagnostic_with_span(
                    path,
                    "E-AUTH-035",
                    "local MFA currently requires the MariaDB runtime",
                    auth.span,
                );
                valid = false;
            }
            if auth.session_table.is_none() {
                diagnostic_with_span(
                    path,
                    "E-AUTH-035",
                    "local MFA requires database-backed sessions",
                    auth.span,
                );
                valid = false;
            }
            if auth.audit_table.is_none() {
                diagnostic_with_span(
                    path,
                    "E-AUTH-035",
                    "local MFA requires an audit table for authentication and factor changes",
                    auth.span,
                );
                valid = false;
            }
            let (Some(mfa_table_name), Some(recovery_table_name)) =
                (&auth.mfa_table, &auth.mfa_recovery_table)
            else {
                diagnostic_with_span(
                    path,
                    "E-AUTH-035",
                    "local MFA requires both `mfa` and `mfa_recovery` tables",
                    auth.span,
                );
                valid = false;
                continue;
            };
            let mut names = HashSet::from([auth.table.as_str()]);
            if let Some(session_table_name) = &auth.session_table {
                names.insert(session_table_name.as_str());
            }
            if !names.insert(mfa_table_name.as_str())
                || !names.insert(recovery_table_name.as_str())
                || mfa_table_name == recovery_table_name
            {
                diagnostic_with_span(
                    path,
                    "E-AUTH-035",
                    "MFA factors and recovery codes require dedicated tables",
                    auth.span,
                );
                valid = false;
            }
            if let Some(session_table_name) = &auth.session_table {
                let session_has_mfa_flag = schema
                    .tables
                    .iter()
                    .find(|table| table.name == *session_table_name)
                    .is_some_and(|table| {
                        table.columns.iter().any(|column| {
                            column.name == "mfa_verified"
                                && !column.nullable
                                && (column.sql_type.to_ascii_uppercase().contains("BOOL")
                                    || column.sql_type.to_ascii_uppercase().contains("TINYINT"))
                        })
                    });
                if !session_has_mfa_flag {
                    diagnostic_with_span(
                        path,
                        "E-AUTH-035",
                        &format!(
                            "MFA session table `{session_table_name}` requires non-null boolean column `mfa_verified`"
                        ),
                        auth.span,
                    );
                    valid = false;
                }
            }
            for (table_name, required_columns) in [
                (
                    mfa_table_name,
                    &[
                        "user_id",
                        "secret_ciphertext",
                        "enabled_at",
                        "last_totp_step",
                        "failed_attempts",
                        "locked_until",
                        "enrollment_expires_at",
                    ][..],
                ),
                (
                    recovery_table_name,
                    &["id", "user_id", "code_hash", "used_at"][..],
                ),
            ] {
                let Some(table) = schema.tables.iter().find(|table| table.name == *table_name)
                else {
                    diagnostic_with_span(
                        path,
                        "E-AUTH-035",
                        &format!("unknown MFA table `{table_name}`"),
                        auth.span,
                    );
                    valid = false;
                    continue;
                };
                for required_column in required_columns {
                    if !table
                        .columns
                        .iter()
                        .any(|column| column.name == *required_column)
                    {
                        diagnostic_with_span(
                            path,
                            "E-AUTH-035",
                            &format!(
                                "MFA table `{table_name}` requires column `{required_column}`"
                            ),
                            auth.span,
                        );
                        valid = false;
                    }
                }
                let expected_types: &[(&str, &str, bool)] = if table_name == mfa_table_name {
                    &[
                        ("user_id", "integer", false),
                        ("secret_ciphertext", "text", false),
                        ("enabled_at", "timestamp", true),
                        ("last_totp_step", "integer", true),
                        ("failed_attempts", "integer", false),
                        ("locked_until", "timestamp", true),
                        ("enrollment_expires_at", "timestamp", true),
                    ]
                } else {
                    &[
                        ("id", "integer", false),
                        ("user_id", "integer", false),
                        ("code_hash", "text", false),
                        ("used_at", "timestamp", true),
                    ]
                };
                for (column_name, expected_type, may_be_nullable) in expected_types {
                    let Some(column) = table
                        .columns
                        .iter()
                        .find(|column| column.name == *column_name)
                    else {
                        continue;
                    };
                    let sql_type = column.sql_type.to_ascii_uppercase();
                    let type_matches = match *expected_type {
                        "integer" => sql_type.contains("INT"),
                        "text" => {
                            sql_type.contains("CHAR")
                                || sql_type.contains("TEXT")
                                || sql_type.contains("CLOB")
                        }
                        "timestamp" => {
                            sql_type.contains("TIMESTAMP") || sql_type.starts_with("DATETIME")
                        }
                        _ => false,
                    };
                    if !type_matches || (!may_be_nullable && column.nullable) {
                        diagnostic_with_span(
                            path,
                            "E-AUTH-035",
                            &format!(
                                "MFA column `{table_name}.{column_name}` must be a {}{}",
                                expected_type,
                                if *may_be_nullable {
                                    ""
                                } else {
                                    " non-null column"
                                }
                            ),
                            auth.span,
                        );
                        valid = false;
                    }
                }
                let key_column = if table_name == mfa_table_name {
                    "user_id"
                } else {
                    "id"
                };
                if !table
                    .columns
                    .iter()
                    .find(|column| column.name == key_column)
                    .is_some_and(|column| column.primary_key || column.unique)
                {
                    diagnostic_with_span(
                        path,
                        "E-AUTH-035",
                        &format!(
                            "MFA table `{table_name}` requires `{key_column}` to be a primary or unique key"
                        ),
                        auth.span,
                    );
                    valid = false;
                }
            }
        }
        if let Some(reset_table_name) = &auth.reset_tokens_table {
            if schema.backend() != Backend::MariaDb {
                diagnostic(
                    path,
                    "E-AUTH-034",
                    "password reset currently requires the MariaDB runtime",
                    auth.span.line,
                    auth.span.column,
                );
                valid = false;
            }
            if auth.audit_table.is_none() {
                diagnostic(
                    path,
                    "E-AUTH-033",
                    "password reset requires an authentication audit table",
                    auth.span.line,
                    auth.span.column,
                );
                valid = false;
            }
            let Some(reset_table) = schema
                .tables
                .iter()
                .find(|candidate| candidate.name == *reset_table_name)
            else {
                diagnostic(
                    path,
                    "E-AUTH-030",
                    &format!(
                        "authentication refers to unknown password reset table {}",
                        reset_table_name
                    ),
                    auth.span.line,
                    auth.span.column,
                );
                valid = false;
                continue;
            };
            if reset_table_name == &auth.table {
                diagnostic(
                    path,
                    "E-AUTH-030",
                    "password reset tokens must use a separate table from user accounts",
                    auth.span.line,
                    auth.span.column,
                );
                valid = false;
            }
            for required_column in [
                "id",
                "user_id",
                "token_hash",
                "expires_at",
                "consumed_at",
                "delivery_payload",
                "delivery_retry_at",
            ] {
                if !reset_table
                    .columns
                    .iter()
                    .any(|column| column.name == required_column)
                {
                    diagnostic(
                        path,
                        "E-AUTH-031",
                        &format!(
                            "authentication password reset table {} requires column {}",
                            reset_table_name, required_column
                        ),
                        auth.span.line,
                        auth.span.column,
                    );
                    valid = false;
                }
            }
            let delivery_payload_is_compatible = reset_table
                .columns
                .iter()
                .find(|column| column.name == "delivery_payload")
                .is_some_and(|column| {
                    column.nullable && column.sql_type.eq_ignore_ascii_case("varchar(2048)")
                });
            if !delivery_payload_is_compatible {
                diagnostic(
                    path,
                    "E-AUTH-037",
                    &format!(
                        "authentication password reset table {} requires nullable delivery_payload VARCHAR(2048)",
                        reset_table_name
                    ),
                    auth.span.line,
                    auth.span.column,
                );
                valid = false;
            }
            let delivery_retry_at_is_compatible = reset_table
                .columns
                .iter()
                .find(|column| column.name == "delivery_retry_at")
                .is_some_and(|column| {
                    column.nullable && column.sql_type.eq_ignore_ascii_case("datetime(3)")
                });
            if !delivery_retry_at_is_compatible {
                diagnostic(
                    path,
                    "E-AUTH-038",
                    &format!(
                        "authentication password reset table {} requires nullable delivery_retry_at DATETIME(3)",
                        reset_table_name
                    ),
                    auth.span.line,
                    auth.span.column,
                );
                valid = false;
            }
            let token_hash_is_unique = reset_table
                .columns
                .iter()
                .any(|column| column.name == "token_hash" && column.unique)
                || reset_table
                    .indexes
                    .iter()
                    .chain(reset_table.uniques.iter())
                    .any(|index| index.unique && index.columns == ["token_hash"]);
            if !token_hash_is_unique {
                diagnostic(
                    path,
                    "E-AUTH-032",
                    &format!(
                        "authentication password reset table {} requires a unique token_hash",
                        reset_table_name
                    ),
                    auth.span.line,
                    auth.span.column,
                );
                valid = false;
            }
            if !reset_table.foreign_keys.iter().any(|foreign_key| {
                foreign_key.column == "user_id"
                    && foreign_key.referenced_table == auth.table
                    && foreign_key.referenced_column == "id"
            }) {
                diagnostic(
                    path,
                    "E-AUTH-036",
                    &format!(
                        "authentication password reset table {} requires user_id to reference {}.id",
                        reset_table_name, auth.table
                    ),
                    auth.span.line,
                    auth.span.column,
                );
                valid = false;
            }
        }
        if let Some(permissions_table_name) = &auth.permissions_table {
            let Some(permissions_table) = schema
                .tables
                .iter()
                .find(|candidate| candidate.name == *permissions_table_name)
            else {
                diagnostic(
                    path,
                    "E-AUTH-007",
                    &format!(
                        "authentication refers to unknown permissions table {}",
                        permissions_table_name
                    ),
                    auth.span.line,
                    auth.span.column,
                );
                valid = false;
                continue;
            };
            for required_column in ["user_id", "permission"] {
                if !permissions_table
                    .columns
                    .iter()
                    .any(|column| column.name == required_column)
                {
                    diagnostic(
                        path,
                        "E-AUTH-008",
                        &format!(
                            "authentication permissions table {} requires column {}",
                            permissions_table_name, required_column
                        ),
                        auth.span.line,
                        auth.span.column,
                    );
                    valid = false;
                }
            }
        }
        if auth.roles_table.is_some() != auth.role_permissions_table.is_some() {
            diagnostic(
                path,
                "E-AUTH-009",
                "authentication roles require both roles and role_permissions options",
                auth.span.line,
                auth.span.column,
            );
            valid = false;
        }
        if let Some(roles_table_name) = &auth.roles_table {
            let Some(roles_table) = schema
                .tables
                .iter()
                .find(|candidate| candidate.name == *roles_table_name)
            else {
                diagnostic(
                    path,
                    "E-AUTH-010",
                    &format!(
                        "authentication refers to unknown roles table {}",
                        roles_table_name
                    ),
                    auth.span.line,
                    auth.span.column,
                );
                valid = false;
                continue;
            };
            for required_column in ["user_id", "role"] {
                if !roles_table
                    .columns
                    .iter()
                    .any(|column| column.name == required_column)
                {
                    diagnostic(
                        path,
                        "E-AUTH-012",
                        &format!(
                            "authentication roles table {} requires column {}",
                            roles_table_name, required_column
                        ),
                        auth.span.line,
                        auth.span.column,
                    );
                    valid = false;
                }
            }
        }
        if let Some(role_permissions_table_name) = &auth.role_permissions_table {
            let Some(role_permissions_table) = schema
                .tables
                .iter()
                .find(|candidate| candidate.name == *role_permissions_table_name)
            else {
                diagnostic(
                    path,
                    "E-AUTH-011",
                    &format!(
                        "authentication refers to unknown role permissions table {}",
                        role_permissions_table_name
                    ),
                    auth.span.line,
                    auth.span.column,
                );
                valid = false;
                continue;
            };
            for required_column in ["role", "permission"] {
                if !role_permissions_table
                    .columns
                    .iter()
                    .any(|column| column.name == required_column)
                {
                    diagnostic(
                        path,
                        "E-AUTH-013",
                        &format!(
                            "authentication role permissions table {} requires column {}",
                            role_permissions_table_name, required_column
                        ),
                        auth.span.line,
                        auth.span.column,
                    );
                    valid = false;
                }
            }
        }
        if let Some(audit_table_name) = &auth.audit_table {
            let Some(audit_table) = schema
                .tables
                .iter()
                .find(|candidate| candidate.name == *audit_table_name)
            else {
                diagnostic(
                    path,
                    "E-AUTH-025",
                    &format!(
                        "authentication refers to unknown audit table {}",
                        audit_table_name
                    ),
                    auth.span.line,
                    auth.span.column,
                );
                valid = false;
                continue;
            };
            for required_column in [
                "actor_user_id",
                "event",
                "target_user_id",
                "details",
                "created_at",
            ] {
                if !audit_table
                    .columns
                    .iter()
                    .any(|column| column.name == required_column)
                {
                    diagnostic(
                        path,
                        "E-AUTH-026",
                        &format!(
                            "authentication audit table {} requires column {}",
                            audit_table_name, required_column
                        ),
                        auth.span.line,
                        auth.span.column,
                    );
                    valid = false;
                }
            }
            if auth.audit_chain {
                for required_column in ["id", "previous_hash", "entry_hash"] {
                    if !audit_table
                        .columns
                        .iter()
                        .any(|column| column.name == required_column)
                    {
                        diagnostic(
                            path,
                            "E-AUTH-027",
                            &format!(
                                "chained authentication audit table {} requires column {}",
                                audit_table_name, required_column
                            ),
                            auth.span.line,
                            auth.span.column,
                        );
                        valid = false;
                    }
                }
            }
        } else if auth.audit_chain {
            diagnostic(
                path,
                "E-AUTH-028",
                "audit_chain requires an audit: <table> option",
                auth.span.line,
                auth.span.column,
            );
            valid = false;
        }
        let admin_options = [
            auth.admin_path.is_some(),
            auth.admin_permission.is_some(),
            auth.admin_role.is_some(),
        ];
        if admin_options.iter().any(|configured| *configured)
            && !admin_options.iter().all(|configured| *configured)
        {
            diagnostic(
                path,
                "E-AUTH-021",
                "authentication administration requires admin_path, admin_permission, and admin_role",
                auth.span.line,
                auth.span.column,
            );
            valid = false;
        }
        if let Some(admin_path) = &auth.admin_path {
            if !admin_path.starts_with('/') || admin_path == "/login" || admin_path == "/logout" {
                diagnostic(
                    path,
                    "E-AUTH-022",
                    "authentication admin_path must be an application path other than /login or /logout",
                    auth.span.line,
                    auth.span.column,
                );
                valid = false;
            }
        }
        if let Some(admin_permission) = &auth.admin_permission {
            if admin_permission.is_empty() {
                diagnostic(
                    path,
                    "E-AUTH-023",
                    "authentication admin_permission must not be empty",
                    auth.span.line,
                    auth.span.column,
                );
                valid = false;
            }
        }
        if let Some(admin_role) = &auth.admin_role {
            if admin_role.is_empty() {
                diagnostic(
                    path,
                    "E-AUTH-024",
                    "authentication admin_role must not be empty",
                    auth.span.line,
                    auth.span.column,
                );
                valid = false;
            }
        }
    }
    if program
        .auth
        .iter()
        .any(|auth| auth.delegated_access_table.is_some())
    {
        for crud in &program.cruds {
            if crud.tenant_column.is_some() && crud.permissions.is_empty() {
                diagnostic_with_span(
                    path,
                    "E-TENANT-004",
                    "tenant-scoped CRUD needs an explicit permission when delegated access is configured",
                    crud.span,
                );
                valid = false;
            }
        }
        for page in &program.pages {
            let tenant_input = page.inputs.iter().any(|input| input.name == "tenant_id");
            if tenant_input && page.requires_auth && page.permissions.is_empty() {
                diagnostic_with_span(
                    path,
                    "E-TENANT-004",
                    "authenticated tenant page needs an explicit permission when delegated access is configured",
                    page.span,
                );
                valid = false;
            }
        }
        for api in &program.apis {
            let tenant_input = api.input.iter().any(|input| input.name == "tenant_id");
            if tenant_input && api.requires_auth && api.permissions.is_empty() {
                diagnostic_with_span(
                    path,
                    "E-TENANT-004",
                    "authenticated tenant API needs an explicit permission when delegated access is configured",
                    api.span,
                );
                valid = false;
            }
        }
    }
    let protected = program
        .pages
        .iter()
        .any(|page| page.requires_auth || !page.permissions.is_empty())
        || program.forms.iter().any(|form| {
            form.actions
                .iter()
                .any(|action| action.requires_auth || !action.permissions.is_empty())
        })
        || program.cruds.iter().any(|crud| {
            crud.requires_auth
                || !crud.permissions.is_empty()
                || !crud.create_permissions.is_empty()
                || !crud.edit_permissions.is_empty()
                || !crud.delete_permissions.is_empty()
        })
        || program
            .tableviews
            .iter()
            .any(|tableview| tableview.requires_auth || !tableview.permissions.is_empty())
        || program
            .apis
            .iter()
            .any(|api| api.requires_auth || !api.permissions.is_empty());
    if protected && program.auth.is_empty() {
        diagnostic(
            path,
            "E-AUTH-003",
            "protected routes require an auth definition",
            1,
            1,
        );
        valid = false;
    }
    valid
}

fn project_optional_setting(path: &str, key: &str) -> Result<Option<String>, String> {
    if let Ok(value) = env::var(key) {
        return Ok((!value.trim().is_empty()).then_some(value));
    }
    let source_path = std::path::Path::new(path);
    let project_directory = source_path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| std::path::Path::new("."));
    let env_path = project_directory.join(".env");
    if !env_path.is_file() {
        return Ok(None);
    }
    let env_path_string = env_path.to_string_lossy();
    Ok(read_env_value(&env_path_string, key)?.filter(|value| !value.trim().is_empty()))
}

fn project_upload_storage_config(
    path: &str,
    project_root: &Path,
) -> Result<zelyra_web::file_storage::UploadStorageConfig, String> {
    use zelyra_web::file_storage::{
        FileStorageBackend, FtpsStorageBackend, LegacyFtpStorageBackend, LegacyFtpStorageConfig,
        RcloneStorageBackend, RcloneStorageConfig, S3StorageBackend, S3StorageConfig,
        SftpStorageBackend, TenantStorageRegistry, UploadStorageConfig, WebDavStorageBackend,
    };

    let backend =
        project_optional_setting(path, "ZELYRA_STORAGE_BACKEND")?.unwrap_or_else(|| "local".into());
    match backend.as_str() {
        "local" => {
            for key in [
                "ZELYRA_STORAGE_S3_ENDPOINT",
                "ZELYRA_STORAGE_S3_REGION",
                "ZELYRA_STORAGE_S3_BUCKET",
                "ZELYRA_STORAGE_S3_ACCESS_KEY_ID",
                "ZELYRA_STORAGE_S3_SECRET_ACCESS_KEY",
                "ZELYRA_STORAGE_S3_PREFIX",
                "ZELYRA_STORAGE_S3_ALLOW_PRIVATE_ENDPOINT",
                "ZELYRA_STORAGE_S3_ALLOW_LOCAL_HTTP",
                "ZELYRA_STORAGE_S3_CA_CERT",
                "ZELYRA_STORAGE_ACCOUNTS_FILE",
            ] {
                if project_optional_setting(path, key)?.is_some() {
                    return Err(if key == "ZELYRA_STORAGE_ACCOUNTS_FILE" {
                        format!(
                            "{key} is configured; set ZELYRA_STORAGE_BACKEND=tenant_accounts to enable tenant storage"
                        )
                    } else {
                        format!(
                            "{key} is configured; set ZELYRA_STORAGE_BACKEND=s3 to enable S3 storage"
                        )
                    });
                }
            }
            if project_bool_setting(path, "ZELYRA_STORAGE_ALLOW_INSECURE_FTP", false)? {
                return Err("ZELYRA_STORAGE_ALLOW_INSECURE_FTP requires ZELYRA_STORAGE_BACKEND=tenant_accounts".into());
            }
            if project_bool_setting(path, "ZELYRA_STORAGE_RCLONE_ENABLED", false)? {
                return Err(
                    "ZELYRA_STORAGE_RCLONE_ENABLED requires ZELYRA_STORAGE_BACKEND=tenant_accounts"
                        .into(),
                );
            }
            Ok(UploadStorageConfig::LocalRoot(
                project_root.join("storage/zelyra"),
            ))
        }
        "s3" => {
            if project_optional_setting(path, "ZELYRA_STORAGE_ACCOUNTS_FILE")?.is_some() {
                return Err(
                    "ZELYRA_STORAGE_ACCOUNTS_FILE requires ZELYRA_STORAGE_BACKEND=tenant_accounts"
                        .into(),
                );
            }
            if project_bool_setting(path, "ZELYRA_STORAGE_ALLOW_INSECURE_FTP", false)? {
                return Err("ZELYRA_STORAGE_ALLOW_INSECURE_FTP requires ZELYRA_STORAGE_BACKEND=tenant_accounts".into());
            }
            if project_bool_setting(path, "ZELYRA_STORAGE_RCLONE_ENABLED", false)? {
                return Err(
                    "ZELYRA_STORAGE_RCLONE_ENABLED requires ZELYRA_STORAGE_BACKEND=tenant_accounts"
                        .into(),
                );
            }
            let required = |key: &str| {
                project_optional_setting(path, key)?
                    .ok_or_else(|| format!("{key} is required when S3 storage is enabled"))
            };
            let allow_private_endpoint =
                project_bool_setting(path, "ZELYRA_STORAGE_S3_ALLOW_PRIVATE_ENDPOINT", false)?;
            let allow_local_http =
                project_bool_setting(path, "ZELYRA_STORAGE_S3_ALLOW_LOCAL_HTTP", false)?;
            let mut config = S3StorageConfig::new(
                required("ZELYRA_STORAGE_S3_ENDPOINT")?,
                required("ZELYRA_STORAGE_S3_REGION")?,
                required("ZELYRA_STORAGE_S3_BUCKET")?,
                required("ZELYRA_STORAGE_S3_ACCESS_KEY_ID")?,
                required("ZELYRA_STORAGE_S3_SECRET_ACCESS_KEY")?,
            );
            if let Some(prefix) = project_optional_setting(path, "ZELYRA_STORAGE_S3_PREFIX")? {
                config = config.with_prefix(prefix);
            }
            if allow_private_endpoint {
                config = config.with_private_endpoint_access(true);
            }
            if allow_local_http {
                config = config.with_local_http(true);
            }
            if let Some(certificate_path) =
                project_optional_setting(path, "ZELYRA_STORAGE_S3_CA_CERT")?
            {
                let pem = project_storage_ca_certificate(path, &certificate_path)?;
                config = config.with_root_certificate_pem(pem);
            }
            let backend = S3StorageBackend::new(config)
                .map_err(|error| format!("invalid S3 storage configuration: {error}"))?;
            Ok(UploadStorageConfig::Backend(Arc::new(backend)))
        }
        "tenant_accounts" => {
            for key in [
                "ZELYRA_STORAGE_S3_ENDPOINT",
                "ZELYRA_STORAGE_S3_REGION",
                "ZELYRA_STORAGE_S3_BUCKET",
                "ZELYRA_STORAGE_S3_ACCESS_KEY_ID",
                "ZELYRA_STORAGE_S3_SECRET_ACCESS_KEY",
                "ZELYRA_STORAGE_S3_PREFIX",
                "ZELYRA_STORAGE_S3_ALLOW_PRIVATE_ENDPOINT",
                "ZELYRA_STORAGE_S3_ALLOW_LOCAL_HTTP",
                "ZELYRA_STORAGE_S3_CA_CERT",
            ] {
                if project_optional_setting(path, key)?.is_some() {
                    return Err(format!(
                        "{key} cannot be combined with ZELYRA_STORAGE_BACKEND=tenant_accounts"
                    ));
                }
            }
            let accounts_file = project_optional_setting(path, "ZELYRA_STORAGE_ACCOUNTS_FILE")?
                .ok_or_else(|| {
                    "ZELYRA_STORAGE_ACCOUNTS_FILE is required when tenant_accounts storage is enabled"
                        .to_owned()
                })?;
            let mut document = read_tenant_storage_accounts(path, &accounts_file)?;
            if document.accounts.is_empty() || document.accounts.len() > 1_000 {
                return Err(
                    "storage accounts file must contain between 1 and 1000 tenant accounts".into(),
                );
            }
            let allow_legacy_ftp =
                project_bool_setting(path, "ZELYRA_STORAGE_ALLOW_INSECURE_FTP", false)?;
            let allow_rclone = project_bool_setting(path, "ZELYRA_STORAGE_RCLONE_ENABLED", false)?;
            let mut registry = TenantStorageRegistry::default();
            for mut account in document.accounts.drain(..) {
                let backend_kind = account.backend.as_str();
                let governance = account.take_governance_metadata()?;
                let backend: Arc<dyn FileStorageBackend> = match account.backend {
                    TenantStorageBackendKind::Local => {
                        if account.has_s3_settings()
                            || account.has_sftp_settings()
                            || account.has_webdav_settings()
                            || account.has_ftps_settings()
                            || account.has_ftp_settings()
                            || account.has_rclone_settings()
                            || account.root.is_none()
                        {
                            return Err(format!(
                                "tenant {} local storage requires only a `root` path",
                                account.tenant_id
                            ));
                        }
                        let root = account.root.take().expect("validated local root");
                        let root =
                            tenant_local_storage_root(root, project_root, account.tenant_id)?;
                        let local =
                            zelyra_web::file_storage::FileStorage::new(root).map_err(|error| {
                                format!(
                                    "tenant {} local storage is invalid: {error}",
                                    account.tenant_id
                                )
                            })?;
                        Arc::new(local)
                    }
                    TenantStorageBackendKind::S3 => {
                        if account.root.is_some()
                            || account.has_sftp_settings()
                            || account.has_webdav_settings()
                            || account.has_ftps_settings()
                            || account.has_ftp_settings()
                            || account.has_rclone_settings()
                        {
                            return Err(format!(
                                "tenant {} S3 storage must not set `root`, SFTP, or WebDAV fields",
                                account.tenant_id
                            ));
                        }
                        if account.endpoint.is_none()
                            || account.region.is_none()
                            || account.bucket.is_none()
                            || account.access_key_id.is_none()
                            || account.secret_access_key.is_none()
                        {
                            return Err(format!(
                                "tenant {} S3 account requires endpoint, region, bucket, access_key_id, and secret_access_key",
                                account.tenant_id
                            ));
                        }
                        let mut access_key_id =
                            Zeroizing::new(account.required_secret("access_key_id")?);
                        let mut secret_access_key =
                            Zeroizing::new(account.required_secret("secret_access_key")?);
                        let mut config = S3StorageConfig::new(
                            account.required("endpoint")?,
                            account.required("region")?,
                            account.required("bucket")?,
                            std::mem::take(&mut *access_key_id),
                            std::mem::take(&mut *secret_access_key),
                        );
                        if let Some(prefix) = account.prefix.take() {
                            config = config.with_prefix(prefix);
                        }
                        if account.allow_private_endpoint.unwrap_or(false) {
                            config = config.with_private_endpoint_access(true);
                        }
                        if account.allow_local_http.unwrap_or(false) {
                            config = config.with_local_http(true);
                        }
                        if let Some(certificate_path) = account.ca_certificate.take() {
                            let pem = project_storage_ca_certificate(
                                path,
                                certificate_path.to_string_lossy().as_ref(),
                            )?;
                            config = config.with_root_certificate_pem(pem);
                        }
                        let s3 = S3StorageBackend::new(config).map_err(|error| {
                            format!(
                                "tenant {} S3 storage is invalid: {error}",
                                account.tenant_id
                            )
                        })?;
                        Arc::new(s3)
                    }
                    TenantStorageBackendKind::Sftp => {
                        if account.has_s3_settings()
                            || account.has_webdav_settings()
                            || account.has_ftps_settings()
                            || account.has_ftp_settings()
                            || account.has_rclone_settings()
                            || account.root.is_none()
                            || account.sftp_host.is_none()
                            || account.sftp_port.is_none()
                            || account.sftp_username.is_none()
                            || account.sftp_password.is_none()
                            || account.sftp_host_key_sha256.is_none()
                        {
                            return Err(format!(
                                "tenant {} SFTP storage requires root, sftp_host, sftp_port, sftp_username, sftp_password, and sftp_host_key_sha256 only",
                                account.tenant_id
                            ));
                        }
                        let mut password =
                            Zeroizing::new(account.required_sftp_secret("sftp_password")?);
                        let root = account
                            .root
                            .take()
                            .expect("validated SFTP root")
                            .to_string_lossy()
                            .into_owned();
                        let config = zelyra_web::file_storage::SftpStorageConfig::new(
                            account.required_sftp("sftp_host")?,
                            account.sftp_port.take().expect("validated SFTP port"),
                            account.required_sftp("sftp_username")?,
                            std::mem::take(&mut *password),
                            account.required_sftp("sftp_host_key_sha256")?,
                            root,
                        );
                        let sftp = SftpStorageBackend::new(config).map_err(|error| {
                            format!(
                                "tenant {} SFTP storage is invalid: {error}",
                                account.tenant_id
                            )
                        })?;
                        Arc::new(sftp)
                    }
                    TenantStorageBackendKind::Webdav => {
                        if account.has_s3_settings()
                            || account.has_sftp_settings()
                            || account.has_ftps_settings()
                            || account.has_ftp_settings()
                            || account.has_rclone_settings()
                            || account.root.is_none()
                            || account.webdav_endpoint.is_none()
                            || account.webdav_username.is_none()
                            || account.webdav_password.is_none()
                        {
                            return Err(format!(
                                "tenant {} WebDAV storage requires root, webdav_endpoint, webdav_username, and webdav_password only",
                                account.tenant_id
                            ));
                        }
                        let mut password =
                            Zeroizing::new(account.required_webdav_secret("webdav_password")?);
                        let root = account
                            .root
                            .take()
                            .expect("validated WebDAV root")
                            .to_string_lossy()
                            .into_owned();
                        let mut config = zelyra_web::file_storage::WebDavStorageConfig::new(
                            account.required_webdav("webdav_endpoint")?,
                            account.required_webdav("webdav_username")?,
                            std::mem::take(&mut *password),
                            root,
                        );
                        if account.webdav_allow_local_http.unwrap_or(false) {
                            config = config.with_local_http(true);
                        }
                        let webdav = WebDavStorageBackend::new(config).map_err(|error| {
                            format!(
                                "tenant {} WebDAV storage is invalid: {error}",
                                account.tenant_id
                            )
                        })?;
                        Arc::new(webdav)
                    }
                    TenantStorageBackendKind::Ftps => {
                        if account.has_s3_settings()
                            || account.has_sftp_settings()
                            || account.has_webdav_settings()
                            || account.root.is_none()
                            || account.ftps_host.is_none()
                            || account.ftps_port.is_none()
                            || account.ftps_username.is_none()
                            || account.ftps_password.is_none()
                        {
                            return Err(format!(
                                "tenant {} FTPS storage requires root, ftps_host, ftps_port, ftps_username, and ftps_password only",
                                account.tenant_id
                            ));
                        }
                        let mut password =
                            Zeroizing::new(account.required_ftps_secret("ftps_password")?);
                        let root = account
                            .root
                            .take()
                            .expect("validated FTPS root")
                            .to_string_lossy()
                            .into_owned();
                        let mut config = zelyra_web::file_storage::FtpsStorageConfig::new(
                            account.required_ftps("ftps_host")?,
                            account.ftps_port.take().expect("validated FTPS port"),
                            account.required_ftps("ftps_username")?,
                            std::mem::take(&mut *password),
                            root,
                        );
                        if let Some(certificate_path) = account.ftps_ca_certificate.take() {
                            let pem = project_storage_ca_certificate(
                                path,
                                certificate_path.to_string_lossy().as_ref(),
                            )?;
                            config = config.with_root_certificate_pem(pem.into_bytes());
                        }
                        let ftps = FtpsStorageBackend::new(config).map_err(|error| {
                            format!(
                                "tenant {} FTPS storage is invalid: {error}",
                                account.tenant_id
                            )
                        })?;
                        Arc::new(ftps)
                    }
                    TenantStorageBackendKind::Ftp => {
                        if !allow_legacy_ftp {
                            return Err("legacy FTP is disabled; set ZELYRA_STORAGE_ALLOW_INSECURE_FTP=true only after accepting its unencrypted credential and data transport".into());
                        }
                        if account.has_s3_settings()
                            || account.has_sftp_settings()
                            || account.has_webdav_settings()
                            || account.has_ftps_settings()
                            || account.root.is_none()
                            || account.ftp_host.is_none()
                            || account.ftp_port.is_none()
                            || account.ftp_username.is_none()
                            || account.ftp_password.is_none()
                        {
                            return Err(format!(
                                "tenant {} legacy FTP storage requires root, ftp_host, ftp_port, ftp_username, and ftp_password only",
                                account.tenant_id
                            ));
                        }
                        let mut password = Zeroizing::new(account.required_ftp_secret()?);
                        let root = account
                            .root
                            .take()
                            .expect("validated FTP root")
                            .to_string_lossy()
                            .into_owned();
                        let config = LegacyFtpStorageConfig::new(
                            account.ftp_host.take().expect("validated FTP host"),
                            account.ftp_port.take().expect("validated FTP port"),
                            account.ftp_username.take().expect("validated FTP username"),
                            std::mem::take(&mut *password),
                            root,
                        )
                        .with_explicit_insecure_transport();
                        let ftp = LegacyFtpStorageBackend::new(config).map_err(|error| {
                            format!(
                                "tenant {} legacy FTP storage is invalid: {error}",
                                account.tenant_id
                            )
                        })?;
                        Arc::new(ftp)
                    }
                    TenantStorageBackendKind::Rclone => {
                        if !allow_rclone {
                            return Err("rclone storage is disabled; set ZELYRA_STORAGE_RCLONE_ENABLED=true after installing and reviewing the fixed rclone executable and private remote config".into());
                        }
                        if account.has_s3_settings()
                            || account.has_sftp_settings()
                            || account.has_webdav_settings()
                            || account.has_ftps_settings()
                            || account.has_ftp_settings()
                            || account.root.is_none()
                            || account.rclone_program.is_none()
                            || account.rclone_config_file.is_none()
                            || account.rclone_remote.is_none()
                        {
                            return Err(format!(
                                "tenant {} rclone storage requires root, rclone_program, rclone_config_file, and rclone_remote only",
                                account.tenant_id
                            ));
                        }
                        let rclone_config = RcloneStorageConfig::new(
                            account
                                .rclone_program
                                .take()
                                .expect("validated rclone program"),
                            account
                                .rclone_config_file
                                .take()
                                .expect("validated rclone config"),
                            account
                                .rclone_remote
                                .take()
                                .expect("validated rclone remote"),
                            account
                                .root
                                .take()
                                .expect("validated rclone root")
                                .to_string_lossy()
                                .into_owned(),
                        )
                        .with_explicit_process_grant();
                        let rclone = RcloneStorageBackend::new(rclone_config).map_err(|error| {
                            format!(
                                "tenant {} rclone storage is invalid: {error}",
                                account.tenant_id
                            )
                        })?;
                        Arc::new(rclone)
                    }
                };
                let info = zelyra_web::file_storage::TenantStorageAccountInfo {
                    tenant_id: account.tenant_id,
                    backend_kind: backend_kind.to_owned(),
                    provider_label: governance.provider_label,
                    location: governance.location,
                    operator: governance.operator,
                    quota_bytes: governance.quota_bytes,
                    active: governance.active,
                    capabilities: backend.capabilities(),
                };
                registry
                    .register_with_info(info, backend)
                    .map_err(|error| {
                        format!(
                            "invalid storage account for tenant {}: {error}",
                            account.tenant_id
                        )
                    })?;
            }
            Ok(UploadStorageConfig::TenantAccounts(Arc::new(registry)))
        }
        _ => Err("ZELYRA_STORAGE_BACKEND must be `local`, `s3`, or `tenant_accounts`".into()),
    }
}

const MAX_TENANT_STORAGE_CONFIG_BYTES: u64 = 64 * 1024;

fn tenant_local_storage_root(
    configured_root: PathBuf,
    project_root: &Path,
    tenant_id: i64,
) -> Result<PathBuf, String> {
    let candidate = if configured_root.is_absolute() {
        configured_root
    } else {
        project_root.join(configured_root)
    };
    let root_existed = fs::symlink_metadata(&candidate).is_ok();
    fs::create_dir_all(&candidate)
        .map_err(|_| format!("tenant {tenant_id} local storage directory cannot be created"))?;
    let canonical_root = fs::canonicalize(&candidate)
        .map_err(|_| format!("tenant {tenant_id} local storage directory is invalid"))?;
    let canonical_project = fs::canonicalize(project_root)
        .map_err(|_| "project directory cannot be resolved for local storage".to_owned())?;
    let is_filesystem_root = canonical_root.parent().is_none();
    if is_filesystem_root
        || canonical_root == canonical_project
        || canonical_project.starts_with(&canonical_root)
    {
        return Err(format!(
            "tenant {tenant_id} local storage must use a dedicated directory, not the project directory or a parent"
        ));
    }
    #[cfg(unix)]
    if root_existed {
        use std::os::unix::fs::PermissionsExt;
        let metadata = fs::symlink_metadata(&canonical_root)
            .map_err(|_| format!("tenant {tenant_id} local storage directory is invalid"))?;
        if !metadata.file_type().is_dir() || metadata.permissions().mode() & 0o077 != 0 {
            return Err(format!(
                "tenant {tenant_id} existing local storage directory must already be private (mode 0700 or stricter)"
            ));
        }
    }
    Ok(canonical_root)
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct TenantStorageAccountsDocument {
    accounts: Vec<TenantStorageAccountConfig>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct TenantStorageAccountConfig {
    tenant_id: i64,
    backend: TenantStorageBackendKind,
    provider_label: Option<String>,
    location: Option<String>,
    operator: Option<String>,
    quota_bytes: Option<u64>,
    active: Option<bool>,
    root: Option<PathBuf>,
    endpoint: Option<String>,
    region: Option<String>,
    bucket: Option<String>,
    access_key_id: Option<String>,
    secret_access_key: Option<String>,
    prefix: Option<String>,
    allow_private_endpoint: Option<bool>,
    allow_local_http: Option<bool>,
    ca_certificate: Option<PathBuf>,
    sftp_host: Option<String>,
    sftp_port: Option<u16>,
    sftp_username: Option<String>,
    sftp_password: Option<String>,
    sftp_host_key_sha256: Option<String>,
    webdav_endpoint: Option<String>,
    webdav_username: Option<String>,
    webdav_password: Option<String>,
    webdav_allow_local_http: Option<bool>,
    ftps_host: Option<String>,
    ftps_port: Option<u16>,
    ftps_username: Option<String>,
    ftps_password: Option<String>,
    ftps_ca_certificate: Option<PathBuf>,
    ftp_host: Option<String>,
    ftp_port: Option<u16>,
    ftp_username: Option<String>,
    ftp_password: Option<String>,
    rclone_program: Option<PathBuf>,
    rclone_config_file: Option<PathBuf>,
    rclone_remote: Option<String>,
}

impl Drop for TenantStorageAccountConfig {
    fn drop(&mut self) {
        self.access_key_id.zeroize();
        self.secret_access_key.zeroize();
        self.sftp_password.zeroize();
        self.webdav_password.zeroize();
        self.ftps_password.zeroize();
        self.ftp_password.zeroize();
    }
}

impl TenantStorageAccountConfig {
    fn has_s3_settings(&self) -> bool {
        self.endpoint.is_some()
            || self.region.is_some()
            || self.bucket.is_some()
            || self.access_key_id.is_some()
            || self.secret_access_key.is_some()
            || self.prefix.is_some()
            || self.allow_private_endpoint.is_some()
            || self.allow_local_http.is_some()
            || self.ca_certificate.is_some()
    }

    fn has_sftp_settings(&self) -> bool {
        self.sftp_host.is_some()
            || self.sftp_port.is_some()
            || self.sftp_username.is_some()
            || self.sftp_password.is_some()
            || self.sftp_host_key_sha256.is_some()
    }

    fn has_webdav_settings(&self) -> bool {
        self.webdav_endpoint.is_some()
            || self.webdav_username.is_some()
            || self.webdav_password.is_some()
            || self.webdav_allow_local_http.is_some()
    }

    fn has_ftps_settings(&self) -> bool {
        self.ftps_host.is_some()
            || self.ftps_port.is_some()
            || self.ftps_username.is_some()
            || self.ftps_password.is_some()
            || self.ftps_ca_certificate.is_some()
    }

    fn has_ftp_settings(&self) -> bool {
        self.ftp_host.is_some()
            || self.ftp_port.is_some()
            || self.ftp_username.is_some()
            || self.ftp_password.is_some()
    }

    fn has_rclone_settings(&self) -> bool {
        self.rclone_program.is_some()
            || self.rclone_config_file.is_some()
            || self.rclone_remote.is_some()
    }

    fn take_governance_metadata(&mut self) -> Result<TenantStorageGovernanceMetadata, String> {
        let provider_label = self
            .provider_label
            .take()
            .map(|value| {
                let trimmed = value.trim();
                if trimmed.is_empty()
                    || trimmed.len() > 64
                    || !trimmed
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte))
                {
                    return Err(format!(
                        "tenant {} storage provider_label is invalid",
                        self.tenant_id
                    ));
                }
                Ok(trimmed.to_owned())
            })
            .transpose()?;
        let location = self
            .location
            .take()
            .map(|value| {
                let trimmed = value.trim();
                if trimmed.is_empty() || trimmed.len() > 64 || trimmed.chars().any(char::is_control)
                {
                    return Err(format!(
                        "tenant {} storage location is invalid",
                        self.tenant_id
                    ));
                }
                Ok(trimmed.to_owned())
            })
            .transpose()?;
        let operator = self
            .operator
            .take()
            .map(|value| {
                let trimmed = value.trim();
                if trimmed.is_empty()
                    || trimmed.len() > 128
                    || trimmed.chars().any(char::is_control)
                {
                    return Err(format!(
                        "tenant {} storage operator is invalid",
                        self.tenant_id
                    ));
                }
                Ok(trimmed.to_owned())
            })
            .transpose()?;
        let quota_bytes = self.quota_bytes.take();
        if quota_bytes.is_some_and(|quota| quota == 0) {
            return Err(format!(
                "tenant {} storage quota_bytes must be positive",
                self.tenant_id
            ));
        }
        let active = self.active.unwrap_or(true);
        Ok(TenantStorageGovernanceMetadata {
            provider_label,
            location,
            operator,
            quota_bytes,
            active,
        })
    }

    fn required_ftp_secret(&mut self) -> Result<String, String> {
        self.ftp_password.take().ok_or_else(|| {
            format!(
                "tenant {} legacy FTP account requires `ftp_password`",
                self.tenant_id
            )
        })
    }

    fn required_ftps(&mut self, field: &str) -> Result<String, String> {
        match field {
            "ftps_host" => self.ftps_host.take(),
            "ftps_username" => self.ftps_username.take(),
            _ => None,
        }
        .ok_or_else(|| format!("tenant {} FTPS account requires `{field}`", self.tenant_id))
    }

    fn required_ftps_secret(&mut self, field: &str) -> Result<String, String> {
        match field {
            "ftps_password" => self.ftps_password.take(),
            _ => None,
        }
        .ok_or_else(|| format!("tenant {} FTPS account requires `{field}`", self.tenant_id))
    }

    fn required_webdav(&mut self, field: &str) -> Result<String, String> {
        match field {
            "webdav_endpoint" => self.webdav_endpoint.take(),
            "webdav_username" => self.webdav_username.take(),
            _ => None,
        }
        .ok_or_else(|| {
            format!(
                "tenant {} WebDAV account requires `{field}`",
                self.tenant_id
            )
        })
    }

    fn required_webdav_secret(&mut self, field: &str) -> Result<String, String> {
        match field {
            "webdav_password" => self.webdav_password.take(),
            _ => None,
        }
        .ok_or_else(|| {
            format!(
                "tenant {} WebDAV account requires `{field}`",
                self.tenant_id
            )
        })
    }

    fn required_sftp(&mut self, field: &str) -> Result<String, String> {
        match field {
            "sftp_host" => self.sftp_host.take(),
            "sftp_username" => self.sftp_username.take(),
            "sftp_host_key_sha256" => self.sftp_host_key_sha256.take(),
            _ => None,
        }
        .ok_or_else(|| format!("tenant {} SFTP account requires `{field}`", self.tenant_id))
    }

    fn required_sftp_secret(&mut self, field: &str) -> Result<String, String> {
        match field {
            "sftp_password" => self.sftp_password.take(),
            _ => None,
        }
        .ok_or_else(|| format!("tenant {} SFTP account requires `{field}`", self.tenant_id))
    }

    fn required(&mut self, field: &str) -> Result<String, String> {
        match field {
            "endpoint" => self.endpoint.take(),
            "region" => self.region.take(),
            "bucket" => self.bucket.take(),
            _ => None,
        }
        .ok_or_else(|| format!("tenant {} S3 account requires `{field}`", self.tenant_id))
    }

    fn required_secret(&mut self, field: &str) -> Result<String, String> {
        match field {
            "access_key_id" => self.access_key_id.take(),
            "secret_access_key" => self.secret_access_key.take(),
            _ => None,
        }
        .ok_or_else(|| format!("tenant {} S3 account requires `{field}`", self.tenant_id))
    }
}

#[derive(Clone, Copy, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum TenantStorageBackendKind {
    Local,
    S3,
    Sftp,
    Webdav,
    Ftps,
    Ftp,
    Rclone,
}

struct TenantStorageGovernanceMetadata {
    provider_label: Option<String>,
    location: Option<String>,
    operator: Option<String>,
    quota_bytes: Option<u64>,
    active: bool,
}

impl TenantStorageBackendKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Local => "local",
            Self::S3 => "s3",
            Self::Sftp => "sftp",
            Self::Webdav => "webdav",
            Self::Ftps => "ftps",
            Self::Ftp => "ftp",
            Self::Rclone => "rclone",
        }
    }
}

fn read_tenant_storage_accounts(
    entry_path: &str,
    configured_path: &str,
) -> Result<TenantStorageAccountsDocument, String> {
    let configured_path = PathBuf::from(configured_path);
    let project_directory = Path::new(entry_path)
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let path = if configured_path.is_absolute() {
        configured_path
    } else {
        project_directory.join(configured_path)
    };
    let metadata = fs::symlink_metadata(&path)
        .map_err(|_| "cannot inspect tenant storage accounts file".to_owned())?;
    if !metadata.file_type().is_file() || metadata.len() > MAX_TENANT_STORAGE_CONFIG_BYTES {
        return Err(
            "tenant storage accounts file must be a regular file no larger than 64 KiB".into(),
        );
    }
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW);
    }
    let file = options
        .open(&path)
        .map_err(|_| "cannot open tenant storage accounts file".to_owned())?;
    let opened_metadata = file
        .metadata()
        .map_err(|_| "cannot inspect tenant storage accounts file".to_owned())?;
    if !opened_metadata.is_file() || opened_metadata.len() > MAX_TENANT_STORAGE_CONFIG_BYTES {
        return Err(
            "tenant storage accounts file must be a regular file no larger than 64 KiB".into(),
        );
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if opened_metadata.permissions().mode() & 0o077 != 0 {
            return Err("tenant storage accounts file permissions must be 0600 or stricter".into());
        }
    }
    let mut bytes = Zeroizing::new(Vec::with_capacity(opened_metadata.len() as usize));
    file.take(MAX_TENANT_STORAGE_CONFIG_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "cannot read tenant storage accounts file".to_owned())?;
    if bytes.len() as u64 > MAX_TENANT_STORAGE_CONFIG_BYTES {
        return Err("tenant storage accounts file exceeds 64 KiB".into());
    }
    let source = std::str::from_utf8(&bytes)
        .map_err(|_| "tenant storage accounts file must be UTF-8 TOML".to_owned())?;
    toml::from_str(source).map_err(|_| "tenant storage accounts file is invalid TOML".to_owned())
}

fn project_bool_setting(path: &str, key: &str, default: bool) -> Result<bool, String> {
    match project_optional_setting(path, key)?.as_deref() {
        None => Ok(default),
        Some("true") => Ok(true),
        Some("false") => Ok(false),
        Some(_) => Err(format!("{key} must be `true` or `false`")),
    }
}

fn project_storage_ca_certificate(
    entry_path: &str,
    configured_path: &str,
) -> Result<String, String> {
    const MAX_STORAGE_CA_CERTIFICATE_BYTES: u64 = 64 * 1024;
    let configured_path = PathBuf::from(configured_path);
    let project_directory = Path::new(entry_path)
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let certificate_path = if configured_path.is_absolute() {
        configured_path
    } else {
        project_directory.join(configured_path)
    };
    let metadata = fs::symlink_metadata(&certificate_path)
        .map_err(|error| format!("cannot inspect ZELYRA_STORAGE_S3_CA_CERT file: {error}"))?;
    if !metadata.file_type().is_file() || metadata.len() > MAX_STORAGE_CA_CERTIFICATE_BYTES {
        return Err(
            "ZELYRA_STORAGE_S3_CA_CERT must name a regular PEM file no larger than 64 KiB".into(),
        );
    }
    let pem = fs::read(&certificate_path)
        .map_err(|error| format!("cannot read ZELYRA_STORAGE_S3_CA_CERT file: {error}"))?;
    if pem.len() as u64 > MAX_STORAGE_CA_CERTIFICATE_BYTES {
        return Err("ZELYRA_STORAGE_S3_CA_CERT exceeds 64 KiB".into());
    }
    String::from_utf8(pem)
        .map_err(|_| "ZELYRA_STORAGE_S3_CA_CERT must contain UTF-8 PEM text".into())
}

fn password_reset_mailer_from_environment(
    path: &str,
    database_url: &str,
    reset_table: &str,
) -> Result<zelyra_web::PasswordResetMailer, String> {
    let required = |name: &str| {
        project_optional_setting(path, name)?
            .ok_or_else(|| format!("{name} is required when password reset is enabled"))
    };
    let host = required("ZELYRA_SMTP_HOST")?;
    let security = project_optional_setting(path, "ZELYRA_SMTP_SECURITY")?
        .unwrap_or_else(|| "implicit_tls".into());
    let default_port = match security.as_str() {
        "implicit_tls" => 465,
        "starttls" => 587,
        "local_plaintext" => 25,
        _ => {
            return Err(
                "ZELYRA_SMTP_SECURITY must be implicit_tls, starttls, or local_plaintext".into(),
            )
        }
    };
    let port = project_optional_setting(path, "ZELYRA_SMTP_PORT")?
        .map(|value| {
            value
                .parse::<u16>()
                .ok()
                .filter(|port| *port > 0)
                .ok_or_else(|| "ZELYRA_SMTP_PORT must be between 1 and 65535".to_owned())
        })
        .transpose()?
        .unwrap_or(default_port);
    let username = project_optional_setting(path, "ZELYRA_SMTP_USERNAME")?;
    let password = project_optional_setting(path, "ZELYRA_SMTP_PASSWORD")?;
    let ca_certificate_pem = project_optional_setting(path, "ZELYRA_SMTP_CA_CERT")?
        .as_deref()
        .map(|configured_path| project_smtp_ca_certificate(path, configured_path))
        .transpose()?;
    let from = required("ZELYRA_SMTP_FROM")?;
    let base_url = required("ZELYRA_PUBLIC_BASE_URL")?;
    let delivery_key = required("ZELYRA_RESET_DELIVERY_KEY")?;
    zelyra_web::PasswordResetMailer::smtp_with_outbox(zelyra_web::PasswordResetSmtpConfig {
        host: &host,
        port,
        security: &security,
        username: username.as_deref(),
        password: password.as_deref(),
        ca_certificate_pem: ca_certificate_pem.as_deref(),
        from: &from,
        base_url: &base_url,
        database_url,
        reset_table,
        delivery_key: &delivery_key,
    })
}

fn validate_cruds(path: &str, program: &zelyra_ast::Program, schema: &Schema) -> bool {
    let mut valid = true;
    let mut names = HashSet::new();
    let mut tables = HashSet::new();
    for crud in &program.cruds {
        if !names.insert(crud.name.clone()) {
            diagnostic(
                path,
                "E-CRUD-002",
                &format!("duplicate CRUD resource `{}`", crud.name),
                crud.span.line,
                crud.span.column,
            );
            valid = false;
        }
        if !tables.insert(crud.table.clone()) {
            diagnostic(
                path,
                "E-CRUD-003",
                &format!("table `{}` already has a CRUD resource", crud.table),
                crud.span.line,
                crud.span.column,
            );
            valid = false;
        }
        if !schema.tables.iter().any(|table| table.name == crud.table) {
            diagnostic(
                path,
                "E-CRUD-001",
                &format!("CRUD resource refers to unknown table `{}`", crud.table),
                crud.span.line,
                crud.span.column,
            );
            valid = false;
            continue;
        }
        let configured_columns = crud
            .view
            .fields
            .iter()
            .chain(&crud.list)
            .chain(&crud.search)
            .chain(&crud.filters);
        for column in configured_columns {
            if !crud_column_exists(program, schema, crud, column) {
                diagnostic(
                    path,
                    "E-CRUD-004",
                    &format!(
                        "CRUD column {column} does not exist in table {}",
                        crud.table
                    ),
                    crud.span.line,
                    crud.span.column,
                );
                valid = false;
            }
        }
        let crud_table = schema
            .tables
            .iter()
            .find(|table| table.name == crud.table)
            .expect("CRUD table existence was checked above");
        for child in &crud.children {
            if !validate_crud_child_relation(path, program, schema, crud, child, crud_table) {
                valid = false;
            }
        }
        for (label, configured, require_nullable) in [
            ("unread", crud.unread_column.as_deref(), true),
            ("expires", crud.expires_column.as_deref(), false),
        ] {
            let Some(column_name) = configured else {
                continue;
            };
            let column = crud_table
                .columns
                .iter()
                .find(|column| column.name == column_name);
            let valid_timestamp = column.is_some_and(|column| {
                let sql_type = column.sql_type.to_ascii_uppercase();
                (sql_type.contains("TIMESTAMP") || sql_type.contains("DATETIME"))
                    && (!require_nullable || column.nullable)
            });
            if !valid_timestamp {
                let expected = if require_nullable {
                    "nullable timestamp"
                } else {
                    "timestamp"
                };
                diagnostic_with_span(
                    path,
                    "E-CRUD-007",
                    &format!(
                        "CRUD {label} column `{column_name}` must be a {expected} column on table `{}`",
                        crud.table,
                    ),
                    crud.span,
                );
                valid = false;
            }
        }
        if crud.unread_column.is_some()
            && (!crud.requires_auth
                || !program.auth.iter().any(|auth| auth.session_table.is_some()))
        {
            diagnostic_with_span(
                path,
                "E-CRUD-007",
                "CRUD unread markers require `requires auth` and database-backed auth sessions",
                crud.span,
            );
            valid = false;
        }
        if let Some(tenant_column) = crud.tenant_column.as_deref() {
            let fail_tenant = |message: &str| {
                diagnostic_with_span(path, "E-TENANT-002", message, crud.span);
            };
            if !crud.requires_auth {
                fail_tenant("tenant-scoped CRUD must declare `requires auth`");
                valid = false;
            }
            if !program.auth.iter().any(|auth| {
                (auth.membership_table.is_some() || auth.tenant_owner_table.is_some())
                    && auth.session_table.is_some()
            }) {
                fail_tenant(
                    "tenant-scoped CRUD requires auth with database sessions and `memberships` or `tenant_owner`",
                );
                valid = false;
            }
            let table = schema
                .tables
                .iter()
                .find(|table| table.name == crud.table)
                .expect("CRUD table existence was checked above");
            match table
                .columns
                .iter()
                .find(|column| column.name == tenant_column)
            {
                Some(column)
                    if tenant_sql_type_is_integer(&column.sql_type) && !column.nullable => {}
                Some(_) => {
                    fail_tenant("tenant key column must be a non-null integer");
                    valid = false;
                }
                None => {
                    fail_tenant(&format!(
                        "tenant key column `{tenant_column}` does not exist in table `{}`",
                        crud.table
                    ));
                    valid = false;
                }
            }
            if crud
                .view
                .fields
                .iter()
                .chain(&crud.list)
                .chain(&crud.search)
                .chain(&crud.filters)
                .any(|column| column == tenant_column)
            {
                fail_tenant("tenant key must not be exposed as a CRUD field, list, search, or filter column");
                valid = false;
            }
        }
        if let Some(recipient_column) = crud.recipient_column.as_deref() {
            let fail_recipient = |message: &str| {
                diagnostic_with_span(path, "E-CRUD-008", message, crud.span);
            };
            if !crud.requires_auth {
                fail_recipient("recipient-scoped CRUD must declare `requires auth`");
                valid = false;
            }
            if !program.auth.iter().any(|auth| auth.session_table.is_some()) {
                fail_recipient("recipient-scoped CRUD requires auth with database sessions");
                valid = false;
            }
            match crud_table
                .columns
                .iter()
                .find(|column| column.name == recipient_column)
            {
                Some(column)
                    if tenant_sql_type_is_integer(&column.sql_type)
                        && !column.nullable
                        && !column.primary_key
                        && !column.auto => {}
                Some(_) => {
                    fail_recipient(
                        "recipient user ID column must be a non-null integer that is not the primary or auto-generated key",
                    );
                    valid = false;
                }
                None => {
                    fail_recipient(&format!(
                        "recipient user ID column `{recipient_column}` does not exist in table `{}`",
                        crud.table
                    ));
                    valid = false;
                }
            }
            if Some(recipient_column) == crud.tenant_column.as_deref() {
                fail_recipient("recipient user ID column must be different from the tenant key");
                valid = false;
            }
            if crud
                .view
                .fields
                .iter()
                .chain(&crud.list)
                .chain(&crud.search)
                .chain(&crud.filters)
                .any(|column| column == recipient_column)
            {
                fail_recipient(
                    "recipient user ID must not be exposed as a CRUD field, list, search, or filter column",
                );
                valid = false;
            }
            let recipient_storage_column =
                storage_column_name(schema, &crud.table, recipient_column);
            let unsafe_outgoing_relation = crud_table.foreign_keys.iter().any(|foreign_key| {
                if crud.tenant_column.is_some() {
                    return false;
                }
                foreign_key.column != recipient_storage_column
                    || foreign_key.referenced_table
                        != program
                            .auth
                            .iter()
                            .find(|auth| auth.session_table.is_some())
                            .map(|auth| auth.table.as_str())
                            .unwrap_or_default()
                    || foreign_key.referenced_column != "id"
            });
            let incoming_relation = schema.tables.iter().any(|source_table| {
                source_table
                    .foreign_keys
                    .iter()
                    .any(|foreign_key| foreign_key.referenced_table == crud.table)
            });
            if unsafe_outgoing_relation || incoming_relation {
                fail_recipient(
                    "recipient-owned tables may only relate through their recipient key; other relations can reveal another user's records",
                );
                valid = false;
            }
        }
        if let Some(soft_delete) = &crud.soft_delete {
            let Some(column) = schema
                .tables
                .iter()
                .find(|table| table.name == crud.table)
                .and_then(|table| {
                    table
                        .columns
                        .iter()
                        .find(|column| column.name == soft_delete.column)
                })
            else {
                diagnostic(
                    path,
                    "E-CRUD-005",
                    &format!(
                        "soft_delete column `{}` does not exist in table {}",
                        soft_delete.column, crud.table
                    ),
                    crud.span.line,
                    crud.span.column,
                );
                valid = false;
                continue;
            };
            let sql_type = column.sql_type.to_ascii_uppercase();
            if !sql_type.contains("TIMESTAMP") && !sql_type.contains("DATETIME") {
                diagnostic(
                    path,
                    "E-CRUD-006",
                    &format!(
                        "soft_delete column `{}` must use a timestamp-compatible type",
                        soft_delete.column
                    ),
                    crud.span.line,
                    crud.span.column,
                );
                valid = false;
            }
        }
    }
    valid
}

fn validate_crud_child_relation(
    path: &str,
    program: &zelyra_ast::Program,
    schema: &Schema,
    crud: &zelyra_ast::CrudDef,
    child: &zelyra_ast::CrudChildRelationDef,
    parent: &zelyra_database::Table,
) -> bool {
    let fail = |message: String| {
        diagnostic_with_span(path, "E-CRUD-009", &message, child.span);
    };
    let model = child.model.to_ascii_lowercase();
    let mut snake = String::new();
    for (index, character) in child.model.chars().enumerate() {
        if character.is_ascii_uppercase() && index > 0 {
            snake.push('_');
        }
        snake.push(character.to_ascii_lowercase());
    }
    let plural = if snake.ends_with('y') {
        format!("{}ies", &snake[..snake.len() - 1])
    } else {
        format!("{snake}s")
    };
    let child_table_name = schema
        .tables
        .iter()
        .find(|table| table.name == model || table.name == snake || table.name == plural)
        .map(|table| table.name.as_str());
    let Some(child_table_name) = child_table_name else {
        fail(format!(
            "CRUD child model `{}` does not resolve to a declared table",
            child.model
        ));
        return false;
    };
    if crud
        .children
        .iter()
        .any(|other| !std::ptr::eq(other, child) && other.name == child.name)
    {
        fail(format!(
            "child collection name `{}` may be declared only once in a CRUD resource",
            child.name
        ));
        return false;
    }
    if crud.children.iter().any(|other| {
        !std::ptr::eq(other, child)
            && table_name_for_model(&other.model, &program.tables).as_deref()
                == Some(child_table_name)
    }) {
        fail(format!(
            "child table `{child_table_name}` may be declared only once in a CRUD resource"
        ));
        return false;
    }
    let child_aggregate_targets = child
        .aggregates
        .iter()
        .map(|aggregate| aggregate.target.as_str())
        .collect::<HashSet<_>>();
    if crud.children.iter().any(|other| {
        !std::ptr::eq(other, child)
            && other
                .aggregates
                .iter()
                .any(|aggregate| child_aggregate_targets.contains(aggregate.target.as_str()))
    }) {
        fail("a parent aggregate target may be assigned by only one child collection".into());
        return false;
    }
    let Some(child_definition) = program
        .tables
        .iter()
        .find(|table| table.name == child_table_name)
    else {
        fail(format!(
            "CRUD child table `{child_table_name}` has no source definition"
        ));
        return false;
    };
    let Some(foreign_key_column) = child_definition.columns.iter().find(|column| {
        column.name == child.foreign_key
            || storage_column_name(schema, child_table_name, &column.name) == child.foreign_key
    }) else {
        fail(format!(
            "child foreign-key field `{}` does not exist on `{child_table_name}`",
            child.foreign_key
        ));
        return false;
    };
    let storage_foreign_key =
        storage_column_name(schema, child_table_name, &foreign_key_column.name);
    let Some(child_schema) = schema
        .tables
        .iter()
        .find(|table| table.name == child_table_name)
    else {
        fail(format!(
            "CRUD child table `{child_table_name}` is missing from the database schema"
        ));
        return false;
    };
    let relation = child_schema.foreign_keys.iter().find(|foreign_key| {
        (foreign_key.column == storage_foreign_key
            || foreign_key
                .columns
                .iter()
                .any(|column| column == &storage_foreign_key))
            && foreign_key.referenced_table == crud.table
            && (foreign_key.referenced_column == "id"
                || foreign_key
                    .referenced_columns
                    .iter()
                    .any(|column| column == "id"))
    });
    let Some(relation) = relation else {
        fail(format!(
            "`{child_table_name}.{}` must be a declared foreign key to `{}`",
            child.foreign_key, crud.table
        ));
        return false;
    };
    let editable_fields = child_definition
        .columns
        .iter()
        .filter(|column| !column.primary_key && !column.auto)
        .filter(|column| {
            column.name != child.foreign_key
                && storage_column_name(schema, child_table_name, &column.name) != child.foreign_key
        })
        .filter(|column| {
            child_definition
                .tenant_scope
                .as_ref()
                .is_none_or(|scope| column.name != scope.column)
        })
        .count();
    if editable_fields == 0 {
        fail("CRUD child relation needs at least one editable child field".into());
        return false;
    }
    if child
        .on_delete
        .is_some_and(|action| action != relation.on_delete)
    {
        let actual_action = match relation.on_delete {
            zelyra_ast::ReferentialAction::NoAction => "no_action",
            zelyra_ast::ReferentialAction::Restrict => "restrict",
            zelyra_ast::ReferentialAction::Cascade => "cascade",
            zelyra_ast::ReferentialAction::SetNull => "set_null",
            zelyra_ast::ReferentialAction::SetDefault => "set_default",
        };
        fail(format!(
            "CRUD child delete behavior must match the schema foreign key (`on_delete {}`)",
            actual_action
        ));
        return false;
    }
    if let Some(order_by) = child.order_by.as_deref() {
        if !child_definition
            .columns
            .iter()
            .any(|column| column.name == order_by)
        {
            fail(format!(
                "child ordering field `{order_by}` does not exist on `{child_table_name}`"
            ));
            return false;
        }
    }
    let mut valid = true;
    for aggregate in &child.aggregates {
        let target_is_numeric = parent
            .columns
            .iter()
            .find(|column| column.name == aggregate.target)
            .is_some_and(|column| is_numeric_sql_type(&column.sql_type));
        if !target_is_numeric {
            diagnostic_with_span(
                path,
                "E-CRUD-009",
                &format!(
                    "aggregate target `{}` must be a numeric field on `{}`",
                    aggregate.target, crud.table
                ),
                aggregate.span,
            );
            valid = false;
        }
        if !crud_aggregate_expression_is_numeric(
            &aggregate.expression,
            child_definition,
            schema,
            child_table_name,
        ) {
            diagnostic_with_span(
                path,
                "E-CRUD-009",
                "aggregate expressions may use only numeric child fields, numeric literals, and arithmetic operators",
                aggregate.span,
            );
            valid = false;
        }
    }
    // Relation fields must be nominal model references, not arbitrary scalar IDs.
    if !foreign_key_column.required
        || !matches!(foreign_key_column.ty, Type::Named(_) | Type::Option(_))
    {
        diagnostic_with_span(
            path,
            "E-CRUD-009",
            "CRUD child foreign key must be a required declared model relation",
            child.span,
        );
        valid = false;
    }
    valid
}

fn is_numeric_sql_type(sql_type: &str) -> bool {
    let sql_type = sql_type.to_ascii_uppercase();
    ["INT", "DECIMAL", "NUMERIC", "FLOAT", "DOUBLE", "REAL"]
        .iter()
        .any(|kind| sql_type.contains(kind))
}

fn crud_aggregate_expression_is_numeric(
    expression: &zelyra_ast::Expr,
    child: &zelyra_ast::TableDef,
    schema: &Schema,
    child_table: &str,
) -> bool {
    use zelyra_ast::{BinaryOp, ExprKind};
    match &expression.kind {
        ExprKind::Int(_) | ExprKind::UInt(_) | ExprKind::Float(_) => true,
        ExprKind::Variable(name) => {
            if !child.columns.iter().any(|column| column.name == *name) {
                return false;
            }
            let storage = storage_column_name(schema, child_table, name);
            schema
                .tables
                .iter()
                .find(|table| table.name == child_table)
                .and_then(|table| table.columns.iter().find(|column| column.name == storage))
                .is_some_and(|column| is_numeric_sql_type(&column.sql_type))
        }
        ExprKind::Unary { op, expr } if *op == zelyra_ast::UnaryOp::Negate => {
            crud_aggregate_expression_is_numeric(expr, child, schema, child_table)
        }
        ExprKind::Binary {
            left,
            op:
                BinaryOp::Add
                | BinaryOp::Subtract
                | BinaryOp::Multiply
                | BinaryOp::Divide
                | BinaryOp::Remainder,
            right,
        } => {
            crud_aggregate_expression_is_numeric(left, child, schema, child_table)
                && crud_aggregate_expression_is_numeric(right, child, schema, child_table)
        }
        _ => false,
    }
}

fn tenant_sql_type_is_integer(sql_type: &str) -> bool {
    let sql_type = sql_type.to_ascii_uppercase();
    ["TINYINT", "SMALLINT", "MEDIUMINT", "INT", "BIGINT"]
        .iter()
        .any(|kind| sql_type.contains(kind))
}

fn crud_column_exists(
    program: &zelyra_ast::Program,
    schema: &Schema,
    crud: &zelyra_ast::CrudDef,
    column: &str,
) -> bool {
    let Some(table) = program.tables.iter().find(|table| table.name == crud.table) else {
        return false;
    };
    let logical_exists = table
        .columns
        .iter()
        .any(|candidate| candidate.name == column);
    if !logical_exists
        && !schema.tables.iter().any(|table| {
            table.name == crud.table
                && table
                    .columns
                    .iter()
                    .any(|candidate| candidate.name == column)
        })
    {
        return false;
    }
    let storage = storage_column_name(schema, &crud.table, column);
    schema
        .tables
        .iter()
        .find(|table| table.name == crud.table)
        .is_some_and(|table| {
            table
                .columns
                .iter()
                .any(|candidate| candidate.name == storage)
        })
}

fn validate_tableviews(path: &str, program: &zelyra_ast::Program, schema: &Schema) -> bool {
    let mut valid = true;
    let mut names = HashSet::new();
    for tableview in &program.tableviews {
        if !names.insert(tableview.name.clone()) {
            diagnostic(
                path,
                "E-VIEW-004",
                &format!("duplicate tableview {}", tableview.name),
                tableview.span.line,
                tableview.span.column,
            );
            valid = false;
        }
        let Some(result_fields) =
            tableview_result_fields(&tableview.result_type, schema, &program.records)
        else {
            diagnostic(
                path,
                "E-VIEW-005",
                &format!(
                    "tableview {} requires a result type that maps to a declared table",
                    tableview.name
                ),
                tableview.span.line,
                tableview.span.column,
            );
            valid = false;
            continue;
        };
        let mut columns = HashSet::new();
        for column in &tableview.columns {
            if !columns.insert(column.as_str()) {
                diagnostic(
                    path,
                    "E-VIEW-006",
                    &format!(
                        "tableview {} contains column {} more than once",
                        tableview.name, column
                    ),
                    tableview.span.line,
                    tableview.span.column,
                );
                valid = false;
            } else if !result_fields.iter().any(|candidate| *candidate == column) {
                diagnostic(
                    path,
                    "E-VIEW-007",
                    &format!(
                        "tableview column {} does not exist in its result type",
                        column
                    ),
                    tableview.span.line,
                    tableview.span.column,
                );
                valid = false;
            }
        }
        let mut filters = HashSet::new();
        for column in &tableview.filters {
            if !filters.insert(column.as_str()) {
                diagnostic(
                    path,
                    "E-VIEW-008",
                    &format!(
                        "tableview {} contains filter column {} more than once",
                        tableview.name, column
                    ),
                    tableview.span.line,
                    tableview.span.column,
                );
                valid = false;
            } else if !result_fields.iter().any(|candidate| *candidate == column) {
                diagnostic(
                    path,
                    "E-VIEW-009",
                    &format!(
                        "tableview filter column {} does not exist in its result type",
                        column
                    ),
                    tableview.span.line,
                    tableview.span.column,
                );
                valid = false;
            }
        }
    }
    valid
}

fn tableview_result_fields<'a>(
    result_type: &zelyra_ast::Type,
    schema: &'a Schema,
    records: &'a [zelyra_ast::RecordDef],
) -> Option<Vec<&'a str>> {
    let result_type = match result_type {
        zelyra_ast::Type::Array(inner) | zelyra_ast::Type::Option(inner) => inner,
        _ => result_type,
    };
    let zelyra_ast::Type::Named(name) = result_type else {
        return None;
    };
    let snake = name.to_ascii_lowercase();
    if let Some(table) = schema
        .tables
        .iter()
        .find(|table| table.name == snake)
        .or_else(|| {
            let plural = if snake.ends_with('y') {
                format!("{}ies", &snake[..snake.len() - 1])
            } else {
                format!("{snake}s")
            };
            schema.tables.iter().find(|table| table.name == plural)
        })
    {
        return Some(
            table
                .columns
                .iter()
                .map(|column| column.name.as_str())
                .collect(),
        );
    }
    records
        .iter()
        .find(|record| record.name == *name)
        .map(|record| {
            record
                .fields
                .iter()
                .map(|field| field.name.as_str())
                .collect()
        })
}

fn tableview_template_fields<'a>(
    result_type: &'a zelyra_ast::Type,
    program: &'a zelyra_ast::Program,
) -> Option<Vec<&'a str>> {
    let result_type = match result_type {
        zelyra_ast::Type::Array(inner) | zelyra_ast::Type::Option(inner) => inner.as_ref(),
        other => other,
    };
    let zelyra_ast::Type::Named(name) = result_type else {
        return None;
    };
    let normalized = name.to_ascii_lowercase();
    let plural = if normalized.ends_with('y') {
        format!("{}ies", &normalized[..normalized.len() - 1])
    } else {
        format!("{normalized}s")
    };
    if let Some(table) = program
        .tables
        .iter()
        .find(|table| table.name == normalized || table.name == plural)
    {
        return Some(
            table
                .columns
                .iter()
                .map(|column| column.name.as_str())
                .collect(),
        );
    }
    program
        .records
        .iter()
        .find(|record| record.name == *name)
        .map(|record| {
            record
                .fields
                .iter()
                .map(|field| field.name.as_str())
                .collect()
        })
}

fn tableview_filter_kind(
    result_type: &Type,
    column: &str,
    schema: &Schema,
    records: &[zelyra_ast::RecordDef],
) -> TableViewFilterKind {
    let result_type = match result_type {
        Type::Array(inner) | Type::Option(inner) => inner,
        _ => result_type,
    };
    let Type::Named(name) = result_type else {
        return TableViewFilterKind::Other;
    };
    let snake = name.to_ascii_lowercase();
    let table = schema
        .tables
        .iter()
        .find(|table| table.name == snake)
        .or_else(|| {
            let plural = if snake.ends_with('y') {
                format!("{}ies", &snake[..snake.len() - 1])
            } else {
                format!("{snake}s")
            };
            schema.tables.iter().find(|table| table.name == plural)
        });
    if let Some(table) = table {
        if let Some(schema_column) = table
            .columns
            .iter()
            .find(|candidate| candidate.name == column)
        {
            return tableview_sql_filter_kind(&schema_column.sql_type);
        }
    }
    records
        .iter()
        .find(|record| record.name == *name)
        .and_then(|record| record.fields.iter().find(|field| field.name == column))
        .map(|field| tableview_type_filter_kind(&field.ty))
        .unwrap_or(TableViewFilterKind::Other)
}

fn tableview_type_filter_kind(ty: &Type) -> TableViewFilterKind {
    let ty = match ty {
        Type::Option(inner) => inner.as_ref(),
        _ => ty,
    };
    match ty {
        Type::Int => TableViewFilterKind::Integer,
        Type::UInt => TableViewFilterKind::Unsigned,
        Type::Float => TableViewFilterKind::Numeric,
        Type::Decimal => TableViewFilterKind::Decimal,
        Type::Date => TableViewFilterKind::Date,
        Type::Time => TableViewFilterKind::Time,
        Type::Timestamp => TableViewFilterKind::Timestamp,
        Type::Named(name) if name == "Money" => TableViewFilterKind::Decimal,
        Type::Named(name) if name == "Id" => TableViewFilterKind::Integer,
        Type::Bool => TableViewFilterKind::Bool,
        Type::String | Type::Char => TableViewFilterKind::Text,
        Type::Named(name) if matches!(name.as_str(), "Email" | "Url" | "Uuid" | "FileRef") => {
            TableViewFilterKind::Text
        }
        _ => TableViewFilterKind::Other,
    }
}

fn tableview_sql_filter_kind(sql_type: &str) -> TableViewFilterKind {
    let sql_type = sql_type.to_ascii_uppercase();
    if sql_type == "DATE" {
        TableViewFilterKind::Date
    } else if sql_type == "TIME" || sql_type.starts_with("TIME(") {
        TableViewFilterKind::Time
    } else if sql_type.contains("TIMESTAMP") || sql_type.contains("DATETIME") {
        TableViewFilterKind::Timestamp
    } else if sql_type.contains("BOOL") {
        TableViewFilterKind::Bool
    } else if sql_type.contains("CHAR") || sql_type.contains("TEXT") {
        TableViewFilterKind::Text
    } else if sql_type.contains("INT") && sql_type.contains("UNSIGNED")
        || sql_type == "DECIMAL(20,0)"
        || sql_type == "NUMERIC(20,0)"
    {
        TableViewFilterKind::Unsigned
    } else if sql_type.contains("INT") {
        TableViewFilterKind::Integer
    } else if sql_type.contains("DECIMAL") || sql_type.contains("NUMERIC") {
        TableViewFilterKind::Decimal
    } else if sql_type.contains("DOUBLE") || sql_type.contains("FLOAT") || sql_type.contains("REAL")
    {
        TableViewFilterKind::Numeric
    } else {
        TableViewFilterKind::Other
    }
}

fn configured_crud_columns(
    program: &zelyra_ast::Program,
    schema: &Schema,
    crud: &zelyra_ast::CrudDef,
    configured: &[String],
    default: impl FnOnce(&zelyra_database::Table) -> Vec<String>,
) -> Vec<String> {
    let table = schema
        .tables
        .iter()
        .find(|table| table.name == crud.table)
        .expect("CRUD table was validated before route generation");
    if configured.is_empty() {
        return default(table);
    }
    configured
        .iter()
        .map(|column| storage_column_name(schema, &crud.table, column))
        .filter(|column| crud_column_exists(program, schema, crud, column))
        .collect()
}

fn configured_crud_filter_columns(
    program: &zelyra_ast::Program,
    schema: &Schema,
    crud: &zelyra_ast::CrudDef,
    configured: &[String],
    default: impl FnOnce(&zelyra_database::Table) -> Vec<String>,
) -> Vec<String> {
    let table = schema
        .tables
        .iter()
        .find(|table| table.name == crud.table)
        .expect("CRUD table was validated before route generation");
    if configured.is_empty() {
        return default(table);
    }
    configured
        .iter()
        .filter(|column| crud_column_exists(program, schema, crud, column))
        .cloned()
        .collect()
}

fn decimal_storage_error_span(program: &zelyra_ast::Program, message: &str) -> zelyra_ast::Span {
    program
        .tables
        .iter()
        .find_map(|table| {
            table
                .columns
                .iter()
                .find(|column| message.contains(&format!("`{}.{}`", table.name, column.name)))
                .map(|column| column.span)
        })
        .unwrap_or_else(|| {
            program
                .tables
                .first()
                .map(|table| table.span)
                .unwrap_or_default()
        })
}

fn bind_web_application(address: &str) -> std::io::Result<(TcpListener, SocketAddr, bool)> {
    match TcpListener::bind(address) {
        Ok(listener) => {
            let actual = listener.local_addr()?;
            Ok((listener, actual, false))
        }
        Err(error) if error.kind() == std::io::ErrorKind::AddrInUse => {
            let candidates = address.to_socket_addrs()?.collect::<Vec<_>>();
            for candidate in candidates {
                let fallback = SocketAddr::new(candidate.ip(), 0);
                match TcpListener::bind(fallback) {
                    Ok(listener) => {
                        let actual = listener.local_addr()?;
                        return Ok((listener, actual, true));
                    }
                    Err(fallback_error)
                        if fallback_error.kind() == std::io::ErrorKind::AddrInUse =>
                    {
                        continue;
                    }
                    Err(fallback_error) => return Err(fallback_error),
                }
            }
            Err(error)
        }
        Err(error) => Err(error),
    }
}

fn doctor_web_port_check(port: u16) -> DoctorCheck {
    match TcpListener::bind(("127.0.0.1", port)) {
        Ok(listener) => {
            let actual_port = listener.local_addr().map_or(port, |address| address.port());
            DoctorCheck {
                name: "web_port",
                category: "connectivity",
                status: "pass",
                message: format!("127.0.0.1:{actual_port} is available"),
            }
        }
        Err(error) if error.kind() == std::io::ErrorKind::AddrInUse => {
            let fallback_available = TcpListener::bind(("127.0.0.1", 0)).is_ok();
            if fallback_available {
                DoctorCheck {
                    name: "web_port",
                    category: "connectivity",
                    status: "warn",
                    message: format!(
                        "127.0.0.1:{port} is already in use; `zelyra serve` will select a free local port automatically"
                    ),
                }
            } else {
                DoctorCheck {
                    name: "web_port",
                    category: "connectivity",
                    status: "fail",
                    message:
                        "the configured web port and an automatic fallback port are unavailable"
                            .into(),
                }
            }
        }
        Err(error) => DoctorCheck {
            name: "web_port",
            category: "connectivity",
            status: "fail",
            message: format!("127.0.0.1:{port} is unavailable ({error})"),
        },
    }
}

fn serve_command(mut args: impl Iterator<Item = String>) -> ExitCode {
    let Some(path) = args.next() else {
        usage();
        return ExitCode::from(2);
    };
    let address = args.next().unwrap_or_else(|| "127.0.0.1:3000".into());
    if args.next().is_some() {
        usage();
        return ExitCode::from(2);
    }
    if validate_execution_settings(&path).is_err() {
        return ExitCode::from(1);
    }
    let (ui_language, ui_level) = match project_ui_settings(&path) {
        Ok(settings) => settings,
        Err(error) => {
            diagnostic(&path, "E-ENV-001", &error, 1, 1);
            return ExitCode::from(1);
        }
    };
    let allowed_hosts = match project_allowed_hosts(&path) {
        Ok(hosts) => hosts,
        Err(error) => {
            diagnostic(&path, "E-ENV-001", &error, 1, 1);
            return ExitCode::from(1);
        }
    };
    let theme_css = match project_theme_css(&path) {
        Ok(theme_css) => theme_css,
        Err(error) => {
            diagnostic(&path, "E-THEME-001", &error, 1, 1);
            return ExitCode::from(1);
        }
    };
    let ui_stylesheet_css = match project_ui_stylesheet_css(&path) {
        Ok(stylesheet) => stylesheet,
        Err(error) => {
            diagnostic(&path, "E-UI-001", &error, 1, 1);
            return ExitCode::from(1);
        }
    };
    let ui_catalogs = match project_ui_catalogs(&path) {
        Ok(catalogs) => catalogs,
        Err(error) => {
            diagnostic(&path, "E-I18N-001", &error, 1, 1);
            return ExitCode::from(1);
        }
    };
    let program = match load_project(&path) {
        Ok(project) => project.program,
        Err(()) => return ExitCode::from(1),
    };
    let project_root = Path::new(&path)
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let upload_storage = match project_upload_storage_config(&path, project_root) {
        Ok(storage) => storage,
        Err(error) => {
            diagnostic(&path, "E-STORAGE-001", &error, 1, 1);
            return ExitCode::from(1);
        }
    };
    let database_url = match database_url_for_project(
        project_root,
        program
            .databases
            .first()
            .map(|database| database.name.as_str()),
    ) {
        Ok(database_url) => database_url,
        Err(error) => {
            diagnostic(&path, "E-ENV-001", &error, 1, 1);
            return ExitCode::from(1);
        }
    };
    if let Some(reserved_path) = project_uses_reserved_ui_asset_route(&program) {
        diagnostic(
            &path,
            "E-UI-002",
            &format!("route `{reserved_path}` is reserved for local Zelyra UI assets"),
            1,
            1,
        );
        return ExitCode::from(1);
    }
    if project_uses_reserved_module_settings_route(&program) {
        diagnostic(
            &path,
            "E-PKG-SETTINGS-005",
            &format!(
                "route `{}` is reserved for the authenticated module settings page",
                zelyra_web::MODULE_SETTINGS_PATH
            ),
            1,
            1,
        );
        return ExitCode::from(1);
    }
    if project_uses_reserved_route(&program, file_retention_admin::RESERVED_PATH)
        || project_uses_reserved_route(&program, storage_accounts_admin::STORAGE_ACCOUNT_PATH)
        || project_uses_reserved_route(
            &program,
            storage_accounts_admin::STORAGE_ACCOUNT_STATUS_PATH,
        )
        || project_uses_reserved_route(
            &program,
            storage_accounts_admin::RESERVED_VERSION_RESTORE_PATH,
        )
        || project_uses_reserved_route(&program, privacy_admin::RESERVED_SUBJECT_EXPORT_PATH)
        || project_uses_reserved_route(&program, privacy_admin::RESERVED_SUBJECT_ERASE_PATH)
        || project_uses_reserved_route(&program, privacy_admin::KEYS_ROTATE_PATH)
        || project_uses_reserved_route(&program, privacy_admin::KEYS_REVOKE_PATH)
        || project_uses_reserved_route(&program, mail_overview::MAIL_DELIVERY_PATH)
        || project_uses_reserved_route(&program, mail_overview::MAIL_DELIVERY_UI_PATH)
        || project_uses_reserved_route(&program, calendar_views::CALENDAR_VIEW_PATH)
    {
        diagnostic(
            &path,
            "E-STORAGE-002",
            "route for tenant-scoped storage and file retention administration is reserved",
            1,
            1,
        );
        return ExitCode::from(1);
    }
    if theme_css.is_some() && project_uses_reserved_theme_route(&program) {
        diagnostic(
            &path,
            "E-THEME-002",
            &format!(
                "route `{PROJECT_THEME_CSS_PATH}` is reserved for the project theme stylesheet"
            ),
            1,
            1,
        );
        return ExitCode::from(1);
    }
    if !program.auth.is_empty() && project_uses_reserved_account_sessions_route(&program) {
        diagnostic(
            &path,
            "E-AUTH-029",
            &format!(
                "route `{}` is reserved for account session management",
                zelyra_web::ACCOUNT_SESSIONS_PATH
            ),
            1,
            1,
        );
        return ExitCode::from(1);
    }
    if project_uses_reserved_mfa_route(&program) {
        diagnostic(
            &path,
            "E-AUTH-035",
            "routes `/login/mfa` and `/account/security` are reserved when local MFA is configured",
            1,
            1,
        );
        return ExitCode::from(1);
    }
    let source = fs::read_to_string(&path).unwrap_or_default();
    if !reject_typed_holes(&source, &path, &program) {
        return ExitCode::from(1);
    }
    if validate_capabilities(&path, &program).is_err() {
        return ExitCode::from(1);
    }
    let capability_grants = match project_capability_grants(&path) {
        Ok(grants) => grants,
        Err(error) => {
            diagnostic(&path, "E-CAP-002", &error, 1, 1);
            return ExitCode::from(1);
        }
    };
    let public_calendar_booking = match calendar_public_booking::project_enabled(&path) {
        Ok(enabled) => enabled,
        Err(error) => {
            diagnostic(&path, "E-CALENDAR-005", &error, 1, 1);
            return ExitCode::from(1);
        }
    };
    let public_calendar_cancellation = match calendar_public_booking::cancellation_enabled(&path) {
        Ok(enabled) => enabled,
        Err(error) => {
            diagnostic(&path, "E-CALENDAR-005", &error, 1, 1);
            return ExitCode::from(1);
        }
    };
    if public_calendar_cancellation && validate_project_features(&path, &program).is_err() {
        return ExitCode::from(1);
    }
    let public_calendar_rescheduling = match calendar_public_booking::rescheduling_enabled(&path) {
        Ok(enabled) => enabled,
        Err(error) => {
            diagnostic(&path, "E-CALENDAR-005", &error, 1, 1);
            return ExitCode::from(1);
        }
    };
    if public_calendar_rescheduling && validate_project_features(&path, &program).is_err() {
        return ExitCode::from(1);
    }
    let public_calendar_feed = match calendar_public_booking::feed_enabled(&path) {
        Ok(enabled) => enabled,
        Err(error) => {
            diagnostic(&path, "E-CALENDAR-005", &error, 1, 1);
            return ExitCode::from(1);
        }
    };
    if public_calendar_feed && validate_project_features(&path, &program).is_err() {
        return ExitCode::from(1);
    }
    if public_calendar_booking {
        match project_features(&path) {
            Ok(features)
                if feature_enabled(&features, "api") && feature_enabled(&features, "web") => {}
            Ok(_) => {
                diagnostic(
                    &path,
                    "E-FEATURE-001",
                    "public calendar booking requires the API and web features",
                    1,
                    1,
                );
                return ExitCode::from(1);
            }
            Err(error) => {
                diagnostic(&path, "E-FEATURE-001", &error, 1, 1);
                return ExitCode::from(1);
            }
        }
    }
    if (public_calendar_booking
        || public_calendar_cancellation
        || public_calendar_rescheduling
        || public_calendar_feed)
        && validate_program(&path, &source, program.clone()).is_err()
    {
        return ExitCode::from(1);
    }
    let runtime_policy = match project_runtime_policy(&path) {
        Ok(policy) => policy,
        Err(error) => {
            diagnostic(&path, "E-POLICY-002", &error, 1, 1);
            return ExitCode::from(1);
        }
    };
    let cors_policy = match project_cors_policy(&path) {
        Ok(policy) => policy,
        Err(error) => {
            diagnostic(&path, "E-WEB-004", &error, 1, 1);
            return ExitCode::from(1);
        }
    };
    if program.pages.is_empty()
        && program.forms.is_empty()
        && program.cruds.is_empty()
        && program.tableviews.is_empty()
        && program.apis.is_empty()
        && !public_calendar_booking
        && !public_calendar_cancellation
        && !public_calendar_rescheduling
        && !public_calendar_feed
    {
        eprintln!("error[E-WEB-001]: {path} does not define a page, form, CRUD resource, or API");
        return ExitCode::from(1);
    }
    if !validate_views(&path, &program)
        || !validate_page_inputs(&path, &program)
        || !validate_page_data(&path, &program)
        || !validate_components(&path, &program)
    {
        return ExitCode::from(1);
    }
    let routes = program
        .pages
        .iter()
        .map(|page| Route {
            path: page.path.clone(),
            html: compose_page_view(&program, page),
            query: page
                .inputs
                .iter()
                .map(|input| RouteQuery {
                    name: input.name.clone(),
                    ty: input.ty.clone(),
                })
                .collect(),
            session_user_id: page.session_user_id,
            public_token: page_public_token_route(&program, page),
            page_size: page.page_size,
            sort_columns: page.sort.clone(),
            search_columns: page.search.clone(),
            filters: page
                .data
                .iter()
                .find(|data| matches!(data.result_type, Type::Array(_)))
                .map(|data| {
                    page.filters
                        .iter()
                        .map(|name| TableViewFilter {
                            name: name.clone(),
                            kind: page_filter_kind(&program, &data.result_type, name),
                        })
                        .collect()
                })
                .unwrap_or_default(),
            data: page
                .data
                .iter()
                .map(|data| RouteData {
                    name: data.name.clone(),
                    query: data.query.clone(),
                    fields: page_data_fields(&program, &data.result_type),
                    collection: matches!(data.result_type, Type::Array(_)),
                    optional: matches!(data.result_type, Type::Option(_)),
                })
                .collect(),
            requires_auth: page.requires_auth,
            permissions: page.permissions.clone(),
        })
        .collect();
    let schema = match build_schema(&program) {
        Ok(schema) => schema,
        Err(errors) => {
            for error in errors {
                diagnostic(
                    &path,
                    "E-DB-001",
                    &error.message,
                    error.span.line,
                    error.span.column,
                );
            }
            return ExitCode::from(1);
        }
    };
    if !validate_auth(&path, &program, &schema) {
        return ExitCode::from(1);
    }
    if !validate_cruds(&path, &program, &schema) {
        return ExitCode::from(1);
    }
    if !validate_tableviews(&path, &program, &schema) {
        return ExitCode::from(1);
    }
    if let Err(errors) = check_form_program(&program, &schema) {
        for error in errors {
            diagnostic(
                &path,
                "E-FORM-001",
                &error.message,
                error.span.line,
                error.span.column,
            );
        }
        return ExitCode::from(1);
    }
    let mut form_routes = Vec::new();
    let auth_route = if let Some(auth) = program.auth.first() {
        let Some(csrf) = CsrfProtection::generate().ok() else {
            eprintln!("error[E-WEB-003]: cannot create a secure CSRF token");
            return ExitCode::from(1);
        };
        Some(AuthRoute {
            table: auth.table.clone(),
            login_enabled_column: auth.login_enabled_column.clone(),
            membership_table: auth.membership_table.clone(),
            delegated_access_table: auth.delegated_access_table.clone(),
            tenant_owner_table: auth.tenant_owner_table.clone(),
            tenant_owner_column: auth.tenant_owner_column.clone(),
            session_table: auth.session_table.clone(),
            permissions_table: auth.permissions_table.clone(),
            roles_table: auth.roles_table.clone(),
            role_permissions_table: auth.role_permissions_table.clone(),
            audit_table: auth.audit_table.clone(),
            audit_chain: auth.audit_chain,
            admin_path: auth.admin_path.clone(),
            admin_permission: auth.admin_permission.clone(),
            admin_role: auth.admin_role.clone(),
            login_rate_limit: auth.login_rate_limit.unwrap_or(zelyra_ast::ApiRateLimit {
                requests: 5,
                window_seconds: 15 * 60,
            }),
            login_block_seconds: auth.login_block_seconds.unwrap_or(60),
            reset_tokens_table: auth.reset_tokens_table.clone(),
            reset_rate_limits_table: auth.reset_rate_limits_table.clone(),
            reset_rate_limit: auth
                .reset_rate_limit
                .unwrap_or(zelyra_web::DEFAULT_RESET_RATE_LIMIT),
            reset_block_seconds: auth
                .reset_block_seconds
                .unwrap_or(zelyra_web::DEFAULT_RESET_BLOCK_SECONDS),
            mfa_table: auth.mfa_table.clone(),
            mfa_recovery_table: auth.mfa_recovery_table.clone(),
            schema: schema.clone(),
            csrf,
        })
    } else {
        None
    };
    let reset_mailer = if auth_route
        .as_ref()
        .is_some_and(|auth| auth.reset_tokens_table.is_some())
    {
        let auth = auth_route.as_ref().expect("reset route was detected");
        let reset_table = auth
            .reset_tokens_table
            .as_deref()
            .expect("reset table was detected");
        match database_url
            .as_deref()
            .ok_or_else(|| "password reset requires a MariaDB database URL".to_owned())
            .and_then(|database_url| {
                password_reset_mailer_from_environment(&path, database_url, reset_table)
            }) {
            Ok(mailer) => Some(mailer),
            Err(error) => {
                eprintln!("error[E-AUTH-035]: {error}");
                return ExitCode::from(1);
            }
        }
    } else {
        None
    };
    for form in &program.forms {
        let Some(csrf) = CsrfProtection::generate().ok() else {
            eprintln!("error[E-WEB-003]: cannot create a secure CSRF token");
            return ExitCode::from(1);
        };
        let table = form.table.as_deref().and_then(|table_name| {
            program
                .tables
                .iter()
                .find(|table| table.name == table_name)
                .cloned()
        });
        form_routes.push(FormRoute {
            path: form
                .path
                .clone()
                .unwrap_or_else(|| format!("/forms/{}", form.name)),
            action: form
                .path
                .clone()
                .unwrap_or_else(|| format!("/forms/{}", form.name)),
            form: form.clone(),
            table,
            schema: Some(schema.clone()),
            tenant_column: None,
            recipient_column: None,
            tenant_membership_table: None,
            requires_auth: false,
            permissions: Vec::new(),
            csrf,
            form_view: zelyra_ast::CrudFormViewDef::default(),
            before_form_html: None,
            after_form_html: None,
            record_context_fields: Vec::new(),
            form_context_fields: Vec::new(),
            field_content_html: HashMap::new(),
            post_only: form.post_only,
            audit_table: None,
            audit_event: None,
            audit_chain: false,
            layout_html: None,
            child_collections: Vec::new(),
        });
    }
    for crud in &program.cruds {
        let Some(table) = program.tables.iter().find(|table| table.name == crud.table) else {
            continue;
        };
        for edit in [false, true] {
            let Some(csrf) = CsrfProtection::generate().ok() else {
                eprintln!("error[E-WEB-003]: cannot create a secure CSRF token");
                return ExitCode::from(1);
            };
            form_routes.push(generated_crud_form(
                &program,
                crud,
                table,
                &schema,
                edit,
                CrudGenerationContext {
                    layout_html: crud_layout_html(&program, crud),
                    before_form_html: (if edit {
                        &crud.view.edit
                    } else {
                        &crud.view.create
                    })
                    .before_form
                    .as_deref()
                    .map(|html| expand_view_components(&program, html.to_owned())),
                    after_form_html: (if edit {
                        &crud.view.edit
                    } else {
                        &crud.view.create
                    })
                    .after_form
                    .as_deref()
                    .map(|html| expand_view_components(&program, html.to_owned())),
                    field_content_html: (if edit {
                        &crud.view.edit
                    } else {
                        &crud.view.create
                    })
                    .field_content
                    .iter()
                    .map(|entry| {
                        (
                            entry.field.clone(),
                            expand_view_components(&program, entry.html.clone()),
                        )
                    })
                    .collect(),
                    csrf,
                    membership_table: auth_route
                        .as_ref()
                        .and_then(|auth| auth.membership_table.clone()),
                    audit_table: auth_route
                        .as_ref()
                        .and_then(|auth| auth.audit_table.clone()),
                    audit_chain: auth_route.as_ref().is_some_and(|auth| auth.audit_chain),
                },
            ));
        }
    }
    let mut crud_routes = Vec::new();
    for crud in &program.cruds {
        let Some(table) = program.tables.iter().find(|table| table.name == crud.table) else {
            continue;
        };
        let Some(csrf) = CsrfProtection::generate().ok() else {
            eprintln!("error[E-WEB-003]: cannot create a secure CSRF token");
            return ExitCode::from(1);
        };
        let soft_delete_column = crud
            .soft_delete
            .as_ref()
            .map(|definition| definition.column.as_str());
        let view_fields = if crud.list.is_empty() {
            &crud.view.fields
        } else {
            &crud.list
        };
        let list_columns = configured_crud_columns(&program, &schema, crud, view_fields, |table| {
            table
                .columns
                .iter()
                .filter(|column| Some(column.name.as_str()) != soft_delete_column)
                .map(|column| column.name.clone())
                .collect()
        });
        let search_columns =
            configured_crud_columns(&program, &schema, crud, &crud.search, |table| {
                table
                    .columns
                    .iter()
                    .filter(|column| {
                        let sql_type = column.sql_type.to_ascii_uppercase();
                        sql_type.contains("CHAR") || sql_type.contains("TEXT")
                    })
                    .map(|column| column.name.clone())
                    .collect()
            });
        let filter_columns =
            configured_crud_filter_columns(&program, &schema, crud, &crud.filters, |table| {
                table
                    .columns
                    .iter()
                    .filter(|column| column.name != "id")
                    .filter(|column| Some(column.name.as_str()) != soft_delete_column)
                    .map(|column| column.name.clone())
                    .collect()
            });
        let actions = crud
            .actions
            .iter()
            .map(|action| {
                generated_crud_action(
                    crud,
                    table,
                    &schema,
                    action,
                    CrudGenerationContext {
                        layout_html: crud_layout_html(&program, crud),
                        before_form_html: None,
                        after_form_html: None,
                        field_content_html: HashMap::new(),
                        csrf: csrf.clone(),
                        membership_table: auth_route
                            .as_ref()
                            .and_then(|auth| auth.membership_table.clone()),
                        audit_table: auth_route
                            .as_ref()
                            .and_then(|auth| auth.audit_table.clone()),
                        audit_chain: auth_route.as_ref().is_some_and(|auth| auth.audit_chain),
                    },
                )
            })
            .collect();
        crud_routes.push(CrudRoute {
            path: format!("/{}", crud.table),
            title: crud
                .title
                .clone()
                .unwrap_or_else(|| zelyra_web::localized_identifier(ui_language, &crud.name)),
            table: crud.table.clone(),
            file_columns: table
                .columns
                .iter()
                .filter(|column| column.attachment.is_some())
                .map(|column| column.name.clone())
                .collect(),
            tenant_column: crud
                .tenant_column
                .as_deref()
                .map(|column| storage_column_name(&schema, &crud.table, column)),
            recipient_column: crud
                .recipient_column
                .as_deref()
                .map(|column| storage_column_name(&schema, &crud.table, column)),
            unread_column: crud
                .unread_column
                .as_deref()
                .map(|column| storage_column_name(&schema, &crud.table, column)),
            expires_column: crud
                .expires_column
                .as_deref()
                .map(|column| storage_column_name(&schema, &crud.table, column)),
            list_columns,
            search_columns,
            filter_columns,
            list_view: crud.view.list.clone(),
            detail_view: crud.view.detail.clone(),
            delete_view: crud.view.delete.clone(),
            loading_view: crud.view.loading.clone(),
            error_view: crud.view.error.clone(),
            layout_html: crud_layout_html(&program, crud),
            soft_delete: crud.soft_delete.clone(),
            actions,
            requires_auth: crud.requires_auth,
            permissions: crud.permissions.clone(),
            create_permissions: effective_crud_permissions(
                &crud.permissions,
                &crud.create_permissions,
            ),
            edit_permissions: effective_crud_permissions(&crud.permissions, &crud.edit_permissions),
            delete_permissions: effective_crud_permissions(
                &crud.permissions,
                &crud.delete_permissions,
            ),
            schema: schema.clone(),
            csrf,
        });
    }
    let tableview_routes = program
        .tableviews
        .iter()
        .map(|tableview| TableViewRoute {
            path: format!("/views/{}", tableview.name.to_ascii_lowercase()),
            title: zelyra_web::localized_identifier(ui_language, &tableview.name),
            layout_html: tableview_layout_html(&program, tableview),
            source: tableview.source.clone(),
            columns: tableview.columns.clone(),
            row_fields: tableview.view.row_fields.clone(),
            column_content: tableview
                .view
                .column_content
                .iter()
                .map(|content| {
                    (
                        content.column.clone(),
                        content.item.clone(),
                        expand_view_components(&program, content.html.clone()),
                    )
                })
                .collect(),
            before_content_html: tableview
                .view
                .before_content
                .as_deref()
                .map(|html| expand_view_components(&program, html.to_owned())),
            after_content_html: tableview
                .view
                .after_content
                .as_deref()
                .map(|html| expand_view_components(&program, html.to_owned())),
            row_actions: tableview.view.row_actions.as_ref().map(|row| {
                (
                    row.item.clone(),
                    expand_view_components(&program, row.html.clone()),
                )
            }),
            policy_row_actions: tableview.view.row_actions.as_ref().and_then(|row| {
                let model = row.crud_model.as_deref()?;
                let crud_index = program.cruds.iter().position(|crud| crud.name == model)?;
                let crud = &program.cruds[crud_index];
                Some(zelyra_web::TableViewPolicyRowActions {
                    crud_index,
                    item: row.item.clone(),
                    edit_html: row
                        .edit_html
                        .as_deref()
                        .map(|html| expand_view_components(&program, html.to_owned())),
                    delete_html: row
                        .delete_html
                        .as_deref()
                        .map(|html| expand_view_components(&program, html.to_owned())),
                    requires_auth: crud.requires_auth,
                    edit_permissions: effective_crud_permissions(
                        &crud.permissions,
                        &crud.edit_permissions,
                    ),
                    delete_permissions: effective_crud_permissions(
                        &crud.permissions,
                        &crud.delete_permissions,
                    ),
                })
            }),
            filters: tableview
                .filters
                .iter()
                .map(|name| TableViewFilter {
                    name: name.clone(),
                    kind: tableview_filter_kind(
                        &tableview.result_type,
                        name,
                        &schema,
                        &program.records,
                    ),
                })
                .collect(),
            searchable: tableview.searchable,
            sortable: tableview.sortable,
            page_size: tableview.page_size,
            requires_auth: tableview.requires_auth,
            permissions: tableview.permissions.clone(),
        })
        .collect();
    let database_capability_granted =
        database_runtime_capability_granted(capability_grants.as_ref());
    if database_capability_granted {
        if let Some(url) = database_url.as_deref() {
            if let Err(error) = zelyra_database::validate_decimal_storage(url, &schema) {
                let span = decimal_storage_error_span(&program, &error.to_string());
                diagnostic_with_span(&path, "E-DB-PRECISION", &error.to_string(), span);
                return ExitCode::from(1);
            }
        }
    }
    if database_capability_granted {
        if let Some(url) = database_url.as_deref() {
            if let Err(error) = zelyra_database::validate_temporal_storage(url, &schema) {
                let span = decimal_storage_error_span(&program, &error.to_string());
                diagnostic_with_span(&path, "E-DB-TEMPORAL", &error.to_string(), span);
                return ExitCode::from(1);
            }
        }
    }
    let mut api_routes = generated_api_routes(
        &program,
        capability_grants.as_ref(),
        runtime_policy.as_ref(),
        auth_route.as_ref(),
        Some(&upload_storage),
    );
    if public_calendar_booking {
        match calendar_public_booking::api_route(
            &program,
            database_url.clone(),
            capability_grants.as_ref(),
            runtime_policy.as_ref(),
        ) {
            Ok(route) => api_routes.push(route),
            Err(error) => {
                diagnostic(&path, "E-CALENDAR-005", &error, 1, 1);
                return ExitCode::from(1);
            }
        }
        match calendar_public_booking::slots_route(
            &program,
            database_url.clone(),
            capability_grants.as_ref(),
            runtime_policy.as_ref(),
        ) {
            Ok(route) => api_routes.push(route),
            Err(error) => {
                diagnostic(&path, "E-CALENDAR-005", &error, 1, 1);
                return ExitCode::from(1);
            }
        }
    }
    if public_calendar_cancellation {
        match calendar_public_booking::cancellation_route(
            &program,
            database_url.clone(),
            capability_grants.as_ref(),
            runtime_policy.as_ref(),
        ) {
            Ok(route) => api_routes.push(route),
            Err(error) => {
                diagnostic(&path, "E-CALENDAR-005", &error, 1, 1);
                return ExitCode::from(1);
            }
        }
    }
    if public_calendar_rescheduling {
        match calendar_public_booking::rescheduling_route(
            &program,
            database_url.clone(),
            capability_grants.as_ref(),
            runtime_policy.as_ref(),
        ) {
            Ok(route) => api_routes.push(route),
            Err(error) => {
                diagnostic(&path, "E-CALENDAR-005", &error, 1, 1);
                return ExitCode::from(1);
            }
        }
    }
    if public_calendar_feed {
        match calendar_public_booking::feed_route(
            &program,
            database_url.clone(),
            capability_grants.as_ref(),
        ) {
            Ok(route) => api_routes.push(route),
            Err(error) => {
                diagnostic(&path, "E-CALENDAR-005", &error, 1, 1);
                return ExitCode::from(1);
            }
        }
        match calendar_public_booking::feed_subscription_route(
            &program,
            database_url.clone(),
            capability_grants.as_ref(),
        ) {
            Ok(route) => api_routes.push(route),
            Err(error) => {
                diagnostic(&path, "E-CALENDAR-005", &error, 1, 1);
                return ExitCode::from(1);
            }
        }
    }
    if public_calendar_booking || public_calendar_cancellation || public_calendar_rescheduling {
        api_routes.push(calendar_public_booking::public_ui_route(
            public_calendar_booking,
            public_calendar_cancellation,
            public_calendar_rescheduling,
        ));
        api_routes.push(calendar_public_booking::public_ui_script_route());
    }
    match task_cli::setup_declared_schedules(std::path::Path::new(&path), false) {
        Ok(messages) => {
            for message in messages {
                println!("{message}");
            }
        }
        Err(error) => {
            diagnostic(&path, "E-TASK-004", &error, 1, 1);
            return ExitCode::from(1);
        }
    }
    let (listener, actual_address, used_fallback) = match bind_web_application(&address) {
        Ok(bound) => bound,
        Err(error) => {
            eprintln!("error[E-WEB-002]: cannot start server on {address}: {error}");
            return ExitCode::from(1);
        }
    };
    let schedule_project_root = std::path::Path::new(&path)
        .canonicalize()
        .ok()
        .and_then(|entry| entry.parent().map(std::path::Path::to_path_buf));
    let service_id = schedule_project_root
        .as_deref()
        .and_then(service_cli::current_project_service_id);
    let is_managed_service = service_id.as_deref()
        == env::var("ZELYRA_SYSTEMD_SERVICE_ID").ok().as_deref()
        && schedule_project_root
            .as_deref()
            .is_some_and(service_cli::current_project_service_is_active);
    let _scheduler_thread = if is_managed_service && !program.schedules.is_empty() {
        if schema.backend() != Backend::MariaDb {
            diagnostic(
                &path,
                "E-TASK-004",
                "durable project schedules currently require a MariaDB database",
                1,
                1,
            );
            return ExitCode::from(1);
        }
        let scheduler_database_url = match outbox_cli::project_outbox_database_url(&path, &schema) {
            Ok(Some(url)) => url,
            Ok(None) => {
                diagnostic(
                    &path,
                    "E-TASK-004",
                    "durable project schedules require a configured MariaDB database URL",
                    1,
                    1,
                );
                return ExitCode::from(1);
            }
            Err(error) => {
                diagnostic(&path, "E-TASK-004", &error, 1, 1);
                return ExitCode::from(1);
            }
        };
        if let Err(error) = zelyra_database::outbox::ensure_outbox(&scheduler_database_url) {
            diagnostic(
                &path,
                "E-TASK-004",
                &format!("cannot initialize durable schedules: {error}"),
                1,
                1,
            );
            return ExitCode::from(1);
        }
        let job_timeout = match project_runtime_limits(&path) {
            Ok(limits) => limits
                .scheduler_job_timeout_seconds
                .map(std::time::Duration::from_secs)
                .unwrap_or(task_cli::DEFAULT_SCHEDULER_JOB_TIMEOUT),
            Err(error) => {
                diagnostic(&path, "E-POLICY-002", &error, 1, 1);
                return ExitCode::from(1);
            }
        };
        match task_cli::start_resident_scheduler(
            PathBuf::from(&path),
            &program,
            scheduler_database_url,
            job_timeout,
        ) {
            Ok(thread) => {
                println!("Zelyra scheduler is active in the project service; schedules are rechecked each minute");
                Some(thread)
            }
            Err(error) => {
                diagnostic(&path, "E-TASK-004", &error, 1, 1);
                return ExitCode::from(1);
            }
        }
    } else if is_managed_service {
        match task_cli::start_stale_schedule_cleanup(PathBuf::from(&path)) {
            Ok(thread) => Some(thread),
            Err(error) => {
                eprintln!("zelyra scheduler: {error}; stale pending jobs may remain until the next `zelyra setup --all`");
                None
            }
        }
    } else {
        None
    };
    let (schedule_probe_token, _schedule_state_guard) =
        if program.schedules.is_empty() || !is_managed_service {
            (None, None)
        } else {
            match task_cli::activate_schedule_probe(std::path::Path::new(&path), actual_address) {
                Ok((token, guard)) => (Some(token), Some(guard)),
                Err(error) => {
                    diagnostic(&path, "E-TASK-004", &error, 1, 1);
                    return ExitCode::from(1);
                }
            }
        };
    if used_fallback {
        println!("note: {address} is already in use; using free port {actual_address}");
    }
    let module_settings_store = match packages::PackageGraph::load(project_root) {
        Ok(Some(graph))
            if graph
                .inventory()
                .iter()
                .any(|package| !package.settings.is_empty()) =>
        {
            Some(
                Arc::new(editor::ProjectModuleSettingsStore::new(project_root))
                    as Arc<dyn zelyra_web::ModuleSettingsStore>,
            )
        }
        Ok(_) => None,
        Err(error) => {
            diagnostic(&path, "E-PKG-001", &error.message, 1, 1);
            return ExitCode::from(1);
        }
    };
    let local_metrics_enabled = match env::var("ZELYRA_METRICS") {
        Err(env::VarError::NotPresent) => false,
        Ok(value) if value == "loopback" => true,
        _ => {
            diagnostic(
                &path,
                "E-CONFIG-001",
                "ZELYRA_METRICS accepts only `loopback`; unset it to keep metrics disabled",
                1,
                1,
            );
            return ExitCode::from(1);
        }
    };
    println!("Zelyra server listening on http://{actual_address}");
    let page_content_types = program
        .pages
        .iter()
        .filter_map(|page| {
            page.content_type
                .as_ref()
                .map(|content_type| (page.path.clone(), content_type.clone()))
        })
        .collect::<HashMap<_, _>>();
    let app = match WebApp::with_database_url(routes, form_routes, database_url)
        .with_page_content_types(page_content_types)
    {
        Ok(app) => app,
        Err(error) => {
            diagnostic(&path, "E-VIEW-038", &error.message, 1, 1);
            return ExitCode::from(1);
        }
    }
    .with_validation_program(program)
    .with_runtime_security(capability_grants, runtime_policy)
    .with_ui_settings(ui_language, ui_level)
    .with_ui_stylesheet_css(ui_stylesheet_css)
    .with_project_theme_css(theme_css)
    .with_project_ui_catalogs(ui_catalogs)
    .with_schedule_probe_token(schedule_probe_token)
    .with_local_metrics(local_metrics_enabled)
    .with_database_capability(database_capability_granted)
    .with_public_dir(schedule_project_root.as_deref().unwrap_or_else(|| {
        std::path::Path::new(&path)
            .parent()
            .unwrap_or_else(|| std::path::Path::new("."))
    }))
    .with_upload_storage_config(upload_storage)
    .with_apis(api_routes)
    .with_auth(
        env::var("ZELYRA_AUTH_TOKEN").ok(),
        env::var("ZELYRA_AUTH_PERMISSIONS")
            .unwrap_or_default()
            .split(',')
            .map(str::trim)
            .filter(|permission| !permission.is_empty())
            .map(str::to_owned)
            .collect(),
    )
    .with_cruds(crud_routes)
    .with_tableviews(tableview_routes);
    let app = if let Some(store) = module_settings_store {
        app.with_module_settings_store(store)
    } else {
        app
    };
    let app = match app.with_allowed_hosts(allowed_hosts) {
        Ok(app) => app,
        Err(error) => {
            diagnostic(&path, "E-ENV-001", &error.message, 1, 1);
            return ExitCode::from(1);
        }
    };
    let app = if let Some(cors_policy) = cors_policy {
        app.with_cors(cors_policy)
    } else {
        app
    };
    let app = if let Some(auth_route) = auth_route {
        app.with_auth_route(auth_route)
    } else {
        app
    };
    let app = if let Some(reset_mailer) = reset_mailer {
        app.with_password_reset_mailer(reset_mailer)
    } else {
        app
    };
    match serve_app_listener(app, listener) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error[E-WEB-002]: cannot serve on {actual_address}: {error}");
            ExitCode::from(1)
        }
    }
}

struct CrudGenerationContext {
    layout_html: Option<String>,
    before_form_html: Option<String>,
    after_form_html: Option<String>,
    field_content_html: HashMap<String, String>,
    csrf: CsrfProtection,
    membership_table: Option<String>,
    audit_table: Option<String>,
    audit_chain: bool,
}

fn generated_crud_form(
    program: &zelyra_ast::Program,
    crud: &zelyra_ast::CrudDef,
    table: &zelyra_ast::TableDef,
    schema: &Schema,
    edit: bool,
    context: CrudGenerationContext,
) -> FormRoute {
    let permissions = if edit {
        effective_crud_permissions(&crud.permissions, &crud.edit_permissions)
    } else {
        effective_crud_permissions(&crud.permissions, &crud.create_permissions)
    };
    let mut aggregate_targets = crud
        .children
        .iter()
        .flat_map(|child| {
            child
                .aggregates
                .iter()
                .map(|aggregate| aggregate.target.clone())
        })
        .collect::<Vec<_>>();
    aggregate_targets.sort();
    aggregate_targets.dedup();
    let child_collections = crud
        .children
        .iter()
        .filter_map(|definition| {
            let table_name = table_name_for_model(&definition.model, &program.tables)?;
            let table = program
                .tables
                .iter()
                .find(|table| table.name == table_name)?
                .clone();
            let foreign_key = definition.foreign_key.as_str();
            let fields = table
                .columns
                .iter()
                .filter(|column| !column.primary_key && !column.auto)
                .filter(|column| {
                    column.name != foreign_key
                        && storage_column_name(schema, &table_name, &column.name) != foreign_key
                })
                .filter(|column| {
                    table
                        .tenant_scope
                        .as_ref()
                        .is_none_or(|scope| column.name != scope.column)
                })
                // Generated child grids are ordinary user-facing forms, so never
                // expose authentication material even when a child model happens
                // to contain credential-like columns.
                .filter(|column| {
                    let name = column.name.to_ascii_lowercase();
                    !["password", "secret", "token", "hash"]
                        .iter()
                        .any(|part| name.contains(part))
                })
                .map(|column| zelyra_ast::FormField {
                    name: column.name.clone(),
                    ty: Some(column.ty.clone()),
                    label: None,
                    placeholder: None,
                    required: column.required && column.computed.is_none(),
                    min_length: None,
                    max: None,
                    min_value: None,
                    max_value: None,
                    choices: Vec::new(),
                    widget: None,
                    appearance: None,
                    file_upload: None,
                    readonly: column.computed.is_some(),
                    span: column.span,
                })
                .collect();
            Some(zelyra_web::CrudChildFormRoute {
                definition: definition.clone(),
                table,
                fields,
                count_key: if crud.children.len() == 1 {
                    "_zelyra_child_count".into()
                } else {
                    format!("_{}_zelyra_child_count", definition.name)
                },
            })
        })
        .collect::<Vec<_>>();
    let configured_fields = (!crud.view.fields.is_empty()).then_some(&crud.view.fields);
    let fields = table
        .columns
        .iter()
        .filter(|column| !column.primary_key && !column.auto)
        .filter(|column| crud.tenant_column.as_deref() != Some(column.name.as_str()))
        .filter(|column| crud.recipient_column.as_deref() != Some(column.name.as_str()))
        .filter(|column| crud.unread_column.as_deref() != Some(column.name.as_str()))
        .filter(|column| crud.expires_column.as_deref() != Some(column.name.as_str()))
        .filter(|column| {
            aggregate_targets
                .iter()
                .all(|target| target != &column.name)
        })
        .filter(|column| {
            !(edit
                && (column.auto_sequence.is_some()
                    || (crud.table == "invoices" && column.name == "invoice_number")))
        })
        .filter(|column| {
            column.auto_sequence.is_some()
                || column.computed.is_some()
                || configured_fields
                    .is_none_or(|fields| fields.iter().any(|name| name == &column.name))
        })
        .filter(|column| {
            crud.soft_delete
                .as_ref()
                .is_none_or(|definition| definition.column != column.name)
        })
        .map(|column| {
            let generated_invoice_number =
                !edit && crud.table == "invoices" && column.name == "invoice_number";
            let generated_number_series = !edit && column.auto_sequence.is_some();
            zelyra_ast::FormField {
                name: column.name.clone(),
                ty: column
                    .attachment
                    .as_ref()
                    .map(|_| Type::Named("File".into())),
                label: generated_invoice_number.then(|| "@i18n:invoice.number.label".into()),
                placeholder: generated_invoice_number
                    .then(|| "@i18n:invoice.number.auto_hint".into())
                    .or_else(|| {
                        generated_number_series.then(|| "@i18n:number.series.auto_hint".into())
                    }),
                required: column.attachment.is_some() && column.required,
                min_length: None,
                max: None,
                min_value: None,
                max_value: None,
                choices: Vec::new(),
                widget: None,
                appearance: None,
                file_upload: column.attachment.clone(),
                readonly: column.attachment.is_none()
                    && (generated_invoice_number
                        || generated_number_series
                        || column.computed.is_some()),
                span: column.span,
            }
        })
        .collect::<Vec<_>>();
    let storage_columns = fields
        .iter()
        .map(|field| storage_column_name(schema, &crud.table, &field.name))
        .collect::<Vec<_>>();
    let is_postgres = schema.backend() == Backend::Postgres;
    let recipient_column = crud
        .recipient_column
        .as_deref()
        .map(|column| storage_column_name(schema, &crud.table, column));
    let query = if edit {
        let assignments = storage_columns
            .iter()
            .zip(&fields)
            .map(|(column, field)| {
                format!("{} = :{}", quote_ident(column, is_postgres), field.name)
            })
            .collect::<Vec<_>>()
            .join(", ");
        format!(
            "UPDATE {} SET {} WHERE {} = :id{}{}",
            quote_ident(&crud.table, is_postgres),
            assignments,
            quote_ident("id", is_postgres),
            crud.tenant_column
                .as_deref()
                .map_or_else(String::new, |column| {
                    format!(
                        " AND {} = :zelyra_tenant_id",
                        quote_ident(
                            &storage_column_name(schema, &crud.table, column),
                            is_postgres
                        )
                    )
                }),
            recipient_column
                .as_ref()
                .map_or_else(String::new, |column| {
                    format!(
                        " AND {} = :zelyra_user_id",
                        quote_ident(column, is_postgres)
                    )
                })
        )
    } else {
        let mut insert_columns = storage_columns.clone();
        let mut insert_values = fields
            .iter()
            .map(|field| format!(":{}", field.name))
            .collect::<Vec<_>>();
        for target in &aggregate_targets {
            insert_columns.push(storage_column_name(schema, &crud.table, target));
            insert_values.push("0".into());
        }
        if let Some(tenant_column) = crud.tenant_column.as_deref() {
            insert_columns.push(storage_column_name(schema, &crud.table, tenant_column));
            insert_values.push(":zelyra_tenant_id".into());
        }
        if let Some(recipient_column) = &recipient_column {
            insert_columns.push(recipient_column.clone());
            insert_values.push(":zelyra_user_id".into());
        }
        let insert_select = if crud.tenant_column.is_some() || recipient_column.is_some() {
            format!(" SELECT {} WHERE true", insert_values.join(", "))
        } else {
            format!(" VALUES ({})", insert_values.join(", "))
        };
        format!(
            "INSERT INTO {} ({}){}",
            quote_ident(&crud.table, is_postgres),
            insert_columns
                .iter()
                .map(|column| quote_ident(column, is_postgres))
                .collect::<Vec<_>>()
                .join(", "),
            insert_select
        )
    };
    let path = if edit {
        format!("/{}/{{id}}/edit", crud.table)
    } else {
        format!("/{}/new", crud.table)
    };
    let form_context_fields: Vec<String> = fields
        .iter()
        .filter(|field| {
            let name = field.name.to_ascii_lowercase();
            !["password", "secret", "token", "hash"]
                .iter()
                .any(|part| name.contains(part))
                && field.widget.as_deref() != Some("password")
        })
        .map(|field| field.name.clone())
        .collect();
    let record_context_fields = if edit {
        form_context_fields.clone()
    } else {
        Vec::new()
    };
    FormRoute {
        path: path.clone(),
        action: path,
        form: zelyra_ast::FormDef {
            name: format!("{}{}", crud.name, if edit { "Edit" } else { "Create" }),
            table: Some(table.name.clone()),
            path: None,
            post_only: false,
            verify: None,
            public_token: None,
            fields,
            actions: vec![zelyra_ast::FormAction {
                name: "save".into(),
                label: None,
                icon: None,
                confirm: None,
                confirm_page: None,
                success_page: None,
                error_page: None,
                fields: Vec::new(),
                requires_auth: false,
                permissions: Vec::new(),
                capabilities: Vec::new(),
                require_match: false,
                statements: vec![zelyra_ast::Stmt::Expr(zelyra_ast::Expr {
                    kind: zelyra_ast::ExprKind::Sql {
                        result_type: zelyra_ast::Type::Unit,
                        query,
                    },
                    span: table.span,
                })],
                execute_body: None,
                guard: None,
                success: Some("@i18n:form.saved".into()),
                redirect: Some(format!("/{}", crud.table)),
                span: table.span,
            }],
            span: table.span,
        },
        table: Some(table.clone()),
        schema: Some(schema.clone()),
        tenant_column: crud
            .tenant_column
            .as_deref()
            .map(|column| storage_column_name(schema, &crud.table, column)),
        recipient_column: crud
            .recipient_column
            .as_deref()
            .map(|column| storage_column_name(schema, &crud.table, column)),
        tenant_membership_table: context.membership_table,
        requires_auth: crud.requires_auth,
        permissions,
        csrf: context.csrf,
        form_view: {
            let page = if edit {
                &crud.view.edit
            } else {
                &crud.view.create
            };
            zelyra_ast::CrudFormViewDef {
                title: page.title.clone().or_else(|| crud.view.form.title.clone()),
                submit: page
                    .submit
                    .clone()
                    .or_else(|| crud.view.form.submit.clone()),
                ..crud.view.form.clone()
            }
        },
        before_form_html: context.before_form_html,
        after_form_html: context.after_form_html,
        record_context_fields,
        form_context_fields,
        field_content_html: context.field_content_html,
        post_only: false,
        audit_table: context.audit_table,
        audit_event: Some(if edit {
            "crud.update".into()
        } else {
            "crud.create".into()
        }),
        audit_chain: context.audit_chain,
        layout_html: context.layout_html,
        child_collections,
    }
}

fn table_name_for_model(model: &str, tables: &[zelyra_ast::TableDef]) -> Option<String> {
    let lower = model.to_ascii_lowercase();
    let mut snake = String::new();
    for (index, character) in model.chars().enumerate() {
        if character.is_ascii_uppercase() && index > 0 {
            snake.push('_');
        }
        snake.push(character.to_ascii_lowercase());
    }
    let plural = if snake.ends_with('y') {
        format!("{}ies", &snake[..snake.len() - 1])
    } else {
        format!("{snake}s")
    };
    tables
        .iter()
        .find(|table| table.name == lower || table.name == snake || table.name == plural)
        .map(|table| table.name.clone())
}

fn generated_crud_action(
    crud: &zelyra_ast::CrudDef,
    table: &zelyra_ast::TableDef,
    schema: &Schema,
    action: &zelyra_ast::FormAction,
    context: CrudGenerationContext,
) -> CrudActionRoute {
    let mut permissions = crud.permissions.clone();
    permissions.extend(action.permissions.clone());
    permissions.sort();
    permissions.dedup();
    let path = format!("/{}/{{id}}/{}", crud.table, action.name);
    CrudActionRoute {
        name: action.name.clone(),
        label: action.label.clone().unwrap_or_else(|| action.name.clone()),
        icon: action.icon.clone(),
        confirm: action.confirm.clone(),
        confirm_page: action.confirm_page.clone(),
        form: FormRoute {
            path: path.clone(),
            action: path,
            form: zelyra_ast::FormDef {
                name: format!("{}{}", crud.name, action.name),
                table: Some(table.name.clone()),
                path: None,
                post_only: false,
                verify: None,
                public_token: None,
                fields: action.fields.clone(),
                actions: vec![action.clone()],
                span: action.span,
            },
            table: Some(table.clone()),
            schema: Some(schema.clone()),
            tenant_column: crud
                .tenant_column
                .as_deref()
                .map(|column| storage_column_name(schema, &crud.table, column)),
            recipient_column: crud
                .recipient_column
                .as_deref()
                .map(|column| storage_column_name(schema, &crud.table, column)),
            tenant_membership_table: context.membership_table,
            requires_auth: crud.requires_auth || action.requires_auth,
            permissions,
            csrf: context.csrf,
            form_view: zelyra_ast::CrudFormViewDef {
                submit: action.label.clone(),
                ..zelyra_ast::CrudFormViewDef::default()
            },
            before_form_html: context.before_form_html,
            after_form_html: context.after_form_html,
            record_context_fields: Vec::new(),
            form_context_fields: Vec::new(),
            field_content_html: HashMap::new(),
            post_only: true,
            audit_table: context.audit_table,
            audit_event: Some(format!("crud.action.{}", action.name)),
            audit_chain: context.audit_chain,
            layout_html: context.layout_html,
            child_collections: Vec::new(),
        },
    }
}

fn effective_crud_permissions(default: &[String], scoped: &[String]) -> Vec<String> {
    if scoped.is_empty() {
        default.to_vec()
    } else {
        scoped.to_vec()
    }
}

fn generated_api_routes(
    program: &zelyra_ast::Program,
    capability_grants: Option<&HashSet<String>>,
    runtime_policy: Option<&RuntimePolicy>,
    auth_route: Option<&AuthRoute>,
    upload_storage: Option<&zelyra_web::file_storage::UploadStorageConfig>,
) -> Vec<ApiRoute> {
    let database_url = database_url_from_program(program);
    let (mut lowered_program, table_validation_functions) =
        zelyra_ast::lower_table_validation_functions(program);
    let (computed_functions, computed_column_functions) =
        zelyra_ast::build_computed_column_functions(&lowered_program);
    lowered_program.functions.extend(computed_functions);
    let mut routes = program
        .apis
        .iter()
        .filter_map(|api| {
            let handler = api.handler.as_ref()?.clone();
            let api = api.clone();
            let program = lowered_program.clone();
            let table_validation_functions = table_validation_functions.clone();
            let computed_column_functions = computed_column_functions.clone();
            let database_url = database_url.clone();
            let capability_grants = capability_grants.cloned();
            let runtime_policy = runtime_policy.cloned();
            let requires_auth = api.requires_auth;
            let permissions = api.permissions.clone();
            let api_version = api.version.clone();
            let api_deprecated = api.deprecated;
            let api_rate_limit = api.rate_limit;
            let api_method = api.method.clone();
            let api_path = api.path.clone();
            let session_user_id = api.session_user_id;
            let tenant_scope = api.validates_table.as_ref().and_then(|table_name| {
                program
                    .tables
                    .iter()
                    .find(|table| &table.name == table_name)
                    .and_then(|table| table.tenant_scope.as_ref())
                    .map(|scope| scope.column.clone())
            });
            let route_handler =
                move |request: &zelyra_web::Request,
                      path_params: &HashMap<String, String>,
                      verified_tenant_id: Option<i64>,
                      verified_session_user_id: Option<i64>| {
                    dispatch_api_with_capabilities(
                        &program,
                        &api,
                        &handler,
                        request,
                        path_params,
                        ApiRuntimeContext {
                            database_url: database_url.as_deref(),
                            capability_grants: capability_grants.as_ref(),
                            runtime_policy: runtime_policy.as_ref(),
                            table_validation_functions: &table_validation_functions,
                            computed_column_functions: &computed_column_functions,
                            verified_tenant_id,
                            verified_session_user_id,
                        },
                    )
                };
            let route = ApiRoute::new_with_verified_context(
                api_method,
                api_path,
                tenant_scope,
                route_handler,
            );
            Some(
                route
                    .with_auth(requires_auth, permissions)
                    .with_session_user_id(session_user_id)
                    .with_metadata(api_version, api_deprecated, api_rate_limit),
            )
        })
        .collect::<Vec<_>>();
    if let Some(route) =
        mail_overview::api_route(program, auth_route, database_url.clone(), capability_grants)
    {
        routes.push(route);
    }
    if let Some(route) =
        mail_overview::ui_route(program, auth_route, database_url.clone(), capability_grants)
    {
        routes.push(route);
    }
    if let Some(route) =
        calendar_views::api_route(program, auth_route, database_url.clone(), capability_grants)
    {
        routes.push(route);
    }
    routes.extend(calendar_admin::routes(
        program,
        auth_route,
        database_url.clone(),
        capability_grants,
        runtime_policy,
    ));
    if let Some(route) =
        mail_overview::retry_api_route(program, auth_route, database_url.clone(), capability_grants)
    {
        routes.push(route);
    }
    if let Some(route) = mail_webhook::api_route(
        runtime_policy.and_then(|policy| policy.mail.as_ref()),
        database_url.clone(),
    ) {
        routes.push(route);
    }
    routes.extend(file_retention_admin::api_routes(
        program,
        auth_route,
        database_url.clone(),
        capability_grants,
        upload_storage,
    ));
    routes.extend(storage_accounts_admin::api_routes(
        program,
        auth_route,
        database_url.clone(),
        capability_grants,
        upload_storage,
    ));
    routes.extend(privacy_admin::api_routes(
        program,
        auth_route,
        database_url,
        capability_grants,
        upload_storage,
    ));
    routes
}

#[cfg(test)]
fn dispatch_api(
    program: &zelyra_ast::Program,
    api: &zelyra_ast::ApiDef,
    handler: &str,
    request: &zelyra_web::Request,
    path_params: &HashMap<String, String>,
    database_url: Option<&str>,
) -> Response {
    dispatch_api_with_tenant(
        program,
        api,
        handler,
        request,
        path_params,
        database_url,
        None,
    )
}

#[cfg(test)]
fn dispatch_api_with_tenant(
    program: &zelyra_ast::Program,
    api: &zelyra_ast::ApiDef,
    handler: &str,
    request: &zelyra_web::Request,
    path_params: &HashMap<String, String>,
    database_url: Option<&str>,
    verified_tenant_id: Option<i64>,
) -> Response {
    let (mut lowered_program, table_validation_functions) =
        zelyra_ast::lower_table_validation_functions(program);
    let (computed_functions, computed_column_functions) =
        zelyra_ast::build_computed_column_functions(&lowered_program);
    lowered_program.functions.extend(computed_functions);
    dispatch_api_with_capabilities(
        &lowered_program,
        api,
        handler,
        request,
        path_params,
        ApiRuntimeContext {
            database_url,
            capability_grants: None,
            runtime_policy: None,
            table_validation_functions: &table_validation_functions,
            computed_column_functions: &computed_column_functions,
            verified_tenant_id,
            verified_session_user_id: None,
        },
    )
}

#[derive(Clone, Copy)]
struct ApiRuntimeContext<'a> {
    database_url: Option<&'a str>,
    capability_grants: Option<&'a HashSet<String>>,
    runtime_policy: Option<&'a RuntimePolicy>,
    table_validation_functions: &'a [zelyra_ast::TableValidationFunction],
    computed_column_functions: &'a [zelyra_ast::ComputedColumnFunction],
    verified_tenant_id: Option<i64>,
    verified_session_user_id: Option<i64>,
}

fn dispatch_api_with_capabilities(
    program: &zelyra_ast::Program,
    api: &zelyra_ast::ApiDef,
    handler: &str,
    request: &zelyra_web::Request,
    path_params: &HashMap<String, String>,
    context: ApiRuntimeContext<'_>,
) -> Response {
    if !matches!(api.method.as_str(), "GET" | "DELETE") && !request.body.trim().is_empty() {
        if let Some(content_type) = request.headers.get("content-type") {
            let media_type = content_type
                .split(';')
                .next()
                .map(str::trim)
                .unwrap_or_default()
                .to_ascii_lowercase();
            if media_type != "application/json" && media_type != "application/x-www-form-urlencoded"
            {
                return api_error_response(
                    415,
                    "UnsupportedMediaType",
                    "API request bodies must use application/json or application/x-www-form-urlencoded",
                );
            }
        }
    }
    let values = if matches!(api.method.as_str(), "GET" | "DELETE") {
        request.target.split_once('?').map_or_else(
            || Ok(HashMap::new()),
            |(_, query)| parse_api_url_values(query),
        )
    } else if request
        .headers
        .get("content-type")
        .is_some_and(|content_type| content_type.starts_with("application/json"))
    {
        parse_api_json_object(&request.body).map_err(|message| zelyra_web::HttpError { message })
    } else {
        parse_api_url_values(&request.body)
    };
    let trusted_tenant_column = api.validates_table.as_ref().and_then(|table_name| {
        program
            .tables
            .iter()
            .find(|table| &table.name == table_name)
            .and_then(|table| {
                table
                    .tenant_scope
                    .as_ref()
                    .and_then(|scope| table.columns.iter().find(|c| c.name == scope.column))
            })
    });
    let mut values = match values {
        Ok(values) => values,
        Err(error) => return api_error_response(400, "BadRequest", &error.to_string()),
    };
    if let Some(column) = trusted_tenant_column {
        if values.contains_key(&column.name) || path_params.contains_key(&column.name) {
            return api_error_response(
                400,
                "BadRequest",
                "tenant key must come from verified session membership, not request or path input",
            );
        }
        let Some(tenant_id) = context.verified_tenant_id else {
            return api_error_response(403, "Forbidden", "verified tenant context is required");
        };
        values.insert(
            column.name.clone(),
            serde_json::Value::Number(tenant_id.into()),
        );
    }
    for (name, value) in path_params {
        values.insert(name.clone(), serde_json::Value::String(value.clone()));
    }
    if api.session_user_id {
        if values.contains_key("user_id") || path_params.contains_key("user_id") {
            return api_error_response(
                400,
                "BadRequest",
                "session user id must come from the verified server-side session",
            );
        }
        if context.verified_session_user_id.is_none() {
            return api_error_response(401, "Unauthorized", "verified session user is required");
        }
    }
    if api.method == "PATCH" {
        if let Some(table_name) = &api.validates_table {
            let Some(table) = program
                .tables
                .iter()
                .find(|table| table.name == *table_name)
            else {
                return api_error_response(
                    500,
                    "InternalServerError",
                    "validated API table is missing",
                );
            };
            let missing_validated_input = api.input.iter().any(|field| {
                table
                    .columns
                    .iter()
                    .any(|column| column.name == field.name && column.computed.is_none())
                    && !values.contains_key(&field.name)
            });
            if missing_validated_input {
                let Some(database_url) = context.database_url else {
                    return api_error_response(
                        503,
                        "ServiceUnavailable",
                        "PATCH validation needs the existing database row when fields are omitted",
                    );
                };
                match merge_api_patch_row_values(
                    program,
                    table,
                    database_url,
                    context.verified_tenant_id,
                    &mut values,
                ) {
                    Ok(()) => {}
                    Err(ApiPatchMergeError::BadRequest(message)) => {
                        return api_error_response(400, "BadRequest", &message);
                    }
                    Err(ApiPatchMergeError::NotFound) => {
                        return api_error_response(404, "NotFound", "record not found");
                    }
                    Err(ApiPatchMergeError::Database(error)) => {
                        eprintln!(
                            "zelyra: could not load a row for partial API validation: {error}"
                        );
                        return api_error_response(
                            500,
                            "InternalServerError",
                            "could not load the existing record for PATCH validation",
                        );
                    }
                }
            }
        }
    }
    let mut arguments = Vec::new();
    for field in &api.input {
        let Some(value) = values.get(&field.name) else {
            if matches!(field.ty, Type::Option(_)) {
                arguments.push(RuntimeValue::Option(None));
                continue;
            }
            return api_error_response(
                400,
                "BadRequest",
                &format!("missing API input `{}`", field.name),
            );
        };
        match api_value_json(value, &field.ty, program) {
            Ok(value) => arguments.push(value),
            Err(error) => return api_error_response(400, "BadRequest", &error),
        }
    }
    let mut computed_api_values = HashMap::new();
    if let Some(table_name) = &api.validates_table {
        let Some(table) = program
            .tables
            .iter()
            .find(|table| table.name == *table_name)
        else {
            return api_error_response(
                500,
                "InternalServerError",
                "validated API table is missing",
            );
        };
        let mut table_values = HashMap::new();
        for column in table
            .columns
            .iter()
            .filter(|column| column.computed.is_none())
        {
            if let Some(value) = values.get(&column.name) {
                let scalar = match value {
                    serde_json::Value::Null => Some(String::new()),
                    serde_json::Value::String(value) => Some(value.clone()),
                    serde_json::Value::Number(value) => Some(value.to_string()),
                    serde_json::Value::Bool(value) => Some(value.to_string()),
                    _ => None,
                };
                if let Some(value) = scalar {
                    table_values.insert(column.name.clone(), value);
                }
            }
        }
        if let Some(column) = trusted_tenant_column {
            table_values.insert(
                column.name.clone(),
                context
                    .verified_tenant_id
                    .expect("checked above")
                    .to_string(),
            );
        }
        if table.columns.iter().any(|column| column.computed.is_some()) {
            if let Err(error) = zelyra_web::evaluate_computed_columns_for_api(
                program,
                context.computed_column_functions,
                table_name,
                &mut table_values,
            ) {
                return api_error_response(400, "BadRequest", &error);
            }
            for column in table
                .columns
                .iter()
                .filter(|column| column.computed.is_some())
            {
                let Some(value) = table_values.get(&column.name) else {
                    return api_error_response(
                        500,
                        "InternalServerError",
                        "computed API field was not produced",
                    );
                };
                let json = if matches!(column.ty, Type::Option(_)) && value.is_empty() {
                    serde_json::Value::Null
                } else {
                    serde_json::Value::String(value.clone())
                };
                let runtime_value = match api_value_json(&json, &column.ty, program) {
                    Ok(value) => value,
                    Err(error) => {
                        return api_error_response(500, "InternalServerError", &error);
                    }
                };
                computed_api_values.insert(column.name.clone(), runtime_value.clone());
                arguments.push(runtime_value);
            }
        }
    }
    if trusted_tenant_column.is_some() {
        arguments.push(RuntimeValue::Int(
            context.verified_tenant_id.expect("checked above"),
        ));
    }
    if api.session_user_id {
        arguments.push(RuntimeValue::Int(
            context.verified_session_user_id.expect("checked above"),
        ));
    }
    if let Some(table_name) = &api.validates_table {
        let mut submitted = api
            .input
            .iter()
            .zip(&arguments)
            .map(|(field, value)| (field.name.clone(), value.clone()))
            .collect::<HashMap<_, _>>();
        submitted.extend(
            computed_api_values
                .iter()
                .map(|(name, value)| (name.clone(), value.clone())),
        );
        if let (Some(column), Some(tenant_id)) = (trusted_tenant_column, context.verified_tenant_id)
        {
            submitted.insert(column.name.clone(), RuntimeValue::Int(tenant_id));
        }
        match zelyra_web::validate_table_runtime_values(
            program,
            context.table_validation_functions,
            table_name,
            &submitted,
        ) {
            Ok(messages) if messages.is_empty() => {}
            Ok(messages) => {
                let message = messages.join(" ");
                let payload = RuntimeValue::String(message.clone());
                if let Some(declaration) = api
                    .errors
                    .iter()
                    .find(|error| error.status == 422 && error.name == "ValidationError")
                {
                    return api_error_response_with_details(
                        422,
                        &declaration.name,
                        &message,
                        declaration.payload.as_ref().map(|_| &payload),
                    );
                }
                return api_error_response(
                    500,
                    "InternalServerError",
                    "API validation error contract is missing",
                );
            }
            Err(error) => {
                return api_error_response(500, "InternalServerError", &error);
            }
        }
    }
    match execute_api_function_with_capabilities_and_policies(
        program,
        handler,
        arguments,
        context.database_url,
        context.capability_grants,
        context.runtime_policy,
        context.verified_tenant_id,
    ) {
        Ok(value) => api_result_response(api, &value),
        Err(error) => api_error_response(500, "InternalServerError", &error.message),
    }
}

#[derive(Debug)]
enum ApiPatchMergeError {
    BadRequest(String),
    NotFound,
    Database(String),
}

fn merge_api_patch_row_values(
    program: &zelyra_ast::Program,
    table: &zelyra_ast::TableDef,
    database_url: &str,
    verified_tenant_id: Option<i64>,
    values: &mut HashMap<String, serde_json::Value>,
) -> Result<(), ApiPatchMergeError> {
    let Some(primary_key) = table.columns.iter().find(|column| column.primary_key) else {
        return Err(ApiPatchMergeError::BadRequest(
            "validated PATCH table has no declared primary key".into(),
        ));
    };
    let Some(id) = values.get(&primary_key.name) else {
        return Err(ApiPatchMergeError::BadRequest(format!(
            "PATCH path must provide primary key `{}`",
            primary_key.name
        )));
    };
    let id_value = if let Some(id) = id.as_i64() {
        QueryValue::Int(id)
    } else if let Some(id) = id.as_str() {
        if let Ok(id) = id.parse::<i64>() {
            QueryValue::Int(id)
        } else {
            QueryValue::String(id.to_owned())
        }
    } else {
        return Err(ApiPatchMergeError::BadRequest(format!(
            "PATCH primary key `{}` must be a scalar",
            primary_key.name
        )));
    };

    let is_postgres = zelyra_database::is_postgres_url(database_url);
    let selected_columns = table
        .columns
        .iter()
        .filter(|column| column.computed.is_none())
        .collect::<Vec<_>>();
    let select_list = selected_columns
        .iter()
        .map(|column| {
            let storage_name = column.storage_name.as_deref().unwrap_or(&column.name);
            quote_ident(storage_name, is_postgres)
        })
        .collect::<Vec<_>>()
        .join(", ");
    let table_name = quote_ident(&table.name, is_postgres);
    let primary_key_name = primary_key
        .storage_name
        .as_deref()
        .unwrap_or(&primary_key.name);
    let mut predicates = vec![format!(
        "{} = :zelyra_patch_id",
        quote_ident(primary_key_name, is_postgres)
    )];
    let mut parameters = vec![("zelyra_patch_id".into(), id_value)];
    if let Some(scope) = &table.tenant_scope {
        let Some(tenant_id) = verified_tenant_id else {
            return Err(ApiPatchMergeError::BadRequest(
                "verified tenant context is required for scoped PATCH validation".into(),
            ));
        };
        let Some(tenant_column) = table
            .columns
            .iter()
            .find(|column| column.name == scope.column)
        else {
            return Err(ApiPatchMergeError::BadRequest(
                "validated PATCH table has no tenant scope column".into(),
            ));
        };
        let tenant_storage = tenant_column
            .storage_name
            .as_deref()
            .unwrap_or(&tenant_column.name);
        predicates.push(format!(
            "{} = :zelyra_patch_tenant",
            quote_ident(tenant_storage, is_postgres)
        ));
        parameters.push(("zelyra_patch_tenant".into(), QueryValue::Int(tenant_id)));
    }
    let sql = format!(
        "SELECT {select_list} FROM {table_name} WHERE {} LIMIT 1",
        predicates.join(" AND ")
    );
    let result = zelyra_database::execute_query(database_url, &sql, parameters)
        .map_err(|error| ApiPatchMergeError::Database(error.message))?;
    let Some(row) = result.rows.first() else {
        return Err(ApiPatchMergeError::NotFound);
    };
    for (index, column) in selected_columns.iter().enumerate() {
        if values.contains_key(&column.name) {
            continue;
        }
        let Some(raw) = row.get(index) else {
            return Err(ApiPatchMergeError::Database(
                "database returned an incomplete row for PATCH validation".into(),
            ));
        };
        let is_null = result
            .nulls
            .first()
            .and_then(|nulls| nulls.get(index))
            .copied()
            .unwrap_or(false);
        let value = if is_null {
            serde_json::Value::Null
        } else if api_type_uses_json_storage(&column.ty, program, &mut HashSet::new()) {
            serde_json::from_str(raw).unwrap_or_else(|_| serde_json::Value::String(raw.clone()))
        } else {
            serde_json::Value::String(raw.clone())
        };
        values.insert(column.name.clone(), value);
    }
    Ok(())
}

fn api_type_uses_json_storage(
    ty: &Type,
    program: &zelyra_ast::Program,
    seen: &mut HashSet<String>,
) -> bool {
    match ty {
        Type::Option(inner) => api_type_uses_json_storage(inner, program, seen),
        Type::Array(_) => true,
        Type::Map(_, _) | Type::Applied { .. } => true,
        Type::Named(name) => {
            if program.records.iter().any(|record| record.name == *name)
                || program
                    .enums
                    .iter()
                    .any(|definition| definition.name == *name)
            {
                true
            } else if let Some(definition) = program.types.iter().find(|item| item.name == *name) {
                seen.insert(name.clone())
                    && api_type_uses_json_storage(&definition.target, program, seen)
            } else {
                false
            }
        }
        _ => false,
    }
}

fn api_result_response(api: &zelyra_ast::ApiDef, value: &RuntimeValue) -> Response {
    if let RuntimeValue::Result(Err(error)) = value {
        let error_name = match &**error {
            RuntimeValue::Object { type_name, .. } => type_name.clone(),
            _ => error.output(),
        };
        if let Some(declaration) = api.errors.iter().find(|declaration| {
            declaration.name == error_name
                || declaration.payload.as_ref().is_some_and(|payload| {
                    payload == &error.ty()
                        || matches!(payload, Type::Named(name) if name == &error_name)
                })
        }) {
            return api_error_response_with_details(
                declaration.status,
                &declaration.name,
                &format!("API handler returned {}", declaration.name),
                declaration.payload.as_ref().map(|_| &**error),
            );
        }
        return api_error_response(
            500,
            "InternalServerError",
            &format!("unmapped API error `{error_name}`"),
        );
    }
    let value = match value {
        RuntimeValue::Result(Ok(success)) => &**success,
        other => other,
    };
    if let RuntimeValue::Object {
        type_name, fields, ..
    } = value
    {
        if type_name == "ApiResponse" {
            return api_explicit_response(api, fields);
        }
    }
    Response::json(200, api_json_value(value))
}

fn api_explicit_response(
    api: &zelyra_ast::ApiDef,
    fields: &HashMap<String, RuntimeValue>,
) -> Response {
    let status = match fields.get("status") {
        Some(RuntimeValue::Int(status)) if (200..=299).contains(status) => *status as u16,
        _ => return api_error_response(500, "InternalServerError", "invalid ApiResponse status"),
    };
    let Some(response_contract) = api
        .responses
        .iter()
        .find(|response| response.status == status)
    else {
        return api_error_response(
            500,
            "InternalServerError",
            "ApiResponse status is not declared for this route",
        );
    };
    let Some(RuntimeValue::Array(headers)) = fields.get("headers") else {
        return api_error_response(500, "InternalServerError", "invalid ApiResponse headers");
    };
    let Some(body) = fields.get("body") else {
        return api_error_response(500, "InternalServerError", "ApiResponse body is missing");
    };
    let mut content_type = response_contract.content_type.clone();
    let mut response_headers = Vec::new();
    for header in headers {
        let RuntimeValue::String(header) = header else {
            return api_error_response(500, "InternalServerError", "invalid ApiResponse header");
        };
        let Some((name, value)) = header.split_once(':') else {
            return api_error_response(500, "InternalServerError", "invalid ApiResponse header");
        };
        let name = name.trim();
        let value = value.trim();
        if name.eq_ignore_ascii_case("content-type") {
            if zelyra_web::validate_page_content_type(value).is_err()
                || value.parse::<mime::Mime>().ok()
                    != response_contract.content_type.parse::<mime::Mime>().ok()
            {
                return api_error_response(
                    500,
                    "InternalServerError",
                    "invalid ApiResponse Content-Type",
                );
            }
            let media_type = value.split(';').next().unwrap_or_default().trim();
            if media_type.eq_ignore_ascii_case("text/html")
                || media_type.eq_ignore_ascii_case("text/javascript")
                || media_type.eq_ignore_ascii_case("application/javascript")
            {
                return api_error_response(
                    500,
                    "InternalServerError",
                    "ApiResponse cannot return executable markup or script content",
                );
            }
            content_type = value.to_owned();
        } else {
            response_headers.push((name.to_owned(), value.to_owned()));
        }
    }
    let media_type = content_type.split(';').next().unwrap_or_default().trim();
    let raw_text = media_type.eq_ignore_ascii_case("text/plain")
        || media_type.eq_ignore_ascii_case("text/csv")
        || media_type.eq_ignore_ascii_case("text/calendar")
        || media_type.eq_ignore_ascii_case("application/xml")
        || media_type.eq_ignore_ascii_case("text/xml")
        || media_type.ends_with("+xml");
    let body = if raw_text {
        let RuntimeValue::String(body) = body else {
            return api_error_response(
                500,
                "InternalServerError",
                "non-JSON ApiResponse bodies must be String",
            );
        };
        body.clone()
    } else if media_type.eq_ignore_ascii_case("application/json") || media_type.ends_with("+json") {
        api_json_value(body)
    } else {
        return api_error_response(
            500,
            "InternalServerError",
            "unsupported ApiResponse Content-Type",
        );
    };
    if matches!(status, 204 | 304) && !body.is_empty() && body != "null" {
        return api_error_response(
            500,
            "InternalServerError",
            "bodyless ApiResponse status must not include a body",
        );
    }
    let mut response = Response::json(
        status,
        if matches!(status, 204 | 304) {
            ""
        } else {
            &body
        },
    );
    response.content_type = content_type;
    response.headers = response_headers;
    response
}

fn api_value_json(
    value: &serde_json::Value,
    ty: &Type,
    program: &zelyra_ast::Program,
) -> Result<RuntimeValue, String> {
    if let Type::Option(inner) = ty {
        if value.is_null() {
            return Ok(RuntimeValue::Option(None));
        }
        return Ok(RuntimeValue::Option(Some(Box::new(api_value_json(
            value, inner, program,
        )?))));
    }
    if let Type::Named(name) = ty {
        if name == "Id" {
            return value
                .as_i64()
                .or_else(|| value.as_str().and_then(|value| value.parse::<i64>().ok()))
                .map(RuntimeValue::Int)
                .ok_or_else(|| format!("invalid Id JSON value `{value}`"));
        }
        if let Some(definition) = program
            .types
            .iter()
            .find(|definition| definition.name == *name)
        {
            return api_value_json(value, &definition.target, program);
        }
        if let Some(record) = program.records.iter().find(|record| record.name == *name) {
            return api_record_value(value, record, &[], program);
        }
        if let Some(definition) = program
            .enums
            .iter()
            .find(|definition| definition.name == *name)
        {
            return api_enum_value(value, definition, &[], program);
        }
    }
    if let Type::Applied { name, args } = ty {
        if let Some(record) = program.records.iter().find(|record| record.name == *name) {
            return api_record_value(value, record, args, program);
        }
        if let Some(definition) = program
            .enums
            .iter()
            .find(|definition| definition.name == *name)
        {
            return api_enum_value(value, definition, args, program);
        }
    }
    match ty {
        Type::Array(inner) => {
            let Some(values) = value.as_array() else {
                return Err("expected a JSON array".into());
            };
            values
                .iter()
                .map(|value| api_value_json(value, inner, program))
                .collect::<Result<Vec<_>, _>>()
                .map(RuntimeValue::Array)
        }
        Type::Map(key, value_type) => {
            if **key != Type::String {
                return Err("API JSON maps require String keys".into());
            }
            let Some(object) = value.as_object() else {
                return Err("expected a JSON object for Map<String, Value>".into());
            };
            object
                .iter()
                .map(|(key, value)| {
                    api_value_json(value, value_type, program)
                        .map(|value| (RuntimeValue::String(key.clone()), value))
                })
                .collect::<Result<Vec<_>, _>>()
                .map(RuntimeValue::Map)
        }
        Type::Int => value
            .as_i64()
            .or_else(|| value.as_str().and_then(|value| value.parse().ok()))
            .map(RuntimeValue::Int)
            .ok_or_else(|| format!("invalid Int JSON value `{value}`")),
        Type::UInt => value
            .as_u64()
            .or_else(|| value.as_str().and_then(|value| value.parse().ok()))
            .map(RuntimeValue::UInt)
            .ok_or_else(|| format!("invalid UInt JSON value `{value}`")),
        Type::Float => value
            .as_f64()
            .or_else(|| value.as_str().and_then(|value| value.parse().ok()))
            .filter(|value| value.is_finite())
            .map(RuntimeValue::Float)
            .ok_or_else(|| format!("invalid numeric JSON value `{value}`")),
        Type::Decimal => {
            let exact = match value {
                Value::String(value) => zelyra_ast::decimal::parse_scaled(value, 9),
                Value::Number(value) => {
                    zelyra_ast::decimal::parse_json_number(&value.to_string(), 9)
                }
                _ => None,
            };
            exact
                .map(RuntimeValue::Decimal)
                .ok_or_else(|| "invalid exact Decimal JSON value".into())
        }
        Type::Date => value.as_str().filter(|value| zelyra_ast::temporal::valid_date(value))
            .map(|value| RuntimeValue::Date(value.into())).ok_or_else(|| "invalid Date JSON value; expected YYYY-MM-DD".into()),
        Type::Time => value.as_str().filter(|value| zelyra_ast::temporal::valid_time(value))
            .map(|value| RuntimeValue::Time(value.into())).ok_or_else(|| "invalid Time JSON value; expected HH:MM:SS".into()),
        Type::Timestamp => value.as_i64().filter(|value| zelyra_ast::temporal::valid_timestamp_millis(*value))
            .or_else(|| value.as_str().and_then(zelyra_ast::temporal::parse_timestamp_input))
            .map(RuntimeValue::Timestamp).ok_or_else(|| "invalid Timestamp JSON value; expected UTC ISO text or Unix milliseconds within years 0001 through 9999".into()),
        Type::Duration => value.as_i64().or_else(|| value.as_str().and_then(|value| value.parse().ok()))
            .map(RuntimeValue::Duration).ok_or_else(|| "invalid Duration JSON value; expected integer milliseconds".into()),
        Type::Bool => value
            .as_bool()
            .or_else(|| {
                value.as_str().and_then(|value| match value {
                    "true" | "1" => Some(true),
                    "false" | "0" => Some(false),
                    _ => None,
                })
            })
            .map(RuntimeValue::Bool)
            .ok_or_else(|| format!("invalid Bool JSON value `{value}`")),
        _ => value
            .as_str()
            .map(|value| RuntimeValue::String(value.to_owned()))
            .or_else(|| {
                if value.is_number() || value.is_boolean() {
                    Some(RuntimeValue::String(value.to_string()))
                } else {
                    None
                }
            })
            .ok_or_else(|| format!("expected a scalar JSON value, found `{value}`")),
    }
}

fn api_record_value(
    value: &serde_json::Value,
    record: &zelyra_ast::RecordDef,
    type_args: &[Type],
    program: &zelyra_ast::Program,
) -> Result<RuntimeValue, String> {
    if record.type_params.len() != type_args.len() {
        return Err(format!(
            "record `{}` expects {} generic type argument(s), found {}",
            record.name,
            record.type_params.len(),
            type_args.len()
        ));
    }
    let substitutions = record
        .type_params
        .iter()
        .zip(type_args)
        .map(|(parameter, argument)| (parameter.clone(), argument.clone()))
        .collect::<HashMap<_, _>>();
    let Some(object) = value.as_object() else {
        return Err(format!("expected JSON object for record `{}`", record.name));
    };
    for field in object.keys() {
        if !record
            .fields
            .iter()
            .any(|candidate| candidate.name == *field)
        {
            return Err(format!(
                "unknown field `{field}` in record `{}`",
                record.name
            ));
        }
    }
    let mut fields = HashMap::new();
    for field in &record.fields {
        let Some(value) = object.get(&field.name) else {
            if matches!(field.ty, Type::Option(_)) {
                fields.insert(field.name.clone(), RuntimeValue::Option(None));
                continue;
            }
            return Err(format!(
                "missing field `{}` in record `{}`",
                field.name, record.name
            ));
        };
        fields.insert(
            field.name.clone(),
            api_value_json(
                value,
                &api_substitute_type(&field.ty, &substitutions),
                program,
            )?,
        );
    }
    Ok(RuntimeValue::Object {
        type_name: record.name.clone(),
        type_args: type_args.to_vec(),
        fields,
    })
}

fn api_enum_value(
    value: &serde_json::Value,
    definition: &zelyra_ast::EnumDef,
    type_args: &[Type],
    program: &zelyra_ast::Program,
) -> Result<RuntimeValue, String> {
    if definition.type_params.len() != type_args.len() {
        return Err(format!(
            "enum `{}` expects {} generic type argument(s), found {}",
            definition.name,
            definition.type_params.len(),
            type_args.len()
        ));
    }
    let Some(object) = value.as_object() else {
        return Err(format!(
            "expected a JSON object for enum `{}`",
            definition.name
        ));
    };
    if object.get("$enum").and_then(serde_json::Value::as_str) != Some(&definition.name) {
        return Err(format!("expected enum `{}`", definition.name));
    }
    let Some(variant) = object.get("variant").and_then(serde_json::Value::as_str) else {
        return Err("expected enum variant String".into());
    };
    if !definition
        .variants
        .iter()
        .any(|candidate| candidate == variant)
    {
        return Err(format!("unknown `{}` variant `{variant}`", definition.name));
    }
    let payload_types = definition
        .variant_payloads
        .iter()
        .find(|(candidate, _)| candidate == variant)
        .map(|(_, payloads)| payloads.as_slice())
        .unwrap_or_default();
    let payload_values = if payload_types.is_empty() {
        if object.len() != 2 || object.contains_key("payload") {
            return Err(format!(
                "unit enum variant `{variant}` must not have a payload"
            ));
        }
        Vec::new()
    } else {
        if object.len() != 3 {
            return Err(format!("enum variant `{variant}` requires a payload array"));
        }
        let Some(values) = object.get("payload").and_then(serde_json::Value::as_array) else {
            return Err(format!("enum variant `{variant}` requires a payload array"));
        };
        if values.len() != payload_types.len() {
            return Err(format!(
                "enum variant `{variant}` expects {} payload value(s), found {}",
                payload_types.len(),
                values.len()
            ));
        }
        let substitutions = definition
            .type_params
            .iter()
            .zip(type_args)
            .map(|(parameter, argument)| (parameter.clone(), argument.clone()))
            .collect::<HashMap<_, _>>();
        values
            .iter()
            .zip(payload_types)
            .map(|(value, ty)| {
                api_value_json(value, &api_substitute_type(ty, &substitutions), program)
            })
            .collect::<Result<Vec<_>, _>>()?
    };
    Ok(RuntimeValue::Enum {
        type_name: definition.name.clone(),
        type_args: type_args.to_vec(),
        variant: variant.to_owned(),
        payloads: payload_values,
    })
}

fn api_substitute_type(ty: &Type, substitutions: &HashMap<String, Type>) -> Type {
    match ty {
        Type::Named(name) => substitutions
            .get(name)
            .cloned()
            .unwrap_or_else(|| ty.clone()),
        Type::Applied { name, args } => Type::Applied {
            name: name.clone(),
            args: args
                .iter()
                .map(|argument| api_substitute_type(argument, substitutions))
                .collect(),
        },
        Type::Option(inner) => Type::Option(Box::new(api_substitute_type(inner, substitutions))),
        Type::Result(ok, error) => Type::Result(
            Box::new(api_substitute_type(ok, substitutions)),
            Box::new(api_substitute_type(error, substitutions)),
        ),
        Type::Array(inner) => Type::Array(Box::new(api_substitute_type(inner, substitutions))),
        Type::Tuple(items) => Type::Tuple(
            items
                .iter()
                .map(|item| api_substitute_type(item, substitutions))
                .collect(),
        ),
        Type::Set(inner) => Type::Set(Box::new(api_substitute_type(inner, substitutions))),
        Type::Map(key, value) => Type::Map(
            Box::new(api_substitute_type(key, substitutions)),
            Box::new(api_substitute_type(value, substitutions)),
        ),
        Type::HttpResult(inner) => {
            Type::HttpResult(Box::new(api_substitute_type(inner, substitutions)))
        }
        Type::Function {
            params,
            return_type,
            capabilities,
        } => Type::Function {
            params: params
                .iter()
                .map(|parameter| api_substitute_type(parameter, substitutions))
                .collect(),
            return_type: Box::new(api_substitute_type(return_type, substitutions)),
            capabilities: capabilities.clone(),
        },
        _ => ty.clone(),
    }
}

fn api_json_value(value: &RuntimeValue) -> String {
    api_json_value_node(value).to_string()
}

fn api_json_value_node(value: &RuntimeValue) -> serde_json::Value {
    match value {
        RuntimeValue::Int(value) => serde_json::Value::from(*value),
        RuntimeValue::UInt(value) => serde_json::Value::from(*value),
        RuntimeValue::Float(value) => serde_json::Number::from_f64(*value)
            .map(serde_json::Value::Number)
            .unwrap_or(serde_json::Value::Null),
        RuntimeValue::Decimal(value) => {
            serde_json::Value::String(RuntimeValue::Decimal(*value).output())
        }
        RuntimeValue::Bool(value) => serde_json::Value::from(*value),
        RuntimeValue::String(value) => serde_json::Value::String(value.clone()),
        RuntimeValue::Char(value) => serde_json::Value::String(value.to_string()),
        RuntimeValue::Enum {
            type_name,
            variant,
            payloads,
            ..
        } => {
            let mut encoded = serde_json::json!({
                "$enum": type_name,
                "variant": variant,
            });
            if !payloads.is_empty() {
                encoded
                    .as_object_mut()
                    .expect("enum JSON is an object")
                    .insert(
                        "payload".into(),
                        serde_json::Value::Array(
                            payloads.iter().map(api_json_value_node).collect(),
                        ),
                    );
            }
            encoded
        }
        RuntimeValue::Timestamp(value) => serde_json::Value::from(*value),
        RuntimeValue::Date(value) | RuntimeValue::Time(value) => {
            serde_json::Value::String(value.clone())
        }
        RuntimeValue::Duration(value) => serde_json::Value::from(*value),
        RuntimeValue::Bytes(values) => serde_json::Value::Array(
            values
                .iter()
                .copied()
                .map(serde_json::Value::from)
                .collect(),
        ),
        RuntimeValue::Json(value) => value.clone(),
        RuntimeValue::Array(values) => {
            serde_json::Value::Array(values.iter().map(api_json_value_node).collect())
        }
        RuntimeValue::Tuple(values) | RuntimeValue::Set(values) => {
            serde_json::Value::Array(values.iter().map(api_json_value_node).collect())
        }
        RuntimeValue::Map(entries) => {
            let object = entries
                .iter()
                .map(|(key, value)| (key.output(), api_json_value_node(value)))
                .collect();
            serde_json::Value::Object(object)
        }
        RuntimeValue::Function { .. } => serde_json::Value::Null,
        // API schema validation rejects class references before execution.
        // Keep this fallback non-panicking for internally invalid responses;
        // the declared API boundary remains fail-closed.
        RuntimeValue::ClassRef { .. } => serde_json::Value::Null,
        RuntimeValue::Object { fields, .. } => {
            let object = fields
                .iter()
                .map(|(name, value)| (name.clone(), api_json_value_node(value)))
                .collect();
            serde_json::Value::Object(object)
        }
        RuntimeValue::Option(Some(value)) => api_json_value_node(value),
        RuntimeValue::Option(None) => serde_json::Value::Null,
        RuntimeValue::Result(Ok(value)) => api_json_value_node(value),
        RuntimeValue::Result(Err(value)) => {
            let mut object = serde_json::Map::new();
            object.insert("error".into(), api_json_value_node(value));
            serde_json::Value::Object(object)
        }
        RuntimeValue::Rows { columns, rows, .. } => serde_json::Value::Array(
            rows.iter()
                .map(|row| {
                    let object = columns
                        .iter()
                        .zip(row)
                        .map(|(column, value)| {
                            (column.clone(), serde_json::Value::String(value.clone()))
                        })
                        .collect();
                    serde_json::Value::Object(object)
                })
                .collect(),
        ),
        RuntimeValue::Unit => serde_json::Value::Null,
    }
}

fn api_error_response(status: u16, code: &str, message: &str) -> Response {
    api_error_response_with_details(status, code, message, None)
}

fn api_error_response_with_details(
    status: u16,
    code: &str,
    message: &str,
    details: Option<&RuntimeValue>,
) -> Response {
    let mut error = serde_json::Map::new();
    error.insert("code".into(), serde_json::Value::String(code.into()));
    error.insert("message".into(), serde_json::Value::String(message.into()));
    if let Some(details) = details {
        error.insert("details".into(), api_json_value_node(details));
    }
    let mut response = serde_json::Map::new();
    response.insert("error".into(), serde_json::Value::Object(error));
    Response::json(status, serde_json::Value::Object(response).to_string())
}

fn parse_api_json_object(source: &str) -> Result<HashMap<String, serde_json::Value>, String> {
    let value: serde_json::Value = zelyra_ast::json::parse(source)
        .map_err(|error| format!("invalid JSON request body: {error}"))?;
    let serde_json::Value::Object(object) = value else {
        return Err("JSON request body must be an object".into());
    };
    object.into_iter().map(Ok).collect()
}

fn parse_api_url_values(
    source: &str,
) -> Result<HashMap<String, serde_json::Value>, zelyra_web::HttpError> {
    parse_urlencoded(source).map(|values| {
        values
            .into_iter()
            .map(|(name, value)| (name, serde_json::Value::String(value)))
            .collect()
    })
}

fn storage_column_name(schema: &Schema, table: &str, field: &str) -> String {
    schema
        .tables
        .iter()
        .find(|candidate| candidate.name == table)
        .and_then(|candidate| {
            candidate
                .columns
                .iter()
                .find(|column| column.name == field || column.name == format!("{field}_id"))
        })
        .map(|column| column.name.clone())
        .unwrap_or_else(|| field.into())
}

const CRUD_LAYOUT_CONTENT_MARKER: &str = "\u{0}ZELYRA_CRUD_CONTENT\u{0}";

fn compose_view_html(program: &zelyra_ast::Program, view_name: &str, content: &str) -> String {
    let (default_body, named_slots) =
        split_view_content(content).expect("page view slots are validated before route generation");
    compose_view_parts_with_props(
        program,
        view_name,
        &default_body,
        &named_slots,
        &HashMap::new(),
    )
}

fn compose_view_parts(
    program: &zelyra_ast::Program,
    view_name: &str,
    default_body: &str,
    named_slots: &HashMap<String, String>,
) -> String {
    compose_view_parts_with_props(
        program,
        view_name,
        default_body,
        named_slots,
        &HashMap::new(),
    )
}

fn compose_view_parts_with_props(
    program: &zelyra_ast::Program,
    view_name: &str,
    default_body: &str,
    named_slots: &HashMap<String, String>,
    supplied_props: &HashMap<String, String>,
) -> String {
    let view = program
        .views
        .iter()
        .find(|view| view.name == view_name)
        .expect("page and CRUD views are validated before route generation");
    let slots = view_template_slot_invocations(&view.html).expect("view slots are validated");
    let mut composed = view.html.clone();
    let mut replacements = Vec::with_capacity(slots.len());
    for (index, slot) in slots.iter().enumerate().rev() {
        let supplied = slot.name.as_deref().and_then(|name| named_slots.get(name));
        let replacement = supplied.map_or_else(
            || match slot.name {
                Some(_) => slot.body.as_deref().unwrap_or(""),
                None => default_body,
            },
            String::as_str,
        );
        let mut replacement = replacement.to_owned();
        if supplied.is_none() && slot.name.is_some() {
            replacement = view.props.iter().fold(replacement, |html, prop| {
                match supplied_props.get(&prop.name) {
                    Some(value) => render_component_property(html, prop, value),
                    None => remove_component_property(html, &prop.name),
                }
            });
        }
        let marker = format!("\0ZELYRA_VIEW_SLOT_{index:08}\0");
        composed.replace_range(slot.start..slot.end, &marker);
        replacements.push((marker, replacement));
    }
    composed = view.props.iter().fold(composed, |html, prop| {
        match supplied_props.get(&prop.name) {
            Some(value) => render_component_property(html, prop, value),
            None => remove_component_property(html, &prop.name),
        }
    });
    for (marker, replacement) in replacements {
        composed = composed.replace(&marker, &replacement);
    }
    expand_view_components(program, composed)
}

fn compose_page_view(program: &zelyra_ast::Program, page: &zelyra_ast::PageDef) -> String {
    if let Some(view_name) = page.view.as_deref() {
        let (default_body, named_slots) = split_view_content(&page.html)
            .expect("page view slots are validated before route generation");
        let supplied_props = page
            .view_props
            .iter()
            .map(|prop| (prop.name.clone(), prop.value.clone()))
            .collect::<HashMap<_, _>>();
        compose_view_parts_with_props(
            program,
            view_name,
            &default_body,
            &named_slots,
            &supplied_props,
        )
    } else {
        expand_view_components(program, page.html.clone())
    }
}

fn crud_layout_html(program: &zelyra_ast::Program, crud: &zelyra_ast::CrudDef) -> Option<String> {
    crud.layout.as_deref().map(|layout| {
        let supplied_slots = crud
            .layout_slots
            .iter()
            .map(|slot| (slot.name.clone(), slot.html.clone()))
            .collect::<HashMap<_, _>>();
        compose_view_parts(program, layout, CRUD_LAYOUT_CONTENT_MARKER, &supplied_slots)
    })
}

fn tableview_layout_html(
    program: &zelyra_ast::Program,
    tableview: &zelyra_ast::TableViewDef,
) -> Option<String> {
    tableview.layout.as_deref().map(|layout| {
        compose_view_parts(program, layout, CRUD_LAYOUT_CONTENT_MARKER, &HashMap::new())
    })
}

fn page_data_fields(program: &zelyra_ast::Program, ty: &Type) -> Vec<String> {
    let ty = match ty {
        Type::Array(inner) | Type::Option(inner) => inner.as_ref(),
        other => other,
    };
    let Type::Named(name) = ty else {
        return Vec::new();
    };
    if let Some(record) = program.records.iter().find(|record| record.name == *name) {
        return record
            .fields
            .iter()
            .map(|field| field.name.clone())
            .collect();
    }
    program
        .tables
        .iter()
        .find(|table| {
            table.name == *name || singular_type_name(&table.name).as_deref() == Some(name)
        })
        .map(|table| {
            table
                .columns
                .iter()
                .map(|column| column.name.clone())
                .collect()
        })
        .unwrap_or_default()
}

fn render_view_component(
    component: &zelyra_ast::ComponentDef,
    attributes: &str,
    body: Option<&str>,
) -> String {
    let attributes = component_attributes(attributes).expect("view components are validated");
    let (default_body, named_slots) = body
        .map(split_component_body)
        .transpose()
        .expect("view component slots are validated")
        .unwrap_or_default();
    let mut template = select_component_branches(&component.html, &attributes);
    let slots = slot_invocations(&template).expect("view component slots are validated");
    for (index, slot) in slots.into_iter().enumerate().rev() {
        let replacement = format!("\u{0}ZELYRA_SLOT_{index}\u{0}");
        template.replace_range(slot.start..slot.end, &replacement);
    }
    let mut rendered = component.props.iter().fold(template, |html, prop| {
        match attributes.get(&prop.name) {
            Some(value) => render_component_property(html, prop, value),
            // Optional semantic appearance has a concrete, documented default
            // so the base component class and its default styling remain.
            None if prop.name == "appearance" => render_component_property(html, prop, "default"),
            // A Grid without a column count defaults to one responsive column.
            None if prop.name == "columns" => render_component_property(html, prop, "one"),
            // Keep the fallback text in the no-JavaScript HTML. The local UI
            // runtime localizes this marked default from the document lang.
            None if component.name == "Dialog" && prop.name == "close_label" => {
                render_component_property(html, prop, "Schließen")
            }
            None => remove_component_property(html, &prop.name),
        }
    });
    if component.name == "Dialog" && !attributes.contains_key("close_label") {
        rendered = rendered.replace(
            "data-z-dialog-close>",
            "data-z-dialog-close data-z-dialog-close-default=\"true\" data-zelyra-i18n=\"ui.dialog.close\">",
        );
    }
    let slots = slot_invocations(&component.html).expect("view component slots are validated");
    for (index, slot) in slots.into_iter().enumerate() {
        let marker = format!("\u{0}ZELYRA_SLOT_{index}\u{0}");
        let replacement = slot
            .name
            .as_deref()
            .and_then(|name| named_slots.get(name))
            .map_or_else(
                || match slot.name {
                    Some(_) => slot.body.as_deref().unwrap_or(""),
                    None => default_body.as_str(),
                },
                String::as_str,
            );
        rendered = rendered.replace(&marker, replacement);
    }
    rendered
}

fn select_component_branches(template: &str, attributes: &HashMap<String, String>) -> String {
    let mut rendered = template.to_owned();
    for _ in 0..16 {
        let Some(start) = rendered.find("<z-if prop=\"") else {
            break;
        };
        let Some(prop_start_relative) = rendered[start..].find("<z-if prop=\"") else {
            break;
        };
        let prop_start = start + prop_start_relative + "<z-if prop=\"".len();
        let Some(prop_end_relative) = rendered[prop_start..].find('\"') else {
            break;
        };
        let prop_end = prop_start + prop_end_relative;
        let property = &rendered[prop_start..prop_end];
        let Some(open_end_relative) = rendered[prop_end..].find('>') else {
            break;
        };
        let body_start = prop_end + open_end_relative + 1;
        let Some(if_end) = rendered[body_start..].find("</z-if>") else {
            break;
        };
        let if_end = body_start + if_end;
        let after_if = if_end + "</z-if>".len();
        let whitespace_end = rendered[after_if..]
            .find(|character: char| !character.is_whitespace())
            .map_or(rendered.len(), |relative| after_if + relative);
        let (else_body, replace_end) = if rendered[whitespace_end..].starts_with("<z-else>") {
            let else_body_start = whitespace_end + "<z-else>".len();
            if let Some(relative_end) = rendered[else_body_start..].find("</z-else>") {
                let else_end = else_body_start + relative_end;
                (
                    Some(rendered[else_body_start..else_end].to_owned()),
                    else_end + "</z-else>".len(),
                )
            } else {
                (None, after_if)
            }
        } else {
            (None, after_if)
        };
        let has_value = attributes
            .get(property)
            .is_some_and(|value| !value.is_empty());
        let replacement = if has_value {
            rendered[body_start..if_end].to_owned()
        } else {
            else_body.unwrap_or_default()
        };
        rendered.replace_range(start..replace_end, &replacement);
    }
    rendered
}

fn component_property_is_bool(prop: &zelyra_ast::ComponentProp) -> bool {
    match &prop.ty {
        Type::Bool => true,
        Type::Option(inner) => matches!(inner.as_ref(), Type::Bool),
        _ => false,
    }
}

fn render_component_property(
    mut template: String,
    prop: &zelyra_ast::ComponentProp,
    value: &str,
) -> String {
    let placeholder = format!("{{{}}}", prop.name);
    let url_encoded_placeholder = format!("{{url_encode:{}}}", prop.name);
    let markdown_placeholder = format!("{{render_markdown:{}}}", prop.name);
    if template.contains(&markdown_placeholder) {
        let replacement = if value.starts_with('{') && value.ends_with('}') {
            format!(
                "{{render_markdown:{}}}",
                value.trim_start_matches('{').trim_end_matches('}')
            )
        } else {
            zelyra_runtime::render_markdown(value).unwrap_or_else(|error| {
                format!(
                    "<div class=\"z-alert z-alert--danger\" role=\"alert\">Markdown rendering failed: {}</div>",
                    html_escape(&error)
                )
            })
        };
        return template.replace(&markdown_placeholder, &replacement);
    }
    if template.contains(&url_encoded_placeholder) {
        let encoded_value = if value.starts_with('{') && value.ends_with('}') {
            format!(
                "{{url_encode:{}}}",
                value.trim_start_matches('{').trim_end_matches('}')
            )
        } else {
            html_escape(&encode_url_component(value))
        };
        template = template.replace(&url_encoded_placeholder, &encoded_value);
    }
    if component_property_is_bool(prop)
        && matches!(
            prop.name.as_str(),
            "required"
                | "disabled"
                | "readonly"
                | "checked"
                | "selected"
                | "multiple"
                | "autofocus"
                | "hidden"
                | "open"
        )
    {
        let attribute = format!("{}=\"{}\"", prop.name, placeholder);
        if value == "false" {
            template = template.replace(&format!(" {attribute}"), "");
            template = template.replace(&attribute, "");
            return template.replace(&placeholder, "");
        }
        if value == "true" {
            template = template.replace(&attribute, &format!("{}=\"true\"", prop.name));
            return template.replace(&placeholder, "true");
        }
        if value.starts_with('{') && value.ends_with('}') {
            template = template.replace(
                &attribute,
                &format!("data-z-ui-{}=\"{}\"", prop.name, value),
            );
            return template.replace(&placeholder, value);
        }
    }
    if value.starts_with('{') && value.ends_with('}') {
        template.replace(&placeholder, value)
    } else if matches!(
        prop.name.as_str(),
        "title"
            | "description"
            | "label"
            | "caption"
            | "legend"
            | "summary"
            | "text"
            | "message"
            | "first_label"
            | "second_label"
            | "open_label"
            | "close_label"
            | "placeholder"
            | "navigation_label"
    ) {
        if let Some(key) = value.strip_prefix("@i18n:").filter(|key| {
            !key.is_empty()
                && key
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.'))
        }) {
            let reference = format!("\u{e000}zelyra-locale:{key}\u{e001}");
            template.replace(&placeholder, &reference)
        } else {
            template.replace(&placeholder, &html_escape(value))
        }
    } else {
        template.replace(&placeholder, &html_escape(value))
    }
}

fn encode_url_component(value: &str) -> String {
    let mut encoded = String::new();
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            encoded.push(byte as char);
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    encoded
}

fn remove_component_property(mut template: String, property: &str) -> String {
    let placeholder = format!("{{{property}}}");
    let mut search_from = 0;
    while let Some(relative) = template[search_from..].find(&placeholder) {
        let start = search_from + relative;
        let tag_start = template[..start].rfind('<');
        let tag_end = template[start..].find('>').map(|offset| start + offset);
        if let (Some(tag_start), Some(tag_end)) = (tag_start, tag_end) {
            if start < tag_end {
                let before = &template[tag_start..start];
                if before.ends_with("=\"")
                    && template[start + placeholder.len()..].starts_with('\"')
                {
                    let attribute_name_start = before[..before.len() - 2]
                        .rfind(char::is_whitespace)
                        .map_or(0, |index| index + 1);
                    let remove_start = tag_start + attribute_name_start;
                    let remove_end = start + placeholder.len() + 1;
                    template.replace_range(remove_start..remove_end, "");
                    search_from = remove_start;
                    continue;
                }
            }
        }
        template.replace_range(start..start + placeholder.len(), "");
        search_from = start;
    }
    template
}

fn expand_view_components(program: &zelyra_ast::Program, mut html: String) -> String {
    let expansion_limit = html.len().saturating_mul(4).max(256);
    let mut next_dialog_id = 0usize;
    for _ in 0..expansion_limit {
        let Ok(invocations) = component_invocations(&html) else {
            break;
        };
        let Some(invocation) = invocations.into_iter().next() else {
            break;
        };
        let Some(component) = program
            .components
            .iter()
            .find(|component| component.name == invocation.name)
        else {
            break;
        };
        let attributes =
            component_attributes(&invocation.attributes).expect("view components are validated");
        if invocation.name == "Dialog" && !attributes.contains_key("id") {
            let id = loop {
                let candidate = format!("z-dialog-auto-{next_dialog_id:010}");
                next_dialog_id += 1;
                if !html.contains(&format!("id=\"{candidate}\"")) {
                    break candidate;
                }
            };
            // The marker lets the server-side collection renderer add a
            // stable loop path to every instance of this call site.
            let rendered = render_view_component(
                component,
                &format!("{} id=\"{}\"", invocation.attributes, id),
                invocation.body.as_deref(),
            );
            let rendered = rendered.replace(
                &format!("data-z-dialog aria-labelledby=\"{id}-title\""),
                &format!(
                    "data-z-dialog data-z-dialog-auto=\"{id}\" aria-labelledby=\"{id}-title\""
                ),
            );
            let rendered = rendered
                .replace(
                    &format!("id=\"{id}-open\" data-z-dialog-open=\"{id}\""),
                    &format!("id=\"{id}-open\" data-z-dialog-auto-open=\"{id}\" data-z-dialog-open=\"{id}\""),
                )
                .replace(
                    &format!("<h2 id=\"{id}-title\">"),
                    &format!("<h2 id=\"{id}-title\" data-z-dialog-auto-title=\"{id}\">"),
                );
            html.replace_range(invocation.start..invocation.end, &rendered);
            continue;
        }
        let rendered = render_view_component(
            component,
            &invocation.attributes,
            invocation.body.as_deref(),
        );
        html.replace_range(invocation.start..invocation.end, &rendered);
    }
    html
}

fn quote_ident(identifier: &str, is_postgres: bool) -> String {
    if is_postgres {
        format!("\"{}\"", identifier.replace('"', "\"\""))
    } else {
        format!("`{}`", identifier.replace('`', "``"))
    }
}

fn quote_identifier(identifier: &str) -> String {
    quote_ident(identifier, false)
}

fn form_usage() {
    eprintln!("Usage: zelyra form validate <file.zyl> <FormName> [field=value ...]");
}

fn form_command(mut args: impl Iterator<Item = String>) -> ExitCode {
    if args.next().as_deref() != Some("validate") {
        form_usage();
        return ExitCode::from(2);
    }
    let Some(path) = args.next() else {
        form_usage();
        return ExitCode::from(2);
    };
    let Some(form_name) = args.next() else {
        form_usage();
        return ExitCode::from(2);
    };
    let mut input = std::collections::HashMap::new();
    for argument in args {
        let Some((field, value)) = argument.split_once('=') else {
            eprintln!("error[E-FORM-002]: expected field=value, found `{argument}`");
            return ExitCode::from(2);
        };
        if field.is_empty() {
            eprintln!("error[E-FORM-002]: field name must not be empty");
            return ExitCode::from(2);
        }
        input.insert(field.to_owned(), value.to_owned());
    }
    let program = match load(&path) {
        Ok(program) => program,
        Err(()) => return ExitCode::from(1),
    };
    let schema = match build_schema(&program) {
        Ok(schema) => schema,
        Err(errors) => {
            for error in errors {
                diagnostic(
                    &path,
                    "E-DB-001",
                    &error.message,
                    error.span.line,
                    error.span.column,
                );
            }
            return ExitCode::from(1);
        }
    };
    if let Err(errors) = check_form_program(&program, &schema) {
        for error in errors {
            diagnostic(
                &path,
                "E-FORM-001",
                &error.message,
                error.span.line,
                error.span.column,
            );
        }
        return ExitCode::from(1);
    }
    let Some(form) = program.forms.iter().find(|form| form.name == form_name) else {
        eprintln!("error[E-FORM-003]: form `{form_name}` was not found in `{path}`");
        return ExitCode::from(1);
    };
    let table_definition = form
        .table
        .as_deref()
        .and_then(|table_name| program.tables.iter().find(|table| table.name == table_name));
    let result = validate_form(form, table_definition, Some(&schema), &input);
    if result.is_valid() {
        println!("valid: {form_name}");
        ExitCode::SUCCESS
    } else {
        for error in result.errors {
            eprintln!("error[E-FORM-004]: {}: {}", error.field, error.message);
        }
        ExitCode::from(1)
    }
}

fn main() -> ExitCode {
    zelyra_runtime::initialize_tls_crypto_provider();
    command_dispatch::run()
}
