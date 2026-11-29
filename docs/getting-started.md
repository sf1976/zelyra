# Getting started with Zelyra

[Deutsch](getting-started.de.md) · English

This guide takes a new user from a repository checkout to the first Zelyra
program, web page, schema, SQL block, and form validation. It describes the
current Zelyra 0.3.0 release, not only the long-term language vision. The
stable `v0.3.0` release is experimental and not approved for production. Its
human onboarding study was explicitly deferred to the mandatory 0.4.0 gate.

## What is Zelyra?

Zelyra is a statically typed language for applications that work with business
data. The language is intended to bring together:

- general-purpose programming;
- database schema definitions;
- checked native SQL;
- web pages and HTTP routing;
- forms and validation;
- initial CRUD lists, details, Create/Edit forms, configurable columns, and
  delete and reversible restore actions;
- initial CRUD, authentication, authorization, contract verification, typed API
  declarations, OpenAPI generation, and optional executable API handlers are
  available; richer versions of these systems are still planned.

The central design goal is to define important information once. For example,
a required String with a maximum length in a table can also provide the basis
for form validation. The compiler and supporting tools should make that
connection explicit and checkable.

Zelyra is not a low-code editor and not an ORM-only language. A complete
programming language remains available. Developers can write functions, native
SQL, custom pages, actions, and business rules.

## What works in the current development line?

The current repository contains:

- a Rust lexer, parser, AST, HIR, type checker, interpreter, and CLI;
- immutable-by-default variables, functions, expressions, conditions, loops,
  Option, Result, nominal types, and pattern matching;
- MariaDB as the default database backend;
- schema planning and DDL support for MariaDB, SQLite, and PostgreSQL;
- MariaDB inspection, schema application, and native SQL execution;
- checked SQL blocks with named parameters;
- an initial built-in HTTP server and GET router;
- an initial schema-aware form parser and validator;
- initial CRUD lists with MariaDB search, filters, sorting, pagination,
  reversible soft delete, restore, and CSRF protection.
- a database-backed login with Argon2 password verification, persistent
  HttpOnly sessions, logout, database-backed permissions, and protected routes.
- typed API declarations with optional executable handlers, OpenAPI generation,
  authentication and permission guards, structured JSON errors, and declared
  `Result` error mapping, including typed API arrays and nested JSON objects
  declared with `struct` records;
- typed API error payloads with `error.details`, OpenAPI schemas, and
  TypeScript payload types;
- browser API integration with exact-origin CORS configuration and automatic
  `OPTIONS` preflight handling;
- API media-type and body-size validation with secure default response headers;
- a dependency-free TypeScript client generator with declared API error codes
  and structured HTTP-error parsing;
- array literals, indexing, `len`, `append`, `contains`, `first`, `last`, and
  array concatenation with `+`;
- structured `for ... in` array iteration with `break` and `continue`;
- record literals and checked field access for nested values;
- initial capability declarations, call propagation, and static enforcement of
  `Database` for native SQL, with project-level grants in `zelyra.toml`.
- runtime enforcement of function capabilities and native SQL boundaries when
  running with project grants;
- safe Clock and Environment host APIs: now() returns a Unix-epoch timestamp
  in milliseconds, while env(name) returns String?; both require a function
  declaration and a project grant;
- secure random_int(min, max) through the Random capability; its bounds are
  inclusive and an invalid range is a runtime error;
- interactive CLI input with read_console(prompt) -> String? through `Console`;
  both the function capability and project grant must be explicit;
- read_text(path), write_text(path, content), delete_file(path), and
  list_dir(path) through FileSystem with project path roots;
- http_get(url) through Network with an explicit host allowlist and bounded
  timeout and response size;
- http_request(method, url, headers, body) with typed HttpResponse results;
- json_encode(value) and json_decode<Type>(text) for checked JSON conversion
  of records, arrays, options, and scalar values;
- http_json<Request, Response>(...) for automatic typed JSON HTTP requests and
  responses;
- http_result<Request, Response>(...) returning typed `HttpResult<Response>`
  values with status, headers, body, data, and structured HTTP errors;
- run_process(command, args) through Process without a shell, using an exact
  command allowlist and bounded execution;
