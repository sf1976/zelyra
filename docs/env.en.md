# Zelyra: `.env` and configuration

This is the central reference for environment-dependent settings and optional
project switches. Update it whenever a Zelyra setting is added or changed.

## Core rule

The simple path requires no extra configuration.

- `zelyra.toml` contains durable project decisions.
- `.env` contains local, environment-specific values and secrets.
- The process environment can override values for one invocation.
- `.env` must never be committed.

For the supported optional feature switches, precedence is:

```text
process environment → .env → zelyra.toml → safe defaults
```

Secrets are never printed by `zelyra config`.

## Optional public calendar booking (1.9.7 working branch)

`[calendar] public_booking` in `zelyra.toml` is a boolean, defaults to `false`,
and has no environment override. It affects `zelyra check` and `zelyra serve`.
Setting it to `true` enables an unauthenticated bearer-token booking endpoint
for the native booking example's checked schema and handler; it requires the
`web` and `api` features and the example's `Database`, `Email`, `Clock`, and
`Random` capabilities. Invalid types, missing contract fields, disabled
features or incompatible schema/handler signatures fail closed. The project
owner must review the handler's behavior; the signature check is not a proof.
This is a security-sensitive
operator choice; the token itself is a secret and must not be stored in this
setting. The project owner controls issuance, permissions and transport.
See the [booking guide](calendar-booking.en.md#optional-public-booking-endpoint)
for the body format, tenant binding, audit limits, TLS, rate limits and tests.


`[calendar] public_cancellation` is an independent boolean switch, defaults to
`false`, has no environment override, and affects `zelyra check` and `zelyra
serve`. It enables `POST /__zelyra/calendar/cancel` for the native booking
example contract, requiring `web`, `api`, Database, Email and Clock. This is a
security-sensitive operator decision: the handler and transport must be reviewed
and bearer tokens kept secret. See the [booking guide](calendar-booking.en.md#optional-public-cancellation)
for request format, tenant binding, limits and tests.

`[calendar] public_rescheduling` independently enables
`POST /__zelyra/calendar/reschedule`. It defaults to `false`, has no environment
override and affects `zelyra check` and `zelyra serve`. The native example
contract, `web`, `api`, Database, Email and Clock are required. This is a
security-sensitive operator choice: review the handler and protect bearer
tokens and transport. See the [booking guide](calendar-booking.en.md#optional-public-rescheduling).

`[calendar] public_feed` independently enables `POST /__zelyra/calendar/feed`. It is a boolean, defaults to `false`, has no
environment override, and affects `zelyra check` and `zelyra serve`. It
requires the native example contract, `web`, `api` and database read/write
capabilities. This security-sensitive switch exposes resource occupancy to
feed-token holders; protect tokens and transport. See the [booking guide](calendar-booking.en.md#optional-public-feed).

`ZELYRA_CALENDAR_BROWSER_E2E` is a test-only process environment flag. It
defaults to disabled; exactly `1` enables the optional Chromium check inside
the ignored live calendar-view test. It contains no secret, does not alter
production commands, and requires the disposable test database and the locked
`editor` Playwright dependencies. CI sets it for both database backends.

`ZELYRA_CALENDAR_PUBLIC_BROWSER_E2E` is a separate test-only process flag. It
defaults to disabled; exactly `1` enables Chromium requests to the public
booking, rescheduling, feed, and cancellation routes in the ignored live
calendar integration test. Tokens are piped to the test process and sent only
in JSON request bodies. CI sets it for both database backends.

## Project-wide CLI `.env` support

`zelyra init` creates a protected, initially empty `.env`, a placeholder-only
`.env.example`, and a `.gitignore` entry for `.env`. New files receive mode
`0600` on Unix. Existing project files are kept. An interactive terminal can
optionally configure MariaDB or PostgreSQL; password input is hidden. A
separate interactive confirmation can test the connection and then initialize
the declared schema. Without that confirmation, `init` does not change a
database. `--no-db` disables the optional question;
`--db mariadb|postgres --non-interactive` uses the documented `ZELYRA_DB_*`
values and never contacts a server.

The CLI loads key/value entries from the project root `.env` for `zelyra run`,
`db setup`, `db check`, `test`, `check`, and `build`. It locates the project
root from the source path and its parent directories, including when invoked
from a subdirectory. Blank lines, comments, `export KEY=...`, single and double
quotes, escape sequences in double quotes, and inline comments are supported.
Explicit process environment variables keep precedence, followed by `.env`,
then documented defaults. Values are not embedded in binaries.
An explicit process `DATABASE_URL` takes precedence over a named database
URL in the project file. Other application keys are available through the
`Environment` capability without being exported to child processes.
For generated MariaDB database URLs, only the `${ZELYRA_DB_HOST_PORT}` and
`${ZELYRA_DB_HOST_PORT:-3306}` templates are expanded using the process value,
the value from that same `.env`, or the `3306` default. No other shell
expansion or command execution takes place.
Without `--env-file`, `zelyra doctor` uses the `.env` beside its source file.
When `--env-file <path>` is explicit, `doctor` reads that file directly; an
automatically loaded project `.env` must not shadow it. Explicit process
environment variables still take precedence.

Database-backed `zelyra test` runs use only `ZELYRA_TEST_DATABASE_URL`. They
never fall back to `DATABASE_URL` or the regular named application connection.
This prevents an accidentally configured production connection from being
reused automatically as a test database. Set `ZELYRA_TEST_DATABASE_URL` only
to an explicitly designated disposable test database.

| Variable | Default | Classification | Use |
|---|---:|---|---|
| `ZELYRA_DB_HOST` | `127.0.0.1` | configuration | `zelyra init --db ... --non-interactive` |
| `ZELYRA_DB_PORT` | MariaDB `3306`, PostgreSQL `5432` | configuration | Non-interactive database initialization |
| `ZELYRA_DB_NAME` | project directory name | configuration | Non-interactive database initialization |
| `ZELYRA_DB_USER` | `zelyra` | configuration | Non-interactive database initialization |
| `ZELYRA_DB_PASSWORD` | empty when unset | secret | Non-interactive initialization only; never pass as a CLI argument |
| `ZELYRA_TEST_DATABASE_URL` | unset | secret | Exclusive database connection for `zelyra test` |

`zelyra db check` is read-only. It checks URL shape, connection,
authentication, database existence, known schema permissions, and whether
declared tables exist. The permission check does not prove that every future
schema change will be supported or permitted.

## Feature switches

Feature switches are optional. Without `[features]`, the currently supported
surfaces remain enabled so existing projects keep working unchanged.

```toml
[features]
web = true
api = true
crud = true
auth = true
audit = true
```

| Switch | `.env` / process variable | Default | Meaning |
|---|---|---:|---|
| `web` | `ZELYRA_FEATURE_WEB` | `true` | pages, forms, and web resources |
| `api` | `ZELYRA_FEATURE_API` | `true` | `api` declarations and API surface |
| `crud` | `ZELYRA_FEATURE_CRUD` | `true` | `crud` declarations and generated CRUD surface |
| `auth` | `ZELYRA_FEATURE_AUTH` | `true` | `auth` declarations and authentication surface |
| `audit` | `ZELYRA_FEATURE_AUDIT` | `true` | audit configuration within authentication |

Example local profile:

```dotenv
ZELYRA_FEATURE_API=false
ZELYRA_FEATURE_CRUD=false
```

If source uses a disabled surface, the compiler reports `E-FEATURE-001`.
Feature switches can never disable type checking, SQL checking, capabilities,
contracts, CSRF protection, or other security rules.

Inspect effective configuration without displaying secrets:

```bash
zelyra config main.zyl
zelyra config main.zyl --format=json
```

The JSON output contains only switches, their source, and the statement that
secrets are not displayed.

## Generated MariaDB/Docker projects

`zelyra new --mariadb`, `zelyra init --mariadb`, and MariaDB templates create
`.env.example` and immediately create a protected local `.env` with randomly
generated passwords. `zelyra setup` remains available as an idempotent recovery
command for existing MariaDB projects.

The generated `.env` activates only the values required by Compose and local
database commands. The selected MariaDB host port stays active so
`ZELYRA_DATABASE_MAIN_URL` and Compose use the same port. Optional web-port,
feature, authentication, MFA, email, and database TLS settings are included
as commented examples in `.env` and `.env.example`; they take effect only
after the operator deliberately uncomments and configures them. The generated
Compose service forwards the supported settings to the application. Test-only
variables and arbitrary application values read with `env(...)` are not
presented as Zelyra-wide defaults. `.env.example` has the same structure, but
its `change-me` placeholders and active secret fields are only a template.
The generated file also ends with commented commands to validate declared
commands and schedules, export a cron preview, and add its reviewed lines
manually with `crontab -e`. Export does not install a job; enabling host
scheduling remains an explicit operator action. See [commands and schedules](tasks.en.md).

| Variable | Generated default | Use |
|---|---:|---|
| `ZELYRA_WEB_PORT` | `3000` | internal web-server port in the container |
| `ZELYRA_HOST_PORT` | `3000` | web port published on the local host |
| `ZELYRA_DB_HOST_PORT` | `3306` | MariaDB port published on the local host |
| `ZELYRA_DATABASE_MAIN_URL` | project-specific | preferred connection for the `database main` declaration; may contain a secret |
| `DATABASE_URL` | project-specific | backwards-compatible connection fallback; may contain a secret |
| `MARIADB_DATABASE` | `zelyra_app` | Compose database name |
| `MARIADB_USER` | `zelyra` | Compose application user |
| `MARIADB_PASSWORD` | generated by `zelyra new`/`init` or `setup` | Compose application password |
| `MARIADB_ROOT_PASSWORD` | generated by `zelyra new`/`init` or `setup` | MariaDB root password |

## UI language and learning level

| Variable | Values | New MariaDB `.env` default | `serve` fallback | Security / effect |
|---|---|---:|---:|---|
| `ZELYRA_LANGUAGE` | `de`, `en` | `de` | `en` | Not a secret; selects the UI locale |
| `ZELYRA_LEVEL` | `learn`, `work` | `learn` | `work` | Not a secret or permission; `learn` shows the learning guide and `work` hides it |

For `zelyra serve`, precedence is the process environment, then the project's
`.env`, then the serve fallback. The CLI process loads project `.env` values
before starting; Compose receives values through its declared container
environment. Values must be exactly `de`/`en` and `learn`/`work`.
Invalid values produce a configuration error instead of being silently ignored.

Affected commands and runtime surfaces: `zelyra serve`, the MariaDB project
scaffolds `new`/`init`, and the generated Compose web service. Regression tests
cover process-environment → `.env` → fallback precedence in the CLI, accepted
values and catalog references in `web/src/i18n.rs`, and generated defaults and
Compose forwarding in `cli/tests/machine_interfaces.rs`. Project catalogs are
also checked for UTF-8, valid JSON, size limits, and symbolic links; a CLI
integration test verifies marker resolution and safe error output.

New MariaDB projects activate `ZELYRA_LANGUAGE=de` and
`ZELYRA_LEVEL=learn`; edit `.env` to change them. The Compose template passes
both variables to the web service. Zelyra's shipped locale catalogs are
`web/locales/de.json` and `web/locales/en.json`. They contain Zelyra-provided
UI copy, including CRUD, form, authentication, error, and learning-guide text.
Example views refer to entries using `data-zelyra-i18n="app.home_title"`;
configurable Zelyra text can use `@i18n:app.home_title`. Missing German entries
fall back to English. A key missing from both catalogs renders as
`[missing translation]` to expose the incomplete catalog entry.

`zelyra new` and `zelyra init` also create optional project catalogs at
`locales/de.json` and `locales/en.json`; the generated Dockerfile copies this
directory into the runtime image. Add project UI keys or override text
referenced by a view using `data-zelyra-i18n="custom.key"` or by a Zelyra text
setting using `@i18n:custom.key`. The same catalogs add or override every
catalog-backed generated label in the shell, CRUD, forms, tableviews, login,
authentication administration, validation, and learning guide. Generated
field identifiers use `identifier.<field>` keys; parameterized copy can use
`{field}` and `{max}`. German lookup order is project German → project English
→ built-in German → its English fallback. These files are optional UTF-8 JSON
objects containing nonempty strings, limited to 256 KiB each. `zelyra serve`
rejects invalid catalogs, symbolic links, and other file types with
`E-I18N-001`. Catalog text is HTML-escaped when inserted. It is presentation
content, not authorization or business-rule configuration; never put
credentials or other secrets in a catalog.

Catalogs do not translate business records or arbitrary HTML text from a
project. Machine API/JSON contracts and compiler diagnostics remain language
neutral or in their defined technical language; the UI locale does not change
them.

## Optional AI suggestions in Zelyra Studio

The IDE can use an OpenAI-compatible chat-completions endpoint for suggestions
requested manually for Zelyra source. The feature stays disabled unless both
an endpoint and model are configured. It sends no code automatically, makes no
background requests, and never applies generated changes. Studio displays the
destination host, model, and exact selected source before sending. Only that
selection and the instruction are transmitted; the whole project is not sent.
Selection is limited to 16 KiB and the instruction to 2 KiB. The provider
receives the selected source only after the explicit **Send selection to
provider** click.

| Variable | Default | Classification and use |
|---|---|---|
| `ZELYRA_STUDIO_AI_ENDPOINT` | unset | Not a secret. OpenAI-compatible URL ending in `/chat/completions`; HTTPS required, HTTP allowed only for loopback. |
| `ZELYRA_STUDIO_AI_MODEL` | unset | Not a secret. Model identifier for the configured endpoint. |
| `ZELYRA_STUDIO_AI_API_KEY` | unset | Secret. Optional bearer key; keep it in `.env` or the process environment and never commit it. |

Precedence is process environment → project `.env`. There is no
`zelyra.toml` setting and no default provider. Configure endpoint and model
together to enable the feature; set the key only when the chosen provider
requires one. Affected command: `zelyra editor`. The Studio API contacts the
configured endpoint only after the Send button is clicked, follows no
redirects, and never displays credentials. Provider error bodies are not
forwarded to the browser.

The settings support local services such as Ollama or a self-hosted compatible
endpoint; loopback HTTP is allowed for these. Public services require HTTPS.
Tests cover URL rules, size limits, payload content, and that only explicitly
selected source is sent for a suggestion. The compiler and tests remain
authoritative; AI output is untrusted and is never inserted into the editor
automatically.

## Application email in 0.9.5

The Zelyra email API uses the SMTP variables below for SMTP and supports
server-owned SMTP, Mailjet, or Mailchimp Transactional accounts through the
private tenant account file. Set `[capabilities].email = true` as well, and add
the exact SMTP or provider host to `[network].allowed_hosts`. The 0.9.5 mail outbox supports MariaDB, MySQL, and
PostgreSQL and must be created explicitly with
`zelyra outbox setup main.zyl`.
`ZELYRA_MAIL_ACCOUNTS_FILE` applies only to application email; password
recovery continues to use the individual SMTP variables.

| Variable | Default | Use and security classification |
|---|---:|---|
| `ZELYRA_MAIL_ACCOUNTS_FILE` | none | Optional path to a private TOML file with server-owned SMTP or API accounts per tenant. Application email only; disables `ZELYRA_SMTP_*`. Regular non-symlink file, mode `0600` or stricter, at most 64 KiB. |
| `ZELYRA_SMTP_HOST` | none | Required SMTP host when no tenant account file is set. |
| `ZELYRA_SMTP_PORT` | `465` / `587` / `25` | Port for `implicit_tls` / `starttls` / `local_plaintext`; plaintext is limited to loopback without authentication. |
| `ZELYRA_SMTP_SECURITY` | `implicit_tls` | `implicit_tls`, `starttls`, or `local_plaintext`; TLS failure never falls back to plaintext. |
| `ZELYRA_SMTP_FROM` | none | Required sender address when no tenant account file is set. |
| `ZELYRA_SMTP_USERNAME` | none | Optional SMTP user; must be set together with the password. Secret. |
| `ZELYRA_SMTP_PASSWORD` | none | SMTP password. Secret; never print or commit it. |
| `ZELYRA_SMTP_CA_CERT` | none | Optional PEM root certificate, relative to the project or absolute; regular non-symlink file up to 128 KiB. Public trust material; hostname checks remain enabled. |

See the [email configuration](mail.en.md#tenant-bound-smtp-accounts) for the
TOML schema, provider-specific credentials, tenant binding, examples, and
Compose paths. API providers use fixed HTTPS endpoints and require the exact
provider host in the project network allow-list. Keep the secret-bearing file
outside version control.

Set up the table and explicitly run a delivery worker:

```sh
zelyra outbox setup main.zyl
zelyra outbox run main.zyl --handler zelyra.mail.send=deliver_mail --once
```

`mail_queue` writes the message to the outbox inside a database transaction.
The worker later sends it over the configured SMTP relay or fixed provider API.
Delivery is at least once and may produce
duplicates. Configuration and a complete example are in
[`mail.en.md`](mail.en.md).

## Private FileRef storage in 1.9.7

`zelyra serve` uses private local storage under `storage/zelyra` by default.
Optionally, configure one S3-compatible storage account shared by all tenants.
The server separates objects with fixed tenant and FileRef namespaces.
Application requests cannot select an account, endpoint or bucket. Operators
can instead configure separate local or S3 accounts per tenant. Selection uses
only the server-authenticated tenant ID; an unmapped tenant has no fallback to
a global account. The config file does not grant management permissions and is
not yet connected to a role/audit interface.

```dotenv
ZELYRA_STORAGE_BACKEND=s3
ZELYRA_STORAGE_S3_ENDPOINT=https://s3.eu-central-1.amazonaws.com
ZELYRA_STORAGE_S3_REGION=eu-central-1
ZELYRA_STORAGE_S3_BUCKET=company-private-files
ZELYRA_STORAGE_S3_ACCESS_KEY_ID=replace-with-server-secret
ZELYRA_STORAGE_S3_SECRET_ACCESS_KEY=replace-with-server-secret
# Optional: defaults are shown.
ZELYRA_STORAGE_S3_PREFIX=zelyra
ZELYRA_STORAGE_S3_ALLOW_PRIVATE_ENDPOINT=false
ZELYRA_STORAGE_S3_ALLOW_LOCAL_HTTP=false
# ZELYRA_STORAGE_S3_CA_CERT=/run/secrets/s3-ca.pem
```

| Variable | Default and allowed values | Classification and effect |
|---|---|---|
| `ZELYRA_STORAGE_BACKEND` | `local` (default), `s3`, or `tenant_accounts` | Operator setting for `zelyra serve` and the managed service. Unknown values fail startup. `tenant_accounts` requires the file below. |
| `ZELYRA_STORAGE_ACCOUNTS_FILE` | Required for `tenant_accounts`; TOML file path | Operator file, at most 64 KiB, regular file without symlinks. Unix permissions must be `0600` or stricter. Relative paths start at the project directory. TOML errors never print file contents. |
| `ZELYRA_STORAGE_S3_ENDPOINT` | Required for `s3`; HTTPS URL | No path, URL credentials, query or fragment. Private IP addresses require the explicit opt-in below. |
| `ZELYRA_STORAGE_S3_REGION` | Required for `s3`; ASCII letters, digits and `-` | Not a secret. Region expected by the S3 service. |
| `ZELYRA_STORAGE_S3_BUCKET` | Required for `s3`; 3–63 lowercase letters, digits, `.` and `-` | Not a secret. Cannot start/end with `.` or `-` or contain `..`. |
| `ZELYRA_STORAGE_S3_ACCESS_KEY_ID` | Required for `s3` | Operator secret. Keep it in ignored `.env`, the process environment or a secret store. |
| `ZELYRA_STORAGE_S3_SECRET_ACCESS_KEY` | Required for `s3` | High-sensitivity operator secret; never commit or print it. Debug output redacts credentials. |
| `ZELYRA_STORAGE_S3_PREFIX` | Defaults to `zelyra`; non-empty path segments of ASCII letters, digits, `-`, `_` | Not a secret. `.` and `..` segments are rejected. |
| `ZELYRA_STORAGE_S3_ALLOW_PRIVATE_ENDPOINT` | Boolean `true`/`false`; defaults to `false` | Enable only for an approved private, ULA or loopback endpoint. Link-local, unspecified and multicast addresses remain blocked. |
| `ZELYRA_STORAGE_S3_ALLOW_LOCAL_HTTP` | Boolean `true`/`false`; defaults to `false` | Plain HTTP only for test endpoints whose DNS answers are all loopback addresses. |
| `ZELYRA_STORAGE_S3_CA_CERT` | Optional PEM file path; at most 64 KiB | Trust material, not a secret. Relative paths start at the project directory. For Compose, mount it read-only into the container. TLS certificate and hostname checks remain enabled. |

The file supports at most 1,000 unique tenant accounts. Unknown keys, duplicate
tenant IDs, and missing required values fail startup. Local `root` and
`ca_certificate` paths can be project-relative; SFTP `root` must be absolute.
An S3 account
uses the same endpoint, bucket, TLS and DNS rules as shared S3 configuration.
Parse errors do not include TOML values. The read buffer and parsed keys are
zeroized after use; active S3 and SFTP backends retain only credentials needed
for requests.

For AWS, the S3 policy should allow only the data actions the deployment needs.
Before logical deletion, Zelyra checks `s3:GetBucketObjectLockConfiguration`.
When Object Lock is enabled, deletion also requires `s3:GetBucketVersioning`,
`s3:GetObjectRetention` and `s3:GetObjectLegalHold` for the affected versions.
Deletion fails closed if any status is denied or unsupported. Low-level lock
changes require `s3:PutObjectRetention` and `s3:PutObjectLegalHold`; a
role-authorized and audited FileRef management workflow is still open. See the
AWS [Object Lock permissions guide](https://docs.aws.amazon.com/AmazonS3/latest/userguide/object-lock-managing.html)
and the [S3 IAM actions reference](https://docs.aws.amazon.com/service-authorization/latest/reference/list_s3.html).

| TOML key | Allowed values and meaning |
| --- | --- |
| `accounts` | Required list with 1 to 1,000 entries. |
| `tenant_id` | Non-negative integer, unique within the file; maps to the authenticated tenant. |
| `backend` | `local`, `s3`, `sftp`, `webdav` or `ftps`; unknown values fail startup. |
| `root` | Required for `local`, `sftp`, `webdav` and `ftps`; a dedicated project-relative or absolute local directory, or an absolute safe remote root. The project root and its parents are rejected for local storage. Existing local directories must already be `0700` or stricter. Forbidden for `s3`. |
| `endpoint`, `region`, `bucket` | Required for `s3`; same validation and DNS rules as the shared S3 backend. |
| `access_key_id`, `secret_access_key` | Required for `s3`; operator secrets. |
| `prefix` | Optional S3 object prefix; defaults to `zelyra`. |
| `allow_private_endpoint`, `allow_local_http` | Optional booleans; both default to `false`. HTTP remains limited to loopback test endpoints. |
| `ca_certificate` | Optional PEM file path, project-relative or absolute, up to 64 KiB. |
| `sftp_host`, `sftp_port`, `sftp_username`, `sftp_password` | Required for `sftp`; server-owned endpoint and credentials. |
| `sftp_host_key_sha256` | Required for `sftp`; verified SHA-256 SSH host-key fingerprint. DNS is pinned at setup; there is no unverified fallback. |
| `webdav_endpoint`, `webdav_username`, `webdav_password` | Required for `webdav`; operator-owned endpoint and credentials. HTTPS is required in production, redirects are disabled, and DNS answers are pinned during setup. |
| `webdav_allow_local_http` | Optional, defaults to `false`; only permits HTTP when every resolved address is loopback. For local acceptance services only. |
| `ftps_host`, `ftps_port`, `ftps_username`, `ftps_password` | Required for `ftps`; explicit FTPS with mandatory TLS certificate verification, server-owned endpoint and credentials. DNS is pinned at setup; passive data connections must use the pinned host addresses. |
| `ftps_ca_certificate` | Optional PEM bundle path, project-relative or absolute, up to 64 KiB; adds private trust roots for self-hosted FTPS certificates. |
| `ZELYRA_STORAGE_ALLOW_INSECURE_FTP` | Boolean; default `false`; only with `tenant_accounts` | Explicit operator opt-in for legacy FTP. Credentials and file bytes are sent without encryption. Use only on a trusted isolated network; prefer FTPS/SFTP/WebDAV. |
| `ftp_host`, `ftp_port`, `ftp_username`, `ftp_password` | Required for `ftp`; only loaded when `ZELYRA_STORAGE_ALLOW_INSECURE_FTP=true` | Operator-owned account; DNS is pinned and passive data connections are restricted to those host addresses. This does not authenticate the server or encrypt transport. |
| `ZELYRA_STORAGE_RCLONE_ENABLED` | Boolean; default `false`; only with `tenant_accounts` | Explicit process grant. It starts only the configured absolute program with the private remote config, without a shell, with a cleared environment, a fixed timeout and a 100 MiB transfer limit. |
| `rclone_program`, `rclone_config_file`, `rclone_remote` | Required for `rclone`; `root` is the remote prefix | Fixed absolute executable with safe permissions; private regular config file without a symlink, at most 64 KiB and Unix mode `0600`; remote name is one safe token. Keep credentials only in the config file. |

```toml
[[accounts]]
tenant_id = 7
backend = "s3"
endpoint = "https://s3.eu-central-1.amazonaws.com"
region = "eu-central-1"
bucket = "company-private-files"
access_key_id = "replace-with-operator-key"
secret_access_key = "replace-with-operator-secret"
prefix = "tenant-7"
allow_private_endpoint = false
allow_local_http = false

[[accounts]]
tenant_id = 8
backend = "local"
root = "storage/tenant-8"

[[accounts]]
tenant_id = 9
backend = "sftp"
root = "/upload/zelyra"
sftp_host = "sftp.internal.example"
sftp_port = 22
sftp_username = "tenant-nine"
sftp_password = "replace-with-operator-secret"
sftp_host_key_sha256 = "SHA256:replace-with-verified-fingerprint"

[[accounts]]
tenant_id = 10
backend = "webdav"
root = "/zelyra/private"
webdav_endpoint = "https://webdav.internal.example/dav/"
webdav_username = "tenant-ten"
webdav_password = "replace-with-operator-secret"
webdav_allow_local_http = false

[[accounts]]
tenant_id = 12
backend = "ftps"
root = "/zelyra/private"
ftps_host = "ftps.internal.example"
ftps_port = 21
ftps_username = "tenant-twelve"
ftps_password = "replace-with-operator-secret"
ftps_ca_certificate = "secrets/ftps-ca.pem"

# Insecure legacy FTP is disabled by default.
# In an isolated test/legacy environment, also set this in .env:
# ZELYRA_STORAGE_ALLOW_INSECURE_FTP=true
# [[accounts]]
# tenant_id = 13
# backend = "ftp"
# root = "/zelyra"
# ftp_host = "legacy-ftp.internal.example"
# ftp_port = 21
# ftp_username = "tenant-thirteen"
# ftp_password = "replace-with-operator-secret"

# Optional rclone remote, only after explicit operator opt-in:
# ZELYRA_STORAGE_RCLONE_ENABLED=true
# [[accounts]]
# tenant_id = 14
# backend = "rclone"
# root = "zelyra"
# rclone_program = "/usr/bin/rclone"
# rclone_config_file = "/run/zelyra-secrets/rclone.conf"
# rclone_remote = "company-private"
```

`/run/zelyra-secrets/rclone.conf` must be an operator-owned regular file with no
symlink, at most 64 KiB and Unix mode `0600`. Enter secrets in rclone's obscured
format using `rclone obscure`. Example for a self-hosted WebDAV remote:

```ini
[company-private]
type = webdav
url = https://webdav.internal.example/dav/
vendor = other
user = tenant-account
pass = <output of rclone obscure>
```

The remote is fixed by operator configuration. Requests cannot change its name,
paths or credentials. Zelyra calls the absolute rclone program without a shell
and with a cleared environment; operations have a five-minute deadline and a
100 MiB transfer limit. This adapter supports metadata, upload/download, bounded
listing and deletion; versioning, immutable retention and atomic publication
are unavailable.

```dotenv
ZELYRA_STORAGE_BACKEND=tenant_accounts
ZELYRA_STORAGE_ACCOUNTS_FILE=secrets/storage-accounts.toml
```

Each entry in `storage-accounts.toml` also accepts optional governance metadata:
`provider_label` (for example `"wasabi"`, `"gdrive"`, or `"onedrive"`),
`location`, `operator`, `quota_bytes` (`> 0`), and `active` (default `true`).
Deactivating an account (`active = false` or via
`POST /__zelyra/storage/account/status` with `storage.accounts.manage` and audit)
blocks even existing authenticated sessions immediately. For interrupted remote
transfers, `zelyra files transfers setup|list|recover` manages `_zelyra_storage_transfers`.

For Compose, place the file in the ignored `./secrets` directory. The generated
service mounts this directory read-only at `/run/zelyra-secrets` and maps the
host `ZELYRA_STORAGE_ACCOUNTS_FILE` setting to a fixed in-container path. The
TOML is never copied into the image or changed by application requests.
`secrets/*.toml` is excluded from Git and the Docker build context by default;
the `.example.toml` template contains placeholders only.

The process environment overrides project `.env`. Generated Compose passes
the variables to the server; `.env`, storage account files and PEM/key files are excluded from the
build context. DNS is checked at setup and pinned. Proxy environment variables
are not used. S3 downloads are capped at 100 MiB, streamed to a private
temporary file, and checked against the hash and metadata before release. The
HTTP response path still buffers the content; end-to-end streaming to the
client remains open. For versioned buckets, Zelyra pins each manifest and file
to the version returned by `HEAD`; the role needs `s3:GetObjectVersion` in
addition to ordinary object read access. Removing a FileRef sends a regular `DeleteObject` without
a version ID. In versioned buckets, S3 hides older versions behind a delete
marker but does not physically erase them. Full version-history erasure is not
implemented. These settings do not enable bucket versioning or Object Lock.
Signed backend operations can apply and verify retention/Legal Hold on an exact
object version, but there is not yet a FileRef-wide confirmation screen or an
authorized, audited application workflow. Separate storage accounts and GDPR
workflows are also open. See
[storage scope and limits](release-plans/1.9.7-storage.en.md).

## Password recovery

An auth declaration with `reset_tokens: password_resets` must also set
`reset_rate_limits: password_reset_limits`. The reset table needs `user_id`, a
unique `token_hash`, `expires_at`, `consumed_at`,
`delivery_payload: String(2048)`, nullable `delivery_retry_at: Timestamp`, and
a foreign key to `users.id`; an auth audit table is also required. The separate
rate-limit table needs `bucket_key: String(64) primary`,
`window_started: Timestamp required`, `request_count: Int required`, `blocked_until: Timestamp?`,
and an index on `window_started`. See the complete
[`examples/password_reset.zyl`](../examples/password_reset.zyl) project.

Limits are keyed by TCP peer IP and shared by instances using the same MariaDB
and identical quota settings and delivery key. Database errors reject reset attempts.
The operator log records the sanitized `E-AUTH-043` diagnostic; public responses
remain generic. The table stores no IP
address: `bucket_key` is an HMAC fingerprint made with the delivery key.
The table admits at most 4,096 entries and rejects new clients when full. A
MariaDB advisory lock coordinates capacity and counters across instances,
waiting for at most one second. Each subsequent request removes at most 100
expired entries whose window started more than 48 hours ago. No automatic
cleanup runs without further requests. Forwarded-IP headers are ignored, so
clients behind one proxy share its limit. This protects
the application's reset endpoints; it is not a network-level defense against
distributed denial-of-service attacks. Password recovery currently requires
MariaDB.

`reset_rate_limits` has no default or environment override; the auth
declaration is authoritative. Its table holds security state. `check` and
`serve` validate its schema, while `db setup` creates declared tables. Existing
reset projects must add the auth option and table and apply a reviewed additive
schema plan. Diagnostics `E-AUTH-039` through `E-AUTH-042` identify missing,
incompatible, or orphaned configuration. Parser, schema, module-permission,
restart tests, and `tests/password-reset-rate-limit-e2e.sh` cover this contract.
Password login without recovery does not require this table.

| Variable | Default | Use and security classification |
|---|---:|---|
| `ZELYRA_PUBLIC_BASE_URL` | none | Public HTTPS origin for email links; HTTP is allowed only for loopback. Not a secret. |
| `ZELYRA_SMTP_HOST` | none | SMTP relay hostname; required when `reset_tokens` is enabled. |
| `ZELYRA_SMTP_PORT` | `465` / `587` / `25` | Port for `implicit_tls` / `starttls` / `local_plaintext`; the last mode permits plaintext only on loopback without authentication. |
| `ZELYRA_SMTP_SECURITY` | `implicit_tls` | `implicit_tls`, `starttls`, or `local_plaintext`; TLS failure never falls back to plaintext. |
| `ZELYRA_SMTP_FROM` | none | Sender address for reset email. |
| `ZELYRA_SMTP_USERNAME` | none | Optional SMTP user; must be set together with the password. Secret. |
| `ZELYRA_SMTP_PASSWORD` | none | SMTP password. Secret; never print or commit it. |
| `ZELYRA_RESET_DELIVERY_KEY` | none | Stable 32-byte key as 64 hexadecimal characters for outbox encryption and HMAC fingerprints. It must match on all instances. Secret. |

For `zelyra serve`, process environment takes precedence over the project
`.env`. If the auth declaration includes `reset_tokens`, `serve` will not start
without complete SMTP configuration and the delivery key. Generate a key with
`python3 -c 'import secrets; print(secrets.token_hex(32))'` and keep it in the
secret store used by every app instance. `ZELYRA_PUBLIC_BASE_URL` must be an HTTPS origin or a loopback HTTP origin
without a path, query, or fragment. Reset
links contain 256 bits of randomness, expire after 15 minutes, and are moved
from the URL into an HttpOnly cookie after exchange. Only the token hash is
stored in the database; the email address and reset link are stored only in the
encrypted outbox payload. A successful password change consumes the token and
revokes the account's persistent and in-process sessions.

Delivery uses a database-backed outbox encrypted with
`ZELYRA_RESET_DELIVERY_KEY`; only the token hash and encrypted mail payload are
stored. A background worker retries pending messages after temporary SMTP
failures and process restarts, with a 30-second retry delay after a failed
attempt. Delivery is at least once: a crash after SMTP
accepts a message but before the database acknowledges it can produce a
duplicate email. Keep the key stable and backed up; losing it makes pending
messages unreadable. The HTTP request does not wait for SMTP responses. The E2E
deliberately delays the SMTP response and verifies that the generic response
returns before delivery finishes. Affected commands are `zelyra serve` and the
generated MariaDB Compose web service; tests cover key parsing/encryption and
restart recovery in `tests/password-reset-e2e.sh`.

This feature is experimental. SMTP availability, public TLS termination,
rate-limit persistence across restarts, and independent security review remain
operational or release gates. `tests/password-reset-e2e.sh` uses a local
loopback SMTP sink and MariaDB; it sends no external email.

## Web server host allowlist

| Variable | Values | New MariaDB `.env` default / fallback | Precedence | Security classification and effect | Affected commands and tests |
|---|---|---|---|---|---|
| `ZELYRA_ALLOWED_HOSTS` | Comma-separated ASCII hostnames or IP addresses (IDNs in punycode); no scheme, port, wildcard, or empty item | `localhost,127.0.0.1,[::1]` | Process environment → project `.env` → loopback fallback | Not a secret, but a security-sensitive allowlist against forged `Host` headers and DNS rebinding. Add only hosts actually used. | `zelyra serve`, MariaDB scaffolds `new`/`init`, generated Compose; CLI, web, and scaffold regression tests |

Every HTTP request containing `Host` must match an entry. Matching is
case-insensitive; a request port is parsed separately and is not compared to
the allowlist. Wildcards, URLs, ports, and invalid hostnames are rejected as
configuration values. An empty or invalid list prevents server startup with
`E-ENV-001`. Internationalized domain names must be entered as ASCII punycode.
If the app is reachable through a reverse proxy or on a LAN under
a custom hostname, configure that hostname explicitly. The proxy must preserve
the public `Host`, overwrite `X-Forwarded-Proto`, and prevent direct access to
the app port. This setting only extends the host allowlist; it does not disable
CSRF or origin checks.

Each accepted HTTP connection has a fixed
30-second deadline for reading the complete request and writing the response.
A timeout closes the connection; there is no configurable retry. During
request dispatch, MariaDB and the bounded PostgreSQL SQL runtime use the
smaller of their configured pool/statement timeout and the remaining request
deadline. The database cancels a statement that reaches that limit;
transactional batches roll back after an error. The synchronous handler then
unwinds. Disconnecting the client does not interrupt the handler. CPU-bound
or other blocking application code is not interrupted; a late response is
discarded, and that handler can occupy a worker until it returns. External TLS
proxies should also set their own deadlines and connection limits.

## Integration-test only

| Variable | Default | Precedence / source | Security classification | Affected commands and tests |
|---|---|---|---|---|
| `ZELYRA_SCHEMA_SAFETY_MARIADB_URL` | unset; SQLite test only | Process environment only; it is not loaded from a project `.env`. An explicit value enables the additional MariaDB test path. | May contain a username and password; use only a local test database, never print or commit it. | `bash tests/schema-safety-e2e.sh`; GitHub Actions sets a local `zelyra_ci` test URL. The test accepts only `localhost`/loopback and a `zelyra_ci` or `zelyra_test` base database; it creates and drops a separate database. |

## Integrated UI stylesheet

`ZELYRA_UI_STYLESHEET` selects the locally served stylesheet for Zelyra UI.
The default is `zelyra`; `tabler` selects the locally bundled Tabler Core CSS;
a project-relative path such as `assets/tabler.css` is also accepted. Paths
must end in `.css`, contain UTF-8 text, and must not use symlinks, `.`/`..`
segments, or files larger than 512 KiB.

| Variable | Default | Precedence | Security classification and effect | Affected commands and checks |
|---|---|---|---|---|
| `ZELYRA_UI_STYLESHEET` | `zelyra` | Process environment → project `.env` → `zelyra` | Not a secret; selects the public CSS file (`zelyra`, `tabler`, or a safe relative `.css` path). | `zelyra serve`, generated MariaDB Compose projects; CLI and Web checks for selection, path safety, MIME type, and caching. |

The selection **replaces** the integrated Zelyra UI stylesheet; the two CSS
frameworks are not loaded together. `tabler` uses the locally bundled MIT-
licensed Tabler Core CSS. It does not load Tabler JavaScript or make CDN
requests. A project `zelyra.theme.css` remains separate and is included after
the selected stylesheet. Custom CSS can make external requests with `@import`
or `url(...)`; review those references yourself.

Versioned asset routes are `/__zelyra/ui/<zelyra-version>/zelyra-ui.css` and
`/__zelyra/ui/<zelyra-version>/zelyra-ui.js`; the project theme is served from
`/__zelyra/ui/project.css`. The CSS bundle keeps the stable
`zelyra-ui.v1.css` interface. Built-in assets are embedded in the Zelyra binary,
work offline, and receive long-lived caching. Selected project CSS is served
with `no-cache`. Zelyra includes UI assets only on pages with Zelyra UI markup.

## Project-local theme

`zelyra new` and `zelyra init` create an optional `zelyra.theme.css`.
`zelyra serve` loads this regular UTF-8 file from the project directory and
includes it after the selected stylesheet. Symbolic links and files larger
than 128 KiB are rejected. The theme changes presentation, not data access,
CSRF checks, authentication, or authorization.

When creating a project color scheme, update related tokens together:

```css
:where(html[data-z-ui]) {
    --z-color-primary: #3157a4;
    --z-color-on-primary: #ffffff;
    --z-color-primary-hover: #274889;
    --z-color-primary-soft: #eaf0fb;
    --z-color-success: #16734c;
    --z-color-on-success: #ffffff;
    --z-color-success-soft: #e9f6ef;
    --z-color-warning: #795000;
    --z-color-on-warning: #ffffff;
    --z-color-warning-soft: #fff4d8;
    --z-color-danger: #a12e39;
    --z-color-on-danger: #ffffff;
    --z-color-danger-soft: #fff0f0;
    --z-color-canvas: #f4f6fa;
    --z-color-surface: #ffffff;
    --z-color-surface-raised: #ffffff;
    --z-color-text: #182230;
    --z-color-text-muted: #526174;
    --z-color-border: #d8e0e9;
    --z-color-focus: #275fc5;
    --z-color-link: #244f9a;
    --z-content-width: 76rem;
    --z-radius-md: .65rem;
    --z-radius-lg: 1rem;
}
```

Change the primary color and `--z-color-on-primary` together, and verify text
contrast. Dark themes use their own `--z-color-on-*` pairs. The
[Zelyra UI handbook](ui.en.md) covers density, content width, and component
adjustments. The theme file is public browser content, not a secret store; do
not put credentials or tokens in it.

The former `/* zelyra:tabler */` marker no longer selects a stylesheet. Set
`ZELYRA_UI_STYLESHEET=tabler` to use the supplied Tabler CSS. The `.env` value
is passed to generated Compose web services; restart a running application to
apply changes.

`ZELYRA_REF` in the generated Dockerfile is a Docker `ARG` containing a
published tag, branch, or commit, not a `.env` variable loaded by Zelyra. The
build fetches the reference and checks it out detached. Set it explicitly
during the Docker build with `--build-arg ZELYRA_REF=...` if needed.

Ports can be changed independently:

```dotenv
ZELYRA_WEB_PORT=3000
ZELYRA_HOST_PORT=18080
ZELYRA_DB_HOST_PORT=3308
```

`zelyra new`, `zelyra init`, and `zelyra setup` select free published host
ports when they create a new `.env` and a default is occupied. `setup` accepts
`--host-port` and `--db-host-port` for strict selections. If Docker Compose
still reports a database or web port conflict, `zelyra setup` selects a free
next port in the existing local `.env`, updates matching local MariaDB URLs,
and retries within a bounded number of attempts. Other `.env` values and
database volumes are preserved. A process-wide `ZELYRA_HOST_PORT` or
`ZELYRA_DB_HOST_PORT` takes precedence; Zelyra does not change that explicit
override and reports that it must be changed or unset.

Then run:

```bash
docker compose --env-file .env -f docker-compose.mariadb.yml up -d --build
```

Starting in 1.0.4, a declaration
`database <name> { ... }` prefers `ZELYRA_DATABASE_<NAME>_URL`; the name is
uppercased and non-alphanumeric characters become `_`. For `database main`,
the key is `ZELYRA_DATABASE_MAIN_URL`. If that key is not set, `DATABASE_URL`
remains the backwards-compatible fallback. When both are set, the named key
wins. A present but empty named variable counts as set and does not fall back.

Starting in 1.9.1, `run`, `serve`, and `db` automatically load project
configuration. A value in the process environment takes precedence over either
file key. Within each source, the named key takes precedence over
`DATABASE_URL`. `zelyra doctor --env-file <file>` selects a specific file for
its read-only diagnosis. Doctor reports the variable name and file path with
the connection value hidden. Restart running servers to pick up changes.

## MariaDB timeouts, connection pool, and TLS

Since 1.9.1, CLI commands that load the project `.env` also use it for these
database settings. The process environment has higher priority. The table
lists the defaults used when neither source supplies a value. A running server
must be restarted to apply changed settings.

| Variable | Default | Allowed | Precedence / source | Secret | Affected paths and tests |
|---|---:|---:|---|---|---|
| `ZELYRA_DB_CONNECT_TIMEOUT_SECS` | `10` seconds | integer `1`–`300` | process environment; otherwise default | no | MariaDB and PostgreSQL pool connections; PostgreSQL applies to the bounded 0.6.0 runtime API |
| `ZELYRA_DB_QUERY_TIMEOUT_SECS` | `30` seconds | integer `1`–`3600` | process environment; otherwise default | no | MariaDB and PostgreSQL runtime statements; not `db apply`/DDL; PostgreSQL applies to the bounded 0.6.0 runtime API |
| `ZELYRA_DB_POOL_MAX_SIZE` | `8` connections | integer `1`–`64` | process environment; otherwise default | no | Hard maximum MariaDB and PostgreSQL pool size per Zelyra process |
| `ZELYRA_DB_POOL_WAIT_TIMEOUT_SECS` | `10` seconds | integer `1`–`300` | process environment; otherwise default | no | Maximum wait for an available MariaDB or PostgreSQL pooled connection |
| `ZELYRA_DB_TLS_MODE` | `auto` | `auto`, `disabled`, or `required` | process environment; otherwise `auto` | no, but security-critical | TLS policy for runtime pools and MariaDB CLI; restart to change |
| `ZELYRA_DB_TLS_CA_CERT_FILE` | unset | absolute path to readable PEM/DER CA file; PostgreSQL runtime API expects PEM | process environment; optional; invalid with `disabled` | no; certificate is public, trust anchor is security-critical | Additional trusted CA for runtime pools and MariaDB CLI |

Invalid values produce a secret-free configuration diagnostic; the supplied
value is not echoed. In `auto` mode, Zelyra requires TLS for non-local hosts and
verifies both the certificate chain and hostname; `localhost`, names under
`.localhost`, and loopback IP addresses remain plaintext for local development.
For the PostgreSQL runtime pool, rustls verifies the certificate chain and host
name using the Mozilla Web PKI roots plus the optional PEM CA. `required` enforces verified TLS even locally. `disabled` explicitly turns TLS
off and is intended only for isolated local networks; TLS failures never fall
back to an insecure connection. Without a custom CA, the Rustls driver uses its
bundled public roots. A PostgreSQL CA file must be absolute, readable, and PEM
encoded; the MariaDB client supports PEM/DER. For schema inspection and DDL, the MariaDB client gets
the same TLS policy through `--ssl` and `--ssl-verify-server-cert`, plus
`--ssl-ca` when configured. With Docker, mount a private CA into the container
and make it readable at the configured path. The full MariaDB project template
explicitly selects `disabled` for its own isolated Compose network. An exported
Docker module connects to an external database and therefore defaults to
`auto`; set its `.env` to `disabled` only for a deliberately isolated local
database network.

The MariaDB client also receives `--skip-reconnect`, so a lost connection
cannot silently reconnect or replay a statement. MariaDB runtime SQL and the
bounded PostgreSQL API use process-wide bounded pools. Connections are
checked on checkout; after statement errors they are discarded, and a rollback
is attempted inside a transaction. There are no automatic retries. A process
can use only one database URL and one pool configuration; changes require a
restart. Schema inspection and DDL are not routed through this pool and still
use the MariaDB client process. MariaDB enforces the statement limit
server-side. It does not bound large-result transfer or the full
response/process lifecycle. DDL remains excluded because an aborted schema
command may leave partial state. The positive TLS handshake and rejection of an
untrusted CA are tested automatically in the MariaDB compatibility matrix;
Windows TLS has not been tested separately.

## Runtime and authentication

| Variable | Use | Security |
|---|---|---|
| `ZELYRA_AUTH_TOKEN` | optional local Bearer token for protected requests | secret; never commit |
| `ZELYRA_AUTH_PERMISSIONS` | comma-separated local permission allowlist | do not log unnecessarily |
| `ZELYRA_MODE` | example value for `env("ZELYRA_MODE")` with `Environment` capability | application-specific |

Applications may use `env(...)` only when the corresponding capability is
granted. `DATABASE_URL` and auth secrets do not belong in source, JSON
diagnostics, context output, or logs.

Optional MFA encryption also uses `ZELYRA_MFA_ENCRYPTION_KEY`. It is an
operator-managed secret containing 64 hexadecimal characters (32 random
bytes), is never set by default, and must remain stable across restarts and
all app instances. Generated MariaDB projects can set it in `.env`; Compose
forwards it to the web service. Leave it empty when MFA is not used. See the
[technical reference handbook](handbook/en/technical-reference.md) for key
loss and backup requirements.

## CLI and test variables

| Variable | Status | Use |
|---|---|---|
| `ZELYRA_INSTALL_ROOT` | implemented | user-local destination for install scripts |
| `ZELYRA_COLOR` | implemented | `auto` (default), `always`, or `never`; controls ANSI color in CLI help and success messages |
| `NO_COLOR` | implemented | When present, disables automatic color; `ZELYRA_COLOR=always` takes precedence |
| `CLICOLOR_FORCE` | implemented | Any nonempty value other than `0` forces color when `ZELYRA_COLOR` is unset and `NO_COLOR` is absent |
| `ZELYRA_DB_TIMEOUT_TEST_URL` | CI/test variable | MariaDB URL for timeout and pool integration tests; local/isolated test database only |
| `ZELYRA_MODULE_IMPORTS_DATABASE_URL` | CI/test variable | Optional base MariaDB URL for package/module runtime integration tests; unset skips the database case, set only to an isolated test server because the test creates and drops a uniquely named database |
| `ZELYRA_UPLOAD_TEST_URL` | CI/test variable | Used only by `tests/mariadb-file-upload-e2e.sh`; points to a disposable MariaDB test database where the test creates and drops `zelyra_upload_e2e`. Never use a production database; do not add it to a project `.env` |
| `ZELYRA_MARIADB_ROOT_PASSWORD` | test/development tool | password for local MariaDB test runs |
| `ZELYRA_MARIADB_PASSWORD` | test/development tool | user password for local MariaDB test runs |
| `ZELYRA_GENERATED_E2E_ROOT_PASSWORD` | test/development tool | root password for generated Docker E2E tests |
| `ZELYRA_BIN` | test/development tool | alternative CLI binary under test |
| `ZELYRA_E2E_PROJECT`, `ZELYRA_E2E_ADDRESS`, `ZELYRA_E2E_DB_PASSWORD` | test/development tool | project, HTTP address, and separate MariaDB E2E password |
| `ZELYRA_GENERATED_E2E_TEMPLATE`, `ZELYRA_GENERATED_E2E_HOST_PORT`, `ZELYRA_GENERATED_E2E_GENERATED_DB_HOST_PORT`, `ZELYRA_GENERATED_E2E_ADDRESS`, `ZELYRA_GENERATED_E2E_DB_HOST`, `ZELYRA_GENERATED_E2E_DB_PORT` | test/development tool | generated CRUD project and test ports/address |
| `ZELYRA_GENERATED_AUTH_ROOT_PASSWORD`, `ZELYRA_GENERATED_AUTH_DB_HOST`, `ZELYRA_GENERATED_AUTH_DB_PORT`, `ZELYRA_GENERATED_AUTH_GENERATED_DB_HOST_PORT`, `ZELYRA_GENERATED_AUTH_ADDRESS` | test/development tool | generated auth project and test ports/address |
| `ZELYRA_AUTH_E2E_PROJECT`, `ZELYRA_AUTH_E2E_ADDRESS`, `ZELYRA_AUTH_DB_PASSWORD` | test/development tool | auth E2E project, address, and separate test password |
| `ZELYRA_GENERATED_BUSINESS_ROOT_PASSWORD`, `ZELYRA_GENERATED_BUSINESS_DB_HOST`, `ZELYRA_GENERATED_BUSINESS_DB_PORT`, `ZELYRA_GENERATED_BUSINESS_GENERATED_DB_HOST_PORT`, `ZELYRA_GENERATED_BUSINESS_ADDRESS` | test/development tool | generated business project and test ports/address |
| `ZELYRA_PROTECTED_E2E_PROJECT`, `ZELYRA_PROTECTED_E2E_ADDRESS`, `ZELYRA_PROTECTED_E2E_DB_PASSWORD` | test/development tool | protected CRUD/auth E2E project |
| `ZELYRA_TABLEVIEW_E2E_PROJECT`, `ZELYRA_TABLEVIEW_E2E_ADDRESS`, `ZELYRA_TABLEVIEW_E2E_DB_PASSWORD`, `ZELYRA_TABLEVIEW_E2E_KEEP_TEMP` | test/development tool | tableview E2E project, address, password, and temporary data |
| `ZELYRA_AUDIT_CHAIN_E2E_PROJECT`, `ZELYRA_AUDIT_CHAIN_E2E_DB_PASSWORD` | test/development tool | audit-chain E2E project and test password |
| `ZELYRA_DOCKER_E2E_WEB_PORT`, `ZELYRA_DOCKER_E2E_HOST_PORT`, `ZELYRA_DOCKER_E2E_DB_HOST_PORT`, `ZELYRA_DOCKER_E2E_ADDRESS` | test/development tool | generated Docker E2E project and ports |
| `ZELYRA_DOCKER_E2E_REF` | test/development tool; defaults to the local checkout branch (published Zelyra tag on detached HEAD) | Git branch or tag used to build the isolated Docker E2E application image |

`ZELYRA_UPLOAD_TEST_URL` is unset by default and read only from the process
environment by the isolated `tests/mariadb-file-upload-e2e.sh`; that test does
not load a project `.env`. The value may contain database credentials and must
be treated as a secret. The script starts its own disposable MariaDB instance,
creates `zelyra_upload_e2e` there, then removes the instance. Production
commands are unaffected.

`ZELYRA_DOCKER_E2E_REF` applies only to
`tests/generated-project-docker-e2e.sh`. When unset, the test uses the local
checkout branch; on a detached HEAD it uses the published tag pinned in the
generated Dockerfile. A process-environment value takes precedence; `.env` is
not read for this setting. The value is not a secret, is restricted to a
simple Git ref, and is built without reusing compiler build layers. The branch
or tag must be available in the GitHub repository. CI sets the branch of the
commit under test. The test covers ref selection, build, and runtime behavior.

Variables beginning with `GENERATED_*`, `*_E2E_*`, and `ZELYRA_BIN` are not a
public application API. They exist for reproducible CI and local integration
tests and must never contain production credentials.

Test variables are not application configuration. Use them only in local test
environments and never store real values in examples.

## Related non-secret `zelyra.toml` settings

Not every project option belongs in `.env`. Current supported configuration
sections include `[capabilities]`, `[filesystem]`, `[network]`, `[process]`,
`[runtime]`, `[web]`, and `[features]`. They are explicit policy, not a way to bypass
security: capabilities, allowlists, SQL checks, CSRF, and destructive database
approval cannot be disabled through `.env`.

Example runtime configuration:

```toml
[runtime]
max_steps = 100000
max_stack_depth = 100
scheduler_job_timeout_seconds = 300
```

`[network].allowed_hosts` defaults to an empty list, which blocks outbound HTTP
requests. Normal entries are exact hostnames or host-and-port values without a
scheme. The sole entry `allowed_hosts = ["*"]` enables public HTTPS requests
on port 443 only. The runtime rejects credentials, fragments, local hostnames,
any private or reserved DNS address, and HTTP redirects; it connects only to
the DNS addresses it checked. `timeout_ms` is a positive integer (default
5,000); `max_response_bytes` is a positive integer (default 1,048,576). Both
limits apply in public mode. This also requires `network = true` under
`[capabilities]` and `uses Network` on the calling handler. Unknown or mixed
`"*"` host lists are rejected.

`[runtime].max_steps` is optional and must be a positive integer representable
on the platform. If unset, AST evaluation through `zelyra run` and regular web
handlers has no evaluation-step limit; MIR and bytecode CLI runs use their
documented 100,000-step default. An explicit `zelyra run --max-steps <n>` takes
precedence over the project value. The project limit applies to `zelyra run`,
web handlers, and scheduler commands launched by the integrated service through
`zelyra run`. It does not limit external process runtime and does not replace
network, database, or process timeouts. It is not secret; `.env` and process
variables do not override it.

The existing `[runtime].max_stack_depth` is separate and limits function-call
depth to 1 through 500 (default 20).

`[runtime].scheduler_job_timeout_seconds` limits one resident scheduler
handler's wall-clock time to 1 through 86,400 seconds; the default is 300
seconds. When it expires, the service terminates the handler process and logs
the timeout. This applies only to schedules in the installed, active Linux
systemd project service, not to manual `zelyra task run` invocations or regular
web handlers. Termination cannot undo external effects the handler already
performed; the scheduler does not automatically retry failed jobs yet. This is
not a secret and is not overridden by `.env` or process variables.

Function-level SQL can use the narrower declarations `uses Database(read)` for
`SELECT` and `uses Database(write)` for `INSERT`, `UPDATE`, or `DELETE`. Grant
them with `database_read = true` and `database_write = true` under
`[capabilities]`. The legacy `uses Database` and `database = true` remain
backward-compatible broad grants. SQL statements the checker cannot classify
require the broad capability; these source grants do not create or restrict
MariaDB users. Framework-managed CRUD, forms, authentication, and page data
still require the broad database grant.

`console = false` is the default project grant for interactive terminal input.
Programs that call `read_console(prompt)` must also declare `uses Console` on
the enclosing function. Set the grant to `true` only for CLI programs; it does
not change web forms or browser routes. When a project has no `[capabilities]`
section, there is no additional project allowlist, but the `uses Console`
function declaration is still required. Process environment variables and
`.env` cannot grant this capability. Terminal input is echoed and must not be
used for passwords or other secrets. Affected checks and commands are
`zelyra check`, `zelyra build`, and `zelyra run`; compiler and CLI integration
tests cover typing, capabilities, prompt output, line endings, and EOF. This
setting is not a secret.

## Local observability

| Variable | Default | Precedence | Classification and effect | Affected commands and tests |
|---|---|---|---|---|
| `ZELYRA_METRICS` | unset; metrics off | Process environment only; the project `.env` and `zelyra.toml` are not read for this setting | Not a secret, but security-sensitive. Only the exact value `loopback` enables `GET`/`HEAD` on `/__zelyra/metrics`; every other set value stops `zelyra serve` with `E-CONFIG-001`. The endpoint exposes fixed aggregate counters and checks the TCP peer address. | `zelyra serve`; `cli/tests/machine_interfaces.rs::local_metrics_are_disabled_by_default_and_require_the_loopback_setting`; see [`observability.en.md`](observability.en.md) |

The loopback check applies to the TCP connection Zelyra actually sees. A local
reverse proxy can forward public requests over a loopback connection. If the
proxy does not authenticate and block `/__zelyra/metrics`, it can therefore
make the endpoint publicly reachable. Operators must explicitly block this
path at every proxy or keep it local.

## Maintenance rule for new settings

Every new environment variable or project switch must be added here before its
commit. The entry must include:

1. name and spelling;
2. storage (`.env`, process environment, or `zelyra.toml`);
3. default;
4. precedence;
5. purpose and affected CLI/runtime commands;
6. secret classification;
7. security impact and tests.

A setting is not fully documented if it appears only in compiler code or a
template.

## DATABASE_URL: fixed decimal precision

With a configured database and a granted Database capability, `serve` and an
interpreter's first SQL operation verify declared Decimal/Money/UInt precision
using read-only metadata. Metadata access is required; a legacy or incompatible
schema is not silently used or migrated. There is no bypass switch. Existing
URL precedence and secret rules still apply. See [rules and tests](decimals.en.md).

## DATABASE_URL: date and time

Native runtime connections use UTC; existing PostgreSQL URL startup options are
preserved with UTC appended. MariaDB/MySQL DATETIME contains no timezone, so
external writers must use the same UTC convention. Before `serve` or the first
interpreter SQL operation, read-only metadata verifies declared Date, Time and
Timestamp storage. Missing columns, wrong kinds and incompatible time precision
produce source-located errors; metadata access is required. Migrations retain
explicit review. There is no new switch. See [date rules](dates.en.md).
## Local package settings (experimental)

`zelyra.settings.toml` stores non-secret package values under
`[package_settings."<package-path>"]`; manifest defaults apply to omitted optional
fields. Secret fields may only reference process environment names matching
`UPPERCASE_NAME`. The CLI reads those values solely for
`zelyra module settings check`; there is no fallback file and no automatic
`.env` resolution for this mechanism. An existing process value is the only
source; secret defaults are forbidden. Output contains only availability
status, never variable names or values. The file is checked for symlinks, types,
and a 1 MiB size limit; it is neither part of the package lockfile nor a runtime
setting yet. Package and CLI integration tests cover the behavior.

## Internal Linux service identity

`ZELYRA_SYSTEMD_SERVICE_ID` is set only in a systemd user unit generated by
`zelyra service install` or `zelyra service change`. Its value is derived
from the canonical project path; it is neither a secret nor an authorization
credential. The unit sets it after the optional project `.env`, so that file
cannot override the internal identity. Setting it manually does not activate
the scheduler: Zelyra also verifies that the systemd unit for this exact
project is active. Without the marker, or outside that service, `serve` does
not execute schedules. Affected commands are `zelyra service install|change`
and `zelyra serve`; the Linux scheduler integration test verifies this gate.

## Tenant administration and persistent sessions (1.9.7)

The [configuration guide](tenant-administration.en.md) explains `auth` source
declarations, grant/session storage, active membership, global versus local
grants and HTTP failures in transactional tenant-administration writes. No
environment switch disables reauthorization. This path requires persistent
database sessions; process settings and `.env` never replace `auth` table mappings.

The live test uses the existing `ZELYRA_TEST_DATABASE_URL` test variable
(process environment only, no default, confidential connection data, not a
production feature). It accepts only database `zelyra_admin197_test`; CI creates
it separately on MariaDB/PostgreSQL. See test
`live_admin_mutations_revalidate_session_membership_and_permissions`.

## Global CLI roles and locks (1.9.7)

The [CLI guide](auth-role-cli.en.md) explains the first auth declaration, global
NULL grants, unchanged local rights and `E-AUTH-044` for non-nullable tenant
context. Commands support MariaDB/MySQL and PostgreSQL. No setting disables
scope checks or locks. `ZELYRA_DB_QUERY_TIMEOUT_SECS` (default 30 seconds,
process environment) also bounds advisory-lock acquisition; existing request
budgets can be stricter. PostgreSQL uses READ COMMITTED for these CLI writes
regardless of the server default, without changing ordinary DecisionTransaction
isolation. Locks require neither extra tables nor a second pool connection.

Live tests use only `zelyra_auth_cli197_test` through the existing process-test
variable `ZELYRA_TEST_DATABASE_URL` (no default; confidential connection data).
They cover real CLI processes and transaction cleanup, including
`ZELYRA_DB_POOL_MAX_SIZE=1`.