- runtime-checked function contracts using `requires` and `ensures`.
- transactional application mail with `mail_queue` and an explicit
  MariaDB outbox worker; SMTP uses authenticated STARTTLS/implicit TLS or a
  loopback-only plaintext sink and checks both email and host capabilities;
- an initial structured-concurrency slice using `parallel` and `await`; each
  branch uses an immutable environment snapshot and all branches are joined
  before execution continues.
- initial `zelyra verify` support for symbolic integer paths, bounded loops,
  `break`/`continue`, and explicit `while` loop invariants. Only `PROVEN` is
  a proof; unsupported cases remain `RUNTIME_CHECK` or `UNPROVEN`.

The following are not complete yet: role administration, login throttling,
password-management commands, richer domain-error values, broader formal
verification, operating-system capability integration, cancellation, database
pool integration for parallel work, and production packaging.

## 1. Requirements

For the easiest source installation you need:

- Bash on Linux/macOS, or PowerShell on Windows;
- Git;
- curl, if Rust is not already installed;
- a network connection for the first Rust toolchain installation.

The installers build Zelyra for the current user and do not use sudo or
administrator privileges. They install Rust automatically when it is missing.
The source installers still need an internet connection for the first toolchain
installation. Published Linux x86_64 and Windows x86_64 releases can be
installed without Rust or Cargo.

Apache is not required. A database server is not required for the language
core, web, and local form examples. MariaDB is needed only when you want to
run database operations against MariaDB.

## 2. Download and install

Clone the repository:

~~~bash
git clone https://github.com/sf1976/zelyra.git
cd zelyra
~~~

Install the command:

~~~bash
./install.sh
~~~

The installer is repeatable and user-local. Useful safety and maintenance
options are:

~~~bash
./install.sh --help
./install.sh --dry-run --root "$HOME/.local"
./install.sh --check
zelyra update --check
zelyra update
./install.sh --uninstall
~~~

Use `--no-rustup` to fail clearly instead of installing Rust automatically,
`--no-path` to suppress PATH guidance, or `--root PATH` / the
`ZELYRA_INSTALL_ROOT` environment variable to choose another user-owned
installation directory. Use `--offline` when the required Rust dependencies
are already cached. A broken or stale `cargo` PATH entry is detected and never
executed as if it were a real compiler. CI also exercises this missing-`cargo`
path without a Rust toolchain.

CI additionally runs `tests/installer-e2e.sh` against an isolated installation
prefix. It performs a real source install, checks the installed version,
repeats the installation, and verifies that `--uninstall` removes only the
installed executable.

`zelyra update --check` checks for a newer stable release without modifying
files. `zelyra update` downloads the standalone Linux or Windows x86_64 binary,
verifies its SHA-256 checksum, and replaces only the executable that was
launched. It does not downgrade a newer local build or touch project files. On
Windows, the verified replacement completes immediately after the update
command exits. macOS and other targets keep using their documented installation
method until release binaries are published for them.

To install a published release without Rust on Linux x86_64, pass its exact
tag. The installer downloads the matching archive over HTTPS and verifies its
SHA-256 checksum before replacing the executable atomically:

~~~bash
./install.sh --release v0.3.0
~~~

On Windows, use PowerShell from the repository directory:

~~~powershell
.\install.ps1
~~~

Alternatively, double-click `install.cmd` or run it from `cmd.exe`. If the
PowerShell execution policy blocks the script, run it for the current terminal:

~~~powershell
Set-ExecutionPolicy -Scope Process Bypass
.\install.ps1
~~~

The Windows installer uses the current user's `%LOCALAPPDATA%\Zelyra\bin`
directory and updates the user PATH. No administrator password is required.

On Windows x86_64, use the matching PowerShell option:

~~~powershell
.\install.ps1 -Release v0.3.0
~~~

The script builds the CLI in locked release mode and installs it at:

~~~text
~/.local/bin/zelyra
~~~

The release mode currently supports Linux x86_64 and Windows x86_64. macOS
continues to use the source installer until a native release target is
published. The archives include the CLI, both language README files, and the
license notices.

If the shell cannot find zelyra, add the directory to PATH for the current
shell:

~~~bash
export PATH="$HOME/.local/bin:$PATH"
~~~

To make that permanent, put the export in the startup file used by your shell,
such as ~/.bashrc or ~/.zshrc.

Verify the installation:

~~~bash
zelyra --help
~~~

Check whether a project is ready to run:

~~~bash
zelyra doctor examples/machine_management.zyl
~~~

`doctor` checks the source and schema, reads the project's `.env` by default
(or a file selected with `--env-file`), reports the configured database
connection without changing it, and checks the requested web port. Process
environment variables take precedence over values from the environment file. If that
port is busy but a fallback is available, it reports a warning: `zelyra serve`
will use a free port and print the address. A missing `DATABASE_URL` is also a
warning; an unreachable configured database or invalid project is a failure.

For CI and IDE integrations, request machine-readable output:

~~~bash
zelyra doctor examples/machine_management.zyl --json
~~~

The JSON document contains `version`, `project`, `status`, `warnings`, and a
`checks` array. Every check includes a stable `category` such as
`configuration`, `project`, `connectivity`, `authentication`, `timeout`,
`schema`, or `tooling`. Database failures are mapped to short, actionable messages; raw
client diagnostics and credentials are not included.

The installation does not require an account password. Do not run the installer
as root unless there is a separate system-wide packaging reason.

## 3. Run the first program

Run the Fibonacci example:

~~~bash
zelyra run examples/fibonacci.zyl
~~~

Expected output:

~~~text
55
~~~

The source is ordinary Zelyra:

~~~zelyra
fn fibonacci(n: Int) -> Int {
    if n <= 1 {
        return n
    }

    return fibonacci(n - 1) + fibonacci(n - 2)
}

fn main() {
    print(fibonacci(10))
}
~~~

Check without running:

~~~bash
zelyra check examples/fibonacci.zyl
~~~

The check command lexes, parses, resolves, and type-checks the program. It
should report:

~~~text
ok: examples/fibonacci.zyl
~~~

## 4. Create a new project

Create a project directory:

~~~bash
zelyra new my-app
cd my-app
zelyra run main.zyl
~~~

The generated project contains a minimal zelyra.toml and main.zyl. To
initialize the current directory instead:

~~~bash
mkdir another-app
cd another-app
zelyra init
~~~

`init` creates `main.zyl`, `.env`, `.env.example`, `.gitignore`, and
`README.md`; it keeps files already present. For scripts, choose a database
explicitly or disable database setup:

~~~bash
zelyra init ./my-local-app --no-db --non-interactive
zelyra init ./my-business-app --db postgres --non-interactive
cd my-business-app
zelyra db check
zelyra db setup main.zyl
~~~

An interactive `zelyra init` can ask for MariaDB or PostgreSQL credentials;
password input is hidden. A separate confirmation may test the connection and
initialize the schema. Database access is optional, so an unavailable server
does not prevent project files from being created. Non-interactive database
settings use `ZELYRA_DB_HOST`, `ZELYRA_DB_PORT`, `ZELYRA_DB_NAME`,
`ZELYRA_DB_USER`, and `ZELYRA_DB_PASSWORD`; the password is not a CLI
argument. The CLI loads project `.env` values automatically from the project
root, including when invoked from a subdirectory. For `zelyra test`, database
tests require the separate `ZELYRA_TEST_DATABASE_URL`; they never use the
application's production connection as a fallback. See the
[environment reference](env.en.md).

For a ready local MariaDB and web-server template, use:

~~~bash
zelyra new my-app --mariadb --web-port 8080 --host-port 18080 --db-host-port 3307
cd my-app
zelyra setup --all
zelyra doctor main.zyl --env-file .env --port 18080
~~~

The generated Compose file starts MariaDB and the Zelyra web server. The
`--web-port 8080` option (used together with `--mariadb`) chooses the internal
server port; `--host-port 18080` chooses the local published web port; and
`--db-host-port 3307` chooses the local MariaDB port. You can change
`ZELYRA_WEB_PORT`, `ZELYRA_HOST_PORT`, and `ZELYRA_DB_HOST_PORT` independently
later in `.env`.
If the host-port flags are omitted, new projects automatically choose free
host ports when the defaults are occupied. Explicit host-port flags are never
silently changed.
Open `http://127.0.0.1:18080` after the example above. The template is for
local development; use a secret manager and TLS for production.
`zelyra setup --all` starts MariaDB and the app, applies the initial schema,
and prints the effective local URL so you do not need to derive it from ports.

`zelyra new --mariadb` creates `.env` with random local MariaDB passwords and
protects it on Unix systems. `zelyra setup` remains an idempotent recovery
command. It never overwrites an existing `.env` and never prints credentials.
Do not use generated local-development credentials as production secrets.

Project paths are resolved from the current directory. For a `test_a` folder
inside it, use `./test_a`; `/test_a` means a directory directly under the
filesystem root. If that absolute path is missing but a same-named child
directory exists in the current folder, `zelyra setup` suggests the matching
relative command.

When setup creates a missing `.env`, it selects free published web and MariaDB
ports if the template defaults are occupied. Use `zelyra setup . --host-port
18080 --db-host-port 3308` for exact ports; explicit port choices are rejected
when unavailable and are never applied to an existing `.env`.

For a ready CRUD application instead of the minimal welcome page, use the
MariaDB CRUD template:

~~~bash
zelyra new machine-management --template mariadb-crud \
    --web-port 8080 --host-port 18080 --db-host-port 3307
cd machine-management
zelyra setup --all
~~~

It includes a fictional workshop model with six production areas and 30
machines, localized machine/department views, schema-mapped forms, CRUD pages,
search, category/status/department filters, pagination, and custom actions.
The generated `machine-management-demo.sql` contains only fictional records
and is safe to import repeatedly. After `zelyra setup --all`, load it
into the local MariaDB service with:

~~~bash
docker compose --env-file .env -f docker-compose.mariadb.yml exec -T mariadb \
    sh -c 'MYSQL_PWD="$MARIADB_PASSWORD" exec mariadb --user="$MARIADB_USER" "$MARIADB_DATABASE"' \
    < machine-management-demo.sql
~~~

The import is explicit; setup never inserts sample records automatically.

For an authentication starter with persistent sessions and permissions:

~~~bash
zelyra new secure-app --template mariadb-auth \
    --web-port 8080 --host-port 18080 --db-host-port 3307
~~~

It includes users, sessions, permissions, the automatic login and logout flow,
and a protected `/admin` page.

For a complete business starter with authentication, protected CRUD, an audit
log, a schema-mapped form, and a typed API:

~~~bash
zelyra new business-app --template mariadb-business \
    --web-port 8080 --host-port 18080 --db-host-port 3307
~~~

This is the recommended starting point for a database-backed business
application that will be extended with ordinary Zelyra code.

The current project file is intentionally small:

~~~toml
[project]
name = "my-app"
version = "0.1.45"
zelyra = "0.1"

[capabilities]
database = true
network = false
~~~

Browser access to APIs is disabled by default. Enable only the exact frontend
origins your application needs:

~~~toml
[web]
allowed_origins = ["http://localhost:5173"]
allow_credentials = false
~~~

Wildcard origins are rejected. Credentialed browser requests require
`allow_credentials = true` and an explicit client-side `credentials:
"include"` setting.

Host APIs are explicitly permissioned. Add the grants needed by your
functions, then run the example:

~~~toml
[capabilities]
clock = true
environment = true
~~~

File-system writes and deletes additionally need an allowlist. Roots are
relative to the project file and must already exist:

~~~toml
[filesystem]
read_roots = ["."]
write_roots = ["data"]
~~~

~~~bash
zelyra run examples/host_apis.zyl
~~~

The example prints the current Unix-epoch timestamp and the optional
ZELYRA_MODE environment value. Missing values are represented as None.

## 5. Language basics

Bindings are immutable by default:

~~~zelyra
name = "Anna"
age: Int = 25
~~~

Mutation is explicit:

~~~zelyra
mutable counter = 0
counter = counter + 1
~~~

Functions have typed parameters and can have a typed result:

~~~zelyra
fn add(a: Int, b: Int) -> Int {
    return a + b
}
~~~

Normal values are not null. Optional values use the question-mark form and
must be handled explicitly:

~~~zelyra
name: String?

match name {
    Some(value) => print(value)
    None => print("Unknown")
}
~~~

The language also distinguishes nominal domain types:

~~~zelyra
type UserId = Id
type OrderId = Id
~~~

A UserId and an OrderId are different types even though both are based on Id.
This prevents an important class of business-logic mistakes.

Loops support explicit control flow and optional invariants on `while` and
unconditional `loop`:

~~~zelyra
mutable current = 3

while current > 0
    invariant { current >= 0 }
{
    current = current - 1
}
~~~

`break` exits the current loop and `continue` starts its next iteration. The
runtime checks declared invariants before and after iterations. The verifier
can use a proven invariant to summarize supported linear loops. `zelyra verify`
also reports every declared invariant separately, using zero-based names such
as `reduce.invariant[0]`. `FAILED` means that an invariant is false or not
preserved on an analyzed path; `RUNTIME_CHECK` means that runtime checking is
needed because the symbolic proof is incomplete. Every result includes a
verification code and source range as
`(file.zyl:start-line:start-column-end-line:end-column)`. Use `--json` for IDEs
or CI. Text output includes an explanation, an optional counterexample, and a
caret-marked source-line excerpt; JSON adds the same explanation as `message`
and the counterexample as an object or `null`. Only `PROVEN` is a proof:

~~~bash
zelyra verify examples/loop_control.zyl
zelyra verify examples/loop_control.zyl --json
~~~

## 6. Start a web page without Apache

Zelyra includes a built-in HTTP server. The example is:

~~~zelyra
page "/hello/{name}" {
    html {
        <html>
            <body>
                <h1>Hello, {name}!</h1>
            </body>
        </html>
    }
}
~~~

Start it:

~~~bash
zelyra serve examples/hello_web.zyl
~~~

Open this address in a browser:

~~~text
http://127.0.0.1:3000/hello/Zelyra
~~~

If that port is already occupied, `zelyra serve` automatically binds a free
local port and prints the actual address. `zelyra doctor` reports the occupied
default port as a warning when a fallback port can be used.

Use another local port if needed:

~~~bash
zelyra serve examples/hello_web.zyl 127.0.0.1:8080
~~~

The current server supports GET routes, literal path segments, path
parameters, query-string removal for matching, basic HTTP parsing, and HTML
responses. Values inserted from path parameters are HTML-escaped by default.

Apache, nginx, Caddy, TLS termination, process supervision, and firewall
configuration are deployment concerns. They are not needed for this first
local step.

## 7. Define a MariaDB schema

MariaDB is the default Zelyra backend and the primary runtime reference. A
schema can be described directly:

~~~zelyra
database main {
    engine: mariadb
}

table customers {
    id: Id primary auto
    customer_number: String(20) required unique
    name: String(100) required
    email: Email?
    active: Bool default true
}
~~~

The existing machine-management example contains related tables:

~~~text
examples/machine_management_mariadb.zyl
~~~

Set a MariaDB connection string through the environment:

~~~bash
export DATABASE_URL='mariadb://user:password@127.0.0.1:3306/my_app'
~~~

Inspect the current database:

~~~bash
zelyra db inspect examples/machine_management_mariadb.zyl
~~~

Preview the schema difference:

~~~bash
zelyra db plan examples/machine_management_mariadb.zyl
~~~

Set `DATABASE_URL` in the shell, then create a new MariaDB database and apply
its initial schema with the beginner-friendly setup command:

~~~bash
export DATABASE_URL='mariadb://user:<password>@127.0.0.1:3306/my_app'
zelyra db setup examples/machine_management_mariadb.zyl
~~~

`db bootstrap` remains available as a compatible alias:

~~~bash
zelyra db bootstrap examples/machine_management_mariadb.zyl
~~~

Apply a reviewed plan:

~~~bash
zelyra db apply examples/machine_management_mariadb.zyl
~~~

`REVIEW` and `DESTRUCTIVE` changes are refused unless explicitly approved.
Use `--allow-risky`; `--allow-destructive` remains limited to destructive-only
plans and does not approve `REVIEW` changes.
Unsupported operations are always refused:

~~~bash
zelyra db apply examples/machine_management_mariadb.zyl --allow-risky
~~~

Changes to defaults, primary keys, or MariaDB auto-increment settings are
currently detected but not migrated automatically. The plan marks them
`UNSUPPORTED`; approval flags cannot override that decision.

Review the full plan carefully. In particular, required columns without a
default may receive engine-specific values for existing rows after approval;
verify those values before relying on them. Unique-constraint creation may fail
if existing duplicates are present. Never place real passwords in a committed
Zelyra file, documentation example, or shell script. Environment variables,
secret managers, and restricted deployment configuration are preferred.

## 8. Use SQLite locally

SQLite is useful when a project needs a local file database without a running
database service:

~~~bash
export DATABASE_URL='sqlite:///tmp/my-app.sqlite3'
zelyra db bootstrap examples/machine_management_sqlite.zyl
zelyra db inspect examples/machine_management_sqlite.zyl
~~~

SQLite and MariaDB are both part of the supported database direction. The
current native SQL runtime path is primarily exercised with MariaDB; schema
DDL and inspection support are broader than runtime query support at this
stage.

## 9. Write native SQL

SQL is written in a native block:

~~~zelyra
customer = sql<Customer?> {
    SELECT id, name, email
    FROM customers
    WHERE id = :id
}
~~~

Named parameters are bound as parameters rather than concatenated into SQL.
When the schema is available, Zelyra can check tables, columns, aliases,
parameters, nullability, and result mappings.

Insert, update, and transaction blocks are also part of the current syntax:

~~~zelyra
transaction {
    sql {
        UPDATE inventory
        SET quantity = quantity - :amount
        WHERE product_id = :product
    }
}
~~~

Zelyra respects complex SQL. It does not force developers to replace every
query with an ORM abstraction.

## 10. Validate a schema-aware form

A form can point to a table and inherit its fields:

~~~zelyra
form CustomerCreate -> customers {
    fields {
        name
        email
    }
}
~~~

An explicit field can add presentation and validation settings:

~~~zelyra
form CustomerForm {
    field email: Email {
        label: "E-mail"
        required
        max: 255
        widget: email
    }
}
~~~

Run local validation:

~~~bash
zelyra form validate examples/customer_form.zyl CustomerCreate \
  name=Anna email=anna@example.test
~~~

Successful output:

~~~text
valid: CustomerCreate
~~~

Try invalid input:

~~~bash
zelyra form validate examples/customer_form.zyl CustomerCreate \
  email=not-an-email
~~~

The validator reports the missing required name and the invalid email. It also
rejects unknown fields, overlong values, invalid numbers, invalid booleans,
and submitted readonly fields.

The built-in server also exposes each form at /forms/FormName. GET renders an
HTML form with escaped values and a per-server CSRF token. POST checks the
token, parses URL-encoded data, and validates the fields. Invalid input returns
field errors with HTTP 422. A form without an action returns HTTP 202 as a
validation confirmation.

For a database-backed action, use the MariaDB example:

~~~bash
export DATABASE_URL='mariadb://root:<password>@127.0.0.1:3306/zelyra_forms'
zelyra db bootstrap examples/customer_form_action.zyl
zelyra serve examples/customer_form_action.zyl
~~~

After a valid POST, Zelyra binds the declared fields as prepared parameters,
executes the action in a MariaDB transaction, and returns HTTP 303 to its
redirect. Without `DATABASE_URL` the action returns HTTP 503; database failures
return a generic HTTP 500. The action SQL is statically checked against the
source schema before serving.

Relationship fields are loaded from MariaDB automatically. In
`examples/machine_form.zyl`, `department: Department required` becomes a
`<select>` using the department ID and name. Zelyra rejects a submitted ID
that is not present in the current database, before executing the form action.

A minimal CRUD resource can be added with:

~~~zelyra
crud Machine -> machines
~~~

For a tailored resource, configure the title, visible columns, searchable
columns, and filters:

~~~zelyra
crud Machine -> machines {
    title: "Machines"
    list { number name department active }
    search { number name }
    filter { department active }
}
~~~

All blocks are optional. Configured columns are checked against the schema;
relationship fields are mapped to their stored foreign-key columns. The
minimal form keeps the default list, text search, and non-ID filters.
Generated CRUD, standalone form, and tableview pages receive the responsive
Zelyra application shell automatically. A CRUD's explicit `layout: ViewName`
replaces the default shell; ordinary authored pages keep their own markup.
Adjust the shared palette in the scaffolded `zelyra.theme.css`; no `.env`
switch is required.

The complete customization example in
`examples/theme_customization/` changes the palette and typography, adapts a
project-local layout with named slots, customizes the `Customer` resource, and
keeps the `Ticket` resource on the standard generated shell. Validate it with
`zelyra check examples/theme_customization/main.zyl`; CI also serves the page
and verifies the project-local stylesheet.

This exposes `GET /machines` with escaped output, search, exact filters,
allowlisted sorting, pagination, linked detail pages, and generated Create/Edit
forms at `/machines/new` and `/machines/<id>/edit`. Filters use
`filter_<column>`; sorting uses `sort=<column>&order=asc|desc`.

For a compact shared view profile, use `view { fields { ... } }` inside a CRUD.
It drives the generated list, detail, and forms; an explicit `list { ... }`
overrides only the list/detail selection.

For a complete relational business example, inspect
`examples/customer_orders.zyl`. It combines customers, orders, a custom
project shell, generated CRUD pages, and a checked aggregate tableview. The
MariaDB tableview integration path can run the same application by setting
`ZELYRA_TABLEVIEW_E2E_PROJECT=examples/customer_orders.zyl` and
`ZELYRA_TABLEVIEW_E2E_PATH=/views/customerorderoverview`.

## 11. Useful commands

Use `zelyra --help` for the full command overview. To see options, examples,
and prerequisites for one command, request help directly from it:

~~~bash
zelyra fmt --help
zelyra init --help
zelyra setup --help
zelyra routes --help
zelyra db plan --help
zelyra db check --help
~~~

`--help` also works on subcommands and does not run the requested action.
Detailed help defaults to German; set `ZELYRA_LANGUAGE=en` for English.

~~~text
zelyra new <directory> [--mariadb] [--template minimal|mariadb-crud|mariadb-auth|mariadb-business] [--web-port <port>] [--host-port <port>] [--db-host-port <port>]
                                         create a project and choose its ports
zelyra init [directory] [--db mariadb|postgres|none] [--no-db] [--non-interactive] [--mariadb] [--template ...]
                                         initialize a project and choose its ports
zelyra setup [directory] [--database|--schema|--all] [--host-port <port>] [--db-host-port <port>]
                                         prepare .env, MariaDB, or schema
zelyra setup --web [directory] [--port <port>]
                                         open the local browser setup assistant
zelyra check <file.zyl> [--format human|json]
                                         check source; JSON is versioned and machine-readable
zelyra db check [file.zyl]               read-only database diagnosis
zelyra context <file.zyl> [--format human|json]
                                         inspect read-only project context
zelyra build <file.zyl>                 build/check source
zelyra run <file.zyl>                   execute a program
zelyra serve <file.zyl> [address]       start the built-in HTTP server
zelyra doctor [file.zyl] [--env-file <path>] [--port <port>] [--json]
                                         check project, database, Docker, and web readiness
zelyra verify <file.zyl>                classify contract checks
zelyra doc <file.zyl> [--openapi]       generate an OpenAPI document
zelyra doc <file.zyl> --typescript     generate a TypeScript client
zelyra form validate <file> <Form> ...  validate form input
zelyra db create <file.zyl>             print schema DDL
zelyra db setup <file.zyl>              create MariaDB database and initial schema
zelyra db bootstrap <file.zyl>          create/apply initial schema
zelyra db inspect <file.zyl>            inspect current database
zelyra db plan <file.zyl>               show schema changes
zelyra db apply <file.zyl>              apply reviewed changes
~~~

For Rust contributors, use cargo commands from the repository root:

~~~bash
cargo fmt --all
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
~~~

For a real MariaDB CRUD check, build the CLI and run the repository's
credential-free integration script with a dedicated test database:

~~~bash
cargo build -p zelyra-cli
export DATABASE_URL='mariadb://user:password@127.0.0.1:3306/zelyra_e2e'
./tests/mariadb-e2e.sh
~~~

The script creates and removes its own test records, checks schema setup and
inspection, starts the Zelyra server, and exercises related CRUD create, read,
edit, and delete flows. It never prints or stores the database password.

To test the complete generated-project path with a fresh database, use the
isolated MariaDB stack and provide its root password:

~~~bash
export ZELYRA_GENERATED_E2E_ROOT_PASSWORD='<test-password>'
./tests/generated-project-mariadb-e2e.sh
~~~

The test creates a temporary project, runs `zelyra setup`, validates the
generated Compose and `doctor` configuration, and removes its temporary
database and project after the CRUD HTTP test.

For the complete clean onboarding path, CI runs
`tests/clean-onboarding-e2e.sh`. It installs the CLI into an isolated prefix,
checks the generated source, runs setup and `doctor`, starts the generated
application, and exercises its MariaDB CRUD workflow.

To also verify the generated Docker runtime, run:

~~~bash
./tests/generated-project-docker-e2e.sh
~~~

It creates a fresh CRUD project and runs `zelyra setup --all` twice. The test
checks protected, unchanged credentials, the reported app URL, generated
machine/department pages, and published mappings. MariaDB and the web server
use isolated host ports 3309 and 18082 by default; all temporary Docker
resources are removed afterwards.

## 12. Common problems

### zelyra: command not found

The user-local bin directory is not on PATH:

~~~bash
export PATH="$HOME/.local/bin:$PATH"
~~~

### Rust or curl is missing

The source installer needs curl only when Rust is missing. Install curl using
the operating system package manager, then run install.sh again. Alternatively,
install Rust through the official rustup process first.

### Docker, Compose, or MariaDB is unavailable

Run the read-only diagnostic against the generated project:

~~~bash
zelyra doctor main.zyl --env-file .env --json
~~~

It reports missing Docker Compose, Docker socket permission failures, occupied
web ports, invalid project configuration, and unreachable MariaDB with an
actionable next step. Docker-group membership grants extensive,
effectively root-equivalent privileges; use the documented distribution setup
and understand that consequence before applying it. Database diagnostics never
echo the credentials from `.env`.

### DATABASE_URL is required

Database inspection, bootstrap, plan against a live database, and apply need a
connection string:

~~~bash
export DATABASE_URL='mariadb://user:password@127.0.0.1:3306/my_app'
~~~

The form validation command and the language examples do not need a database
connection.

### A destructive schema change is refused

This is intentional. Run db plan, inspect the affected rows and SQL, then
repeat db apply with `--allow-risky` only after review. The older
`--allow-destructive` remains accepted for destructive-only plans. It does not
approve `REVIEW` changes. Changes shown as unsupported
cannot be applied by this version; resolve them with a supported schema plan or
manual database work, then inspect again.

### A page starts but the browser shows 404

Check the exact route, including every path parameter. The example route is
hello followed by one name segment. Query strings are ignored for matching, but
the path itself must still match.

## 13. Where to go next

Read the phase documents for implementation details:

- [Phase 2: Type System](phase-2.md);
- [Phase 3: Database Core](phase-3.md);
- [Phase 4: Native SQL](phase-4.md);
- [Phase 5: Web Core](phase-5.md);
- [Phase 6: Forms](phase-6.md);
- [Phase 7: CRUD](phase-7.md).
- [Phase 8: Authentication and authorization](phase-8.md).
- [Phase 9: Capabilities](phase-9.md).
- [Phase 10: Typed APIs and OpenAPI](phase-10.md).
- [Phase 11: Browser API integration and CORS](phase-11.md).
- [Phase 12: Request validation and secure response defaults](phase-12.md).

The German versions use the same filenames with the .de.md suffix.

The CRUD list now also provides detail, Create/Edit forms, configurable
columns, and a CSRF-protected Delete action. Authentication supports persistent
sessions and permission lookup through MariaDB tables.

To create a password hash for the required `password_hash` column, use the
interactive command:

~~~bash
zelyra auth hash-password
~~~

The password is not echoed and must be entered twice. For explicit automation,
pipe one password line with `--stdin`; never put a real password in a command
argument or commit the resulting value to source control:

~~~bash
printf '%s\n' 'change-this-password' | zelyra auth hash-password --stdin
~~~
