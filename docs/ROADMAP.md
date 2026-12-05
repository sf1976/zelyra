Warning: truncated output (original token count: 14079)
Total output lines: 883

# Zelyra Roadmap

This is the maintained roadmap for Zelyra. It records both required work and
optional ideas. An item is not considered complete until it has syntax or API
documentation, implementation, positive and negative tests, diagnostics, and a
working example where applicable.

Status legend:

- ✅ implemented (`[x]`)
- 🧪 partially implemented or experimental (`[~]`)
- 🗺️ planned (`[ ]`)
- ◻️ optional or under evaluation (`[?]`)
- ⛔ blocked or deliberately deferred (document the reason beside the item)

The visible emoji makes the status unambiguous on GitHub; the bracket markers
remain machine-searchable for now.

Digital sovereignty is a cross-cutting product constraint, not a completed
feature: local control, no mandatory cloud or AI provider, no unsolicited
telemetry, explicit effects, portable data, resource discipline, and honest
proof claims guide every phase. The [manifesto](MANIFESTO.md) states the
principles; the roadmap below tracks what is actually implemented.

The current stable release is
[1.9.2](https://github.com/sf1976/zelyra/releases/tag/v1.9.2).
**Current milestones** is the source of near-term commitments. Older numbered release sections below are retained as
historical planning and evidence; they do not by themselves define current
release targets. Longer-term ideas remain in the post-1.0 evolution section.

- 🧪 Local unreleased correction: typed CRUD guards inherit explicit action capabilities; regression covers declared and missing database read effects. Disposable MariaDB HTTP suite passed for inactive/archived catalog items (409, unchanged totals).

## Binding Master Roadmap (`1.7.0 → 3.0.0`)

This sequence is the authoritative, strategically closed schedule for all active
work from **Zelyra 1.6.0** through **Zelyra 3.0.0**. It is organized into two
sequential phases:

- **Phase A (`1.7.0 → 2.0.0`) — The *Proof-Carrying Business Language* (LTS)**
- **Phase B (`2.1.0 → 3.0.0`) — The *Verifiable Business Operating System* (LTS)**

> **Overarching Goal:** Rather than proving source-code correctness in
> isolation, Zelyra makes the entire chain across **business logic, data
> storage, authorization, communication, deployment, execution, and evolution**
> continuously verifiable.
>
> **Explicit Scope & Proof Honesty:** Every guarantee carries an explicitly
> defined scope, documented assumptions, and verifiable proof boundaries. Legal
> compliance, external system states, and organizational prerequisites are never
> presented as blanket mathematical proofs.

### Binding Evidence Classes (Fail-Closed)

Every verified property in Zelyra reports, `zelyra-proof.json`, and the
standalone Proof Checker carries one of six binding evidence classes:

| Evidence Class | Meaning |
| --- | --- |
| `PROVEN` | Statically or formally proven within its documented assumptions. |
| `ENFORCED` | Technically enforced fail-closed at compile time or runtime (e.g., type, capability, row-lock, or sandbox boundary). |
| `TESTED` | Demonstrated by reproducible positive, negative, differential, or fault-injection tests over a defined corpus. |
| `ATTESTED` | Cryptographically signed, reproducibly built, or externally audited (e.g., SBOM, build attestation, audit). |
| `ASSUMED` | Explicitly documented environmental, infrastructure, or organizational assumption outside technical control. |
| `UNVERIFIED` | Not checked, out of scope, undecidable, or terminated due to a solver timeout. |

**Non-Negotiable Fail-Closed Rule:** Undecidable proofs, SMT/solver timeouts,
and unknown states must **never** count as successful verification or `PROVEN`.

### In Plain Language: What This Evolution Means for Your Project

Without jargon—what concretely improves for teams, operators, and real
business applications at each stage:

- **Through `1.6.0` (Finance & Process Integrity):** Your application cannot accidentally mix currencies,
  silently overwrite accounting history in a ledger, or bypass four-eyes
  approvals—checked automatically before going live.
- **Release candidate (`1.7.0`, Privacy & Permissions):** The compiler checks
  supported flows of annotated data to logs and public routes. Zelyra derives
  data inventories and export and erasure plans from source annotations.
- **Starting in `1.8.0` (Independent Safety Proof):** Every release ships with
  an open, independently verifiable safety report (`zelyra-proof.json`). Changes
  from humans or AI tools are automatically checked for hidden privilege
  escalations or weakened safety rules.
- **Starting in `1.9.0` & `2.0.0` (Resilience & 3-Year Stability):** Database
  updates run without downtime, server crashes do not cause lost orders or
  duplicate bookings, and the stable `1.0` language line provides 3 years of
  dependable long-term maintenance on MariaDB and PostgreSQL.
- **Starting in `2.1.0` – `2.3.0` (Self-Protecting Operations & Simulation):**
  Legacy systems can be migrated step by step, backups are automatically tested
  for consistency, concurrent edits cannot silently overwrite inventory, and new
  pricing or tax rules can be simulated safely before going live.
- **Starting in `2.4.0` – `2.7.0` (Safe Evolution & Bounded AI Agents):**
  Running workflows survive software updates cleanly, every business calculation
  remains traceable step by step, and AI agents operate strictly inside hard
  budget and privacy limits.
- **Starting in `2.8.0` – `3.0.0` (Open Integration & 5-Year LTS):** Existing
  PHP, Python, TypeScript, Java, and C# applications connect via auto-generated
  typed SDKs—backed by an end-to-end verifiable chain and 5 years of LTS
  stability.

### Product Milestones — Already Shipped (`1.2.56 – 1.6.0`)

| Version | Focus | Exit Criteria |
| --- | --- | --- |
| 1.2.56 ✅ | Studio File/Edit menus, readable UI, and SQL workbench | Released as [v1.2.56](https://github.com/sf1976/zelyra/releases/tag/v1.2.56); full PR CI, reproducible Linux/Windows packages, checksums, and SPDX SBOMs passed. |
| 1.3.0 ✅ | Compiler and Studio foundations | Released with canonical database starters, architecture checks, declaration-level migration preview, and compiler-guided Studio workflows. |
| 1.3.5–1.3.6 ✅ | Language & Invariant Breakthrough (`states`, `transaction`, `?`, tenant joins) | Released as [v1.3.5](https://github.com/sf1976/zelyra/releases/tag/v1.3.5) and [v1.3.6](https://github.com/sf1976/zelyra/releases/tag/v1.3.6): declarative table state machines (`states` + `when` guards), control-flow decision transactions, postfix `?` across AST/MIR/Bytecode v30 (with transaction rollback), schema-checked upserts/row locks, and compiler-verified multi-table tenant `SELECT` queries (`INNER`/`LEFT JOIN`). |
| 1.4.0 ✅ | **Production Core & Developer Joy** | Released as [v1.4.0](https://github.com/sf1976/zelyra/releases/tag/v1.4.0): first-class `zelyra test` with declarative `test "..." [uses ...] { ... }` blocks, `--filter`, `--format json`, and automatic rollback-only DB transaction sandboxes (`with_rollback_transaction` on MariaDB/MySQL & PostgreSQL), `assert_eq`/`assert_ne`/`assert_ok`/`assert_err` across AST/MIR/Bytecode v30, and `zelyra lsp` with `textDocument/formatting`, enriched `states`/contract hover, and `test` document symbols (building on pooled DB drivers, string interpolation, and generic functions). |
| 1.5.0 ✅ | **Living Business Processes (`states` v2, `four_eyes`, and `workflow`)** | Released as [v1.5.0](https://github.com/sf1976/zelyra/releases/tag/v1.5.0): `states` v2 with `requires role(...)` and native fail-closed `requires four_eyes(<col>)` (static identity-column validation + runtime enforcement under `SELECT ... FOR UPDATE`), declarative `workflow` blocks (`after`, `on enter`, `compensate`) with static type/capability checking and timer-cycle verification in `zelyra verify`, `zelyra doc --workflows`, `zelyra reflect` export, and `zelyra lsp` support. |
| 1.6.0 ✅ | **Financial & Temporal Integrity (`Money<C>`, `ledger`, `auditable`, E-Invoicing)** | Released as [v1.6.0](https://github.com/sf1976/zelyra/releases/tag/v1.6.0): currency-safe `Money<C>` (mixed currencies fail at compile time, `convert_money<From, To>`), append-only `ledger` (`UPDATE`/`DELETE` rejected at compile time with `E-LEDGER-001`, `verify_ledger_balance`), bitemporal `auditable` tables (`valid_from`, `valid_to`, `recorded_at`, `recorded_by`), and XXE-safe EN 16931 e-invoice XML generation and validation (`einvoice_xml`, `einvoice_validate`). |

### Phase A (`1.7.0 → 2.0.0`) — The *Proof-Carrying Business Language*

| Version | Focus | Binding Scope & Exit Criteria |
| --- | --- | --- |
| 1.7.0 🧪 | **Information Flow Control, Tenant SQL & Verified Authorization v1** | Language-wide static tracking of sensitive data (`@pii`, `@secret`, `@redact` with `E-PRIVACY-001`), technically enforced data privacy, tenant isolation, and prevention of unauthorized data leakage; compiler-derived GDPR catalog (`zelyra privacy map\|export-plan\|erase-plan`); expanded fail-closed tenant SQL algebra (non-recursive `WITH` CTEs, `GROUP BY`/`HAVING`, tenant-safe batch writes); resource-scoped capabilities (`Database(read/write)`, `Network(allow: [...])`, `FileSystem(scope: ...)`); **Verified Authorization v1** (statically checked role, object, and tenant authorization matrix preventing unauthorized privilege escalation). The candidate passes live tenant SQL tests and the annotated Mini-ERP privacy-plan checks. It enforces the verified session tenant for checked SQL in API handlers and checks locked package resource ceilings. Authorization and other open criteria are tracked in the [1.7.0 roadmap assessment](release-notes/1.7.0.en.md#roadmap-assessment). |
| 1.8.0 ✅ | **Independent Proof Verification v1, Proof-Carrying Deployment v1 & Explainable Decisions v1** | Open proof format (`zelyra certify` → `zelyra-proof.json`) carrying all 6 evidence classes (`PROVEN`–`UNVERIFIED`) and explicit proof assumptions; **Independent Proof Verification v1** (standalone open-source Proof Checker with a minimal Trusted Computing Base); semantic PR/AI diff verification (`zelyra diff-verify --fail-on-privilege-escalation`); **Proof-Carrying Deployment v1** (`zelyra build --bundle`, reproducible builds, SPDX SBOM, cryptographically signed deployment attestation); **Explainable Business Decisions v1** (auditable decision and rule traces); Bytecode default gate (only with demonstrated parity and measured benefit); and opt-in capability-sandboxed Wasm extensions. The release implements the source-bound proof checker, scoped security diff, signed deployment directory, public-input AST traces, and the opt-in integer Wasm profile. AST remains the default while bytecode parity and benchmark evidence are open. [Evidence and release gates](release-notes/1.8.0.en.md). |
| 1.9.0 🧪 | **Formal Verification Foundation v1, Verified Resilience v1 & Enterprise DX v1** | Feature freeze for `2.0.0`; **Formal Verification Foundation v1** (bounded SMT integration with strict timeout→`UNVERIFIED` semantics, lexer/parser and source-through-MIR fuzzing, formal core-semantics specification; internal adversarial review complete, independent core-semantics and external security reviews explicitly waived for 1.9.0 and not represented as passed); **Verified Resilience v1** (idempotency, Transactional Outbox/Inbox, crash recovery, reproducible fault-injection tests); bounded zero-downtime schema migrations (`zelyra db plan --zero-downtime`: `expand -> backfill -> contract`); **Enterprise DX v1** (dependency verification, backward-compatibility and binding security-update policy, complete bilingual manuals); Zelyra Studio 2.0 (Schema, State-Machine, Workflow & `@pii` Explorer); local telemetry-free observability with loopback/reverse-proxy boundary (`/__zelyra/metrics`); and no-telemetry CI gate. |
| 1.9.1 ✅ | **Interactive Runtime Output & Project Initialization v1** | `print()` is emitted immediately during execution across AST, MIR, and Bytecode; input, loops, errors, pipes, and PTYs preserve chronological order. Bare `None` is an `Option` constructor, and finite nested payload matches are checked exhaustively. Official automated number-guessing example. `zelyra init` creates `main.zyl`, `.env`, `.env.example`, `.gitignore`, and `README.md` without overwriting existing files; optional MariaDB/PostgreSQL setup, hidden password input, native project-wide `.env` loading, and read-only `zelyra db check`; repeatable `db setup` for MariaDB, PostgreSQL, and SQLite. Database tests use only `ZELYRA_TEST_DATABASE_URL`. |
| 1.9.2 🧪 | **Built-in Name Resolution Patch** | User-declared functions and callable local function values take precedence over same-named built-ins on AST, MIR, and Bytecode; ordinary built-ins remain available alongside non-callable local bindings. See the [1.9.2 release notes](release-notes/1.9.2.en.md). |
| 1.9.3 🧪 | **Optional Form Relationships** | Generated forms render nullable relations as selects and validate submitted options in the active tenant. See the [1.9.3 release notes](release-notes/1.9.3.en.md). |
| 1.9.4 🧪 | **Typed CRUD Relationship Actions** | Actions receive relation keys as IDs and load row values using the checked storage schema. [Release notes](release-notes/1.9.4.en.md). |
| 1.9.5 🧪 | **Transactional Auto-Sequence Validation** | Validate generated sequence values inside the creation transaction; broader Laravel runtime requirements remain follow-up work. [Release notes](release-notes/1.9.5.en.md). |
| 1.9.6 🧪 | **Verified Production, Business Rules & Data Safety** | Thirty prioritized requests cover signed production starts, guarded updates, runtime and audit integrity, expiring permissions, idempotency, write/schema safety, cross-table invariants, workflow and rule analysis, privacy, resilience, isolation, backend parity, and proof requirements. The first bounded fix prevents users from having to enter required fields whose values are generated automatically. Existing support, gaps, and work status are itemized in the [1.9.6 assessment](release-plans/1.9.6-scope.en.md); the remaining requests are not yet delivered. |
| 1.9.7 🧪 | **Calendar, Storage, Email, Secure Authorization and Compiler Diagnostics** | Make compiler and runtime diagnostics exceptionally clear and actionable, with stable codes, exact source locations, plain-language causes, relevant rule context, and concrete fixes. English is the default; `--error-language en|de` selects the language. The requested [`E-BUSINESS-014` acceptance example](release-plans/1.9.7-diagnostics.en.md) describes a violated four-eyes rule. The SQL checker must also accept valid MariaDB clauses such as `GROUP_CONCAT(... ORDER BY ... SEPARATOR ...)` and `TIMESTAMPDIFF` units contextually, without allowing actual unknown columns through; the [SQL compatibility defects](release-plans/1.9.7-sql-compat.en.md) require regression coverage. Also evaluate `UNION`/`UNION ALL` only after independently tenant-verifying every SELECT branch. A restricted public-slug lookup for tenant-scoped records must prove global uniqueness and bind internal tenant/record IDs; see [security and acceptance criteria](release-plans/1.9.7-tenant-authorization.en.md). Until then, public appointment paths keep the tenant ID explicit and fail closed. The typed API must accept `text/calendar` as a non-executable string media type so standards-compliant iCalendar feeds can be served; [acceptance criteria](release-plans/1.9.7-content-types.en.md) cover compiler, runtime, and documentation parity. Also make authorization role- and permission-aware per tenant; the [acceptance criteria](release-plans/1.9.7-tenant-authorization.en.md) cover the data model, runtime paths, admin UI, migration, and end-to-end isolation. Calendars become a shared native business capability for resources, schedules, conflict checks, atomic booking, time zones/DST, views, and iCalendar; see [scope and acceptance](release-plans/1.9.7-calendar.en.md). The accepted 1.9.7 slice includes the implemented typed calendar bindings and helpers plus the live-tested example booking, scheduling, token and feed flows. A persistent Google/Microsoft synchronization worker is excluded by the owner scope amendment dated 2026-12-05; bounded one-shot provider-write adapters are the implemented integration surface, and the worker is follow-up work. |
| 1.9.8 🧪 | **Functional Application Recreation: iTIP Calendar Scheduling** | Extend the advanced native booking recreation with language-level typed builders for RFC 5546 `REQUEST` and `CANCEL`, strict input checks, matching `text/calendar; method=...` MIME parameters, and persisted event sequence across confirmation, reschedule, and cancellation. The app example queues each message transactionally with its state change. Fix issue #280 so `files transfers` and `privacy setup-ledger` appear in bilingual top-level and nested CLI help. Implementation, database acceptance, PR CI, and candidate artifacts pass; merge and stable tagging remain ([release scope](release-plans/1.9.8-scope.en.md), [iTIP evidence](release-plans/1.9.8-calendar-invitations.en.md)). |
| 2.0.0 🗺️ | **The Proof-Carrying Business Language (LTS)** | Stable `1.0` language line (3-year LTS maintenance); **mandatory independent proof verification** via the standalone Proof Checker in the release and deployment pipeline; versioned contracts for `reflect`, `certify`, `diff-verify`, `lsp`, `zelyra.lock`, and Zelyra UI CSS; full MariaDB/PostgreSQL parity within defined scope; reproducible Mini-ERP reference with independently verified `zelyra-proof.json`; retain positive and negative regression gates for nested finite payload exhaustiveness (including bare `None`); plus the binding project-initialization and database-configuration gate below. |

**1.9.7 storage:** The [shared storage module](release-plans/1.9.7-storage.en.md)
has a backend-neutral FileRef contract, a streaming local backend, server-owned
tenant mapping and a basic S3-compatible backend for private FileRefs. S3
versioning and Object Lock bucket configuration are read without changing
them; version-pinned retention and Legal Hold operations read provider state
back without Governance bypass. A regression fixture confirms v1.9.6 local
FileRef manifests and bytes remain readable without migration. Bounded local
and tenant-prefix S3 metadata lookup and cursor-based listing are implemented;
the S3 in-memory contract test and local S3Mock version-history listing pass.
Read-only version listing is tenant/FileRef scoped and bounded; mutation,
restore and permanent version deletion remain open. A tenant SFTP adapter now
supports pinned-host-key FileRef transfers, metadata, deletion and bounded
listing. FileRef-wide confirmation, account
authorization/audit, external S3 acceptance and additional S3 services, CI and
production acceptance of SFTP, HTTPS WebDAV, FTPS, explicit legacy FTP and
optional `rclone` remain open.
`zelyra serve` can select server-owned local, S3 or SFTP accounts by tenant
from a restricted TOML file. Production database upgrade acceptance, transfer states,
backup/restore and privacy requirements remain open; see the linked plan for
verified capabilities and limits.

Storage scope also includes privacy defaults, encryption/key management,
retention/deletion across versions and restore, subject exports and documented
provider/location approval. [Privacy acceptance](release-plans/1.9.7-storage.en.md)
remains open; no blanket GDPR compliance is claimed.

A branch-level S3 route slice now provides tenant/session-authorized,
audited FileRef-wide retention/Legal Hold preview and apply, with a fingerprint
that covers the listed versions and their current lock state. Live provider,
authorization, audit-failure and browser acceptance remain open, as do
erasure, export, key management, restore and storage-account lifecycle.

**1.9.7 email:** Fixed-endpoint HTTPS send adapters for Mailjet v3.1 and
Mailchimp Transactional v1.4 now share the tenant account configuration and
public-only host transport. Provider responses are bounded and failure details
are redacted. Mock tests verify distinct provider selection for two trusted
tenants without contacting providers. API requests also carry the opaque
outbox event ID as Mailjet `CustomID` or Mandrill metadata for future
correlation; mocked tests verify the request fields. Mandrill has a configured
HTTPS callback route with HMAC signature verification, exact tenant/account/
recipient correlation, replay idempotency, and payload-free delivery status.
Its database-backed HTTP acceptance passes locally on MariaDB and PostgreSQL,
including invalid signatures and cross-tenant callback rejection. Mailjet
callbacks remain unsupported because its documented callback authentication is
not a signature. Callback metadata now has an explicit preview/confirm prune
command based on server-side receipt time; it does not prune queued outbox
messages and has no default period. Applying the prune requires an unchained
audit table and atomically records the cutoff and deleted count. Broader
retention-policy acceptance remains open. A database-backed HTTP acceptance test
now passes locally on MariaDB 11.4.13 and PostgreSQL 16.15: it checks
tenant-specific role grants and immediate revocation, denial before enqueue,
selection between two accounts for one tenant, a distinct account for a second
tenant, cross-tenant account rejection, and the tenant/account IDs stored in
accepted outbox events. The built-in `GET /__zelyra/mail/delivery` now requires
the verified tenant, `mail.delivery.view`, and a configured audit table. Its
bounded response omits message payload and recipient data; successful reads are
audited. PostgreSQL uses unchained audit, matching its current database
support. The extended tenant authorization, isolation and audit acceptance
passes locally on MariaDB 11.4.13 and PostgreSQL 16.15; the PR CI rerun is
pending. A separate `POST /__zelyra/mail/delivery/{event_id}/retry` route
requires `mail.delivery.retry`; live acceptance on both databases verifies
audit, immediate permission denial, tenant isolation, and retry of exhausted
events only. Real provider acceptance, Mailjet callback support, callback
retention, graphical administration and broad acceptance remain open; see
[email scope](release-plans/1.9.7-email.en.md).

**1.9.7 global CLI roles:** Global NULL grants are isolated from local rows,
verified on MariaDB/PostgreSQL and serialized per target table through commit.
Live cases cover eight parallel processes, shared targets across different
project mappings and audit rollback. Errors/panic/deadline expiry roll back
and release locks; see [CLI configuration](auth-role-cli.en.md). Operator CLI
role revocations now protect the last global and previously present tenant
administrator; a valid replacement permits the revocation. Production upgrades
and lock-load measurement remain open.

**1.9.7 global role web actions:** Role and role-permission grant/revoke
recheck the session and global admin right in the write transaction, preserve
local rows and serialize per target table with the CLI. MariaDB/PostgreSQL HTTP
live cases cover revocation, stale source and audit rollback. Role/permission
revocation now protects the last active global administrator using poststate.
Global account, session and membership-grant writes now reauthorize in their
write transaction; deactivation protects the last global admin. Global role
revocation and deactivation also preserve the last tenant admin. Operator CLI
role revocations use the same poststate checks.

**1.9.7 tenant-admin poststate:** Role, role-permission and membership
revocation check active accounts/memberships and direct plus role-based admin
rights after mutation in the same transaction. MariaDB/PostgreSQL cases cover
replacement rights, a second role, an inactive backup, global role revocation,
account deactivation and operator CLI revocation.

**1.9.7 tenant-admin transactions:** The write path rereads and locks sessions,
grants and tenant access; role assignment also rechecks target membership and
role. MariaDB/PostgreSQL live cases verify denial after revocation, shared audit
rollback and actual lock waits. The native [example and configuration](tenant-administration.en.md)
are documented. Production upgrades, load measurement for large account/tenant
sets and broad HTTP/browser acceptance remain open.

**1.9.7 permission queries:** The shared query builder is verified on an isolated
MariaDB for global/local grants, same-named roles across two tenants and
revocation, and included in CI. Integrating reauthorization into all critical
administration transactions is complete for the current global and tenant
account, role, permission and membership paths.

**1.9.7 working status:** Permission-storage schema checking (`E-AUTH-043`)
is implemented with positive and negative CLI tests. Global account, session,
membership and role mutations, including last-global/tenant-admin guards, now
use transactional checks in the web and operator paths. Production upgrades,
lock-load measurement and broad HTTP/browser acceptance remain open. A [shared email module](release-plans/1.9.7-email.en.md)
is planned for SMTP, relay adapters (including Mailjet/Mailchimp Transactional),
tenant-bound delivery accounts, templates, attachments and delivery status.
The existing outbox now accepts bounded, validated `.ics` attachments as well
as rendered PDFs. Multi-account tenant selection, provider API adapters and the
tenant-authorized, audited delivery overview API and permission-checked retry
for exhausted mail events are implemented. Signed provider events and a
graphical administration surface remain open.

**1.9.7 calendar:** The compiler checks nested `calendar` bindings, tenant and
resource identity, UTC time fields, and occupying states. Typed helpers resolve
local time with explicit IANA zone/DST policy, expand recurring weekly rules
and date exceptions, calculate free windows and weighted capacity, lock
resources/events, and render bounded iCalendar. The runnable booking example
persists schedules and capacities and composes booking, idempotency,
cancellation, cross-resource rescheduling, confirmation/cancellation/update
mail, and a reminder task within MariaDB/PostgreSQL transactions. Live tests
cover concurrency, rollback, retries, tenant isolation, weighted capacity,
recurrence, exceptions and DST behavior on both backends.

Authenticated server-rendered month/week/day/list/print views and a tenant-audited
iCalendar export are available. Opt-in public token endpoints cover booking,
cancellation, rescheduling and bounded feeds. Feed tokens are hashed,
revocable, and available as short-lived request tokens or 30-day subscription
tokens. The direct GET feed uses opaque event UIDs, no-store/no-referrer headers,
and omits customer data. A server-rendered, opt-in action page provides a
resource-local date/duration picker for booking plus cancellation and
rescheduling forms. A token-scoped slot endpoint derives suggestions from the
room's time zone, weekly rules, date exceptions, manual windows and weighted
occupancy; the booking transaction checks the selected interval again under
lock. Chromium exercises the picker, forms and public HTTP routes on MariaDB
and PostgreSQL, including direct feed download and stale-suggestion reset.
Rescheduling still accepts UTC times.

An authenticated weekly-rule/date-exception manager now uses `calendar.manage`,
the verified session tenant and operator ID, and transactional schedule audit.
Chromium/server acceptance covers the manager on MariaDB and PostgreSQL,
including permission denial, tenant isolation, overlap rejection and audit
rollback. The authenticated manager issues and revokes booking, cancellation,
rescheduling and feed tokens with transactional operator audit. Confirmation,
cancellation, update and reminder mail use the project-defined typed
`BookingNotificationMail` view; its HTML can be customized in source and
runtime rendering strips the empty content slot. The 1.9.7 calendar gate accepts the live-tested example flows listed in the
[release plan](release-plans/1.9.7-calendar.en.md). The runtime has bounded
one-shot provider-write adapters, but no persistent provider worker. By the
owner scope amendment dated 2026-12-05, synchronization, retries, reconciliation
and audit by a worker are follow-up work outside 1.9.7. Existing local token
tasks remain available to trusted embedding callers.

### Additional Binding 2.0.0 Gate: Project Initialization & Database Configuration

These requirements add to every other `2.0.0` exit criterion; they do not
replace or defer existing goals. The workflows introduced by `1.9.1` must be
preserved in full and extended in `2.0.0`:

- Preserve the console regressions from 1.9.1. Concurrent branches publish
  their output in source order even on a runtime error. Interactive branches
  preserve prompt order and terminal echo is disabled before password prompts.
- `zelyra init` creates `main.zyl`, `.env`, `.env.example`, `.gitignore`, and
  `README.md`; it never overwrites existing files without explicit consent.
  `.env` is ignored and created with mode `0600` on Linux/macOS;
  `.env.example` contains placeholders only.
- Interactive and non-interactive MariaDB/PostgreSQL configuration with host
  default `127.0.0.1`, backend-specific port, project name as the default
  database, hidden password input, and correctly URL-encoded credentials.
  Missing or unreachable servers do not prevent project creation. Database
  servers and privileged users are never installed or created automatically;
  destructive database changes require an explicit action.
- Native `.env` loading for `run`, `db setup`, `test`, `check`, and `build` when
  required; precedence is process environment → project `.env` → documented
  defaults. An explicit `doctor --env-file` must not be shadowed by the
  automatically discovered project `.env`; explicit process variables still
  take precedence. Preserve positive and negative regression coverage for
  both precedence paths. Project-root discovery works from nested directories. Comments,
  blank lines, quoting, and special characters parse correctly. Resolve only
  Zelyra's documented `${ZELYRA_DB_HOST_PORT}` database-URL template for direct
  CLI use without evaluating arbitrary shell expressions. Passwords
  never appear in logs, diagnostics, or binaries.
- Non-interactive `init --db ... --non-interactive` and `--no-db` preserve
  automation. Passwords never need to be CLI arguments. `zelyra test` uses
  only an explicitly configured, separate test database and never silently
  uses the application connection.
- `zelyra db check` remains read-only and checks configuration, URL validity,
  reachability, authentication, database existence, required permissions, and
  schema initialization. `E-DB-003` remains stable and provides safe,
  context-specific remedies.
- `db setup` is idempotent and does not overwrite or delete existing
  structures or data; it is transactional where the backend supports
  transactional DDL. Real integration tests establish MariaDB/PostgreSQL
  parity.
- Release acceptance covers initialization, environment precedence, password
  encoding, existing-file protection, repeated setup, nested-directory calls,
  and safe diagnostic output on Linux, Windows, and macOS.

The binding happy-path acceptance remains: `zelyra init zelyra-lernen`,
`cd zelyra-lernen`, `zelyra db setup`, `zelyra run main.zyl` — with an existing,
correctly configured database server and without a manual
`export DATABASE_URL`.

### Additional Binding 2.0.0 Gate: User Functions and Built-in Names

The 0.1 language line preserves ordinary name resolution when the standard
library grows. A user-declared function or local function value takes
precedence over a built-in with the same callable name. Positive and negative
tests must cover names including `map`, `find`, `reduce`, `unwrap_or`,
`push_mut`, and `pop_mut` on AST, MIR, and Bytecode. Calls with no shadowing
declaration must retain their built-in behavior, while mismatched arguments
must report the user declaration's type diagnostic.

The 1.9.0 branch implements deterministic `zelyra db plan --zero-downtime` output and reviewed phase execution for a limited additive-schema subset. Backfill updates are bounded and idempotent, persist progress atomically with the data change, resume under the same plan id, and require explicit confirmation before contract. PostgreSQL and MariaDB integration tests terminate the worker after committed batches and verify resumption; CI runs this coverage on PostgreSQL and the MariaDB compatibility matrix. Row counts, lock duration, and deployed application-version compatibility remain unmeasured or operator-reviewed, and complex changes fail closed. The read-only Studio business-model explorer is implemented and checked with compiler, API, and browser end-to-end tests; it presents local declarations for schemas, state machines, workflows, and privacy, loads no database rows, and omits sensitive values and guard/hook content. The bilingual core semantics v1 records central runtime rules and their boundaries. An SMT timeout now terminates solver descendants that hold output pipes; the new fuzz entry point carries arbitrary source through type checking and MIR lowering. `ZELYRA_METRICS` is process-environment-only, and the docs explain that a reverse proxy can relay public requests as loopback. An internal adversarial review is complete, but it was not independent. The independent core-semantics and external security reviews were explicitly waived for this release and are not represented as passed; scope and residual risk are in the [review record](release-readiness/1.9.0-review.en.md). Other final release gates are being checked on the candidate. See the [1.9.0 implementation plan](release-plans/1.9.0.en.md).

### Phase B (`2.1.0 → 3.0.0`) — The *Verifiable Business Operating System*

| Version | Focus | Binding Scope & Exit Criteria |
| --- | --- | --- |
| 2.1.0 🗺️ | **Proof-Carrying Runtime, Verified Resilience v2 & Verified Disaster Recovery** | Strangler-Fig integration (`external table` with explicit `ASSUMED` boundary); **Proof-Carrying Runtime** (continuous production monitoring of proof assumptions and invariants, detection of external database changes and schema drift, and automatic isolation of faulty processes); **Verified Resilience v2** (persistent workflows, compensation sagas, systematic chaos and fault-injection testing); **Verified Disaster Recovery** (verifiable backups, consistent restore, automated post-restore invariant verification, documented RPO/RTO requirements, and automated restore drills). |
| 2.2.0 🗺️ | **Verified Concurrency, Performance Discipline & Deep IFC** | **Verified Concurrency** (static and runtime verification against race conditions, lost updates, write skew, transaction isolation violations, concurrent workflow transitions, and deterministic lock ordering); static performance, index, and lock discipline (`E-PERF-001` rejecting missing indexes/unbounded scans); Deep Information Flow Control (context- and path-sensitive information flow analysis); expanded SMT verification and formal semantics. |
| 2.3.0 🗺️ | **Temporal Business Logic & Business Digital Twin** | **Temporal Business Logic** (bitemporal data storage with `AS OF` queries, time-dependent business rules, and historically reproducible calculations under the contract, tax, and legal rules in force at the time); deterministic shadow replay against real historical events; **Business Digital Twin** (forward-looking what-if simulations executing the exact same business logic as production, technically isolated with zero real side effects). |
| 2.4.0 🗺️ | **Proof-Preserving Evolution & Explainable Business Decisions v2** | Proof-preserving evolution of live systems (`zelyra evolve`, `migrate state`, zero orphaned live workflows or invalid intermediate states); **Explainable Business Decisions v2** (fully traceable business decisions with documented calculation paths, rule versions, and machine-verifiable decision proofs). |
| 2.5.0 🗺️ | **Verified Authorization v2, WebAuthn `four_eyes` & Proof-Carrying Deployment v2** | **Verified Authorization v2** (formally verifiable authorization models covering separation of duties, delegation, inheritance, and formal prevention of unauthorized privilege escalation); cryptographically Passkey/WebAuthn-signed `four_eyes` approvals and mTLS for service-to-service communication; **Proof-Carrying Deployment v2** (continuous cryptographic integrity verification from source code, build, and SBOM to the running production environment). |
| 2.6.0 🗺️ | **Capability-Bounded Autonomous Agents & Enterprise DX v2** | Language-native, capability-bounded `agent` construct with technically enforced safety limits (`Money<C>` budget caps, `forbid @secret/@pii`, mandatory `four_eyes` escalation above thresholds, mandatory prompt-injection negative tests); **Enterprise DX v2** (capable debugger, signed package management, transitive dependency verification, and binding LTS security-update channels). |
| 2.7.0 🗺️ | **Executable Law & Independent Proof Verification v2** | Declarative domain and regulatory rule modeling (`norm` & `conforms to`) strictly within documented technical scope and explicit assumptions; **Independent Proof Verification v2** (extending the standalone open-source Proof Checker with norm and compliance proof checks while preserving a minimal Trusted Computing Base). |
| 2.8.0 🗺️ | **Inter-Company `protocol`, Verified Interoperability & Business Modules** | Inter-company `protocol` construct with static deadlock-freedom proofs; **Verified Interoperability** (automatic SDK generation for **PHP, Python, TypeScript, Java, and C#**, versioned API and event contracts, and automatic compatibility verification against breaking changes); pre-verified business modules (`pkg:zelyra/*`: full EN 16931 profile with PDF/A-3, SEPA/ISO 20022, DATEV/GoBD within documented technical scope). |
| 2.9.0 🗺️ | **3.0 Hardening, Deep SMT, Multi-Target Reproducibility & Audit** | Feature freeze for `3.0.0`; deep SMT path proofs (fail-closed on timeout); multi-target reproducibility (Linux x64/ARM64, Windows, macOS); independent external security audit; Zelyra Studio 3.0 including a machine-verifiable auditor export kit. |
| 3.0.0 🗺️ | **The Verifiable Business Operating System (LTS)** | Stable `2.0` language line (5-year LTS maintenance); end-to-end verifiable chain across business logic, data storage, authorization, communication, deployment, execution, and evolution; reproducible multi-company reference application with independently verified end-to-end proof bundle. |

### Mandatory Release Gates (Binding for All Future Releases)

Every future Zelyra release must pass all of the following objectively
measurable release gates without exception:

1. **100% of mandatory CI and regression tests passed.**
2. **No known open critical or high security vulnerabilities in the supported production scope.**
3. **No regression of previously assured security and verification guarantees.**
4. **Full MariaDB/PostgreSQL parity within the defined feature scope.**
5. **Reproducible builds per supported target platform and cryptographically verifiable release artifacts.**
6. **Published performance benchmarks with defined regression tolerances.**
7. **Complete bilingual documentation including application examples.**
8. **Backward-compatibility verification and documented upgrade paths where applicable.**
9. **Explicit documentation of all proof assumptions, system boundaries, and unverified properties.**
10. **SMT timeouts, unknown solver results, and undecidable properties must never be classified as `PROVEN`.**
11. **Every version receives objectively measurable, feature-specific exit criteria.**
12. **External side effects — especially payments and agent actions — must be bounded by technically enforced safety limits.**
13. **Legal compliance claims may only be made within their documented technical scope.**

> **Strategic Closure Rule:** This roadmap is strategically closed. Additional
> feature areas may only be added if strictly required for existing guarantees.
> **Quality, security, stability, and real-world practicality take precedence
> over additional features.**

Supplementary details from the original 2.0 specification remain available in
[VISION-2.0.en.md](VISION-2.0.en.md). After each release, scope and evidence are
reviewed against real Zelyra applications.

**Current capability-gap status (as of `1.6.0`):**
- ✅ **Multi-table tenant-scoped `SELECT` (campaign exclusions):** Solved and
  verified in `1.3.6` via `verify_tenant_scoped_select` (fail-closed for
  `INNER JOIN` and `LEFT [OUTER] JOIN` over `tenant_scope` tables in typed
  `program.functions` bound to one shared nominal `TenantId` parameter).
  Further SQL algebra extensions (non-recursive `WITH` CTEs, aggregations,
  tenant-safe batch writes) are scheduled for `1.7.0`.
- 🧪 **Typed e-invoicing (Factur-X / ZUGFeRD / XRechnung XML + PDF/A-3):**
  As of `1.6.0`, Zelyra generates and validates XXE-safe EN 16931 XML directly
  in the compiler/runtime (`einvoice_xml`, `einvoice_validate`). Full EN 16931
  profile coverage with PDF/A-3 outbox embedding follows as a pre-verified
  business module through `2.8.0`.

### Real-world hardening (folded into 1.4.0): password generator, then Mini-ERP Benchmark 01

This phase starts after 1.3.0 is complete. Install Zelyra itself under `/opt/`
and use it to run a customer area with no public self-registration. Accounts
are provisioned manually; successful login opens a dashboard of applications.
The first application is a password generator, implemented solely with
Zelyra's own syntax, compiler, runtime, and UI. Run it with
`ZELYRA_LEVEL=work` and German as its initial interface language. Do not use
another language or an uncharacteristic escape hatch to fill a gap. If a
required capability is missing, add the smallest native Zelyra support needed
and verify it through the project.

**Mini-ERP Benchmark 01 is queued after the password generator works. Do not
start its Phase A before that gate.** The benchmark then tests Zelyra against a
complete, integrated, native business application—not a CRUD-only showcase.
Its scope includes customer, supplier, and article master data; multi-warehouse
stock movements, reservations, inventory, and atomic concurrent bookings;
purchasing and sales workflows; offers, orders, partial deliveries, invoices,
credit notes, exact decimal money, and PDF output; dashboards and reports; and
manually provisioned users, server-enforced roles, row-level permissions, and
audit history. MariaDB is the primary database. The UI, validation, SQL,
transactions, authorization, and application logic must use idiomatic Zelyra.

Apply STOP → ANALYZE → FIX → TEST → RESUME whenever a requirement exposes a
language, compiler, runtime, database, UI, or Studio gap. Do not hide gaps with
foreign-language business logic, direct DOM manipulation, or benchmark-only
compiler exceptions. Add positive and negative tests, concurrency and security
checks, interpreter/VM differential tests where relevant, realistic data and
performance measurements, bilingual docs, and benchmark metrics. Track each
language gap in `benchmarks/business-app-01/reports/LANGUAGE_GAPS.md` when
Phase A begins. The detailed user brief is the acceptance source; Phase A must
first produce the capability matrix, domain/data model, process map, role
model, UI plan, and test strategy. Release 1.3.50 is the target for a completed
benchmark; if any mandatory criterion remains open, report the benchmark as
incomplete instead of claiming success.
### Continuous functional testing with a real business application

The business capabilities of the application in
`/opt/siedelmann-laravel/app` are an ongoing practical test for Zelyra. The
question is whether Zelyra can express and reliably execute the required
workflows, data relationships, permissions, validation, background tasks, and
integrations. The application is a source of business requirements; its
Laravel code, architecture, and views are not to be reproduced one-to-one.
Implementations should use Zelyra's own language, compiler, runtime, and
database concepts idiomatically.

Relevant compiler, runtime, database, package, and Studio changes should
trigger repeat checks of the applicable business workflows. Success means
more than a similar-looking page or code that compiles: data flow, error
cases, permissions, and persisted results must also be correct. Record results
and reproducible regressions. Fix small, bounded capability gaps directly.
Document and prioritize larger language, runtime, or architecture gaps in
this roadmap with evidence, impact, and a proposed release. Claims about
Zelyra's capabilities must be based on these functional checks, not on
Laravel or view similarity.
The initial documented comparison and its test evidence are in the
[business application capability benchmark](benchmarks/business-application-capability.en.md).

- [ ] **1.1.5 — reusable Zelyra modules and packages:** Complete the local,
  offline package workflow, typed public APIs and effects, deterministic locks,
  reusable business modules, safe settings management, and documented
  deployment evidence. Close remaining package trust, extension-boundary,
  module configuration, and integration gaps. CSV is the first exchange
  module; ODBC, Excel-compatible export, PDF workflows, and additional
  backends are only included when their own bounded, tested integrations are
  ready. No Laravel-specific implementation is part of this release.
- [~] **1.2.0 — application operations and deployment foundation:** Add the
  declarative command/scheduler/job lifecycle and management views in bounded
  stages; typed request/forms and scoped query foundations; and the static
  `public/` directory. Provide production `serve` configuration and reviewed
  Apache/Nginx reverse-proxy examples. Apache/Nginx proxy HTTP traffic to the
  Zelyra process; they do not execute `.zyl` files. `main.zyl` remains the
  application entry point and its routes handle `/`. Add
  `zelyra service install --port <port>` with a fixed port and an OS service
  definition (Linux systemd first). A busy port is an error; installation must
  never silently select another port. Persist project, executable, working
  directory, and safe environment references without copying secret values.
- [x] **1.2.5 — operations and package foundations:** Deliver signed source
  packages with publisher trust and exact registry resolution, a Linux
  systemd service with a fixed port, its resident scheduler, static `public/`
  serving, and verified deployment bundles/runtime improvements. Package
  recovery is delivered in 1.2.6; transitive resolution, typed query/forms,
  durable jobs, and remaining ecosystem work are staged through 1.2.15. See the
  [package ecosystem plan](release-plans/1.2.5-module-ecosystem.en.md).
  `zelyra service change --port <port>`
  validates the new port, stops the old service, updates its configuration,
  and starts the new one; on failure it restores the prior configuration and
  service. Include explicit `status`, `restart`, and `remove` operations where
  the platform service manager supports them. Extend service support to other
  operating systems only with lifecycle and upgrade tests.
- [x] **1.2.6 — recoverable package mutations:** Serialize package mutations
  per project and recover interrupted add/update/remove/cache operations from a
  versioned journal. `zelyra package recover` previews by default and changes
  files only with `--apply`; cache cleanup uses validated quarantine paths.
  Full PR CI passed on `abd2dee` and the change is integrated in `main` as
  `fb330e0`. Recovery is not a filesystem-wide atomic transaction. See the
  [recovery work log](release-plans/1.2.6-package-recovery.en.md).
- [x] **1.2.7 — trusted transitive registry packages:** Published at
  https://github.com/sf1976/zelyra/releases/tag/v1.2.7. The full PR CI passed
  before merge, and the release workflow built and attested reproducible Linux
  and Windows artifacts with verified SHA-256 sidecars and SPDX SBOMs. A
  three-level signed package closure is installed, compiler-checked, run and
  bundled offline; update plans resolve the closure, and cycle rejection
  preserves project state. The signing command remains offline, so full
  compiler validation for registry-linked packages happens after trusted
  closure installation. The 1.2.6 journal records each new staging and cache
  path so failed updates can roll back the whole closure.
- [~] **1.2.8 — typed query, tenant, request and form pipeline:** The first
  query-HIR slice now carries the checked SQL operation, deterministically
  ordered table accesses, parameter locals, and resolved parameter types from
  HIR into MIR. The MIR verifier recomputes operation/table/parameter metadata
  from the SQL source and rejects stale plans with `E-MIR-VERIFY-004`. This
  adds no parallel query syntax. Existing authenticated generated CRUD remains
  the supported tenant-scoped read/write path; raw SQL for scoped tables stays
  rejected in AST, MIR, and bytecode. The current API error/output contract,
  typed page/form inputs, server-side form validation, CSRF, and safe-value
  preservation remain the request/form path. Form-action redirects are
  statically constrained to safe same-origin absolute paths (`E-FORM-007`).
  Full web-runtime parity in MIR/bytecode remains a 1.3.0 gate; the HTTP server
  continues to use AST.
- [x] **1.2.9 — durable scheduler jobs:** The installed, active Linux systemd
  project service writes deterministic scheduled occurrences to the MariaDB
  outbox. A serialized worker validates current declarations, renews leases,
  applies bounded retries, and exposes payload-free status through
  `zelyra schedule jobs`. Removed schedules cancel unleased pending jobs during
  setup or service startup. No host cron entries are installed; delivery is
  at-least-once and missed offline minutes are not backfilled.
- [~] **1.2.10 — safe module configuration and reusable packages:** Complete
  the protected Studio settings page for compiler-checked package settings,
  including cross-process concurrent-save serialization, stale-revision
  rejection, secret redaction, and no implicit capability grants. Keep
  HostServices documented as a versioned embedding API, not a stable native
  ABI or package plugin contract. Verify reusable CSV import/export packages
  across supported execution backends. Ordinary application-served settings
  pages and cross-process settings transactions move to 1.2.12.
- [✅] **1.2.11 — tutorial UI and CLI reliability:** Released the consistent
  invoice tutorial design, actionable missing-outbox-table guidance,
  Debian/Ubuntu Compose-v2 version recognition, project `.env` resolution for
  audit/auth-role commands, and normal Unix SIGPIPE behavior. Further invoice
  layout and project-theme editor refinements are tracked under 1.2.12. The
  wider application-settings, ecosystem parity, and deployment-security work
  remains in 1.2.12.
- [✅] **1.2.11 invoice tutorial CSS subtask:** Centralize generated-page,
  CRUD, form, filter, and table styling in Zelyra UI; give the invoice tutorial
  one responsive design and generated forms the same page frame. Keep
  project-specific design in the synchronized theme template.
- [x] **1.2.12 — application settings and tutorial polish:** Released as
  [`v1.2.12`](https://github.com/sf1976/zelyra/releases/tag/v1.2.12). The app
  settings page, dialog defaults, Studio access to `zelyra.theme.css`,
  responsive invoice CRUD, and related security tests passed the full release
  gates. Apache/TLS testing, full package/backend parity, and the remaining
  business workflows stayed outside this scoped release and are assigned to
  1.2.14–1.2.15.
- [x] **1.2.13 — canonical project structure:** Released as [`v1.2.13`](https://github.com/sf1976/zelyra/releases/tag/v1.2.13). `zelyra new --layout standard`
  creates a checkable minimal `routes/`, `domain/`, `schema/`, `public/`, and
  `assets/` tree. `[project].layout = "standard"` opts in; `check`, `run`, and
  `serve` require these roots to be real directories contained in the project.
  The existing `import "domain::feature::actions" as actions` syntax now
  resolves project namespaces under `schema/`, `domain/`, and `routes/` only in
  this profile; legacy imports remain unchanged. Subsequent 1.3.x work also
  enables the MariaDB minimal, CRUD, auth, and business starters in this layout.
  Their schema declarations go to `schema/tables.zyl`, their connected web
  declarations to `routes/web.zyl`, and generated table access remains explicit.
  These starters pass the normal project compiler check; this does not claim
  conformance with opt-in `strict_architecture`, which remains a separate open
  check for templates that contain route-local SQL actions. `plugins/` is
  deferred until it has a secured loader.
- [~] **1.2.14 — invoice tutorial and project architecture:** Give the invoice
  tutorial a consistent responsive Zelyra UI theme, a designed sample invoice,
  aligned CRUD cards with clear labels, and a shared source-code dialog.
  `zelyra migrate-layout --check [entry.zyl] [--format human|json]` provides a
  deterministic AST-based read-only preview and flags mixed or ambiguous files
  for manual review. It rejects source symlinks and does not modify files.
  `strict_architecture = true` checks declaration kinds under `schema/`,
  `domain/`, and `routes/` (`E-ARCH-001`); it is not a complete call-graph or
  effect analysis. The tutorial was tested with sample data in Chromium,
  Firefox, and WebKit. Apache/TLS integration and deeper architecture checks
  continue after this release.
- [x] **1.2.15 — business workflows and backend parity:** Prove settings,
  effects, jobs, data access, and HostServices across supported AST/MIR/Bytecode
  paths, or fail closed with stable diagnostics. Complete CSV modules, bounded
  state transitions, audit/history, balanced ledger operations, reflection and
  export metadata, health checks, and modular bundles with concrete integration
  tests. Complete Apache/TLS loopback tests and reverse-proxy configurations.
  Add composable, type-checked extension points to generated CRUD and tableview
  surfaces for create/edit pages, field help, page content, and row-level UI
  actions while keeping routing, persistence, and security checks centralized.
  The page-customization subfeature was tested in the merged change and shipped
  in [`v1.2.15`](https://github.com/sf1976/zelyra/releases/tag/v1.2.15). Other
  work originally grouped under 1.2.15 remains open and is reassigned below;
  Wasm/sidecars remain optional and require their own sandbox/ABI gate.
- [~] **1.2.16 — composable TableView cells:** Add typed supporting content to
  displayed columns and explicit non-displayed result fields for row templates.
  The parser, SQL projection checking, web query selection, and safe HTML
  rendering are implemented with positive and negative tests. Workspace tests,
  Clippy, handbook checks, the MariaDB/browser invoice E2E across Chromium,
  Firefox, and WebKit, and Linux artifact smoke passed. The PR's Windows CI and
  release workflow remain pending. This does not add arbitrary per-request
  SQL, a write action, or access to undeclared result fields.
- [x] **1.2.17 — tenant-safe relations:** Optional table relations produce
  nullable foreign-key columns. Relations between tables with the same tenant
  identity use a composite `(tenant_id, relation_id) -> (tenant_id, id)` key;
  incompatible identities and tenant-key `SET NULL` are rejected. The
  MariaDB end-to-end test checks cross-tenant rejection.
- [~] **1.2.18 — backend differential coverage:** Expand the bounded MIR and
  bytecode differential corpus for tuples, conditional expressions, record
  updates, closures and guarded matches. Experimental backends remain opt-in;
  this milestone does not imply full language parity.
- [~] **1.2.19 — tenant-scoped unique values:** Add `unique within tenant` for
  scoped tables. It generates a composite unique index, rejects ambiguous
  declarations, and requires review plus a duplicate-row preflight when
  changing an existing schema. Existing-row repair remains an explicit
  operator task.
- [~] **1.2.20 — table and form invariants (released in 1.2.21):** Add typed
  cross-field validation
  with source-mapped diagnostics and consistent generated CRUD/API checks
  before database writes. A backend that cannot preserve the checked
  validation semantics must reject that path.
  Declarative forms and generated CRUD run rules before write actions; APIs can
  explicitly bind POST/PUT/PATCH input to unscoped tables and return a typed
  HTTP 422 error. Scoped API bindings are rejected until a verified tenant
  context is available, and raw SQL writes are not covered. See
  [`table-invariants.en.md`](table-invariants.en.md).
- [x] **1.2.21 — lifecycle guards and row-conditioned CRUD policies:** The
  parser and type checker now lower row conditions to ordinary typed Boolean
  functions. Edit guards and conditional permissions are evaluated for edit
  forms, including again under the edit transaction's row lock; delete guards
  and permissions are checked inside the delete transaction. Detail-page edit
  links and explicitly scoped TableView edit/delete slots use the same
  evaluator. TableView operation slots must name their CRUD model and select
  the complete typed row; incomplete policy rows are rejected by the compiler.
  MariaDB direct-request and row-lock race coverage runs in the CI workflow;
  local tests and the merged PR's complete external CI passed. Relation values
  are also resolved correctly in table-invariant checks, and tables without
  declared rules skip that evaluator.
  Keep custom actions bound to typed, capability-checked functions. See the
  [1.2.21 work log](release-plans/1.2.21-crud-lifecycle-policies.en.md).
- [x] **1.2.22 — transactional master-detail CRUD (released):** A typed
  `has_many` collection is checked and rendered as bounded server-side rows on
  Create/Edit. Parent/child writes, child invariants, and aggregate
  recomputation share one transaction. MariaDB E2E covers invalid-submit
  rollback, create, edit/recompute, and schema cascade. Multiple child
  collections and more than 50 rows per submit remain unsupported. See the
  [1.2.22 work plan](release-plans/1.2.22-business-invariants-and-master-detail.en.md).
- [x] **1.2.23 — authenticated tenant-scoped API invariants (released):** `validates`
  binds scoped table rules only on authenticated APIs with a configured active
  membership table. Zelyra rejects tenant keys from request input, resolves the
  selected tenant against the session and memberships, evaluates the rule with
  that verified tenant, and passes it as a typed final handler parameter.
  Missing or unauthorized context fails before the handler. This validates
  declared inputs, not arbitrary handler transformations or raw SQL writes.
  Released as [`v1.2.23`](https://github.com/sf1976/zelyra/releases/tag/v1.2.23);
  the full PR and release workflows passed. See the
  [1.2.23 plan](release-plans/1.2.23-scoped-api-validation.en.md).
- [x] **1.2.24 — multiple transactional CRUD child collections (released):** Extend the
  existing typed `has_many` path from one child collection to multiple named
  collections on Create/Edit. Validate all parent and child values before
  writing, then save or replace every declared collection in the same database
  transaction, recompute each collection's aggregates, and roll back all rows
  when any collection fails. Preserve tenant scoping, per-table invariants,
  row limits, and existing single-collection behavior. Do not add arbitrary
  CRUD action code as part of this change. Require a MariaDB HTTP E2E covering
  two collections, an invalid second collection with full rollback, and edit
  replacement without cross-parent access. See the
  [1.2.24 work plan](release-plans/1.2.24-multiple-crud-children.en.md).
  Released as [`v1.2.24`](https://github.com/sf1976/zelyra/releases/tag/v1.2.24);
  Linux and Windows packages, SHA-256 sidecars, and SPDX SBOMs are available.
- [x] **1.2.25 — native database console and query commands:** Add host client
  passthrough for MariaDB/MySQL and PostgreSQL, credential lookup from the
  project's named database URL and `.env`, and direct single-statement queries
  with table/JSON/CSV output. Queries default to database-enforced read-only
  transactions; mutation is a visible opt-in. Tenant ids bind only to explicit
  parameters and never imply automatic row filtering. See the
  [1.2.25 work plan](release-plans/1.2.25-db-cli-console-query.en.md).
  Released as [`v1.2.25`](https://github.com/sf1976/zelyra/releases/tag/v1.2.25).
- [~] **1.2.26 — interactive language console:** Add an incremental AST
  interpreter session with persistent typed bindings, table and field-name
  tab completion, line continuation,
  recoverable two-line source-located diagnostics, safe project context, and explicit backend selection
  only where equivalent semantics are implemented. `--backend bytecode` now
  runs the supported MIR/VM subset through the shared REPL frontend; it remains
  experimental and unsupported operations fail closed. Sandbox writes inside a
  pinned MariaDB/MySQL transaction and roll them back on exit unless `--persist`
  is explicit. `:commit` and `:rollback` rotate the pinned transaction after
  each explicit operation. `--tenant` and `:tenant` expose both the legacy
  `tenant_id` binding and typed `session.tenant_id: Option<Int>` context,
  without adding authorization or row filtering. AST and bytecode SQL share
  the same pinned MariaDB transaction and per-input savepoints. PostgreSQL
  sandbox remains unsupported. Preserve compiler, capability, contract,
  step-budget, and stack
  depth checks. If an input savepoint cannot be safely created, released, or
  rolled back, the session fails closed and refuses later expressions until
  exit triggers the outer rollback.
  `tests/language-console-mariadb-e2e.sh` verifies exit rollback, explicit
  `:rollback`, batch commit, and `--persist` against an isolated disposable
  MariaDB; the same E2E verifies bytecode SQL rollback. Pipe tests cover
  persistent bindings and error recovery on both backends. PostgreSQL sandbox
  transactions remain open. The record pretty-printer marks Decimal values
  with `[Decimal]`; it does not invent scale absent from the runtime value.
- [x] **1.2.27 — Laravel website import foundation:** Reintroduce a new,
  read-only-first importer for migrating selected website behavior into native
  Zelyra modules; this is not Laravel framework compatibility or PHP runtime
  support. Generation requires `--table <name>` or an explicit
  `--all-supported`; it no longer silently selects every recognized subset.
  Analyze routes, controller actions, services, models, migrations,
  Blade layouts/views/assets, and optional live database schema metadata as a
  source-evidenced graph. Read `.env` only for an explicitly requested
  read-only schema connection; never print credentials, read application rows,
  mutate the source, or run imported PHP. Generate only explicitly selected,
  supported modules into a new destination, then run Zelyra compiler checks.
  Current generation emits selected schemas, narrow pure model/service helpers,
  view/layout and asset candidates, plus `ROUTE_CANDIDATES.json` with resolved
  resource routes and model consumers; route handlers and behavior are still
  not generated. Explicit read-only database inspection resolves an unresolved
  MariaDB Compose alias within the source project's Compose working directory,
  requests no container environment values, detects the server vendor for
  bounded metadata queries, and reports 80 tables/1,215 columns on the first
  fixture. This host's local Docker DB required an explicit TLS-disabled
  invocation; TLS is never disabled automatically. A full scaffold compared
  78 migration-table candidates with zero schema differences; two live tables
  were outside the migration scanner. Its `main.zyl` and separate validation
  candidate module both passed compiler checks. This does not prove route or
  workflow migration. A resolved conventional `tenant_user` pivot and
  `tenants.user_id` owner relation are now included with `users` in the reusable
  `imported_identity` package, so the package's auth declaration can validate
  membership and direct ownership without a cross-package table dependency.
  The actual Laravel active/default tenant selection is still not transferred.
  The 1.2.27 fixture generated 71 schema declarations and passed `zelyra check`;
  its auth package owns `users`, `tenant_user`, `tenants`, and Zelyra sessions.
  A disposable MariaDB 11.4 runtime test also passed with a membership pivot
  that has no `active` column: a user with direct `tenants.user_id` ownership
  could create a tenant-scoped invoice without a pivot row, while an account
  with neither membership nor ownership remained denied. Write transactions
  revalidate the same membership/ownership rules before mutation.
  Module interoperability was exercised end to end: the generated package
  resolved through `module plan`, passed source-closure bundling, and was
  copied into a separate consumer project using a relative `pkg:` dependency.
  The consumer lock and compiler check passed and it exposed the five native
  auth/session routes. The bundle still reports incomplete deployment because
  runtime effects, project configuration, and deployment artifacts are not
  fully modeled. A CLI regression test repeats the package-consumer path with a
  minimal Laravel fixture.
  Keep unresolved behavior and exact source locations visible in a versioned
  report. The `/opt/siedelmann-laravel/app` project is the acceptance fixture;
  broader route/workflow coverage continues in 1.2.30. Released as
  [`v1.2.27`](https://github.com/sf1976/zelyra/releases/tag/v1.2.27); its PR
  and release workflows passed all checks. See the
  [1.2.27 importer plan](release-plans/1.2.27-laravel-website-importer.en.md).
- [x] **1.2.28 — typed CRUD domain actions and REPL safety (released):** Add a checked execution context
  for action statements with explicit row, authenticated user, and verified
  tenant values. Reuse the language type/effect checker, require explicit
  permissions, support transaction-safe SQL plus allowlisted typed calls, and
  evaluate an action guard while holding the target row lock. Retain one
  transaction for business writes and audit insertion. Use existing
  `hash_sha256` and `now()` spellings and their capability rules; PDF rendering
  and mail outbox calls must follow their existing transaction and attachment
  restrictions. No implicit `crypto::` namespace or raw SQL interpolation.
  The parser stores explicit execute/guard nodes; CLI and web use common AST
  lowering for typed `row`/`session` scopes. Web execution now loads the target
  under `FOR UPDATE`, revalidates tenant membership/ownership in the same
  transaction, evaluates the pure guard, then executes typed SQL and automatic
  audit insertion through the borrowed transaction bridge. A `transaction`
  block inside an action is a logical batch on the caller-owned transaction;
  it cannot commit or open a second connection. Its checked `mail_queue` path
  supports locally rendered PDF attachments. MariaDB HTTP E2E proves
  state/hash/time update, one audit insert, repeat-guard rejection, rollback
  after a later runtime failure, and an outbox row with a real PDF attachment
  that remains pending for a separately started worker. Granular
  `Database(read/write)` grants also open the web database gate correctly.
  The tenant HTTP E2E also verifies that `session.tenant_id` and
  `session.user_id` come from the authenticated selected tenant, a wrong-tenant
  target fails with 404, and direct POST without the action permission returns
  403; invalid CSRF also fails without a write. The permitted user sees the
  action control, while a CRUD viewer without the action permission does not.
  A separate-database PostgreSQL HTTP E2E now proves successful row/hash/
  time and audit updates plus rollback after a runtime error. Both database
  E2Es also send two simultaneous lock requests and verify exactly one success,
  one guarded conflict, and one audit row. The REPL sandbox now rejects
  MariaDB/MySQL DDL, transaction-control, and session-control statements that
  could bypass rollback; tests cover denied grants, rollback, and explicit
  commit. `:schema` prints invariant messages and source positions. The REPL
  required the aggregate `Database` grant at release time; the bytecode REPL
  was added later as an experimental 1.2.26 follow-up and uses the same grant
  checks. Released as [`v1.2.28`](https://github.com/sf1976/zelyra/releases/tag/v1.2.28); release gates passed. The broader security/permission matrix remains an open follow-up. See the
  [1.2.28 work plan](release-plans/1.2.28-typed-crud-actions.en.md).
- [x] **1.2.29 — bounded secure file upload foundation (released):** Architecture inventory
  is complete. The HTTP server now reads bounded byte requests and sends valid
  multipart bodies through the decoder; the existing public text `Request` API
  and 1 MiB global limit remain unchanged. Multipart receives HTTP 415 on
  routes without declared file fields; malformed multipart
  receives HTTP 400. POST multipart requests matching a declared File form get
  a route-derived body ceiling; all other routes remain at 1 MiB. A global
  256 MiB in-flight body budget bounds aggregate buffering. Parser and live HTTP tests cover binary payloads,
  malformed boundaries, duplicate headers, and limit failures. A
  coverage-guided fuzz target completed a local six-second run with 647,431
  inputs and no crash. Compiler-checked `File` form metadata now accepts bounded
  sizes and the PDF/PNG/JPEG allowlist, rejects table-backed forms and
  storage/action contexts, and renders a multipart file input without echoing
  client filenames. Matching POST form routes now validate and stage uploads
  after authorization and CSRF; successful actions publish before SQL, failed
  actions remove them. A Unix-only private storage primitive now
  provides staged publication, opaque tenant-scoped references, private
  sidecar manifests, verified reads, file modes, no-follow opens,
  signature-based PDF/PNG/JPEG selection, and size/SHA-256 checks. Partial
  publication failures remove both final entries. Removal checks both entry
  types before mutation and removes the manifest first, preventing an invalid
  manifest from causing partial deletion. The generated
  `/crud/{id}/files/{field}` download route requires authentication, uses the
  CRUD read permission, verifies the owning row and tenant/recipient scope, and
  returns only checksum-verified bytes with private attachment headers. CRUD
  detail pages show a localized download link and never display the opaque
  FileRef. The HTTP/storage path is not crash-atomic across filesystem and
  database commits; a crash can leave an orphan. `zelyra files cleanup`
  previews old unreferenced blobs and abandoned staging pairs, rechecks declared
  FileRef columns, caps filesystem entries and fetched reference rows at 100,000
  each, and refuses symlinks or inconsistent paths. It defaults to 30 days and
  requires both `--apply` and `--maintenance-window` to delete. Upload-enabled
  Zelyra servers hold a shared local file lock; cleanup requires the exclusive
  lock, rechecks references under it, and prevents another Zelyra server from
  starting during deletion. This coordinates processes on one local host, not
  unrelated programs or arbitrary network filesystems. A disposable MariaDB
  E2E proves preview, referenced-file preservation, and explicit orphan removal;
  it also starts a real upload-enabled `zelyra serve`, verifies cleanup is
  refused while that process holds the lock, then verifies cleanup succeeds
  after the server exits. `zelyra files backup --output <new-directory>` now
  creates a versioned, private directory snapshot of verified blobs and
  manifests under the exclusive lock; it refuses missing database references
  and never overwrites an existing destination. `zelyra files restore --from
  <directory> --apply` stages and checks every size, media type, manifest and
  SHA-256 before atomically publishing the tenant tree, and refuses missing
  database references or existing uploads. A disposable MariaDB E2E verifies
  byte/manifest restoration and that corrupted input publishes nothing. These
  commands cover only the private file-storage component: database contents,
  app configuration and secrets are excluded and must be backed up separately.
  Replacing a file on an authorized edit now removes the previous blob only
  after the database action commits; cleanup failure leaves a managed orphan
  for the explicit reference-aware cleanup command. Permanent CRUD deletion removes an upload after commit only when no declared
  FileRef still uses it; soft-delete retains the recoverable file. Coordinated
  whole-application database-plus-file backup and crash/failure recovery remain
  open. Non-Unix
  creation fails closed pending ACL support.
  `FileRef` maps to `CHAR(36)`/`UUID`/`TEXT` by backend, checked file forms must
  match a same-named reference column, automatic CRUD cannot render it as text,
  and JSON API inputs reject the opaque reference. A MariaDB E2E verifies that
  the reference and private bytes persist after a successful POST, while a later
  SQL failure rolls back the row and removes only the failed upload. Unscoped
  projects use a project-local storage tenant id of 0; scoped forms require the
  authenticated tenant. Edit forms retain an authorized existing FileRef when
  no replacement is selected, even for required file fields; request-supplied
  references cannot override it. A MariaDB E2E verifies the previous file
  remains readable after changing another field. GitHub CI's rolling toolchain
  advanced to Rust 1.99.1, where Clippy rejects the deprecated atomic
  `fetch_update` API.
  Request-budget reservation now uses a bounded `compare_exchange_weak` loop.
  A concurrent regression test exposed eager `then_some` guard construction,
  which could release bytes after a failed reservation and admit
  more than the configured in-flight budget. The code also checks with local
  Rust 1.98.
  A static analysis of
  `/opt/siedelmann-laravel/app` identified upload
  flows in invoices,
  contracts, settings, postal letters, and inbound mail; the importer does not
  generate them. `tests/mariadb-upload-cleanup-e2e.sh` now simulates a crashed
  upload leaving a staged blob/manifest pair and verifies preview and explicit
  cleanup. The upload POST E2E sends a successful multipart request over a
  local HTTP connection and verifies the stored reference/bytes, then separately
  checks rollback cleanup. File-storage backup intentionally excludes the
  database, configuration, and secrets. A later disposable-MariaDB E2E now
  verifies the paired manual recovery sequence: stop Zelyra, dump the database,
  back up files, remove both data sets, restore the database, then restore and
  checksum-check the referenced files. This is not a single archive or a
  crash-atomic application snapshot; project configuration and secrets remain
  separate. See the
  [1.2.29 secure upload plan](release-plans/1.2.29-secure-uploads.en.md). Released as
  [`v1.2.29`](https://github.com/sf1976/zelyra/releases/tag/v1.2.29); all
  release gates passed, and Linux/Windows artifacts and checksums were
  published.
- [~] **1.2.30 — Laravel import workflow coverage:** The release candidate adds
  tenant-safe scalar references and the checked token-form foundation below.
  This advances, but does not complete, import of the acceptance website.
  Standalone forms now
  support checked local routes with captured path parameters, a compiler-checked
  read-only `verify sql<T>` gate before GET rendering, and `require_match` for
  direct SQL actions. The required first `SELECT` and all later SQL run on the
  same transaction; no match returns 404 before writes, CSRF remains required,
  and verified-token pages are marked `Cache-Control: no-store`. A repeatable
  MariaDB/HTTP E2E exercises the flow against the explicitly unscoped example
  `examples/csv_mailer_unsubscribe.zyl`. In the 1.2.30 run against the real
  Laravel project `/opt/siedelmann-laravel/app`, this workflow was not generated:
  `csv_mailer_suppressions` is tenant-owned, while its public token route has no
  authenticated tenant context. `tests/laravel_import_unsubscribe_e2e.py` now
  verifies that the table remains tenant-scoped, the unsafe route is omitted,
  and the scaffold documents this limitation. It does not connect to a
  database; the actual project workflow remains an open migration item.
  Tenant-scoped invoice-number collision checks and updates now include the
  authenticated tenant key, and generated master-detail legend locale markers
  survive HTML escaping. Generic number-series definitions, per-tenant
  counters, computed table fields, and FileRef-aware CRUD controls remain
  unsupported; standalone checked file forms and private FileRef storage do
  exist.
  Scalar nominal ID columns may now add `references <table>` while preserving
  their Zelyra type and emitting a real SQL FK. The project linker now rewrites
  module-local tenant aliases on both columns and scope declarations. Based on
  static migration evidence, the importer maps
  `foreignId('tenant_id')->constrained('tenants')` to `TenantId`, table scopes,
  and the real reference. Scoped-to-scoped relations use composite foreign
  keys and the required `UNIQUE (tenant_id, id)` target key. A live MariaDB 11.8
  run confirmed same-tenant references succeed and cross-tenant references are
  rejected by the FK; the repeatable
  `tests/mariadb-tenant-relations-e2e.sh` checks both record-typed and scalar
  nominal references. Generated composite-key names now avoid collisions with
  existing single-column tenant unique constraints. The Laravel importer auth
  E2E sets up the generated identity package in a separate disposable MariaDB
  database and verifies native login, session persistence, and logout; it does
  not import Laravel credentials or rows. Laravel `SET NULL` on such a composite key cannot be
  preserved safely: the review candidate emits `RESTRICT` and records the
  behavioral difference. No Laravel database contents or source files were
  modified.
  Every generated scaffold now includes `IMPORT_COVERAGE.json`, which
  separates source inventory, finding classifications, generated artifacts,
  compiler status, and behavior-test status. The source-only integration test
  checks it against the source-file plan and generation manifest and confirms
  generation did not claim workflow runtime coverage. Its latest run against
  `/opt/siedelmann-laravel/app` accounted for 572 PHP files and 2,263 findings
  (1,387 manual/unresolved and 876 partial).
  The source-only full-project check also asserts the generated native
  login/logout and unsubscribe routes, validates the package lock offline, and
  runs module plan for pkg:imported_identity to verify its package identity
  and declaration closure, then creates an offline source bundle and checks
  its entry and package lock. This verifies module/package distribution
  wiring, not authentication runtime behavior or deployment readiness.
  `tests/laravel-import-auth-e2e.sh` adds the separate runtime proof: against
  both a compact CI fixture and `/opt/siedelmann-laravel/app`, it provisions a
  new destination-only test account and verifies invalid login, successful
  login, persisted session creation, logout, and session revocation through
  local HTTP and disposable MariaDB. It copies no Laravel credentials or user
  rows. The importer now recognizes the project's simple required-Boolean
  `is_approved` guard and emits `auth users { login_enabled: is_approved }`;
  the E2E proves an unapproved test account is rejected and the same account
  can sign in after an explicit approval update. The special administrator
  exception, custom messages, registration, tenant-selection, and 2FA flows
  are still not transferred. The local MariaDB client reports that TLS
  certificate verification is disabled for this password-authenticated
  disposable test connection.
  PHP method recognizer uses the existing lexical source map and balanced code
  braces; regression tests reject method-shaped comments and cover nested
  blocks, typed return declarations, and lookup/update/view patterns that occur
  only in comments or string literals. The real Laravel source was regenerated
  after this change and its main scaffold passed `zelyra check`. Repeat the
  source-only generation and check with
  `python3 tests/laravel_import_project_check.py /opt/siedelmann-laravel/app`;
  the script strips ambient database URLs and removes its temporary scaffold.
  This check does not run the generated HTTP workflow or connect to a database.
  The scaffold
  remains an incomplete migration: a fresh `--all-supported` generation on
  2026-10-21 passed `zelyra check` for its `main.zyl` scaffold, but generated no
  route workflow (`no_complete_supported_workflow_found`). It translated two
  static presentation components, neither wired to a route. The report lists
  2,268 findings (1,391 manual/unresolved and 877 partial across 575 source
  files). These are analysis findings, not a migrated-feature count. A
  standalone translated success component is reused only when the narrowly
  verified unsubscribe workflow is generated; that workflow was not eligible
  in this full-project run. This describes the 1.2.30 state; the workflow is
  added in the active 1.2.40 milestone below.
  Laravel, Composer packages, PHP controllers, Blade runtime files, and source
  credentials are not copied. The source-only integration check compares an
  independently traversed PHP source tree with `SOURCE_FILE_PLAN.json` and
  `MIGRATION_FILES.md`, rejects duplicate or missing entries, and requires a
  category, translation status, and proposed action for each file. This proves
  coverage of the detected PHP file set, not completeness of the behavior
  graph or that source behavior has been translated.
  The latest explicit live-schema run now compares known MariaDB storage types
  (including Decimal precision/scale) and full foreign-key source/target
  column tuples, including composite tenant keys, as well as
  presence, nullability, and indexes. Unknown mappings remain listed
  separately; default values, engine, charset, collation, and triggers are not
  compared. Against the real database it connected read-only, read no
  application rows, inspected 89 tables/1,293 columns, and compared all 80
  generated migration candidates. It reported 297 SQL-type differences, 117
  static-default differences, and 59 foreign-key differences (473 total).
  This supersedes the earlier “zero schema differences” result, which covered
  only the previously documented metadata subset. Static integer, boolean,
  text, Decimal, Time, and `now` defaults are now compared where Zelyra can
  interpret them safely; reports omit the actual default text, and unsupported
  expressions are listed as unclassified. All 59 foreign-key differences are
  live single-column references where generated tenant-scoped relations
  require the composite `(tenant_id, relation_id) -> (tenant_id, id)` key; 29
  also differ in delete action because the safe candidate uses `RESTRICT` where
  Laravel declares `SET NULL`. MariaDB cannot null the relation key while
  preserving the required tenant key under a composite `ON DELETE SET NULL`.
  The importer records these differences for review rather than claiming
  behavioral parity.
  Engine, charset, collation, and triggers remain unchecked. This read-only
  snapshot is specific to the inspected source database and can change as its
  schema changes.
- [ ] **1.3.0 — canonical structure and experimental Bytecode:** Complete the
  opt-in versioned project layout (`routes/`, `domain/`, `schema/`, `public/`,
  and `assets/`), including compiler-checked MariaDB minimal, CRUD, auth, and
  business project starters; complete architecture checks and safe layout
  migration preview.
  `plugins/` remains deferred until a concrete secured loading format exists.
  Keep Bytecode opt-in and fail-closed; AST remains the reference and
  default for `run`, `serve`, and declared tasks. Expand the supported Bytecode
  slice, differential checks, and security evidence incrementally. The decision
  to change the default is a separate release gate for 1.5.0.

- [~] **1.3.0 — verified web/compiler capabilities and remaining gaps:** SQL-loaded `Option<Record>` page data, dynamic `page content_type`, static `public/` assets, bounded `run_process_piped` for allowlisted processes, typed successful API responses via `ApiResponse<T>`, typed properties for reusable `view` layouts, and bounded safe CommonMark/GFM rendering are implemented on `main`. Piped process input does not itself execute Zelyra source or provide a web sandbox. Checked static locale references and `/{locale}/...` route selection were merged in PR #155. `HttpResult<T>` remains the result type for outbound HTTP calls. The pure `markdown_toc(source, label)` builtin produces escaped Markdown links using the same heading IDs as `render_markdown`; applications render the combined source through the existing bounded Markdown renderer. Typed translation calls in arbitrary expressions, plural rules, and code highlighting remain open.
- [🧪] **1.3.0 — Zelyra Studio compiler-aware workflow:** Studio is a dedicated Zelyra environment, not a general-purpose editor with a Zelyra theme. Its launch experience should make the language's descriptive model visible and give developers a clear sense of the project and its next useful step. The startup page reads the local compiler project map and presents recognized modules, data models, web surfaces, and SQL queries with a contextual next action. Editing assistance should use Zelyra syntax, declarations, and compiler-resolved relationships to suggest valid next steps. Inside a function call, it also shows the resolved signature and active parameter, including public imported functions and unsaved source; unresolved calls receive no guessed signatures. After `import "`, completion offers matching `.zyl` files from the current project, omitting duplicate imports and the active file; after assigning an alias, completion is scoped to that module's public declarations and uses the current editor buffer, including unsaved import changes. Enum namespaces retain their normal completion behavior. SQL completion reads declared table fields from the project map and offers columns after resolved table references/aliases; ambiguous names are omitted and no live database is queried. At explicit Ctrl+Space on a blank top-level line, Studio offers a CRUD block for each uniquely named declared table with no existing CRUD and a form scaffold from the declared editable fields where no form exists. Form suggestions omit primary-key, automatic, computed, and sequence-generated columns; missing field metadata, incomplete or ambiguous maps, duplicate generated names (including collisions with existing declarations or other suggestions), and empty editable-field sets produce no form suggestion. Both suggestions use the current unsaved project map, and code is inserted only after the developer selects it. Ctrl+Space also offers declared record fields after an expression whose receiver type is inferred from the current source, including public records from imported modules and concretely resolved generic field types; incomplete or unresolved receiver types produce no guessed fields. The editor inserts matching closing brackets and quotes, uses four-space block indentation, and supports Tab/Shift+Tab indentation. The compiler type checker remains authoritative. Incomplete analysis is labeled and recommends a compiler check; the startup overview generates or changes no code and does not require an AI or cloud service. As an optional experimental extension, Studio can contact an explicitly configured OpenAI-compatible AI: only a visible source selection and instruction, no background transmission, and no automatic code application. Local and self-hosted providers remain possible; public endpoints require HTTPS. Browser and API verification covers import path and module completion, unsaved imports, private declaration exclusion, the generated-project summary, next-action choice, language switching, opening the project map without an active editor tab, schema-based SQL completion, compiler-resolved fields including imported generic records, signature help for imported calls with the active parameter, sending the AI selection only after explicit user action, and automatic bracket pairing and indentation, plus selection and compiler checking of suggested CRUD and form declarations for eligible tables.

- [🧪] **1.3.0 — compiler-inferred expression-hole assistance:** At `_`, Studio now includes types inferred from local initializers and applies the same known-type compatibility relation as the compiler. Unknown types, including nested unknown generic arguments, are excluded. Targeted tests prove the suggested local can be selected and the completed source type-checks; broader compiler-guided suggestions for the next declaration or block remain open.

- [🧪] **1.3.0 — installation recovery:** Source installers persist Cargo's user-local `bin` directory to Unix login profiles and the Windows user PATH. MariaDB project creation and interactive setup ask before installing missing Compose v2 through supported package managers; non-interactive and browser setup paths do not run system package commands. Docker Engine installation remains explicit, and unsupported platforms/package managers receive official setup guidance.

- [🧪] **1.3.0 — ARCH-001, SQL writes in API and form routes:** For `api` handlers and form/CRUD actions in `routes/`, `strict_architecture` follows statically resolved Zelyra function calls through all areas until the intended `domain/` boundary, including project-entry and package helpers. It follows stored named function values, direct named function returns, and statically known function values passed through typed function parameters. Unresolved indirect calls through function parameters or local function values that carry the `Database` capability fail closed with `E-ARCH-005`; pure callbacks do not trigger this diagnostic. Complex indirect returns and other dynamic constructs remain outside the analysis. Write SQL reports `E-ARCH-002`; SQL that cannot be safely classified fails closed with `E-ARCH-003` and a source location. `E-ARCH-001` remains the declaration-placement rule and now points to the offending declaration. Put direct writes in callable `domain/` functions. Positive and negative CLI integration tests cover direct writes, route-local helpers, stored, passed and directly returned named function values, unresolved database callbacks, pure callbacks, domain calls, read queries, form/CRUD actions, and source locations.

- [x] **1.3.0 — declaration-level locations in the layout migration preview:** `migrate-layout --check --format json` uses schema version 2 and includes each parsed declaration's kind, name, destination, status, rule, reason, and source offsets/line/column. Mixed files show a destination for each declaration; declarations found in the wrong standard area receive a manual-review finding. The file summary remains available, malformed non-entry files still produce a source-located review item, and preview remains deterministic and read-only. CLI unit and machine-interface tests cover ordering, mixed declarations, wrong-area placement, and JSON output.

- [🧪] **1.3.0 — HTTP-independent domain modules:** `strict_architecture` reports direct imports of modules from `routes/` inside `domain/` as `E-ARCH-004` at the import site. Domain functions are called with business inputs instead of depending on route modules. Types for incoming requests, responses, sessions, or cookies are not currently exposed as usable Zelyra APIs, so deeper type checks for these values are not yet possible.

- [🧪] **1.3.0 — Laravel read-only schema/compiler check:** A read-only run against `/opt/siedelmann-laravel/app` exposed a generator defect: selected customer/invoice tables omitted scalar foreign-key targets such as `tenants`, leaving the generated Zelyra schema uncompilable. Selection now follows both typed relations and `references_table` foreign keys. The selected `customers`, `invoices`, and `invoice_items` slice now includes `customer_groups`, `document_templates`, `suppliers`, `tenants`, and `users` and passes `zelyra check`. A fresh static analysis on 2026-10-24 reports 2,279 findings (1,326 manual, 70 unresolved, 883 partial); the requested schema slice regenerated with eight dependency-closed tables and still passes `zelyra check`. Neither result proves workflow, authorization, tenant-security, or full feature parity. No PHP, environment files, database, or application rows were accessed in this run. This 1.3.0 item is only a read-only generator/schema regression check; reproducing real business workflows is explicitly deferred until after the work-mode password generator in the 1.3.1–1.3.50 benchmark phase.

- [🗺️] **1.5.0 — Bytecode as a candidate default backend:** Keep AST as the
  default through this milestone; MIR and Bytecode remain explicitly selectable
  and experimental. Promote Bytecode only after supported language, SQL,
  effects, capabilities, contracts, resource limits, diagnostics, and host
  operations are shown to match AST/MIR; unsupported programs fail closed;
  portable artifacts and upgrades are checked; and representative applications
  show measurable benefits without regressions. Keep AST as the reference and
  differential-test backend.

- [x] **Zelyra Studio project menu (released in 1.2.55):** a dedicated Project menu exposes capability/path review and package/module settings, while View, Run, File, and Database keep their corresponding actions discoverable after the legacy toolbar buttons are hidden. Browser E2E tests follow these visible menu paths, and the screenshot baseline matches the current menu layout.
- [x] **1.2.56 — Studio menus and readability (released):** File and Edit menus provide the expected file actions plus undo/redo, cut/copy/paste, select all, and document search. Ctrl+H opens Find and Replace in the active document; Ctrl+Shift+F remains project-wide search. The menu bar, quick actions, and file sidebar use a comfortable default font size while retaining the optional medium and large settings. Stable Linux/Windows packages and release evidence are published.

**Post-1.3.0 or explicitly reprioritized:** a native AOT backend is optional
and depends on benchmark evidence. No open task is silently dropped: work that cannot meet its release
gate stays open and blocks the relevant milestone instead of being represented
as complete.

## Reprioritized work — Laravel website importer

The earlier experimental migrator was removed in v1.1.2 at the owner's request
and its source, tests, reports, and generated scaffold are retained in a local
archive. On 2026-10-20 the owner reprioritized importing Laravel-built websites
for Zelyra migration testing. The archived analyzer is reference material, not
an accepted implementation. The new work must generate idiomatic reusable
Zelyra modules from selected source-backed website behavior and state exactly
what remains unmigrated. It must not recreate Laravel or claim complete PHP
translation. The bounded plan is in the linked 1.2.27 work plan.
The 2026-10-21 read-only live-schema inspection found 89 database tables;
nine were outside the 80 migration-derived candidates, and their ownership is
not established. It also reported 473 catalog differences. The candidate
projection is not a safe replacement for the current database schema; see the
importer progress log.

### 1.2.34 — ordered, wholly guarded migration callbacks

The current importer hardening change statically skips a `Schema::table`
callback only when its complete supported body is one
`if (!Schema::hasColumn(...))` guard and an earlier migration has already
declared that exact column. Mixed or unsupported callbacks remain subject to
the existing fail-closed review. This improves schema reconstruction for the
acceptance project; it does not import the guarded callback's skipped fields
or claim full Laravel parity.

### ✅ [x] 1.2.35 — preserve unsigned integer storage widths (released)

Released as [`v1.2.35`](https://github.com/sf1976/zelyra/releases/tag/v1.2.35).
The Laravel schema importer preserves the MariaDB physical widths of
`id()`, `foreignId()`, and Laravel's `unsignedTinyInteger()` through
`unsignedBigInteger()` methods while retaining Zelyra's nominal/value types.
The `unsigned_storage` table-column modifier is compiler checked and affects
DDL only: `UInt`, `Id`, and table relations retain their existing Zelyra type
semantics. MariaDB receives the matching `UNSIGNED` type and live-schema
comparison recognizes display-width spellings without conflating integer
widths. Ordinary `UInt` fields use `NUMERIC(20,0)` on PostgreSQL and SQLite;
auto-incrementing IDs and relation columns keep matching native backend key
types. This does not claim MariaDB range parity on those backends. Signed
Laravel integer widths and full schema parity remain separate open importer
work.

### ✅ [x] 1.2.36 — reuse AST runtime context across guarded CRUD actions (released)

Released as [`v1.2.36`](https://github.com/sf1976/zelyra/releases/tag/v1.2.36).
Generated guard and handler share one AST interpreter and derived program
context while preserving guard capabilities, short-circuit behavior, and
request-owned SQL transactions. This reduces setup work; no performance
improvement is claimed without a benchmark. Linux and Windows artifacts,
reproducible builds, attestations, and the complete CI passed.

### ✅ [x] 1.2.37 — explicit CSV conversion and imported enum parity (released)

Released as [`v1.2.37`](https://github.com/sf1976/zelyra/releases/tag/v1.2.37). The reusable `csv_import` example converts explicitly mapped cells to tagged text, integer, or Boolean values and reports invalid row/target-column values. MIR normalizes qualified enum variants so imported package enums match across AST, MIR, and Bytecode. Conversion is not inferred from schemas and does not write to databases; Decimal conversion followed in 1.2.38, while date/time conversion remains open. Full GitHub CI passed, and published Linux/Windows artifacts passed checksum and archive-integrity checks.

### ✅ [x] 1.2.38 — exact Decimal CSV conversion (released)

Released as [`v1.2.38`](https://github.com/sf1976/zelyra/releases/tag/v1.2.38). The standard library provides exact `parse_decimal(String) -> Result<Decimal, String>` conversion and the reusable CSV package exposes it through explicit typed mappings. It accepts at most nine fractional digits without a Float intermediate. It does not infer a schema or write to a database. PR CI and release workflows passed; reproducible Linux and Windows artifacts, checksums, and SPDX SBOMs were published. Downloaded archives and checksum sidecars were verified, and the Linux executable reported `zelyra 1.2.38`.

### ✅ [x] 1.2.39 — explicit CSV Date and Time conversion (released)

Released as [`v1.2.39`](https://github.com/sf1976/zelyra/releases/tag/v1.2.39). The shared pure runtime adds typed `parse_date` and `parse_time` Results for the canonical, locale-independent forms `YYYY-MM-DD` and `HH:MM:SS`. The reusable CSV importer returns tagged `Date` and `Time` values and identifies invalid input by row and target column. Full PR CI and reproducible Linux/Windows release workflows passed. Published archives, checksum sidecars, and executable version were verified. This is not timezone-aware timestamp parsing, schema inference, or transactional database import; see the release notes for exact test evidence and artifact hashes.

### 🧪 [~] 1.2.40 — tenant-safe imported public-token workflow

The Laravel importer now generates the verified unsubscribe route from the
real tenant-scoped `csv_mailer_suppressions` table using a constrained
`public_token` form primitive. The compiler requires a globally unique
`String(64)` hash, a scoped table, nullable `Timestamp?`, one route capture,
and a confirmation-only action with no caller SQL or handler. Runtime hashes
the bearer token, resolves one record, and updates only its primary and tenant
keys in a transaction; CSRF is required, token responses are `no-store`, and
repeat requests preserve the first timestamp. The current-project scaffold
check and disposable MariaDB/HTTP E2E pass, including invalid-token, invalid
CSRF, idempotency, and second-tenant isolation checks. Generated success
components carry explicit module dependencies. PR #176 was merged as
`6fc61c31`; its GitHub CI passed. The v1.2.40 release tag points to merge
`4d5a58ab`; the published release now includes Linux and Windows archives,
checksums, and SPDX SBOMs. The latest published stable release is [v1.2.45](https://github.com/sf1976/zelyra/releases/tag/v1.2.45).
This imports one specifically recognized workflow, not the Laravel website or
all 2,274 findings.

### ✅ [x] 1.2.41 — literal Laravel public-file routes (released)

The importer recognizes a deliberately narrow route shape: an ungrouped,
middleware-free `GET` closure whose only statement returns
`response()->file(public_path('<literal path>'))`, where the route path exactly
matches that file under `public/`. If the existing bounded, symlink-safe asset
copy succeeds, the generated scaffold serves the same-origin path using
Zelyra's existing static-file server and records the mapping in
`STATIC_ASSET_ROUTES.json`. The real `/opt/siedelmann-laravel/app` acceptance
check verifies `/favicon.ico` was copied byte-for-byte and the generated
scaffold passes `zelyra check`. This does not translate dynamic responses,
middleware, route groups, PHP logic, or arbitrary controller routes. It is a
small route-import slice, not Laravel compatibility.
PR #177 passed full GitHub CI; PR #179 passed full release CI and PR #180
fixed the release workflow's 21,000-character input limit, then passed CI and
reproducible Linux/Windows artifact builds. Release v1.2.41 was published
with checksum sidecars, SPDX SBOMs, and attestations. Downloaded Linux and
Windows archives and binaries passed SHA-256 verification. Tag-triggered workspace CI passed on run #39693042950. This remains a narrow static file-route
import, not general Laravel compatibility.

### ✅ [x] 1.2.42 — source-resolved Laravel view dependencies

`VIEW_LINKS.json` now resolves literal Blade `@extends`, `@include`,
`@includeIf`, `@includeWhen`, `@each`, and local anonymous `@component`
references against the scanned `resources/views` inventory. Anonymous
components use Blade's `components/` view directory; class-based or package
components without a local template remain unresolved. It emits deterministic dependency edges
with original source spans, lists unresolved literal references, and detects
composition cycles iteratively. `VIEW_LAYOUTS.md` presents resolved edges,
unresolved references, and cycles in a reviewable report. The acceptance-project check resolves the
shared `app.layouts.app` edge and currently sees 231 dependencies, no
unresolved references, and no cycles across the scanned views. This is an
analysis graph only: it does not translate Blade layout or fragment behavior,
wire page routes, or claim the site has been imported. Focused Rust tests, the
source-only check against `/opt/siedelmann-laravel/app`, and full GitHub PR CI
passed. Linux and Windows release archives and SBOMs were built and verified
in the PR release workflow. Release v1.2.42 is published with verified Linux
and Windows archives, SHA-256 sidecars, SPDX SBOMs, and attestations.
Tag-triggered GitHub CI run #39705431062 passed.

### ✅ [x] 1.2.43 — route wiring for translated static Blade views (released)

The importer emits a native Zelyra `page` for a translated static view only
when the source has one ungrouped, middleware-free literal `GET` closure whose
sole statement returns that exact literal view. It binds the page to the
generated shared layout or public shell, rejects route-path collisions and
ambiguous duplicate paths, and records route-to-view wiring in
`GENERATION_SELECTION.json`, `VIEW_TRANSLATIONS.json`, and
`SOURCE_FILE_PLAN.json`. Synthetic scaffold generation passes `zelyra check`.
The real `/opt/siedelmann-laravel/app` inventory and generated scaffold pass,
but no page in that project currently matches this narrow shape. Dynamic
layouts, Blade expressions, controllers, and protected routes remain manual;
this is not a general Blade importer. Synthetic route tests, the real-project
check, release metadata/readiness checks, and full GitHub CI on the merge commit
passed. Release v1.2.43 published verified Linux and Windows artifacts,
SHA-256 sidecars, SPDX SBOMs, and attestations; the downloaded Linux archive
checksum and contents were verified.

## Active architecture milestones (1.1.5 through 1.3.0)

These milestones are in progress and unreleased. Items with `[~]` are partially implemented; open subgoals remain explicit. Entries for released versions remain historical evidence.

### 🗺️ [ ] Zelyra 1.1.5 — backend-independent modules and packages

- [~] **Local package import slice:** Existing `import "path.zyl" as alias` remains compatible; experimental `import "pkg:name" as alias` resolves the declared local package entry by dependency key, which may differ from the package identity, and uses existing `pub`, type, cycle, and capability checks. Package entries and internal source imports resolve within their package root and reject `.git/` and `target/`, which are deliberately omitted from package checksums. A generated bundle marks its source closure complete only after an empty unresolved-reference inventory and a successful compiler check; this does not mark deployment complete. A transitive three-source local package example also passes package locking, project linking, MIR verification, and AST/MIR result comparison for pure cross-package record construction and a field read; MIR remains experimental and is not selected by CLI execution.
- [~] **Signed source artifact and static registry foundation — unreleased:** `zelyra package keygen`, `sign`, `verify`, and `trust add|list|remove` use Ed25519 and an explicit project trust file. Versioned source artifacts bind publisher, exact identity/version, compatibility manifest, normalized digest, and compiler-checked source, with limits of 32 MiB and 4,096 files; package-local dependencies are supported only when their full source closure is contained under the package root; separately published transitive dependencies are implemented in the unreleased 1.2.7 worktree. `zelyra package registry build <dir>` creates a deterministic static index, and `package search` displays index metadata as untrusted discovery data. `zelyra package add <index-url> <name> <exact-version> --as <alias>` downloads one exact trusted artifact over HTTPS (loopback HTTP for tests), checks the index and signature, installs without overwrite, records registry/publisher/key/digest provenance in `zelyra.lock`, compiler-validates the tentative project, and rolls back a failed manifest/lock/project update. Bundles relocate cache-backed package roots to portable `packages/<name>/<version>` paths while retaining source provenance. `package update` changes one alias to an exact release or accepts `--plan <file.toml>` for up to 128 aliases. A plan pins every package/version, verifies all artifacts before switching, preserves each publisher key, caps downloads at 256 MiB and five minutes, validates the complete project, and rolls back reported failures. Its integration test covers two aliases, duplicate-alias rejection, an untrusted publisher, digest rejection before commit, compiler rejection after staging, manifest/lock rollback, and a successful offline-locked update. `package remove` validates and rolls back project metadata changes; `package cache clean` previews unused versions and `--apply` removes only lock-unreferenced cache roots after stale-lock and symlink checks. Docker bundles now reject a selected closure without a routable web declaration instead of emitting a `serve` application that fails at startup. Ordinary application-page module settings and integration packages remain open; this is not a completed package ecosystem.
- [x] **Offline package scaffolding:** `zelyra module init <directory> --name <package-name> [--version <semver>]` creates a small, compiler-checkable local package, pins its CLI compatibility to the current minor line, starts with no declared effects, and refuses existing targets. The end-to-end integration test locks, checks, and runs the generated package and verifies invalid names, repeated version flags, and overwrite attempts are rejected.
- [~] Typed public functions/records/enums/generics, exports, dependency graphs, cycle/visibility diagnostics, and capability propagation through imports are implemented and tested. Optional `[package].effects` ceilings reject function effects outside a package's declared set; they do not grant application runtime capabilities.
- [~] **Reusable application modules and web configuration:** `zelyra module list` now shows the loaded module graph, public exports, local package identity/version/checksum, dependency aliases, and declared effect ceilings in deterministic human or JSON output. It never grants runtime capabilities or includes secrets. Login/authentication, import, export, reporting, and similar business workflows should be versioned Zelyra modules reused across projects, not Laravel-specific copies. Packages expose typed settings-schema metadata through `zelyra module list`; required/default/type consistency is checked, secret defaults are prohibited, and values are never included. Non-secret values and environment references for secrets can be persisted in `zelyra.settings.toml`; environment secrets are converted and validated according to their declared scalar type without emitting variable names or values. Invalid, empty, or oversized values are rejected before execution; intermediate values are zeroized. `zelyra module settings check` validates types, required fields, defaults, and secret availability without emitting values. JSON output explicitly includes whether each setting is required. `zelyra run` and `zelyra serve` refuse to start with missing or invalid required values without disclosing secret names. Package code can read its own declared values using `module_setting<T>("name")`: literal names and exact schema types are checked statically, runtime values are scoped by source/package and redacted in Debug output. This access is integrated with AST, MIR, and bytecode; this does not establish complete parity of the experimental backends. Zelyra Studio now provides a protected local editor for typed package values with revision checks, atomic writes, and rollback on invalid configuration; existing secret values and environment-variable names are neither read nor displayed. When package settings and an auth `admin_permission` are configured, `zelyra serve` also exposes the schema-backed `/__zelyra/module-settings` page, protected by that permission, same-origin CSRF checks, server-side schema validation, and revision checks. It never displays stored secret values or environment-variable references; changes apply to new runs and require a server restart. Missing required settings must be provisioned before `serve` starts, using Studio or the CLI. Secure secret management beyond process environment variables and general-purpose capability-aware settings forms remain open. No UI grants capabilities implicitly. Local package reuse and a CLI inventory alone do not fulfill this goal.
- [~] **Business data exchange modules:** Reusable local `csv_export` and pure `csv_import` packages are included in `examples/business_modules`. Export provides deterministic UTF-8 encoding and root-checked file output under an explicit `FileSystem` effect; import decodes bounded input, requires non-empty headers, rejects rows with mismatched column counts, previews at most 100 data rows, and maps uniquely named source columns to explicit target columns. Explicit String/Int/Bool/Decimal/Date/Time mappings return tagged values and report row/target-column errors; Decimal is exact base 10 (up to nine fractional digits), while Date and Time accept only `YYYY-MM-DD` and `HH:MM:SS`. CLI integration tests cover these conversions on AST, MIR, and Bytecode. CSV documents are bounded to 16 MiB and processed in memory. A preview UI, transactional database apply, ODBC import, PDF printing, Excel-compatible export, and wider backend compatibility remain open. The importer does not infer types from database schemas; this does not complete the business-data exchange goal.
- [~] **Runnable modular deployment evidence:** `examples/customer_orders_modules` has been checked and exported as a standalone Docker source application. The generated-project Docker E2E also ran the multi-module customer/order workflow and separately exported and started the customer and inventory modules against an isolated MariaDB test service. This verifies the exercised paths only; the bundle manifest correctly keeps `complete_deployment: false`, and other backends and application configurations remain unverified. A package-backed example composes the root app, a billing package, and a separate storage/database package. Its runtime now uses `sql_decode` before treating SQL rows as an array. An optional isolated-MariaDB integration case bootstraps a uniquely named database and executes the root → billing → storage call; it passes and cleans up. A Docker image built from the current local source snapshot also runs this call against the disposable MariaDB and prints `0`. The Dockerfile now runs `zelyra check main.zyl` with its pinned compiler during image construction. A negative Docker build using the older `e33e101` pin fails there with `E-MOD-001` for `pkg:storage`, so an incompatible pin cannot produce an image. A package-aware published compiler pin still needs validation. A Compose smoke with commit `bfc177655edae4e175014bff1aa0baedcc63b192` built and started the package-backed web bundle; `GET /` returned the rendered page. Docker bundles without pages, forms, CRUD, API, or auth routes are now rejected before writing. The generated bundle still advertises `complete_deployment: false`, and resource-specific HTTP behavior and published-image compatibility remain open. Revalidated on 2026-10-17 with `tests/generated-project-docker-e2e.sh`, a local CLI built from this worktree, Compose test ports 28081–28084 and 23309, and the full module compiler pin `84c1d4e2a0f9f7b968d91dfd51a121a2cf2ad1c1`. The run passed generated-app setup/recovery/CRUD, the multi-module business workflow, and separate build/start/HTTP and permission checks for the customer and inventory exports. Only test-owned containers, networks, volumes and temporary files were removed; unrelated running containers were left untouched. This is evidence for those source-module and MariaDB paths, not general package/backend or deployment parity.
- [~] Versioned Rust HostServices API v7 is connected to the AST interpreter for clock, environment, randomness, console, HTTP, mail, processes, filesystem, and database ([current contract](runtime-host-services.en.md)). MIR and bytecode now use the same provider for their implemented slices. Bytecode v24 supports local mutability metadata and inline and stored capturing lambdas with typed capture layouts, plus static and dynamic named function-value `map`/`filter`/`find`/`reduce` lowering and direct calls through typed named function values held in locals with capability checks in addition to enum payload construction and MIR-lowered match statements/expressions, and `now()`/Clock, `env(name)`/Environment, and `read_console(prompt)`/Console and `random_int`/`uuid_v4`/Random, plus the complete implemented root-checked FileSystem set: `read_text`/`read_text_result`, `file_exists`/`dir_exists`, `file_size`, `list_dir`, `write_text`/`write_text_result`, `write_text_new_result`, `atomic_write_text_result`, `append_text_result`, `delete_file`/`delete_file_result`, `copy_file_new_result`, and `rename_file_result`; all use the injected host and configured filesystem policy. Bytecode also supports allowlisted `run_process` through the injected host; artifact capabilities are verified and execution requires explicit grants, while `execute` defaults to no grants. Bytecode supports `run_process`, `http_get`, `http_request`, `http_json`, and `http_result` in addition to the listed Clock, Environment, Console, Random, and FileSystem calls; `mail_deliver` also uses the injected host after explicit `Email` grant and shared SMTP/network policy validation; tests use a fake transport. Bytecode v21 executes checked SQL and `mail_queue` operations with optional PDF attachments in one injected transaction batch; referenced views are embedded and use the shared bounded text renderer. `Email` and `Database(write)` are preflighted before message fields are evaluated. Other transaction effects remain unsupported. MIR has broader but still partial coverage. SQL, network, and mail policy checks remain in the runtime before calls. This API is not a stable native plugin ABI.
- [ ] Support pure Zelyra packages first. Design a safe, explicit extension mechanism for Rust-hosted integrations; do not expose Rust's unstable native ABI as a public plugin contract. Consider versioned host APIs and later a stable C ABI or component model if dynamic loading is justified.
- [ ] Preserve compile-time SQL checks, contract semantics, explicit effects, sandboxing, and human approval for destructive operations. Modules must not bypass security through native entry points.
- [ ] Prove extensibility with a reference database-driver adapter and a read-only banking integration design (FinTS/HBCI and EBICS), including explicit authorization, secret isolation, audit, and mock-based tests. Do not claim universal banking support without provider-specific interoperability tests.
- [ ] Document package publishing/trust policy, dependency and supply-chain security, compatibility rules, CLI/Studio integration, diagnostics, positive and negative tests, and runnable examples.
- [ ] Release gate: no 1.1.5 completion claim without passing compatibility, capability-denial, dependency, offline/reproducibility, and integration tests.

### ✅ [x] Business CRUD findings from the 1.2.30 review

The five findings were completed in published releases 1.2.31 and 1.2.32.

| Finding | Delivered result | Remaining limit |
| --- | --- | --- |
| Reusable sequential document numbers | 1.2.31 provides declarative `auto_sequence`, transactional allocation, tenant/year scope, forged-value protection, and a source-mapped SQLite rejection (`E-DB-001`). | Numbering is intentionally not gapless. |
| Tenant scope for number allocation | 1.2.31 applies the verified tenant to both legacy invoice-number checks and generic sequence allocation. Database CI covers MariaDB, MySQL, and PostgreSQL. | None for the reported finding. |
| Server-computed fields | 1.2.32 recomputes typed values for generated CRUD and validated API POST/PUT/PATCH, rejects forged writes, checks dependencies, and validates Decimal precision/rounding. Partial PATCH merges omitted inputs from the existing tenant-scoped row before validation. | AST/MIR/Bytecode parity remains part of the 1.3.0 gate. |
| Localized master-detail labels | 1.2.32 resolves escaped locale tokens in child-collection legends; fallback/project catalogs and invoice-tutorial locale references are covered. | None for the reported finding. |
| CRUD attachments | 1.2.32 adds bounded `FileRef` policies, generated upload controls, private storage, and permission/tenant-checked downloads. MariaDB and headless Chromium E2E cover upload, download, MIME, redaction, and cross-tenant denial. | Separate DB/file backups are required; no single crash-atomic snapshot is provided. |

Both releases passed their release gates and are published. This summary does
not claim crash-atomic combined backups or full AST/MIR/Bytecode parity. See the
[business CRUD completion plan](release-plans/1.2.31-1.2.32-business-crud.en.md).

### ✅ [x] Zelyra 1.2.33 — experimental backend safety checks (released)

Released as [`v1.2.33`](https://github.com/sf1976/zelyra/releases/tag/v1.2.33).
The release aligns source-level `--max-steps` accounting for the supported
AST, MIR, and bytecode execution slices while keeping the VM instruction cap.
Differential coverage compares one transaction containing a SQL audit insert
and one queued PDF email across AST, MIR, and encoded/decoded bytecode. This is
a bounded test scope, not general backend, transaction, rollback, or host
effect parity. AST remains the default; MIR and bytecode remain explicit
experimental opt-ins. Linux and Windows archives, checksums, SPDX SBOMs, and
attestations were published; downloaded release assets passed SHA-256 checks.

### 🗺️ [ ] Zelyra 1.3.0 — typed MIR and experimental Bytecode VM

AST interpreter scopes, path/host built-ins, and filesystem metadata/I/O have
been modularized incrementally. Native SQL row decoding is now shared by AST,
MIR, and bytecode. Table-derived `Invoice[]` projections travel as separate
SQL metadata through MIR and bytecode serialization. The `examples/business_modules`
path runs on MariaDB in all three backends. This is not complete backend
semantic parity.

- [~] **Typed MIR and experimental execution slice:** `zelyra-runtime` exposes source-mapped inferred types only after a successful full-program type check. `zelyra-mir` builds and verifies explicit basic blocks for `if`, `while`, `loop`, `for`, `match`, `break`, `continue`, and `return`, and structurally lowers expressions into typed MIR nodes with child IDs and source spans. Its verifier checks CFG dominators, branch and invariant types, signatures, typed assignments, and array-index/tuple updates (`E-MIR-VERIFY-002`). The experimental MIR interpreter executes verified control flow, user-function calls, records, fields and checked copy updates, arrays and indexes, opt-in mutable array updates, tuple construction, indexing and destructuring, collection/range loops, enum payload construction, lambda callbacks with lexical captures in `map`/`filter`/`find`/`reduce`, and stored capturing lambdas that can be passed, returned, and invoked within a MIR execution, and expression and statement matches with guards for a differential-tested subset of scalar semantics. It includes pure implementations for `Some`, `None`, `Ok`, `Err`, `len`, `append`, `contains`, `range`, `to_string`, Unicode text operations (`text_contains`, `text_trim`, `text_chars`, case conversion, prefix/suffix checks, replacement, and split), and `parse_int`/`parse_float` with Result errors. It also implements `abs`, `min`, `max`, `clamp`, `sqrt`, `pow`, `floor`, `ceil`, `round`, and the `decimal` constructor, the array built-ins `sort`, `sort_desc`, `reverse`, `slice`, `concat`, and `join`, and the set built-ins `set`, `set_add`, and `set_remove`. Date built-ins include `date_add_days`, `date_diff_days`, their Result-returning variants, and the Option/Result/Date predicates `is_ok`, `is_err`, `is_some`, `is_none`, `is_before`, and `is_after`. Step and call-depth limits are enforced on a bounded runtime thread stack; tests compare supported executions to the AST interpreter. Clock, environment, random, console, process, filesystem, HTTP, simple SQL query execution, and `mail_deliver` use injected HostServices; capability declarations, optional project grants, and the relevant process, filesystem-root, network, and database policies are checked before provider access. HTTP policy and response validation, SQL parameter conversion, and database schema/storage validation use shared AST runtime helpers. MIR's SQL slice captures parameter LocalIds during HIR resolution, binds those values through the shared placeholder scanner, validates schema/storage once per execution, and routes queries through the host. SQL transaction blocks lower to a verified MIR transaction node and execute through one injected `execute_database_batch(..., true)` call. The supported body contains direct SQL expressions, SQL let-statements, and standalone `mail_queue` calls with optional PDF attachments; PDF bytes use the same runtime view renderer as AST and the shared outbox validator. SQL retains HIR-resolved parameter LocalIds, runtime capability checks, and shared database storage validation. Differential fake-host tests compare SQL batches, outbox inserts with and without PDF attachments, typed SQL lets, provider failures, missing database context, denied grants, and invalid MIR references. Parallel `await` bindings now execute in scoped MIR worker threads with snapshot inputs, join-before-binding behavior, shared step accounting, and the same capability/policy host checks. Other transaction contents remain fail-closed. A transitive local `pkg:` module graph now loads through the project linker, lowers to verified MIR and bytecode, and executes with the AST-equivalent result in both backend tests and a CLI `--backend bytecode` integration test. An injected-host differential test also verifies imported `Console` access with a grant and zero provider calls when denied. The exercised paths remain experimental; the structural MIR interpreter is distinct from bytecode. `zelyra run --backend mir` now opts into MIR for its supported subset, while AST remains the default and `--backend ast` explicitly selects it. MIR rejects unsupported operations and defaults to a 100,000-step budget when none is configured. The versioned bytecode v29 slice is selectable only through the experimental opt-in `zelyra run --backend bytecode`; AST remains the default and unsupported programs fail closed. MIR and bytecode now execute stored capturing lambdas within the same program run; bytecode v22 encodes typed capture layouts and enforces capture types and capability ceilings. Snapshot closure captures now match static mutability rules: lambdas may read captured mutable bindings but writes through captures are rejected by the type checker; shared mutable capture cells remain open. Full closure/backend parity remains open. Complete built-in semantics, effect inference, optimizations, broad differential coverage, and default backend selection remain open; Bytecode v20 supports verified parallel `await` branches with snapshot captures and a shared step budget; a shared four-branch maximum is checked by the type checker, MIR and bytecode verifiers, and each runtime before workers start; the experimental CLI opt-in does not establish feature parity. Bytecode v24 currently captures `print` output through success and runtime errors, supports inline-lambda plus static and dynamic named function-value `map`/`filter`/`find`/`reduce` lowering and direct calls through typed named function values held in locals, type-checked record copy updates, enum payload construction, and MIR-lowered match statements, and supports injected HostServices for clock, environment, console, random, process, HTTP, mail delivery, and every currently implemented filesystem operation (`read_text`, `read_text_result`, `file_exists`, `dir_exists`, `file_size`, `list_dir`, `write_text`, `write_text_result`, `write_text_new_result`, `atomic_write_text_result`, `append_text_result`, `delete_file`, `delete_file_result`, `copy_file_new_result`, and `rename_file_result`), with serialized declarations, explicit grants, and configured filesystem-root validation; a verified preflight authorizes each host call before argument evaluation. A bounded deterministic bytecode v22 encoder/decoder is implemented for this supported subset; lowering now lives in `mir/src/bytecode/compiler.rs` and its differential/verifier suite in `mir/src/bytecode/tests.rs`, while `mir/src/bytecode.rs` retains the shared instruction model, verifier, and VM. This is an internal organization change with no intended API or language-semantic change. Persistent caching remains open. MIR and bytecode execute function preconditions and postconditions at runtime, but do not prove them. Runtime HostServices API v7 abstracts clock, environment, randomness, processes, filesystem, database access, console input, HTTP transport, and mail delivery. See the [1.1.5–1.3.0 work log](release-plans/1.1.5-to-1.3.0-progress.en.md).
- [~] **Execution model audit:** The AST reference backend in `runtime/src/ast_interpreter.rs` and its evaluation modules recursively evaluates typed AST expressions/statements; public execution APIs and interpreter initialization live in `runtime/src/execution_api.rs`. It enforces bounded steps/call depth, runtime contracts, and injected HostServices with capability and resource policies. MIR lowers checked HIR to verified source-mapped CFG and executes a tested subset; bytecode v29 uses an iterative frame stack and a verified bounded artifact format; v28 serializes typed property metadata for embedded views. Shared operator, pure-builtin, and atomic step-budget implementations reduce semantic duplication. Runtime values (`Value`, `FunctionValue`, `SqlRowsMetadata`, `ClassObjectRef`) and map normalization now live in `runtime/src/value.rs`; filesystem, network, process, mail, and aggregate runtime policies live in `runtime/src/policies.rs`. Existing public re-exports remain unchanged. AST evaluation components now live in `runtime/src/builtin_evaluation.rs`, `runtime/src/call_evaluation.rs`, `runtime/src/expression_evaluation.rs`, `runtime/src/statement_execution.rs`, `runtime/src/json_codec.rs`, `runtime/src/host_effects.rs`, `runtime/src/host_builtins.rs`, `runtime/src/filesystem_metadata_builtins.rs`, `runtime/src/function_execution.rs`, `runtime/src/environment.rs`, and `runtime/src/path_builtins.rs` under the internal `ast_interpreter` namespace. `Environment::with_scope` centralizes cleanup of block, loop, match, and lambda scopes even when runtime errors return; pure path helpers, filesystem metadata operations, and clock/environment/random/console host built-ins are split out of the large builtin dispatcher into focused interpreter components. Shared capability analysis and static type checking live separately in `runtime/src/capabilities.rs` and `runtime/src/type_checker.rs`; both retain shared language semantics for AST, MIR, and CLI. The formal contract verifier is isolated in `runtime/src/verifier.rs`; this is a structural change with no intended language-semantic or API change. Further decomposition and full backend parity remain open. AST, MIR, and bytecode now share overflow and over-limit attempt accounting, including parallel branches; the first over-limit attempt is counted and later concurrent failures cannot inflate the counter. The number of charged operations remains backend-specific. A coverage-guided fuzzer now targets the bounded bytecode decoder and accepted-artifact encode/decode round trips. One real 15-second run on this host processed 783,917 inputs without a crash. A second 10-second run started from a valid artifact generated from `fn main() -> Int { return 7 }`, exercising the accepted encode/decode path as well. These are bounded runs, not a broad security proof. AST remains the complete reference and default. Full AST/HIR/SQL/effect/closure/concurrency parity, bytecode policy surfaces for unsupported effects, broad property/fuzz coverage, and reproducible performance benchmarks remain open; see the execution audit in the 1.1.5–1.3.0 work log.
- [~] **Bytecode mail delivery:** Bytecode v19 supports `mail_deliver(event_id, payload_json)` through the shared HostServices mail path. Its verifier enforces arity, `Result<Unit, String>`, `Email` declaration, and preflight before argument evaluation; execution also requires an explicit grant and the common SMTP/network policies. AST/bytecode differential tests use fake transports. Bytecode v24 supports checked SQL and `mail_queue` operations with optional PDF attachments in one transaction batch. The binary artifact carries referenced local views, and `render_pdf` uses the same bounded, text-oriented renderer as AST and MIR. The VM queues messages only; it does not send them. Other transaction effects remain unsupported, and static SQL expressions require an explicit database context.
- [ ] **Complete MIR foundation:** Finish typed, validated MIR with source spans, explicit control flow, and verified effects as the common intermediate representation.
- [~] **Typed MIR foundation:** checked HIR lowers into source-mapped typed expressions and explicit CFG; lowering reuses the AST capability analyzer and reports capability violations as `E-MIR-EFFECT-001` before producing MIR. The verifier checks control-flow, signatures, locals, expression references, local mutability for assignments, array-index updates, and existing tuple/parallel targets, selected update invariants, capability declarations, static function-call edges, and calls through typed local function values (`E-MIR-EFFECT-001`). For indirect calls it validates the local function type, arity, argument types, result type, and required capabilities; runtime call entry rechecks the caller's declared capability ceiling. Direct built-in and SQL effects are also checked through the shared AST capability mapping. MIR and bytecode now execute stored capturing lambdas within the same program run. Bytecode v24 encodes typed capture layouts, enforces capture types and capability ceilings, and rejects writes to snapshot captures; format v25 also serializes local mutability and exact initialization sites, rejecting later writes to immutable locals; full closure/backend parity and broader MIR coverage remain open.
- [~] **MIR scalar constant folding:** The explicit `optimize_scalar_constants` API folds verified `Int`, `UInt`, `Float`, `Bool`, and `Char` unary, binary, and binary-chain expressions through shared AST/VM operator helpers. It leaves calls and other nonliteral/effectful operands untouched, preserves runtime failures and their spans, and verifies MIR before and after transformation. An explicit `zelyra run --backend mir --optimize-mir` opt-in invokes this pass; ordinary `run` and unoptimized MIR remain unchanged. The step budget counts executed MIR steps after optimization; a differential test confirms the optimized sample consumes fewer steps. Tests also compare AST and optimized MIR results, division-by-zero diagnostics, observable function output, and CLI rejection of incompatible backends. Broader optimization passes remain open.
- [~] **Bytecode v29 execution slice:** format v29 serializes typed view properties (name, type, and source span) for embedded view definitions; this preserves checked property metadata without adding VM instructions. The supported execution slice in `mir/src/bytecode.rs` compiles a reachable call closure over the supported scalar and aggregate subset from verified MIR into a deterministic versioned binary format and executes it with an iterative frame stack, source spans, explicit source-step budget markers, a separate VM operation ceiling, and stack/control-flow/call-arity verification. Bounded encode/decode APIs structurally verify artifacts and reject malformed input. AST, MIR, and bytecode delegate value-level unary/binary operators and shared pure built-ins for conversions and Unicode text operations including `text_contains`, `text_trim`, `text_chars`, `text_to_lower`, `text_to_upper`, `text_ucfirst`, `text_starts_with`, `text_ends_with`, `text_replace`, `text_split`, `text_index_of`, `text_repeat`, `text_is_empty`, `text_capitalize`, `text_trim_start`, `text_trim_end`, `text_is_blank`, `text_substring`, `parse_bool`, `text_replace_result`, `text_split_result`, `text_pad_left`, and `text_pad_right`—to shared runtime helpers; the bytecode compiler still applies its documented supported-type subset. Enum payloads and MIR-lowered match statements/expressions with guards have encode/decode differential coverage. Differential tests cover arithmetic, branches, short-circuit logic, scalar `while`/`loop` control with `break` and `continue`, single-binding integer `range` loops (including descending and empty ranges), array/set iteration with tuple destructuring, array/tuple construction and indexing, array concatenation, Decimal arithmetic, Duration addition/subtraction, temporal ordering, mutable array updates including `push_mut`/`pop_mut`, structural Array/Tuple/Option/Result equality, new/existing tuple assignment, typed generic record construction, record spread/copy-with-update including generic type arguments, field reads and Array<Record> iteration, typed Map literals/lookup with duplicate-key semantics, inline-lambda `map`/`filter`/`find`/`reduce` with lexical capture and encode/decode AST/MIR parity, function pre/postcondition and loop-invariant execution (including break, continue, returns, and nested returns), shared pure built-ins, budget failures, malformed tuple rejection, fail-closed unsupported effects, explicitly granted Clock/Environment/Console/Random/FileSystem/Process host calls plus `http_get` and `http_request`, with verified preflight before argument evaluation, and SQL expressions and SQL transaction batches revalidated against the checked schema and actual parameter types before database host calls; no-attachment outbox operations are capability-preflighted and batched without sending email. See the [bytecode guide](bytecode.en.md). Persistent caching, signatures, effect inference, mixed transaction effects, full language support, broad differential coverage, and default selection of the bytecode backend remain open; PDF-attachment `mail_queue` batches now have differential coverage for two messages and an injected host failure. The experimental CLI opt-in does not establish feature parity. Trusted runtime policy must remain authoritative.
- [~] Share runtime semantics and host services between the reference AST interpreter and VM. Pure standard-library operations and value-level unary/binary operators now use shared runtime dispatch across AST, MIR, and bytecode execution. Bytecode compilation still restricts operators to its documented subset; broader helpers do not silently expand the accepted bytecode format. Host services and selected SQL/policy helpers are also shared. Differential AST/MIR/decoded-bytecode tests cover a SQL audit insert and two PDF-attachment `mail_queue` writes in one transaction batch. They compare transaction mode, query order, and serialized parameters, and verify that a failure from the injected database host is reported identically by all three backends. A disposable MariaDB 11.4.13 rollback E2E passed across AST, MIR, and Bytecode locally and in GitHub CI (PR #193). Other transaction effects and complete capability/effect handling, contracts, broader error behavior, resource accounting, and module APIs still need a systematic parity pass.
- [~] **AST runtime construction shared:** Program execution and direct function execution use one interpreter constructor. HostServices, capability grants, and filesystem/network/process/mail/package policies are grouped in an internal `ExecutionContext`; parallel AST workers clone this context as one unit instead of reconstructing each security field independently. Immutable functions, record definitions, enum definitions, and view ASTs are borrowed from the program into a shared `Arc<ProgramContext>`; names and scoped-table metadata are indexed once, so workers do not clone those declaration trees. Type aliases and derived SQL projection metadata remain indexed runtime data. Runtime type-alias expansion is precomputed once per program context rather than rebuilding and cloning the alias map for each value check. Database transaction handles remain separately scoped so borrowed request transactions are not copied into workers. This is a structural change with no language-semantic or public API change; broader backend parity and iterative AST evaluation remain open.
- [~] **Shared interpreter resource limits:** AST and MIR now use the same helper for the default and hard-capped call depth and for calculating bounded worker-stack allocation; MIR parallel branches use the same stack policy. This removes backend-local cap literals but does not make the recursive interpreters iterative.
- [~] **Structured AST type checker:** Control-flow/match-exhaustiveness analysis lives in `runtime/src/type_checker/flow.rs`; type relations, generic inference, alias expansion, and type-annotation validation live in `runtime/src/type_checker/type_relations.rs`; binary operator checking lives in `runtime/src/type_checker/expression_operators.rs`; built-in, user-function, and constructor call checking lives in `runtime/src/type_checker/call_expressions.rs`. Return/fallthrough, loop, guard, operator, and call rules are unchanged by these structural splits. Runtime and phase-one tests pass. This is internal restructuring; further decomposition, flow diagnostics, and complete MIR/bytecode parity remain open.
- [~] Host-provided arguments to public function execution are now runtime-checked against resolved parameter and generic types in AST as well. AST, MIR, and bytecode share the mismatch diagnostic and parameter source span; a differential test verifies that, for example, an `Int` is rejected for `Customer`. Compiler-generated table validators preserve their checked database representation: relation keys and `Id` aliases use integer types in the private runtime bridge, including optional relations. This hardens the embedding boundary and does not claim full backend parity.
- [ ] Keep the AST interpreter selectable until the VM reaches complete supported-language compatibility. Add differential, property-based, fuzz, security, and regression tests.
- [~] Opt-in CLI execution is available for AST, MIR, and the supported bytecode subset. Studio Run now exposes an opt-in MIR/Bytecode choice for console programs, persists it locally, validates it server-side, and keeps web previews on AST. This is partial Studio integration; MIR/bytecode inspection, safe versioned caching, stable machine-readable diagnostics, full Studio integration, and backend parity remain open without changing the AST default.
- [~] A reproducible CPU benchmark compares mutable array updates across AST, MIR, and Bytecode; its method and three release runs are recorded in the [benchmark report](benchmarks/mutable-array-backends.en.md). I/O workloads, startup, memory, throughput, and compilation cost remain open.
- [~] A deterministic, bounded scalar differential corpus now generates 96 integer expressions and checks each result against an independent host-language oracle, AST, MIR, encoded/decoded Bytecode, and VM execution. This increases arithmetic regression coverage only; it does not establish full operator, error, resource, or language parity.
- [~] Checked `Int` arithmetic failures are compared across AST, MIR, and decoded Bytecode: add/subtract/multiply overflow, negation of `Int::MIN`, division/remainder by zero, and `Int::MIN / -1` or `% -1` preserve diagnostic messages and exact source spans. This covers these eight cases only; backend-specific step accounting and broader diagnostics remain open.
- [~] A deterministic boundary corpus checks add/subtract/multiply/divide/remainder across seven values around `i64::MIN`, zero, and `i64::MAX` against Rust checked-arithmetic results. Successful values and rejected-operation messages/spans are compared across AST, MIR, and decoded Bytecode; this is a bounded integer-operator slice, not general numeric or runtime parity.
- [~] A second boundary corpus checks UInt add/subtract/multiply/divide/remainder across zero, small values, and `u64::MAX` boundaries against Rust checked arithmetic. AST, MIR, and decoded Bytecode must agree on successful values, error messages, and exact spans. UInt underflow is kept distinct from overflow; this adds bounded unsigned-integer evidence only.
- [~] A Decimal boundary corpus compares add/subtract/multiply/divide/remainder across AST, MIR, and encoded-then-decoded Bytecode. It checks ordinary fixed-point values, `i128` addition/subtraction/multiplication overflow, division by zero, and exact error messages/source spans. This is targeted Decimal operator evidence only; it does not establish scale/formatting or general numeric parity.
- [~] Configured recursion-depth limits are compared across AST, MIR, and decoded Bytecode: the same recursive function succeeds at depth 24 with limit 40 and fails at limit 20 with the same call-site source span. This verifies the tested depth boundary, not complete stack-resource parity.
- [~] **Common source-level step budget:** MIR now charges source-level statements and loop iterations, and Bytecode v27 embeds source-step spans on the following instruction where possible and uses a local serial counter, avoiding standalone `Step` dispatch in the common case. Differential tests sweep budgets 0–63 over a while loop, 0–95 through function calls/contracts, 0–127 over collection loops, match/if expressions including a bound guarded match arm, and 0–128 for `break`/`continue`. SQL-only transaction batches are checked at 0–63. Parallel `await` workers run unequal 40- and 80-iteration loops under budgets 0–300; a built CLI sweep also checks recursive and parallel programs across all three backends. Tested results, success/failure boundaries, diagnostics, and source spans match, and no database batch starts after budget exhaustion. Bytecode keeps a separate 10,000,000-op execution ceiling for malformed or hand-built artifacts. Mixed-effect transactions, parallel host effects, and all remaining source constructs still need coverage; the default-backend gate is not met. See the [progress log](release-plans/1.1.5-to-1.3.0-progress.en.md). The v27 instruction-step fusion and serial local counter reduced the measured v1.2.28-relative slowdown from 25.8% to 12.7% on that mutable-array workload; the remaining difference and other workloads need measurement before backend-default consideration.
- [~] **Host-effect and transaction parity:** Differential tests cover two parallel awaited `http_get` calls and a SQL audit insert combined with a rendered-PDF outbox write across AST, MIR, and encoded/decoded Bytecode. Parallel HTTP preserves branch binding and rejects missing `Network` grants or disallowed hosts before transport. For the PDF batch, a fake host verifies that all backends send one two-write transaction and produce the same injected database-error message and source span. This checks the batch boundary, not a real database rollback or external-side-effect rollback. Other host operations, timeout/cancellation, race behavior, and broader transaction parity remain open.
- [~] The zero-step source-span mismatch is closed, and source-step markers now align tested statement/loop budgets across AST, MIR, and decoded Bytecode. The budget parity scope and remaining gaps are recorded in the progress log; this is not full runtime parity.
- [ ] **1.5.0 default-backend gate:** Promote the VM only after demonstrated
  feature parity, security checks, differential tests, documented limits,
  reproducible artifacts/upgrades, and measurable benefits on representative
  applications. Keep AST as the default until then.

### Cross-cutting business-platform extensions added to the 1.2.0–1.3.0 goal

These requirements come from the project owner's `/root/5erweiterungen.md` brief and are now part of the active objective. Existing foundations are partial; none of the rows below means the whole feature is complete. See the [detailed bilingual plan](release-plans/1.3.0-business-platform-extensions.en.md).

The AST implementation remains the reference, but it is not sufficient by itself: every language or AST semantic added for these extensions must also be safely represented and differentially checked in MIR and bytecode, or fail closed with a clear unsupported diagnostic in that backend.

- [~] **1.2.0–1.3.0 compiler-enforced tenancy and typed queries:** First scope slice: `table ... scoped by tenant_id: TenantId` is parsed and type-checked (`TenantId` must resolve nominally to `Id`; the column must be required). `zelyra check`, AST, MIR verifier/runtime, and bytecode verifier/VM reject raw SQL against these tables; bytecode v24 carries the metadata and checks it against the checked project schema at database execution. Authenticated tenant CRUD remains allowed only with the same scope column. Since 1.2.17, optional table relations are nullable foreign-key columns, and relations between tables with the same tenant identity use composite tenant/record foreign keys plus a unique `(tenant_id, id)` target key; incompatible tenant identity types and tenant-key `SET NULL` are rejected. The authorized tenant context, query HIR and safe scoped reads/writes are assigned to 1.2.8; final backend parity is a 1.3.0 gate. Do not claim automatic N+1 prevention without independent evidence.
- [~] **1.2.0–1.2.5 request/response and forms:** Existing `Request`, Page/Form/CRUD and CSRF paths are the foundation. Form `widget` values are finite and checked; `password` renders as a password input, and forms do not replay passwords or values from fields named with `password`, `token`, `secret`, or `hash` (`E-FORM-006` rejects invalid widgets). The 422 validation path preserves safe submitted values, escapes them, marks invalid fields, and has an integration test that also verifies secret redaction. A typed handler/middleware/response lifecycle and complete redirect/notice contract remain open; credentials and sensitive input must never be replayed.
- [x] **1.2.0–1.2.9 durable jobs and scheduler runtime:** Declarative
  `command`/`schedule` syntax, service lifecycle, and MariaDB-backed durable
  delivery are implemented. Only the installed active Linux systemd project
  service enqueues deterministic per-minute occurrences. A serial worker
  revalidates current source, renews leases, uses bounded retries/dead-letter
  handling, and reports jobs without payloads. `schedule status` reports the
  service state; `schedule jobs` reports durable occurrences. Manual `serve`
  does not run the scheduler. `[runtime].max_steps` limits evaluation steps;
  `[runtime].scheduler_job_timeout_seconds` bounds handler wall time (default
  300 seconds, range 1–86,400). Setup and service startup cancel pending,
  unleased jobs for removed declarations. No host cron is installed and
  foreign crontabs are untouched. Delivery is at-least-once; missed offline
  minutes are not backfilled, and exactly-once external effects are not
  promised.
- [~] **1.2.8–1.3.0 Wasm and sidecar bridge:** Versioned HostServices and local locked source packages exist. Sandboxed/versioned Wasm computation and explicitly launched, authenticated local sidecar RPC are assigned to 1.2.8, with cross-backend and release parity in 1.3.0. No stable Rust ABI, auto-download, or implicit capability grant. A local mock integration precedes any real provider claims.
- [ ] **Cross-backend release gate:** Query, tenant, request, and job semantics must match across AST, MIR, and bytecode or be rejected with explicit unsupported diagnostics. Add security, MariaDB integration, compatibility, offline, and adversarial tests. Do not claim 1.3.0 completion or production readiness until these gates and the detailed plan are satisfied.
- [~] **Studio import-aware completion:** Typing `alias::` after importing a Zelyra module automatically opens completion with that module's public symbols. Completion is limited to declared imports and ignores strings/comments; member completion for an already typed prefix continues to work. Browser E2E verifies public exports and hides private members. This is one context-aware editing step, not general next-block generation; broader compiler-guided next-step suggestions remain open.

### Additional enterprise extensions through 1.3.0

The six work packages from `/root/weitereerweiterungen.md` are now staged roadmap goals, not claims about implemented behavior. Dependencies, security boundaries, and acceptance steps are recorded in the [detailed plan](release-plans/1.3.0-business-platform-extensions.en.md).

- [ ] **1.1.5 — architecture contracts:** Define syntax and semantics for state machines, auditable/bitemporal tables, ledger, LiveUI, and bundled deployment. The deterministic checked JSON `zelyra reflect` slice is already implemented (`docs/reflect.en.md`); its schema evolution and remaining export formats need versioning rules. Design work alone does not count as implementation.
- [ ] **1.2.0 — safe foundations:** Prepare typed metadata and compiler diagnostics for managed transitions, audit tables, and ledger. Specify LiveUI protocol/session boundaries and bundle format, embedded assets, health endpoints, and explicit migration behavior. Live database schema inspection, Markdown/OpenAPI and richer semantic relations remain open.
- [ ] **1.2.8 and 1.3.0 — verified vertical slices:** Deliver tested, bounded state transitions with contracts/outbox, transactional ledger balancing, audit/history queries, versioned `reflect` exports, LiveUI, Wasm/sidecar integration, and deployment bundles. Each executable path must be covered by AST/MIR/bytecode or rejected fail-closed by unsupported backends; final parity and distribution gates belong to 1.3.0. Bitemporal `as_of` queries depend on Query HIR. Universal compliance, high-load, diff-latency, or zero-ops claims are not acceptance criteria without measurements and backend evidence.
- [ ] **Continue after 1.3.0 if gates remain open:** Full bitemporal history, production-wide LiveUI, portable static bundles, and additional `reflect` formats must not be declared complete merely because a version milestone has arrived.

**Shared safeguards:** Managed state writes and ledger postings are checked before commit and are atomic. Direct UPDATE/DELETE paths cannot bypass audit history; history DDL and `as_of` respect schema and database boundaries. LiveUI sessions, queues, and patches are bounded and isolated per session. `--auto-migrate` is opt-in and cannot open the application port before plan/policy checks succeed. `reflect` exports checked project metadata and does not claim immutability or completeness without evidence.

### Canonical project layout and architecture rules through 1.3.0

The requirements in `/root/struktur.md` are staged roadmap work. Its tree and
syntax examples are a target design, not evidence that the manifest fields,
autoloading, scheduler syntax, or `zelyra migrate-layout` already exist.
Verify the current parser, module resolution, project configuration, and
compatibility behavior before changing syntax. See the detailed
[project-layout plan](release-plans/1.3.0-project-layout.en.md).

- [x] **1.1.5 — Inventory and architecture contract:** Inventory project files,
  `zelyra.toml`, `use`/package resolution, `zelyra new`, build/bundle paths,
  and route/SQL/domain boundaries. Define `routes/`, `domain/`, `schema/`,
  `public/`, `assets/`, and `plugins/` responsibilities without implicitly migrating
  existing projects.
- [x] **1.2.0 — Opt-in profile and module foundation:** Implement a versioned,
  backward-compatible profile and explicit namespace resolution where they fit
  the existing module architecture. Let `zelyra new` create it as an explicit
  template. Avoid implicit autoloading until import graphs, ambiguity, and
  diagnostics are specified.
- [🧪] **1.3.0 — Checker and safe migration:** Add source-mapped architecture
  rules for route mutations, HTTP-independent domain code, and declared state
  machines. Initially, `migrate-layout --check` reports deterministic
  findings and suggestions only; writes require preview, conflict checks, and
  recovery. Accept bundles and starter projects only for supported
  assets/plugins. Projects without the opt-in profile remain in legacy mode.
- [ ] **After 1.3.0 if needed:** Automatic multi-file moves remain follow-up
  work until recovery and platform tests pass. The bounded Wasm/sidecar scope
  is assigned above; broader runtime support is not implied.

### ◻️ [?] Post-1.3.0 — optional native AOT backend

- [ ] Evaluate Cranelift after profiling shows a material need. Reuse typed MIR and the shared runtime, preserve capability and contract guarantees, and avoid an independent divergent language implementation.
- [ ] Decide on AOT only from benchmark evidence, deployment requirements, and maintenance costs.

### Language features audit — four gaps closed; VM backend remains experimental

- [x] User-defined payload enums and exhaustive matching are parsed, checked,
  and executable. The type-system examples and AST/MIR/bytecode tests cover
  payload arity/types, guards, round trips, and rejection of non-exhaustive
  matches.
- [x] String interpolation type-checks embedded expressions, supports literal
  braces with `{{`/`}}`, and reports source-mapped errors. The technical
  reference documents that interpolated text is not HTML-escaped output.
- [x] Generic structs and records support explicit/inferred type arguments,
  field checks, updates, and JSON round trips; the bytecode test compares the
  supported subset against AST execution.
- [x] Opt-in mutable arrays support checked O(1) index assignment and
  `push_mut`/`pop_mut`. AST, MIR, and bytecode tests cover supported updates,
  immutability errors, bounds errors, and differential results. This does not
  claim a general array optimizer or a benchmarked numeric-performance target.
- [~] Portable versioned bytecode and an iterative VM are implemented for a
  documented subset, with differential tests. AST remains the default and
  reference; complete language/effect/security parity and all 1.3.0 gates are
  still open. Native machine-code AOT remains an optional post-1.3.0 decision
  based on measured need.

## Current milestones

- [x] **1.2.12 application settings and tutorial polish — released:** [v1.2.12](https://github.com/sf1976/zelyra/releases/tag/v1.2.12) includes the authenticated, CSRF-protected, revision-checked settings page with schema validation, secret redaction, and safe atomic writes; simpler dialog defaults; Studio access to `zelyra.theme.css`; responsive invoice CRUD styles; and integration tests. PRs #107 and #108 passed full CI. Release workflows built reproducible Linux and Windows archives and attested them; all four archives and installers passed SHA-256 verification. The Linux binary reports `zelyra 1.2.12`. Apache/TLS testing and MIR/Bytecode parity remain open.

- [x] **1.2.13 project layout foundation — released:** [`v1.2.13`](https://github.com/sf1976/zelyra/releases/tag/v1.2.13) adds `zelyra new --layout standard`, validates real layout roots, and resolves schema/domain/route namespaces only for opted-in projects. Full PR CI passed; Linux/Windows archives were built reproducibly and attested, all four archives/installers passed SHA-256 verification, and the Linux binary reported `zelyra 1.2.13`. Architecture rules and migration preview stay open until their implementation is verified; `plugins/` is not included.






- [x] **1.0.5 Studio logs:** Added the Studio Logs panel and a local JSONL
  store for Studio run/setup events and application or preview output, with
  level and text filters, secret redaction, bounded rotation, and owner-only
  Unix permissions. See the [logs guide](studio-logs.en.md).
- [x] **1.0.5 installation-aware uninstall:** Added `zelyra uninstall` for the
  active user-owned executable, including binaries outside the default install
  directory. It reports duplicate PATH entries, identifies package-manager-
  owned installs, and requires confirmation before removal; project files and
  data remain untouched. See the [uninstall guide](uninstall.en.md).
- [x] **1.0.5 invoice data entry:** `issued_at` is a localized date-only field
  with a matching German or English format hint. The server assigns a unique
  invoice number from the inserted record ID and keeps it unchanged on edits.
- [x] **1.0.5 invoice home and overview:** `/` now guides the customer, item,
  and invoice workflow; `/views/invoicedashboard` is presented as the invoice
  overview, with consistent German and English labels.
- [x] **1.0.5 invoice tutorial walkthrough:** Rewrote the generated English
  and German guides to explain setup commands, options, source files, and
  important lines. They trace generated `/invoices/new` routes to
  `crud Invoice -> invoices` and document `zelyra routes main.zyl`.

- [x] **1.0.6 Zelyra UI:** Integrated a
  locally bundled, versioned UI framework with compiler-checked components,
  semantic presentation variants, themes, and progressive interaction.
  Generated CRUD, Studio layouts, the invoice tutorial, and MariaDB starters
  use Zelyra UI; Tabler loads only when explicitly selected as the stylesheet.
  Bar, line, and donut charts plus a print-ready invoice with browser PDF output
  are available. The email component opens a local draft; attach a saved PDF
  manually. Automatic PDF attachment delivery and a server-side PDF renderer
  are not included. Full Tabler class compatibility is not claimed. See the
  [Zelyra UI guide](ui.en.md) and the
  [work log](release-plans/1.0.6-zelyra-ui-progress.en.md).

- [x] **1.0.7 language, runtime, and PDF mail — released:** Adds
  value-producing if expressions, record updates, typed lambda pipelines,
  match guards and nested record patterns, tuple assignment, and a bounded,
  configurable recursion depth. `--max-steps` counts interpreter statements
  and evaluations under one shared budget, including `parallel` branches.
  Tests also protect nominal IDs, `Result`-bound API errors, offline
  transaction checking, view slot fallbacks, auth handlers, and `parallel`
  joining. `render_pdf("ViewName", record)` creates a local searchable text
  PDF; the mail outbox can attach a validated PDF. Server PDF output does not
  render CSS, images, or charts. Released as
  [`v1.0.7`](https://github.com/sf1976/zelyra/releases/tag/v1.0.7); see the
  [1.0.7 work log](release-plans/1.0.7-language-runtime-progress.en.md).

- [x] **1.1.0 Studio/LSP — released:** Offline single-binary Studio with
  embedded CodeMirror 6, compiler-backed analysis, shared overlays, verifier
  and typed-hole views, pipeline/nullability map, isolated static canvas,
  theme and capability tools, budget execution, PDF/outbox views, semantic
  rename and recovery-journaled file rename. `zelyra lsp` uses the same
  semantic service. Adds checked string interpolation and opt-in mutable local
  arrays. Known boundaries: analysis jobs are bounded but not cooperatively
  preemptible; rename is limited to supported statically resolved symbols;
  server PDF output is text-oriented. See the
  [1.1.0 release notes](release-notes/1.1.0.en.md) and
  [work log](release-plans/1.1.0-studio-deep-native-progress.en.md).

- [x] **1.1.1 Studio and port-conflict handling — released:** Expected browser
  disconnects no longer clutter Studio stderr, successful web-server startup
  is informational output, and Canvas explains the separate explicit action
  needed to open the running application. `zelyra serve` binds a free local
  port when its requested port is occupied; `zelyra doctor` reports that case
  as a warning when a fallback is available and reads the project `.env` by
  default. Outbox connection/table warnings
  explain the optional setup and can be dismissed when unused. Verified with
  Chromium against a running local web app and unreachable MariaDB, fallback
  port unit tests, and the cold Compose invoice Studio flow. See
  [1.1.1 release notes](release-notes/1.1.1.en.md).

- [x] **1.1.2 Laravel migrator removal — released:** Removed the experimental
  Laravel migration tool from the product and preserved its source and prior
  analysis in an archive outside the repository. Published as
  [`v1.1.2`](https://github.com/sf1976/zelyra/releases/tag/v1.1.2); its release
  workflow completed for Linux and Windows artifacts.

- [~] **1.1.5 reusable modules and packages — active:** Finish the offline,
  compiler-checked local package system, typed module APIs, backend-independent
  host services, safe settings, and runnable modular deployment evidence.
  Package trust, extension boundaries, application-page settings, exchange
  modules, and release gates remain open; see the detailed 1.1.5 section above.
  No Laravel import is part of this milestone.
- [~] **1.2.0 operations and deployment foundation:** Add staged command,
  scheduler and job workflows, typed request/forms and scoped query
  foundations, `public/`, production serving guidance, Apache/Nginx reverse
  proxy examples, and Linux systemd service installation with an explicit
  fixed port.
- [x] **1.2.5 operations and package foundations:** Fixed-port Linux service,
  resident scheduler, static `public/`, signed registry foundation, and
  portable package bundles are implemented and tested. Query/request/job
  workflows are now staged across 1.2.7–1.2.9.
- [x] **1.2.6 package recovery:** Recover interrupted package mutations; see the
  release note and recovery work log above.
- [x] **1.2.7 trusted transitive packages:** Published with successful PR CI
  and reproducible, attested Linux/Windows release artifacts. Three-level add,
  update-plan, offline run/check, bundle, provenance, bounded resolution, and
  cycle rollback have integration coverage.
- [ ] **1.2.8 typed query/request/forms:** Complete bounded query HIR and typed
  tenant/request/form lifecycle across supported backends.
- [x] **1.2.9 durable jobs:** Transactional scheduler occurrences, leases,
  bounded retries, idempotency, dead-letter handling, and service lifecycle
  are delivered; see the release plan and 1.2.9 notes.
- [~] **1.2.10–1.2.15:** Deliver module settings/HostServices, backend parity,
  tested business verticals, canonical project structure, and Bytecode gates as
  assigned in the release sequence at the top of this roadmap.
- [~] **1.3.0 interpreter architecture — active after 1.2.0 foundations:**
  Continue typed MIR and the opt-in bytecode VM while keeping AST as the
  reference and default through at least 1.5.0. Unsupported operations fail
  closed. Any default switch requires the separate 1.5.0 release gate. This targets
  portable Bytecode, not native machine-code generation. See the detailed
  1.3.0 section above.
- [~] **Laravel project as a Zelyra acceptance fixture — active through 1.3.0:** Use `/opt/siedelmann-laravel/app` to test whether Zelyra can express real business behavior and expose gaps in its language, database, web runtime, modules, and tooling. The importer must analyze behavior across routes, controllers, services, models, validation, permissions, and database operations, then generate selected workflows as actual, compiler-checked Zelyra functions, data definitions, modules, and Zelyra-native UI. It must not reproduce Laravel architecture or copy Blade views/layouts; the user-facing behavior may be redesigned around Zelyra conventions. Any core language gap found this way must be designed around Zelyra semantics and useful general cases, never as a Laravel construct or compatibility layer. Keep the core small and composable. Reusable packages/modules should provide recurring business capabilities that are useful across projects, with visible types, effects, assumptions, and tests; a one-off exception should remain explicit application-level code rather than becoming a package or hidden importer special case. Generated behavior must be reviewable and tested against explicit business cases; unknown or unsupported semantics remain findings and may reveal core Zelyra gaps. Keep Laravel source files read-only and require explicit selection before generation. Compose with the 1.1.5 module/package system and 1.2.0 operations foundation, without a parallel plugin/runtime. Releases 1.2.34 and 1.2.35 added storage-width support, but the importer does not yet generate complete financial workflows.
- [~] **1.2.40 importer vertical slice:** The real project's public unsubscribe route is generated only through the checked tenant-scoped `public_token` form primitive. Its real-project scaffold and disposable MariaDB/HTTP E2E pass; all other importer findings remain open. Release v1.2.40 is published.
- [~] **1.2.41 — literal Laravel public-file routes (released):** The importer recognizes one narrow route shape: an ungrouped, middleware-free `GET` closure whose only statement returns `response()->file(public_path('<literal path>'))`, with an exact route/file path match. Bounded, symlink-safe copying feeds the existing static-file server and records `STATIC_ASSET_ROUTES.json`. The real-project check verifies byte-identical `/favicon.ico` output and `zelyra check` on the generated scaffold. It does not translate dynamic responses, middleware, route groups, PHP logic, or arbitrary controllers. Release v1.2.41 is published with verified Linux/Windows archives, checksums, SBOMs, and attestations; see the [release page](https://github.com/sf1976/zelyra/releases/tag/v1.2.41). Full tag-triggered workspace CI passed on run #39693042950.
- [x] **1.2.43 — translated static Blade page routes (released):** The importer wires an already translated standalone view to a generated Zelyra page only for an ungrouped, middleware-free literal GET closure whose sole statement returns that exact view. It rejects duplicate and occupied route paths and reports the generated page. A synthetic scaffold passes compiler validation; the real integration project passes importer checks but currently has no page matching this strict shape. Dynamic Blade layouts and application routes remain manual. See [v1.2.43](https://github.com/sf1976/zelyra/releases/tag/v1.2.43).
- [x] **1.2.44 — live schema evidence (released):** `zelyra import laravel analyze --inspect-database` explicitly compares generated schema candidates with read-only database catalog metadata. Raw differences remain visible; cautious classifications include evidence and review steps and never apply migrations. For `/opt/siedelmann-laravel/app`, 80 candidates were compared with 89 tables and 1,294 columns; this does not mean the application was fully imported. Reusable packages bundle recurring business capabilities; one-off cases remain application code. All PR CI checks, including Docker and invoice E2E, passed. See [v1.2.44](https://github.com/sf1976/zelyra/releases/tag/v1.2.44).
- [x] **1.2.45 — reusable billing calculation (released):** The `billing` package adds a typed per-line net/tax/gross calculation with explicit tax fraction, Decimal scale, and rounding mode. It assumes no jurisdiction, tax rate, numbering scheme, or posting workflow. The AST/MIR/Bytecode differential test and runnable example are in place. Full PR and tag CI passed; Linux/Windows archives, checksums, and attestations were published. The Laravel importer was revalidated against the real project: inventory, coverage report, scaffold, module plan, offline bundle, and public unsubscribe workflow passed; scope and limits are recorded in the [acceptance report](release-plans/1.2.45-importer-revalidation.en.md). See [v1.2.45](https://github.com/sf1976/zelyra/releases/tag/v1.2.45).
- [x] **1.2.46 — collection index parity (released):** AST, MIR, and verified Bytecode share array/tuple index diagnostics and source spans; mutable indexed compound assignment checks its target before evaluating a side-effecting RHS. Bytecode format v29 carries the verifier-checked check instruction. Full PR and tag CI passed, including MariaDB/MySQL matrices, generated-project Docker E2E, browser checks, fuzzing, reproducible Linux/Windows builds, attestations, downloaded archive/checksum verification, and the Linux binary smoke test. Bytecode remains opt-in and general backend parity is still open. See [v1.2.46](https://github.com/sf1976/zelyra/releases/tag/v1.2.46).
- [x] **1.2.47 — host argument validation (released):** Public function execution checks host-provided arguments against resolved parameter and generic types before contracts or function code run. AST, MIR, and Bytecode use the same type mismatch diagnostic and parameter source span. Internal generated table validators use the stored integer representation for relation keys and `Id` aliases without weakening public type boundaries. PR #198 and release PR #199 were merged. Full PR and tag CI passed, including fuzzing, Docker E2E, MariaDB 10.11/11.4/11.8/12.3, MySQL 8.4, reproducible Linux/Windows builds, artifact attestations, and downloaded artifact verification. Linux/Windows archives, checksums, and SPDX SBOMs are available on [GitHub Releases](https://github.com/sf1976/zelyra/releases/tag/v1.2.47). Bytecode remains experimental; general backend parity remains open.
- [x] **1.2.48 — Bytecode array increments (released):** For `mutable_array[index] += <Int literal>`, the verifier-checked `ArrayIndexAddInt` instruction checks and updates the array in one dispatch while preserving validation before the RHS step budget. Other right-hand expressions retain the general `ArrayIndexCheck` path. The artifact format advances to v30. A same-core benchmark measured medians of 33.77 ms before and 29.45 ms after for 100,000 updates in a 20,000-element array (12.8% lower); this is one workload-specific result, not a general performance guarantee. Linux/Windows archives, checksums, and SPDX SBOMs are published on [GitHub Releases](https://github.com/sf1976/zelyra/releases/tag/v1.2.48). Bytecode remains experimental; general backend parity remains open.
- [x] **CSS 1.1.0 — professional Zelyra design system (released in 1.2.55):** Refresh the generated application shell and CRUD, form, table, and navigation defaults with responsive layouts and documented light/dark theme tokens. Preserve the stable `zelyra-ui.v1.css` interface and version the generated bundle independently from Zelyra releases. The release includes the CSS 1.1.0 bundle and synchronized customization guides. A visual theme editor and broader template coverage remain separate follow-up work.
- [🗺️] **1.4.0 — Zelyra Visual Design Platform (Visual Form and Style Designers):** Build one compiler-aware design model for native themes, typed design tokens, responsive component styles, CSS generation, reusable and composable templates, visual style editing, and the planned visual form designer. Zelyra source and explicitly included project resources remain authoritative; visual edits must produce checked, readable source, preserve unknown/raw CSS through source-positioned minimal edits, and never introduce a proprietary second source of truth. A future Style Inspector must distinguish static cascade analysis from browser-computed values and show matching rules, their source files or Zelyra definitions, specificity, source order, cascade layers, overridden properties, referenced custom properties, and effective browser values obtained from the existing preview/browser integration where possible. Manual CSS must survive visual edits unchanged unless the user explicitly targets it: retain stable source mappings, use selective edits, protect unsupported constructs, report conflicts, and offer a choice among global, component, and local scope whenever the target is ambiguous. Undo/redo must span both editing paths and editor switches. Templates must support one deterministic base template, derived templates, explicit overrides, component variants, runtime theme switching including light/dark mode, versioning, and dependency validation; avoid multiple inheritance and document precedence. The Form Designer and Style Designer must share one Component Registry and one live preview. Component metadata must describe supported tokens, variants, states, responsive properties, permitted local overrides, defaults, and accessibility requirements; users must be able to distinguish global styling from a local override. The visual responsive editor must support arbitrary preview dimensions, managed breakpoints, container queries, per-range layout changes, desktop/tablet/phone previews, horizontal-overflow detection, and touch use, while showing the resulting regular Zelyra or CSS rules. Diagnostics must cover invalid CSS values, unresolved variables, overridden properties, reliably detectable unused rules, contrast, overflow, problematic responsive rules, and generated/manual-style conflicts; provide understandable suggestions with source locations, and apply automated corrections only after review and confirmation. Preserve selection, viewport, and editing context while switching designers, and update the shared preview incrementally where possible. Roadmap dependencies: first establish source mapping, shared component metadata, preview context, and edit transactions; then build the typed theme core and deterministic CSS compiler before visual controls and template composition; implement safe CSS analysis and provenance before cascade inspection; add source synchronization and cross-editor undo/redo before joint form/style editing; then responsive controls, diagnostics, accessibility checks, broader CSS compatibility, and production hardening. Acceptance coverage includes preservation of manual CSS, correct cascade resolution, deterministic template inheritance and responsive output, consistent component variants/registry, accurate source locations/source maps, cross-editor undo/redo, theme changes isolated from business logic, and unchanged behavior for existing apps. Target release: 1.4.0. After the current editor work and the 1.3.0 gates are complete, begin Phase 0 with repository analysis and specification; implementation phases follow after a separate technical approval.
- [ ] **Follow-up product video:** After the Visual Design Platform in 1.4.0 is complete, recreate the starter-project demonstration with German narration, English subtitles, a short generated Zelyra intro, and the new professional template as the final reveal. The existing homepage video remains a separate published version until the replacement is ready.

- [ ] **1.2.0 — interactive console menus:** A simple declarative
  menu API and `zelyra new --template console-menu` create a complete terminal
  menu from a title, description, and choices in only a few lines. The menu
  provides a polished presentation with a clear selection highlight, keyboard
  navigation, a layout for narrow terminals, and a numbered fallback. Color
  and Unicode output respect terminal capabilities, `ZELYRA_COLOR`, and
  `NO_COLOR`; terminals without ANSI support receive a plain-text menu. EOF
  exits cleanly without hanging. The starter, a runnable example, and tests
  cover selection, EOF, narrow widths, color, and fallback behavior.
- [x] **1.0.2 Studio and invoice tutorial reliability:** Resolve generated
  MariaDB port placeholders consistently in Studio and the launched app. On
  first Run, start Compose and apply the schema only when the active URL matches
  the generated local database URL in `.env`; retry transient startup
  disconnects and show persistent setup errors. External or overridden URLs do
  not trigger automatic schema changes. The invoice database map and row preview
  work after startup. Program output is more readable at 13 px without changing
  the code editor font. Browser tests cover a fresh Compose database and an
  external MariaDB project; MariaDB and PostgreSQL Studio flows also pass.
- [x] **1.0.2 stepped integer ranges:** Support `for i in 1..21 step 2` with
  exclusive ends, a default step of 1, positive and negative steps, empty
  direction mismatches, and a checked nonzero step. `range(start, end, step)`
  provides the same sequence as a bounded array. Parser, runtime, type, and
  boundary tests pass.
- [~] **Language ergonomics follow-up:** Typed `if` expressions, record updates,
  lexical lambdas, guarded record patterns, tuple returns/destructuring, and
  context-sensitive field names are implemented and tested in 1.0.7. User-
  defined operators and labeled loop control remain outside the supported
  grammar; no custom operator precedence is configurable.
- [x] **String and math library:** Unicode-aware text helpers, checked math,
  rounding rules, error results, typed interpolation with escaped literal
  braces, and pipeline composition have compiler/runtime coverage. Interpolated
  strings are plain text; HTML escaping still occurs at the view boundary.
- [~] **Collections and algorithms:** Typed `map`, `filter`, `find`, and
  `reduce` pipelines, captured lexical lambdas, tuple `entries`, checked
  `map_increment`, and opt-in mutable arrays with indexed updates and
  `push_mut`/`pop_mut` are implemented. The runnable exercise project covers
  sorting, search, stack behavior, recursion, and dynamic programming; dedicated
  stack types remain follow-up work. The project now runs with matching
  expected output on AST, MIR, and Bytecode. Verified MIR and Bytecode v25
  support `push_mut`/`pop_mut`; the bytecode artifact encodes and verifies
  those mutations. Functional arrays and maps otherwise retain value semantics.
- [x] **1.2.5 — interactive Studio console:** Studio Run streams prompt output
  from the real Zelyra process, accepts one bounded input line, resumes the
  same process, and supports explicit EOF, cancellation, a 15-second limit, and
  secret-redacted output. The CLI remains interactive; browser E2E runs the
  same console program in CLI and Studio and compares their output.
- [x] **1.2.5 — idiomatic algorithm exercises:** `examples/algorithms/` now
  contains executable insertion sort, linear search, an array-backed stack,
  bounded recursive factorial, and bottom-up Fibonacci. The project has a
  20,000-step budget, per-algorithm input limits, documented expected output,
  and CLI integration tests for edge cases.
- [~] **Compiler diagnostics:** Targeted errors and source spans exist for
  syntax, types, callbacks, pipelines, and runtime limits. Broader recovery
  suggestions for nested errors remain an improvement area.
- [x] **1.0.4 invoice tutorial restart reliability:** Give each newly generated
  tutorial a unique stable Compose project namespace. For older marked invoice
  tutorials, recover from stale database credentials by starting an isolated
  database while preserving the previous volume. Accept Compose v2 minor-only
  version output from either output stream. Compose 5.6.0 / Engine 29.8.2
  verified both this recovery and a fresh start; all six tutorial routes
  returned HTTP 200 and sample counts were 2 customers, 3 items, 1 invoice,
  and 2 lines. The port-fallback path selected DB port 3307 when 3306 was busy.
- [x] **1.0.3 invoice tutorial startup through CLI and Studio:** On Compose
  port conflicts, automatically select a free next port for MariaDB or the web
  application, update the local `.env` and matching MariaDB URLs, and retry a
  bounded number of times. The invoice tutorial now has repeatable local sample
  data. Studio Run starts the matching local database service, applies the
  schema, loads the seed only for the marked local tutorial project, and then
  starts the preview. CLI and Studio were run against Docker Compose 5.6.0 /
  Engine 29.8.2; both HTTP dashboards and the stored sample records were
  checked.
- [x] **1.0.1 published-artifact language review:** 80 cases, 100 task repeats,
  600 numeric comparisons and 1,408 calendar/UTC reference cases passed with
  no unexpected findings; published installation/upgrade/rollback and
  MariaDB/PostgreSQL HTTP/SQL checks also passed. See the
  [verification report](release-readiness/1.0.1-language-review.en.md).
- [x] **1.0.1 tutorial startup fix:** Require Compose v2 or newer and reject
  Python Compose v1 before startup. Distinguish `ContainerConfig` failures and
  Ubuntu crash-report permissions from Docker socket access. Retain generated
  projects and database volumes for retry. Fix Studio Run entry-point selection
  to restore console execution and web previews; see the [tutorial guide](tutorials/invoice.en.md).
- [x] **0.8.0 stably released:** Zelyra Studio includes a local read-only
  database map for MariaDB and PostgreSQL plus guided CRUD source preview,
  compiler checking, and explicit apply. It also includes a bounded MariaDB
  outbox, compatibility fixtures for language line 0.1, and published
  Linux/Windows artifacts with SBOMs. Exact evidence is in the
  [0.8.0 candidate verification](release-readiness/0.8.0-candidate-verification.md).
- [x] **0.9.0 stable release published:** Guided Studio business workflows,
  invoice tutorial improvements, preview-bound `zelyra text edit`, and the
  expanded language corpus are released. Optional local TOTP is limited to
  MariaDB with persistent sessions and audit. Exact CI, Linux/Windows artifacts,
  checksums, SBOMs, attestations, and the bilingual website handbook are
  verified in the [0.9.0 release record](release-readiness/0.9.0-candidate-verification.md).
  Human acceptance stays reserved for 1.0.0.
- [x] **0.9.1 stable release published:** Studio session, save, Problems panel,
  and invoice tutorial workflows are extended; language line 0.1 uses `#` and
  `##` comments. Full CI, Linux/Windows artifacts, checksums, SBOMs,
  attestations, and website updates are verified in the
  [0.9.1 release record](release-readiness/0.9.1-candidate-verification.md).
  Independent human acceptance remains reserved for 1.0.0.

- [x] **0.9.3 stable release published:** Studio read-only database browsing
  with bounded pages, checked source-column edits, confirmed MariaDB creation,
  a read-only Laravel inventory, native values, and CSV/labyrinth examples are
  released. Main CI and release packaging passed on the exact tag commit;
  artifacts, checksums, SBOMs, and attestations are published. Type coverage
  remains 17 supported, 5 partial, and 3 unavailable. See the
  [0.9.3 candidate verification](release-readiness/0.9.3-candidate-verification.md). Human product acceptance
  remains reserved for 1.0.0.
- [x] **0.9.5 stable release published:** typed application mail queues through
  the MariaDB transactional outbox and an explicit SMTP worker with required
  TLS, authentication, private CA roots, bounded messages, and redacted errors.
  Versioned Laravel findings cover authorization, tenant-like fields, money,
  and file operations. The release remains experimental, mail delivery is at
  least once, and PostgreSQL outbox support, templates, and attachments are
  deferred. Exact release CI, MariaDB 10.11/11.4/11.8/12.3, MySQL 8.4,
  Linux/Windows builds, SBOMs, and attestations are attached to the
  [0.9.5 release](https://github.com/sf1976/zelyra/releases/tag/v0.9.5).
  Human acceptance remains reserved for 1.0.0.

- [~] The 0.4 development branch adds administrative listing/revocation of
  persistent sessions, CSRF/permission checks and an audit request event.
  `/account/sessions` also lists and revokes the signed-in user's sessions,
  including in-memory sessions, with CSRF and same-origin checks. In-memory
  sessions expire after 24 hours. A bounded, escaped `User-Agent` label is
  optionally stored when the session table declares `device_label`; it is not a
  verified device identity. Password recovery remains experimental. An
  AES-256-GCM-encrypted MariaDB outbox now retries after SMTP failure and
  process restart; the E2E verifies recovery after restart with no older worker
  active. Delivery is at least once, so the SMTP-acceptance/database-acknowledgement
  crash window can duplicate mail; key loss strands pending messages. Persistent
  throttling now uses a declared MariaDB table and a keyed fingerprint shared
  across instances; independent security review and the complete account
  lifecycle evidence remain open, so this does not complete the milestone.
  Legacy session tables without an `id` column retain their previous behavior;
  administrative listing and revocation still require that column.

- [~] The [Docker module acceptance](module-docker-acceptance.en.md) checks
  the combined application, separate invoice/inventory exports, missing `.env`,
  excluded routes and denied MariaDB access. Fixture accounts are read-only;
  full writable CRUD acceptance remains open.

- [~] The 0.4 release workflow creates deterministic SPDX-2.3 SBOMs for Linux
  and Windows and verifies each binary hash. CI runs pinned `cargo-deny` over
  Linux and Windows dependency graphs. Its policy checks advisories, licenses,
  sources, wildcard requirements, and duplicate versions; duplicate `base64`
  and `getrandom` versions warn, and `rustls-pemfile` has a documented
  unmaintained advisory exception. Human dependency/license review, a
  published-candidate attestation rehearsal, and native artifact review remain
  open. Tagged release builds attest both platform archives and their SBOMs;
  see the [verification guide](release-readiness/artifact-verification.en.md).

- [~] The HTTP server handles up to 64 connections concurrently and drops
  excess connections instead of creating an unbounded worker queue. Connection
  reads and writes are limited to 30 seconds and late responses are dropped.
  MariaDB pool waits and statements are now bounded by the remaining exchange
  deadline, and timed-out statements are aborted server-side. CPU-bound or other
  blocking handler work remains synchronous and can still occupy a worker slot;
  the [HTTP operations guide](http-operations.en.md) defines TCP listener reachability,
  the built-in process liveness route, application-owned readiness, and bounded
  retries only for safe/idempotent requests. The generated MariaDB business
  project now includes an application-owned readiness query; its E2E covers
  reachable and unreachable MariaDB. Other dependencies remain application-
  owned; the server does not retry automatically.

- [x] Language core: lexer, parser, AST, functions, expressions, control flow,
  immutable-by-default bindings, arrays, deterministic typed maps, records,
  Option, Result, and exhaustive pattern matching as statements and expressions.
  `Int`/`UInt` overflow, division by zero, and more than 20 nested function
  calls return controlled runtime errors. `Unit` is usable in type signatures.
  `examples/type_system` records tested coverage and unsupported areas.
- [x] Static checking, nominal domain types, capabilities, contracts, runtime
  checks, and an initial verifier.
- [x] MariaDB-first schema definitions, inspection, DDL planning, schema
  application, SQLite support, and PostgreSQL schema support.
- [x] Typed native SQL with schema, column, parameter, nullability, result,
  transaction, and safe parameter checks.
- [x] HTTP server, pages, forms, CRUD, search, filtering, sorting, pagination,
  APIs, OpenAPI, and TypeScript client generation.
- [~] Reusable web views: named layouts, page composition, a validated content
  slot, and typed self-closing components with properties are available.
  Views also declare typed properties, and pages pass statically checked
  literal or page-scope values for shared layout data such as titles and meta
  content. Optional properties may be used by CRUD and TableView layouts.
  Named slots with fallback content, CRUD view overrides, and per-resource
  content for named CRUD-layout slots are available. Static slot markup may
  use checked components; record-bound custom slot content remains open.
  Project-local CSS tokens, a shared responsive default theme, and a starter
  customization example are maintained together. A visual theme editor and
  broader template coverage remain open.
- [~] Built-in German/English UI catalogs are selected by `ZELYRA_LANGUAGE`,
  and `ZELYRA_LEVEL=learn|work` controls the contextual learning guide. The
  minimal and machine-management MariaDB starters and generated CRUD, form,
  tableview, login, and authentication-admin pages have a responsive Zelyra
  application shell by default. Explicit CRUD layouts take precedence, and
  authored pages remain untouched. Project-local `locales/de.json` and
  `locales/en.json` overlays can add or override all catalog-backed generated
  shell, CRUD, form, tableview, login, authentication-admin, validation, and
  learning-guide copy, as well as explicitly marked view/text references.
  Parameterized labels and generated field identifiers are supported; resolved
  values are escaped and German falls back through the project English catalog
  to built-in translations. Business records and unmarked user-authored content
  are not translated. Broader template coverage and a visual theme editor
  remain open. Project-local CSS overrides for documented visual tokens are
  available.
- [x] Authentication, persistent sessions, Argon2 passwords, direct and
  role-based permissions, browser administration, and MariaDB audit logging.
  Browser writes also require same-origin evidence; the 0.2.0 release adds a
  default loopback Host allowlist to reject forged hosts and DNS rebinding.
- [~] Audit operations: inspect, JSON/CSV export, structural verification, and
  confirmed pruning are available. Tamper-evident chaining is available as an
  explicit opt-in; archival and retention remain.

## Cross-cutting: AI-native development

The strategic product goal is: **AI writes. Zelyra verifies.** People and AI
systems are equal code authors, but the compiler, tests, capabilities, and
security rules remain authoritative. This is an AI-native and AI-independent
architecture requirement for every phase, not a provider-specific feature.

- [~] **Stage A — machine foundation:** versioned JSON diagnostics for
  `check --format=json`, stable codes, source spans, deterministic output, a
  read-only `context --format=json` project summary, and machine-format tests
  are implemented. Project files use project-relative portable paths; other
  commands and complete secret-redaction coverage remain. The unreleased 0.4
  development branch also includes import edges and the currently supported
  public functions, types, and records per file (`modules[].exports`) in its
  deterministic module context. `zelyra module plan` also provides a read-only
  closure of explicit imports and statically recognized references from the
  impact graph, starting either from a source module or a supported
  page/API/CRUD/form/tableview resource root. It lists declaration inventories
  for included source files and distinguishes the statically reachable
  declaration closure from additional declarations in those files. This
  analysis is incomplete; `configuration_edges` reports database configuration
  separately, and `database.configurations` identifies the declared backend,
  logical database name, source file, and preferred
  `ZELYRA_DATABASE_<NAME>_URL` runtime setting (`DATABASE_URL` remains a
  fallback). The runtime still has one project-wide connection; this name
  mapping is not a reusable multi-database interface. Known
  page-to-view/component, page-SQL and
  form/CRUD-action-SQL-to-table, API-handler-to-function, type references in
  API fields, function signatures and bodies (including explicit local types,
  record literals, and SQL result types), records, and aliases (including
  aliases referenced by table columns and typed resource fields),
  protected-resource-to-authentication,
  authentication-to-table,
  table-relation, and database-configuration edges, and reports references it
  cannot resolve. SQL-to-table edges additionally report conservative
  `read`, `write`, `read_write`, or `unknown` access modes; complex joined
  `UPDATE`/`DELETE` forms remain `unknown`. `schema_ownership` reports only an
  inferred table owner based on declaration source and explicitly sets
  `enforced` to `false`. This is observational metadata, not permission or
  ownership enforcement; unrecognized SQL forms may be absent. Dynamic or
  unmodeled dependencies, assets, runtime
  configuration, external service contracts, and Docker packaging remain
  outside this preview. `complete_deployment` remains `false`; it is neither a
  complete export manifest nor part of published 0.3.0.
- [x] **Stage B — canonical source:** deterministic `zelyra fmt` formats
  parseable source, supports `--check` for CI, preserves comments and raw
  SQL/HTML bodies, and has idempotence and semantic-preservation coverage.
- [~] **Stage C — typed gaps:** expression holes written as `_` now report
  contextual expected types, visible values/functions, capabilities, contract
  obligations, and source spans; incomplete code cannot build or run. Typed
  holes in more declaration contexts and richer edit integration remain.
- [~] **Stage D — impact analysis:** a deterministic source-only
  `zelyra impact --format=json` slice now reports tables, SQL, forms, CRUD,
  views, APIs, permissions, contracts, and a structured deterministic
  `references` edge list. A focused `--symbol <kind:name>` query is available
  for directly connected references; emails, jobs, tests, and live schema
  changes remain to be connected.
- [~] **Stage E — semantic edits:** a validated, atomic rename operation for
  declared functions, types, records, tables, tableviews, forms, CRUDs, views,
  and components is available as a versioned preview and explicit `--apply`.
  Project-local `.zyl` boundaries, stale-source fingerprints, and full
  compiler validation before and after the edit are enforced; richer
  scope-aware operations remain. Function, type, and record renames now
  resolve declarations and known references through the AST without changing
  shadowing local bindings. Table renames also update checked SQL table
  positions while preserving literals, comments, parameters, and HTML; richer
  cross-resource reference resolution remains open.
- [~] **Stage F — contracts and effects:** contracts and capability checks
  exist; `Database(read)`, `Database(write)`, and `Email` are implemented with
  runtime grants and policy checks. A separate `Jobs` effect remains planned.
  AI must never add an effect silently.
- [ ] **Stage G — benchmark:** establish a reproducible AI-authoring
  benchmark before making comparative suitability claims. Results are empty
  until real controlled experiments exist.

## 1. Beginner experience and distribution

- [~] Simple defaults with optional, documented project feature switches are
  available through `zelyra.toml`, `.env`, and process overrides; broader
  profile management and interactive configuration remain open. The complete
  setting reference is maintained in `docs/env.en.md` and `docs/env.md`.

- [~] One-command source installation for Linux, Windows, and macOS is
  available with user-local, repeatable Bash/PowerShell installers; Rust-free
  release installation is available for published Linux/Windows x86_64 assets.
- [~] Release archives with SHA-256 checksums are available for Linux and
  Windows x86_64. The public [0.2.0 release][release-020] includes pinned
  Linux/Windows builds, byte-identical repeated binaries, normalized archives,
  and SHA-256 sidecars. Signed binaries and checksums for every supported
  platform remain.

[release-020]: https://github.com/sf1976/zelyra/releases/tag/v0.2.0
- [~] User-local install/check/update/uninstall scripts remain available.
  `zelyra update [--check]` also checks stable GitHub releases and verifies a
  SHA-256 checksum before replacing its own Linux/Windows x86_64 executable;
  Windows replacement is staged until the running process exits. The release
  workflow is configured to publish standalone update assets with future
  releases; automatic updates for other targets remain unavailable.
- [~] A deterministic first-run project flow supports MariaDB scaffolding,
  secure local `.env` creation directly during `zelyra new` and `zelyra init`,
  extensively commented optional settings, and validated selectable ports;
  free host ports are selected automatically for new projects and when setup
  creates a missing `.env` while defaults are occupied; explicit setup port
  choices remain strict and existing `.env` files remain protected. Interactive
  connection configuration remains open.
- [~] A shared console/browser setup assistant is available through
  `zelyra setup --database|--schema|--all` and `zelyra setup --web`; it starts
  generated MariaDB Compose projects and applies the initial schema; console
  and browser actions are now HTTP-/integration-tested on isolated ports, with
  platform-specific Docker installation guidance when Compose is missing,
  compose-command detection, safe Docker-permission/port-conflict errors, and
  actionable Linux group refresh and access verification steps.
  Docker installation, remote administration, and production deployment remain
  intentionally outside the assistant.
- [~] The generated Docker Compose template starts MariaDB and the internal
  web server with independently configurable web and MariaDB host ports plus
  container ports. `tests/generated-project-docker-e2e.sh` now creates a fresh
  CRUD project and runs `zelyra setup --all` twice. It verifies schema-backed
  machine/department pages, the reported local URL, owner-only `.env` mode,
  secret-free output, unchanged credentials across recovery, port mappings,
  and cleanup of only its uniquely named Compose project and volume. Clean-host
  coverage beyond this isolated Docker workflow and production hardening remain
  open.
- [ ] Optional automatic reverse-proxy setup for Apache and Nginx, with safe
  defaults and generated configuration previews.
- [~] `zelyra doctor` checks project validity, database connectivity, Docker
  Compose availability, an optional `.env` without exposing credentials, and
  host-port readiness. JSON checks now carry stable configuration,
  project, connectivity, authentication, timeout, schema, and tooling categories with
  normalized secret-free database errors; TLS, permissions, and broader
  external-tool guidance remain open.
- [~] Project templates: minimal, MariaDB CRUD, MariaDB authentication, and
  MariaDB business starters are available; API and production-deployment
  templates remain.
- [ ] Offline installation bundle and reproducible toolchain metadata.
- [?] Package-manager distribution where practical (Homebrew, winget,
  Debian packages, and container images).

## 2. Language and compiler

- [🧪] **Language compatibility:** the initial enforcement in 0.7 accepts
  `zelyra = "0.1"`, rejects unsupported explicit lines with `E-LANG-001`, and
  preserves older projects without the field. The language line remains `0.1`
  through 0.9.9; compiler release numbers do not change it automatically. 0.7
  now includes the first
  runnable accepted/rejected/runtime corpus. Version 0.8 expands grammar,
  typing, and formatter coverage; 0.9 adds runtime, module, effect, contract,
  and SQL fixtures; 0.9.7–0.9.8 audit reference and corpus gaps. Version 0.9.9
  freezes
  grammar and semantics as a release candidate and allows only documented
  corrections. Only 1.0.0, after its independent human acceptance gate, makes
  the contract production-ready.
  See the [language compatibility guide](language-compatibility.en.md) for the
  rules and acceptance criteria.
- [~] Experimental function/type/record/table/view/component imports and project-wide database
  configuration in the current development
  branch support project-root-relative imports, `pub` declarations, qualified
  calls and type references, dependency-cycle rejection, project-root/symlink
  containment, per-file source IDs, and
  type/capability/contract checks across imported calls. `check`, `build`,
  `run`, `serve`, `context`, and `verify` validate this graph; machine context now emits
  a deterministic, sorted module/import inventory. Imported database
  definitions and tables join the shared schema; imported views/components
  compose into the application and are rendered through `serve`. Their context
  spans include project-relative file paths. Imported pages join the
  application route set; forms, CRUD declarations, API routes, and authentication
  configuration also compose from imported files. API handler references and
  declared types resolve in their owning module; some template diagnostics and
  verification results still lack complete per-module source
  provenance.
  Database configuration is not addressed through its alias and is
  limited to one connection per project. Imported tables retain global SQL
  names; imported tableview, view, and component names are global, with
  collisions rejected.
  Forms, CRUD declarations, API routes, and authentication configuration compose
  from imported files; auth tables are checked against the shared schema.
  Imported pages join the route set, with overlapping patterns rejected;
  MariaDB-backed tableviews are composed and served. Database commands load
  the linked graph when building the shared schema, and schema-building errors
  retain imported source paths and spans. Template and verification diagnostics
  still need complete module-level source attribution. `impact` analyzes the linked graph
  with file-aware spans; `fmt` and `edit` remain file-local. This
  is not part of the published 0.3.0 binary.
- [ ] Generics, interfaces/traits, enums, ta…5079 tokens truncated…es.
- [ ] Generated SDKs for additional languages where justified.

## 8. Verification, concurrency, and performance

- [ ] More complete contract language for collections, records, errors, and
  database-independent business rules.
- [ ] Proof-result caching and explicit trusted assumptions.
- [ ] SMT/SMT-LIB integration and solver timeout/resource diagnostics.
- [~] Clear separation of `PROVEN`, `RUNTIME_CHECK`, `UNPROVEN`, and `FAILED`
  exists in the CLI and documentation; IDE integration remains planned.
- [ ] Structured concurrency cancellation, timeouts, supervision, and database
  pool integration.
- [ ] Shared-state rules, channels, actors, and data-race testing.
- [ ] Benchmark suite for compile time, startup, routing, SQL, forms, CRUD, and
  memory use.
- [ ] Local, opt-in profiling and diagnostics without hidden collection or
  automatic remote telemetry.
- [?] CP-SAT, MILP, and SMT optimization interface with reproducible solver
  inputs and bounded execution.

## 9. Quality, operations, and governance

- [ ] Full integration matrix for supported OS, database, browser, and runtime
  versions.
- [~] Deterministic bounded mutation regressions exercise the lexer/parser, SQL
  binder, template renderer, and HTTP parser in normal CI (2,048 inputs per
  path). Coverage-guided runs found a parser stack overflow; recursive syntax
  now has a 24-frame recursion limit, focused regressions, and a retained crash
  seed. Four post-fix 60-second local runs passed; the 15-second CI rerun for
  the fixed revision remains open.
- [~] Security regression coverage and dependency/license scanning run in CI.
  Coverage includes credential redaction, network capability enforcement,
  CSRF/origin/host boundaries, release-archive traversal and duplicate-member
  rejection, checksum validation, and atomic updater replacement. A separate
  unsolicited-network/telemetry regression guard and independent security
  review remain open.
- [ ] Regression guard against unsolicited network or telemetry activity;
  explicit application network capabilities and user-initiated update or
  installation commands must remain separately visible.
- [ ] Reproducible release builds, SBOMs, provenance attestations, and signed
  artifacts.
- [x] Release assets can be built for Linux and Windows on relevant pull
  requests and through a manual, non-publishing workflow run; publication is
  restricted to validated version-tag pushes. See the bilingual
  [release guide](releasing.md).
- [ ] Bilingual documentation kept in sync, including migration and upgrade
  guides.
- [ ] Contributor guide, architecture decision records, code of conduct, and
  transparent issue labels.
- [ ] Semantic versioning policy, deprecation window, and compatibility tests.
- [ ] Public alpha, beta, and stable release criteria based on real business
  applications, not only language demonstrations.

## 0.2.0 release milestone

Zelyra 0.2.0 was published on 2026-09-20. This section records its delivered
scope and release evidence; the release is experimental and is not approved
for production use. The release-gate results do not imply completion of the
remaining roadmap items below.

- [~] **Distinctive Views system:** reusable layouts/components, typed CRUD
  presentation controls, and per-resource named layout slots are available.
  Project-local German/English catalogs can add or override all
  catalog-backed generated labels, including parameterized field labels and
  generated identifier labels, as well as explicitly marked view/text
  references. Business records and unmarked authored text remain unchanged;
  deeper theme authoring and record-bound custom slots remain open.
- [~] **Flagship business application:** the MariaDB business template and
  generated-project integration path exist. A database-free CLI/HTTP test now
  covers its generated CRUD form, missing-token and insufficient-API-permission
  denials, authorized access, and project-local German/English copy overrides;
  the MariaDB-backed path in `tests/generated-project-business-e2e.sh` has also
  passed against an isolated test database with cleanup verified. The
  MariaDB machine-management acceptance test now checks localized machine and
  department views in all four German/English × Learn/Work combinations,
  including presence/absence and localization of the learning guide. Novice-
  tested onboarding and broader documented user acceptance remain release
  work. A protected machine-management fixture and generated-project E2E now
  also cover anonymous denial, viewer access, create/edit denial, authorized
  CRUD forms, search, and deletion.
- [~] **Simple first run:** the zelyra new and zelyra setup commands, generated
  protected `.env`, Docker Compose, free-port selection, actionable Docker
  permission guidance, and a printed application URL exist. The generated
  CRUD stack has passed an isolated first-run and repeat-setup test, including
  schema-backed HTTP pages, unchanged credentials, secret-free setup output,
  ports, and cleanup. Setup also explains that minimal `init` projects need no
  database and suggests a likely relative path when an absolute path is
  missing. Generated Docker builds can pin a published tag, branch, or commit;
  the exact reference is fetched and checked out detached. Clean-host
  installation and recovery coverage across supported platforms remain open.
- [~] **Database safety:** MariaDB is the reference runtime and SQLite has
  end-to-end paths. The schema-safety test exercises both backends: destructive
  drops require approval; required columns without defaults, new unique
  constraints, and MariaDB foreign-key additions/removals are marked `REVIEW`;
  adding a required no-default column to a populated table is blocked by a
  read-only preflight before any plan SQL;
  MariaDB/PostgreSQL default drift is marked `REVIEW`; SQLite default changes
  and primary-key/auto-increment changes without supported migrations remain
  `UNSUPPORTED`;
  duplicate rows and orphan rows remain intact when index/foreign-key changes
  fail; unknown external indexes are preserved and untracked foreign-key
  removals fail closed. Unsupported changes fail closed with `E-DB-006`.
  The legacy `--allow-destructive` option does not approve `REVIEW` changes;
  `--allow-risky` is required after reviewing them. MariaDB/PostgreSQL
  nullability changes require review and tightening checks existing NULL rows
  before any SQL; SQLite nullability and type, foreign-key, and unique-
  constraint alterations remain unsupported. Type and nullability drift are
  evaluated independently. The
  generated MariaDB business acceptance test has passed. The [version
  matrix](database-compatibility.en.md) lists four
  MariaDB Community LTS patch images and the core database/CRUD paths they
  test; this is not MySQL or full feature certification. PostgreSQL runtime
  parity, general data backfills, row/lock risk estimates, and operational risk
  analysis remain outside the 0.2.0 claim. PostgreSQL primary-key and
  serial/identity metadata drift is
  detected and refused; migrations for those metadata changes remain
  unsupported.
- [x] **Release evidence:** the bilingual quickstarts, internal security review,
  full branch CI, workspace checks, four-version MariaDB compatibility matrix,
  and database-backed integration tests pass. A fresh generated MariaDB CRUD
  application passed first-run and repeat-setup acceptance in the isolated
  Docker E2E test. Linux and Windows release binaries were rebuilt byte-for-byte
  identically in their pinned CI toolchains, and both release packages passed
  validation. This is technical acceptance for an experimental release, not a
  novice-user study, Windows clean-host onboarding study, production approval,
  or external security audit; those are not claimed.

The 0.2.0 scope does not require a visual drag-and-drop editor, a model-provider
integration, compiler self-hosting, full formal verification, or PostgreSQL
runtime parity. Keep those as separate roadmap goals; do not blur planned
capabilities into the 0.2.0 release claim.

## Release milestone 0.3.0 (published)

Zelyra [`v0.3.0`](https://github.com/sf1976/zelyra/releases/tag/v0.3.0) was
published as an experimental release on 2026-10-03. The completed [release
plan](release-plans/0.3.0.en.md) records scope, verification evidence, and known
limits. The release workflow built and verified Linux and Windows x86_64
artifacts; the published Linux installer, including checksum, repeat install,
and update check, subsequently passed its smoke test.

The independent human onboarding study was not conducted for 0.3.0. The project
owner explicitly deferred it to 0.4.0. This is risk acceptance, not user-test
evidence; human acceptance is mandatory before the final 0.4.0 release. See the
[decision record](release-readiness/0.3.0-human-gate-decision.en.md).

The current database acceptance evidence is green in [CI run
35571692858](https://github.com/sf1976/zelyra/actions/runs/35571692858): the
four-version MariaDB matrix, schema-safety checks, SQLite regression path,
generated applications, and isolated customer/order workflow all passed.
The clean installed-CLI onboarding path is also green in [CI run
35573616419](https://github.com/sf1976/zelyra/actions/runs/35573616419).

## Release milestone 0.4.0 (published, not fully closed)

Stable `v0.4.0` is published and its artifacts passed technical verification.
The [0.4.0 release plan](release-plans/0.4.0.en.md) remains open: independent
human onboarding acceptance was deferred first to 0.5.0 and, by the newer
project-owner decision, is now deferred to 1.0.0. It has not been conducted.
Manual feedback using the published 0.4.0 CLI also exposed an incorrect
absolute-path invocation for `setup` and unclear expectations for `setup` in a
minimal `init` project. The diagnosis and documentation were corrected for
0.5.0 preparation and regression-checked; published 0.4.0 artifacts do not
contain these corrections. See the bilingual 0.5.0
[study protocol](release-readiness/0.5.0-onboarding-study.en.md) for the record
and its limits. It is not evidence of human acceptance.

## Release milestone 0.5.0 (published)

Stable `v0.5.0` is published from commit `6c0c0e6`. It delivers experimental
Docker bundles for a statically recognized subset, separate schemas and
least-privilege database accounts, and a modular customer/order workflow.
Complete dependency/effect closure, shared schema ownership, and a reusable
multi-connection database module are not included. Technical release gates,
artifact verification, and published install/update/rollback smoke passed.
Human acceptance was not conducted and remains deferred to 1.0.0. See the
[release notes](release-notes/0.5.0.en.md) and
[verification record](release-readiness/0.5.0-candidate-verification.md).

- [🧪] The unreleased 0.4 branch can now generate a commit-pinned Dockerfile,
  a Compose app, and a secret-free `.env.example` from `zelyra module bundle`;
  `--dry-run` also returns a deterministic JSON inventory of intended output
  paths without creating the requested destination; the temporary candidate
  package is checked and removed. Locale JSON files are sorted in the manifest,
  and a repeated-export integration test verifies byte-identical bundle files.
  A separate-container smoke test for an
  imported route passes. Each exported
  app receives its own `DATABASE_URL`, while MariaDB remains external. The
  compiler also rejects recognized cross-module table references without an
  import dependency path (`E-MOD-019`), including tables declared in the entry
  module; shared tables must live in an importable schema module. Tables also
  accept explicit `access` lists for `read`, `write`, and `read_write`;
  recognized cross-module accesses without a matching grant fail with
  `E-MOD-021`. CRUD/forms/auth and unknown SQL accesses require `read_write`.
  These are compiler contracts, not MariaDB grants; schema-change rights and
  unknown SQL forms remain unchecked. Database-consuming modules must also
  directly or transitively import the provider (`E-MOD-022`); an entry-only
  import is not inherited. An entry-local declaration must move to an
  importable module. `context --format=json` now lists the provider, each
  database-consuming module, its direct/transitive binding, and the runtime
  variable and actual `DATABASE_URL` fallback without exposing credentials.
  Runtime remains one connection per process; this is introspection, not
  routing. The MariaDB project generator now places
  the database declaration in
  `src/database.zyl` and imports it from `main.zyl`; this is source separation,
  not multiple independently configurable connections. The
  bundle rejects multiple database definitions with `E-DB-001` before writing
  files; only one project-wide connection is supported. The manifest still
  records `source_closure_complete: false` and
  `complete_deployment: false`. Complete dependency analysis, a modular
  database interface, and technical candidate verification remain open. Human
  acceptance is deferred to 1.0.0. The same
  dependency preview now follows named function calls in form and CRUD action
  bodies to their declarations and source modules; a multi-module integration
  test covers both cases. This expands known edges but does not establish
  complete dependency analysis. Table columns now also link to named type
  aliases, so selecting a schema module includes the alias declaration in its
  known declaration closure; a multi-module regression test verifies the
  resource edge and closure. Typed fields on forms, form actions, and CRUD
  actions now link to their named type aliases as well; an integration test
  checks both form and CRUD resource plans. This remains a statically recognized
  subset. Function-body annotations, record constructors, and SQL result types
  also contribute type edges. MariaDB SQL result mapping now accepts a
  module-qualified record name by removing the module qualifier before
  matching the backing table; focused tests cover the resolver and composed
  project path.
  staged-directory publication now uses atomic no-replace operations on Linux,
  macOS, and Windows, so a destination created during export cannot be
  overwritten; a regression test covers both the collision and successful
  publication cases. Separately, the unreleased branch now supports `pub view`
  and `pub component`; imported
  page/CRUD layout references and recognized component tags in page, view,
  component, and CRUD slot HTML require a public declaration plus an explicit
  import path (`E-MOD-007` / `E-MOD-020`). This is a tested visibility
  increment, not a complete HTML namespace or module contract system.
- [🧪] The generated customer/order Docker rehearsal now backs up and restores
  its business rows with scoped MariaDB accounts, applies an additive schema
  migration, then kills MariaDB during an uncommitted customer update. After
  restart it verifies the committed customer/order rows and migrated table
  remain while the interrupted update is rolled back. This is bounded to a
  disposable MariaDB 11 fixture; complete module closure and schema ownership
  enforcement remain open.

## Release 0.6.0

The scoped [0.6.0 release](release-plans/0.6.0.en.md) shipped a native, pooled
PostgreSQL 16 direct-SQL path for a bounded set of parameter types and
transactions. It does not promise complete PostgreSQL parity or generated
web/CRUD support. The release also added a deterministic route inventory with
collision errors and `zelyra db map`, a read-only mapping of tables and
relationships to source modules that shows differences from the live database.
Module ownership remains advisory and changes neither schema nor permissions.
Independent human acceptance remains deferred to 1.0.0.

## Release 0.7.0

- [🧪] **Experimental release:** local Studio, bounded typed MySQL 8.4.11 SQL,
  invoice tutorial, initial language-0.1 corpus, and a MariaDB tenant CRUD path
  for one declared table. The maintainer security review and mutation rollback
  E2E are recorded in the 0.7 plan. This is limited to MariaDB, one tenant-
  owned table, and CRUD without relations; it is not the complete multi-
  database tenant CRUD required for 1.0.0. No tenant migration or backfill is added.
  Independent security review and human acceptance remain pre-production gates
  for 0.9.9/1.0.0. See the [0.7.0 plan](release-plans/0.7.0.en.md).

## Release 0.8.0

- [🗺️] Add a read-only visual database map and guided CRUD builder. A developer
  selects a connection and table, inspects fields and relationships, previews
  compiler-checked source, and explicitly applies the change. Expand language
  fixtures across grammar, typing, and formatting. Include the bounded local
  MariaDB transactional outbox already under review, with explicit worker
  invocation and at-least-once delivery semantics. See the
  [0.8.0 plan](release-plans/0.8.0.en.md).

## Release 0.9.0

- [x] **Stable release published:** guided
  Studio business workflows, the invoice path, preview-first readable regex
  text editing, and expanded language fixtures are implemented. Database
  claims are limited to the exact server matrix and workflow evidence. Optional
  MariaDB TOTP remains a preview pending independent production security
  review. See the [0.9.0 plan](release-plans/0.9.0.en.md), release notes, and
  [release verification record](release-readiness/0.9.0-candidate-verification.md).

## Product direction: language, compiler, database, and Studio

Zelyra's core product idea is one connected path from readable source through
the compiler and database to a finished business application. Studio should
take on as many common, safely modelled language and framework tasks as possible:
explain valid choices, guide workflows, show errors, and generate checked,
readable Zelyra source. Diagrams and presentations are examples of that broader
direction. Shared JavaScript modules should remain ordinary reusable project
files, with cross-file navigation and diagnostics from Studio. The roadmap
stages these goals across 0.9.2–0.9.8; they are not capabilities of the
released 0.9.0.

The Laravel Migrator is also an implementation driver for Zelyra itself. When
an accepted Laravel mapping is blocked by a missing Zelyra language, compiler,
database, runtime, or Studio capability, record that gap against the release
that needs it and implement it within 0.9.3–0.9.8. Do not label a mapping
"direct" until its generated project runs through the promised workflow. Keep
genuinely ambiguous or unsafe business behavior as explicit manual work, with
its source evidence and reason.

## Release 0.9.1 — IDE foundation

- [🧪] Studio already provides the project explorer, tabs, visible save state,
  undo/redo, project-root containment, and file/span diagnostics. Source-file
  rename and delete require visible confirmation and a current content hash;
  existing destinations are never overwritten, and `main.zyl` and
  `zelyra.toml` are protected. Rename does not update import references. Browser
  end-to-end verification now covers session start and reload, unsaved changes,
  keyboard save, compiler diagnostics, and restart. The session token is removed
  from the address bar and kept for that tab session. API and filesystem checks
  cover stale edits, path traversal, secret files, protected files, and explicit
  CRUD apply. Access remains loopback-bound, and the compiler remains
  authoritative. The tagged `v0.9.1` passed the full CI; Linux/Windows artifacts,
  checksums, SPDX SBOMs, and attestations were published. The bilingual website
  handbook is live; see the [0.9.1 plan](release-plans/0.9.1.en.md).
- Exit evidence: Chromium browser coverage, editor API/security checks, and
  MariaDB/PostgreSQL Studio workflows pass locally. CI must repeat them against
  the exact release candidate. The invoice example opens and runs from the
  workspace.
- [🧪] The invoice tutorial shows net, 19% VAT, and gross amounts from stored
  lines and provides a print-ready view the browser can save as PDF. The German
  standard rate is only an assumption for this learning example; this is not a
  native PDF engine or a complete legally compliant invoice template.
- [🧪] Language line 0.1 uses `#` for line comments and standalone `##` lines
  as non-nesting block-comment delimiters. Existing `//` comments remain
  compatible.

## Release 0.9.2 — IDE language services

- [✅] Add safe UTF-8 text-file operations for exclusive creation, atomic file
  replacement, append, copy, rename, and Result-based deletion. Literal text
  search, replacement, and splitting support the multi-file console notes
  manager in `examples/notes_manager`, including pre-change backups, restore,
  filesystem boundaries, action logging, and automated regression tests.
- [✅] Add the type-checked `assert(condition[, message])` runtime intrinsic.
  A false condition becomes a runtime error, so the inventory/orders, CSV, and
  notes-manager suites produce a failing process status instead of only printing
  a failure line. Inventory state uses atomic replacement and has a Zelyra-level
  save/load round-trip check. `text_trim` removes Unicode whitespace at text
  boundaries; CSV import uses it to reject required fields containing only
  whitespace.

- [🧪] The guided tutorial command starts MariaDB and the web app, then applies
  the schema. The Compose web app gets its database URL from project setup, so
  beginners need not set `DATABASE_URL` or run separate `db setup` and `serve`
  commands. Its responsive theme styles the dashboard, CRUD forms, lists, and
  print view.

- [🧪] Grow Studio into an IDE with a context-sensitive properties sidebar.
  Selecting a file, route, table, field, or diagram element shows the relevant
  valid settings in clear language. Common workflows should use selection and
  properties instead of requiring users to memorize commands or chart APIs.
  While writing, users can request the description and options for the current
  command. The current work already adds file properties, F1 help for core
  language terms, a filterable action finder on Ctrl+Shift+P, and
  compiler-checked diagnostics while typing, suggestions from the compiler
  project model, and F12 navigation to definitions in saved project files. A
  literal project search and Shift+F12 lexical identifier occurrences are also
  available for saved `.zyl` files. Occurrences are not scope-aware semantic
  references. Ctrl+Space also completes parameters and in-scope `let`, loop,
  and match bindings from valid unsaved source. Type inference and
  symbol-level properties remain open. Studio can explicitly run `main.zyl`
  with a 15-second timeout, bounded output, and redaction of recognized
  environment and `.env` secrets. This remains an experimental local task. A
  compiler-backed project map now displays module imports, declaration
  ownership, CRUD/table links, page/view links, and uniquely resolved API
  handlers, with source navigation and explicit incomplete status. It omits
  dynamic and database-query relationships.
- [🧪] Continue the IDE language services: add scope-aware semantic references,
  type-aware completion, symbol/route properties, integrated verify/test tasks,
  and diagnostics that link across the project. Complete deterministic project,
  module, route, and resource diagrams. Keep claims scoped to language 0.1 and
  mark unsupported relationships incomplete instead of guessing.
- Exit evidence: positive and negative multi-file projects verify contextual
  properties and help, completions, live diagnostic ranges, navigation,
  formatter idempotence, task output, and deterministic diagram data;
  unsupported syntax is identified instead of guessed.

## Release 0.9.3 — database workbench

Scope and technical gates are in the [0.9.3 release plan](release-plans/0.9.3.en.md).

- [✅] Add CSV foundations for import and export: parse `String[][]` as a
  nested type, correctly decode and encode quoted delimiters/quotes/newlines,
  and convert decimal text to scaled integers without Float. The
  `examples/csv_catalog` project creates source data, validates fields, logs
  errors, sorts/exports valid records, and automatically checks the round trip.
  CSV is processed as a complete UTF-8 string in memory; streaming is not
  included. The Zelyra tests use `assert` so failures are reflected in process
  status.
- [✅] Add `text_chars(text)` to return Unicode code points as `String[]`. The
  multi-file `examples/labyrinth_solver` uses it to load and validate variable-
  sized grids, run breadth-first search for a shortest path, render results and
  counters, and verify a file round trip.

- [🧪] Fix the invoice tutorial startup defect found after 0.9.2: declarative
  web layouts must load the project theme; the CLI prints the local browser
  address when scaffolding and preserves it when schema setup fails. Studio's
  **Run** action executes console programs and starts a local preview for web
  projects with a clickable address. A new preview replaces the prior one and
  Studio stops the active preview when it closes; **Stop preview** ends it
  immediately. Databases still start explicitly and separately. The tutorial
  is generated as a real imported multi-file project with separate database,
  customer, item, invoice, layout, and dashboard modules. CLI and Studio
  browser E2E evidence covers the web workflow; human acceptance remains for
  1.0.0.
- [🧪] Expand CLI help: `zelyra <command> --help` and nested calls such as
  `zelyra db plan --help` explain purpose, options, examples, and prerequisites
  in German or English without running the command.
- [🧪] Start a read-only Laravel project analyzer in the Zelyra CLI:
  `zelyra migrate laravel <project> --report <path>`. The first static inventory
  already detects
  Laravel/package versions, routes and middleware, controllers, models,
  migrations, validation, views, jobs, and integrations, and links findings to
  source locations. It must not boot the application, invoke Artisan, connect to
  a database, or read `.env` files. Reports distinguish directly mappable,
  partially mappable, manual, and unresolved items and identify a safe next
  step. Start with a documented supported-pattern subset; ambiguous matches
  remain unresolved rather than guessed. The first release scans Composer
  constraints, routes, models, controllers, schema creation, relationships,
  validation entry points, queued jobs, Blade views, and selected integrations
  with source locations in Markdown or JSON. It creates only a new report
  outside the source project. Versioned compatibility mapping, linked project
  graph, package/rule analysis, and scaffold generation continue in 0.9.4–0.9.8.
- [🧪] Grow the IDE database view into a safe workbench: inspect tables,
  columns, indexes, and declared relationships; browse records read-only by
  default; show how source modules own each object. Make the ER diagram
  filterable and navigable so selecting a field or relationship reveals its
  declaration module and using resources. Studio now offers a session-protected
  read-only data browser capped at 25 rows per request and a compiler-checked
  helper to add/edit simple source columns. A declared MariaDB database can be
  created after confirmation when a connection is already configured.
  Connection selection, PostgreSQL/MySQL database creation, and the complete
  reviewed plan/risk view remain open.
- [🗺️] Deliver foreign-key relationships as an end-to-end database feature by
  1.0.0: declare references in Zelyra table fields, validate target table and
  column types in the compiler, create and inspect real constraints, and show
  relationship metadata in the Studio map. Ship the supported create/change
  workflows separately for MariaDB, MySQL, and PostgreSQL. Schema plans must
  detect orphan rows before adding a constraint, preserve data on failure, and
  require review for risky changes; unsupported actions fail closed. The
  default delete behavior is restrictive. Any explicit cascade or set-null
  behavior must be declared, type-checked, and covered by each backend's
  integration matrix before it is advertised.
- [🗺️] Extend tenant-filtered generated CRUD beyond the experimental MariaDB
  path: bind tenant selection to the authenticated user's active membership,
  require the resource permission, and enforce the tenant predicate in list,
  detail, create, edit, update, delete, and restore operations. Tenant keys are
  server-bound and cannot be selected through submitted fields or exposed as
  ordinary CRUD filters. Once foreign keys land, related-record choices and
  writes must also prove that referenced rows belong to the active tenant.
  Custom SQL actions on tenant-owned data must be tenant-aware or be rejected
  at compile time. Exit evidence includes two-tenant positive and negative
  integration cases for every mutation and read path, including membership
  revocation and forged/conflicting selectors.
- [🧪] Let users add and edit table columns through the properties sidebar.
  Show the complete schema plan, impact, and risks; run compiler checks and
  require explicit confirmation before applying changes. Let users choose the
  database backend and connection, then create the project database from Studio
  where the backend and granted privileges support it. Clearly explain
  unsupported combinations and never store or print credentials in the browser.
  Add/Edit for simple source columns is compiler-checked, hash-bound, and
  explicitly confirmed. Key, unique, and defaulted columns cannot be edited
  visually. Backend/connection selection and PostgreSQL/MySQL database
  creation remain open; MariaDB creation uses an existing configured URL.
- [🗺️] Prepare typed, read-only data sources for metrics so 0.9.4 can offer
  selections without free-form SQL. Mutations and generated schema changes
  require a reviewed plan and explicit confirmation.
- [🗺️] Plan reusable JavaScript ES modules as project files: keep shared
  functions once in a clear asset/client area and import them from multiple
  pages. Studio should find imports and exports, show cross-file references,
  and provide relevant help and error locations. Common browser tasks can also
  have simple Zelyra building blocks; those must not replace normal JavaScript
  or existing JS libraries. Specify module wiring, asset output, security
  boundaries, and interoperability before implementation.
- Exit evidence: separate MariaDB, MySQL, and PostgreSQL tests match the published
  database matrix. Unsupported schema actions fail closed, stale plan hashes or
  database state block apply, read-only browsing is enforced, and credentials
  never enter editor output, URLs, diagnostics, or browser storage.

## Release 0.9.4 — CLI, setup, and tutorial reliability (complete)

- [✅] Audited every documented top-level and nested CLI command, its options,
  help output, successful path, and expected error path. Reproduce the reported
  setup and database problems, correct the behavior and explanations, and keep
  an English/German command matrix with regression coverage. `db create` must
  clearly emit SQL only; `db setup` and `setup <directory> --all` must identify
  their actual database and schema effects.
- [✅] Made setup progress visible while Docker Compose builds and starts the
  application. Surface the final schema-setup failure details without exposing
  credentials, and print the actual application URL after startup.
- [✅] Kept the invoice tutorial's protected `.env` available with and without
  `--no-start`. Verify from Studio that the preview uses the project database,
  then exercise customer form load, create, redirect, and list. When a query
  fails, show a safe next step to check the database and applied schema. Open
  the default browser after successful tutorial startup and print the URL in
  headless environments.
- [✅] Create a missing MariaDB database from Studio: after explicit user
  confirmation, use protected local Compose admin credentials when available,
  otherwise try the configured account. Do not require a host `mariadb`
  executable or send credentials to the browser.
- Exit evidence: bilingual command/help coverage has no missing documented
  command; `setup --all` is exercised against an isolated MariaDB Compose
  project; the Studio-compatible customer flow passes against MariaDB; and the
  complete workspace test suite and release metadata checks pass.

## Work staged for 0.9.5–0.9.8

The product work below remains part of the 1.0.0 plan, but is staged so each
release has testable acceptance criteria instead of treating the full IDE and
language backlog as one 0.9.4 change.

- [🧪] Language type coverage: exclusive range loops, payload-free nominal
  enums, calendar/UTC timestamp operations, Decimal quantization, and safe
  value-semantic record/array updates are added in 0.9.8. The 0.9.9 branch adds
  named typed function values, bounded generic functions, and payload enums.
  Generic user-defined records/enums remain open; a Zelyra-native
  identity-bearing business entity is not required unless a concrete use case
  demonstrates a need. Keep records value-based and preserve the explicit
  `Int`/`UInt` and `Float`/`Decimal` model. Update compiler, runtime,
  diagnostics, compatibility fixtures, Studio help, and `examples/type_system`.
  Before the 0.9.9 freeze, positive, expected-compiler-error,
  expected-runtime-error, and serialization checks must pass with no unexpected
  failures.
- [🗺️] Extend the Laravel analyzer from inventories to evidence-linked route,
  middleware, controller, model/relation, migration/table, and view graphs.
  Emit Markdown and JSON with source locations, package and validation findings,
  unresolved edges, versioned mappings, and explicit manual-work and security
  findings. Later add opt-in, separate-project scaffolding with provenance;
  never copy secrets or production data or claim automatic business parity.
- [🗺️] Grow Studio from its existing safe CRUD/schema tools into reviewed
  relational CRUD design, foreign-key selection, and typed chart configuration
  through the properties sidebar. Then add compiler-checked diagrams and
  presentation exports. Keep generated queries typed and read-only, enforce
  permissions and tenant boundaries, inspect the complete diff, and require
  explicit apply. Verify each database backend only for the operations it
  supports; arbitrary client hydration remains out of scope.

## Release 0.9.5 — first-party mail and SMTP

- [x] Expanded the existing Laravel analysis into a versioned compatibility
  ruleset for authentication, policies/permissions, business logic,
  transactions, money fields, jobs, integrations, file handling, and views.
  Mark security-sensitive or behavior-dependent findings for human review,
  including status changes, totals, side effects, and failure handling. Keep
  static analysis independent of PHP packages and a running Laravel environment.
- [x] Added the first explicit application mail API without a mandatory
  provider: MIME text/HTML, SMTP authentication, implicit TLS, STARTTLS, private
  certificate authorities, bounded messages, and integration with the existing
  MariaDB outbox. Dispatch remains explicit; TLS never silently downgrades.
  Document email capabilities and the local test sink.
- [ ] Add safe named templates and bounded file attachments in 0.9.7 alongside
  recipient-aware notification delivery; use shared size, escaping, and source
  checks.
- Exit evidence passed on the exact candidate: local SMTP end-to-end test with a trusted local CA, STARTTLS,
  and authentication; plus tests for rejected configuration, size limits,
  header injection, secret redaction, capability checks, and transactional
  enqueueing. Document delivery and its duplicate window in both languages.
  See the [0.9.5 plan](release-plans/0.9.5.en.md).

## Release 0.9.6 — notification center

- [🗺️] Add opt-in scaffold generation with
  `zelyra migrate laravel <project> --output <target>`; allow `--report` and
  `--output` together. Generate a separate Zelyra project only when requested,
  preserve source attribution and mapping-rule identifiers in generated files,
  and never copy secrets, `.env` values, personal records, or production data.
  Refuse overlapping source/report/output paths and unsafe existing targets.
  The report must distinguish generated scaffolding from transferred business
  behavior, and every generated project must pass the matching Zelyra compiler.
  Treat each blocker in an accepted mapping as a Zelyra implementation item in
  the same release train, and close it before calling that mapping supported.
- [🗺️] Add a tenant-scoped shared in-app notification feed with unread counts,
  pagination, expiry filtering, soft-delete archive, and editable preference
  records. This first slice does not claim per-user read receipts, scheduled
  retention deletion, or event-triggered email; those require recipient-aware
  delivery and are planned for 0.9.8. Keep this slice useful with SMTP disabled.
- Exit evidence: MariaDB integration proves a member cannot list or count a
  different tenant's notifications, archived and expired items are excluded as
  configured, and guessed cross-tenant IDs stay hidden. Localization, generated
  forms, and failure states have coverage. No external push service is required.

## Release 0.9.7 — Studio, invoice tutorial, and hardening

- [✅] Split the invoice tutorial between `main.zyl` and feature modules, with
  a desktop dashboard backed by real metrics and a guided customer/item/invoice
  flow. The Tabler CSS component is optional, local, and MIT-licensed; no CDN
  dependency. Keep the learning path's net, 19% VAT, and gross print output.
- [✅] Fix project-map gaps: resolve views across modules only within the local
  module or through imported public views, include CRUD layouts, and show table
  views. Explain limits and unresolved relationships with localized stable
  reasons; do not guess SQL relationships.
- [✅] Add responsive browser E2E for desktop and narrow viewports, real
  metrics, generated CRUD forms, offline local Tabler delivery, and printable
  invoices.
- [🗺️] Deliver personal read receipts and recipient authorization, bounded
  retention, safe templates/attachments, and optional SMTP in 0.9.8. Verify
  atomic enqueueing, idempotent retries, cross-tenant/recipient IDs, and
  duplicate delivery behavior.
- [🗺️] Harden Laravel analysis for tenant boundaries, authorization,
  downloads/uploads, payments/accounting, and public endpoints by 0.9.8.
  Missing or ambiguous evidence requires manual review.
- [🗺️] Close the promised MariaDB, MySQL, and PostgreSQL workflow matrix for
  1.0; document exact server versions, supported workflows, and limitations.
  Verify relations, TLS, backup/restore, and tenant-filtered CRUD with negative
  authorization tests.
- Exit criteria: the project-map regression resolves the imported tutorial
  layout, browser checks show real metrics, and all findings/backend limits are
  documented. Full scope: [0.9.7 plan](release-plans/0.9.7.en.md).

- [🗺️] Extend the notification center with per-user read receipts, recipient
  authorization, bounded retention, safe named templates, and optional SMTP
  delivery through the transactional outbox. Verify atomic enqueueing,
  idempotent retries, cross-tenant and cross-recipient ID attacks, and duplicate
  SMTP delivery behavior.
- [🗺️] Harden Laravel migration analysis for tenant boundaries, authorization,
  downloads/uploads, payments/accounting, and public endpoints. Trace evidence
  through routes, middleware, controllers, models, and relations where the
  supported syntax permits; flag manipulated-ID and cross-tenant risks. When
  static evidence is missing or ambiguous, require manual review and never
  silently omit the behavior. Add fixtures for tenant isolation, foreign keys,
  transactions, decimal money, permissions, and file storage.
- [🗺️] Close the promised MariaDB, MySQL, and PostgreSQL workflow matrix for
  1.0, including schema inspection, migrations, CRUD, transactions, TLS, backup,
  and restore where each backend claims support. Complete independent review
  of authentication, MFA, tenant isolation, authorization, CSRF, SMTP secrets,
  and Studio mutation boundaries. Resolve every release-blocking finding.
- [🗺️] Run the complete tenant-filtered CRUD authorization matrix against the
  exact supported MariaDB, MySQL, and PostgreSQL versions. Cover tenant
  selection, membership and permission checks, generated list/detail and
  create/update/delete/restore paths, relation ownership, and fail-closed
  behavior when context or membership is missing or revoked. Document the
  supported tenant model and migration expectations; do not imply that
  existing installations are automatically backfilled.
- Exit evidence: exact server versions and limitations are published; each
  supported workflow has CI evidence, negative authorization tests, and a
  maintainer-reviewed disposition for every security finding. Do not claim
  universal SQL parity.

## Release 0.9.8 — production-readiness rehearsal

- [✅] Delivered the language-stabilization slice: controlled deep-call
  limits, complete return paths, direct `Int::MIN`, calendar/UTC arithmetic,
  Decimal quantization, payload-free enums, exclusive integer ranges,
  value-semantic record/array updates, a tagged Result JSON codec, and
  iterative handling of long expressions. Workspace tests, Clippy, formatting,
  324 handbook examples, all 80 corpus cases, 100 repeat runs, and 300 integer
  division/remainder plus 100 Decimal reference checks passed. The 0.9.9
  rerun closes the ten earlier language-gap probes; four bounded observations
  are documented in the specification and type matrix.
- [✅] Studio's light appearance now covers the editor, project navigation,
  properties, help, database workbench, task finder, and dialogs. Browser E2E
  verifies persistence, keyboard access, consistent surfaces, and at least
  4.5:1 contrast for text and syntax tokens. At 360 CSS pixels, the work
  surface and theme control stay usable without horizontal overflow. The
  broader IDE work continues with the visual relational and chart workflows
  planned for 0.9.9.
- [✅] MySQL Server 8.4.11 now passes an isolated schema workflow through
  `db setup`, `inspect`, read-only `map`, reviewed `plan`, explicitly approved
  `apply`, and `history`. The CI job also checks parameterized SQL queries.
  This does not prove full CRUD/auth, MFA, TLS, backup/restore, or general
  MariaDB parity; the backend matrix states the limits.
- [🗺️] Carried to 0.9.9: complete the supported Laravel Migrator scope and its versioned
  compatibility matrix. Verify read-only analysis, secret/PII redaction,
  source-location accuracy, route-to-data relationship reports, ambiguity
  handling, path separation, provenance in generated files, and compiler-valid
  output on representative Laravel fixtures. Run generated applications through
  real CRUD workflows on the supported databases, including the supported
  relation, tenant, permission, transaction, and money cases. Resolve any
  Zelyra capability that blocks an accepted mapping before 0.9.9 exits. Document
  supported Laravel and package patterns plus known limits. No automatic
  business-logic or security parity claim is made; the tool supplies an
  auditable migration starting point.
- [🗺️] Carried to 0.9.9: rehearse clean installation, upgrades, rollback, migration, backup and
  restore on supported operating systems and databases. Finish operator and
  user documentation, dependency/license review, resource limits, error
  redaction, reproducible artifacts, SBOM/provenance, and offline workflows.
  Verify diagrams and presentations in clean environments, including accessible
  reading, stable exports, and secret redaction. Measure startup, common CRUD
  paths, and bounded resource use; publish results without unsupported
  performance promises.
- [🗺️] Close the mandatory 0.9.8 carry-over in 0.9.9: clean-environment and
  database rehearsals, security/dependency dispositions, integrated
  Studio/tutorial/mail/notification flows, Laravel Migrator E2E, and chart and
  presentation evidence. See the [0.9.8 plan](release-plans/0.9.8.en.md) and
  [0.9.9 plan](release-plans/0.9.9.en.md).

## Release 0.9.9 — feature freeze and final technical candidate

- [✅] Typed Decimal tableview presentation retains exact digits without added
  fractional padding; ordinary text and raw data keep their representation.

- [✅] Correct setup dependency after precision hardening: MariaDB first,
  schema in a separate container run, web service only after success;
  migration approvals remain enforced.

- [✅] Decimal package: explicit SQL scale, lossless JSON transport, exact
  forms/filters and PostgreSQL NUMERIC decoding; aliases, numeric boundaries,
  intermediate overflow and controlled resource errors are tested.
  See [rules](decimals.en.md) and [package report](release-readiness/0.9.9-exact-decimals.en.md).
- [✅] Calendar/UTC arithmetic, typed form/HTTP input and native SQL
  Date/Time/Timestamp parameters/storage pass on MariaDB, MySQL and PostgreSQL;
  UTC sessions and exact time precision are enforced. See [rules](dates.en.md)
  and [SQL evidence](release-readiness/0.9.9-calendar-sql.en.md).
  The SMTP/reset fixture accounts for guarded suppression of superseded
  delivery jobs and verifies the retained replacement token before continuing.
  Generated-business readiness checks honor mandatory metadata access before
  startup, including controlled, redacted failure when the database is absent.
- [✅] Explicit `sql_decode<T>(sql<…> { … })` materializes scalar/record/array
  values with checked cardinality, projection, native type families and NULL
  flags. Exact numbers and downstream calendar operations pass on three real
  backends; legacy raw-row HTTP/JSON is retained. See [rules](sql-results.en.md)
  and [evidence](release-readiness/0.9.9-typed-sql-results.en.md).

- [✅] Edit snapshots preserve native NULL flags, reject stale NULL/literal-text
  changes before writing, and render NULL separately from literal `\N`.
  Omitted implicitly nullable fields bind SQL NULL; required/readonly rules stay.
  MariaDB/MySQL HTTP and malformed-metadata regressions pass. See
  [rules](edit-snapshots.en.md) and [evidence](release-readiness/0.9.9-null-edit-snapshots.en.md).

- [✅] Native decision transaction foundation covers PostgreSQL/MariaDB/MySQL
  on one connection, rollback/unwind, swallowed SQL errors and pre-commit/request
  deadlines. [Rules](decision-transactions.en.md), [evidence](release-readiness/0.9.9-decision-transactions.en.md).

- [✅] PostgreSQL form decisions execute tenant membership, resource recipient
  checks, locked row snapshots (NULL vs. `\N`), business mutations, and atomic
  unchained audit writes within the same native transaction and connection.
  Tampered tenant/foreign keys, revoked membership during lock wait (two-connection
  race), and audit errors roll back atomically. Chained PostgreSQL audit remains
  diagnostically rejected. [Evidence](release-readiness/0.9.9-postgres-form-decisions.en.md).

- [✅] Database matrix, transactions, and relational CRUD on MariaDB 11.4.13,
  MySQL 8.4.11, and PostgreSQL 16.15: setup/introspection of real foreign keys,
  migration preflight orphan rejection (`error[E-DB-005]`) with data preservation,
  hardened MySQL write locks (`innodb_lock_wait_timeout`), tenant-isolated
  selection lists, tamper protection (422), relational join display, and
  restrictive deletion with ordered child-then-parent deletion.
  See [evidence](release-readiness/0.9.9-relational-crud-matrix.en.md).

- [🗺️] Freeze language, CLI, runtime, databases, IDE, mail, notification, and
  tutorial scope. Complete every accepted 0.9.1–0.9.8 requirement and run the
  complete technical gates on an immutable candidate. Prepare exact 1.0.0
  human-study materials. At this point independent human acceptance should be
  the only remaining gate; do not claim production approval or run acceptance
  against 0.9.9.
- [✅] Language review against the 0.9.9 source build: 80 cases with no
  unexpected outcomes, 20 tasks, 35 controlled negative cases, 100 repeats,
  and 400 independent numeric comparisons passed. The four observations and
  Linux-only scope are recorded in the
  [review report](release-readiness/0.9.9-language-review.en.md). The corpus
  was rerun after the Clippy compatibility fix in `1bf09ea`, using compiler
  SHA `89b880d753e12ac09b2fbb4dc754586d18c7a808845b991b331cb1ae00153c0d`.
- [🧪] Rust package tests, formatting, and Clippy plus installer, clean MariaDB
  onboarding, and generated Docker/module bundle E2E checks pass locally on
  `1bf09ea`. CI and packaging passed on documentation descendant `8db093c`;
  later source packages and the final candidate need their own CI. See the
  [technical rehearsal](release-readiness/0.9.9-technical-rehearsal-2026-10-12.en.md).
- [🗺️] Close the remaining CLI, setup, database, migrator, security,
  documentation, and packaging gates. General constraints/traits, closures,
  and generic function references remain explicit language boundaries. The
  [0.9.9 plan](release-plans/0.9.9.en.md) lists the testable criteria.
- [✅] Add and verify an optional colored CLI help mode with `ZELYRA_COLOR`,
  `NO_COLOR`, and `CLICOLOR_FORCE`, plus a brief Studio startup splash that
  respects the persisted appearance and reduced-motion preference.
- [✅] Generic functions, records, and enums are implemented on the 0.9.9
  branch. Type arguments are inferred or explicit, including through nested
  records, arrays, `Option`, and `Result`. Conflicting, missing, and wrong-arity
  types have regression coverage. The type-system example includes module
  imports and positive/negative cases. Persistent SQL columns explicitly reject
  generic records. Payload enums and named typed function values/indirect calls
  also pass focused positive and negative tests, including capability
  propagation. General constraints/traits, generic aliases, closures, and
  generic function references remain outside this supported scope.
- [🧪] Studio charts now support fixed aggregates, exact text filters,
  inclusive `DATE` ranges, safe parameter binding, saving and reloading chart
  configurations, and local presentation/PDF previews. MariaDB and PostgreSQL
  browser/database E2E checks pass. Saved SQL views, application-page embedding,
  compiler validation of report files, and full accessibility/export evidence
  remain open release criteria.
- [✅] Persistent MariaDB reset limits, bounded cleanup/capacity, safe operator
  errors, and reset-storage module dependencies pass positive and negative
  checks. Generated SQL names respect backend limits throughout creation and
  planning; long declarations fail before SQL execution. Rust, MariaDB SMTP/
  quota, and PostgreSQL schema checks are recorded in the
  [package report](release-readiness/0.9.9-reset-and-schema.en.md).
  Independent security review remains open.
- [🗺️] Add visual form and output editors with a property sidebar for fields,
  validation, database/table binding, column selection, filters, sorting,
  search, pagination, and charts. Generate editable Zelyra source and local
  styles with compiler-backed previews and protection for manual edits.
- [✅] A bounded Zelyra-style class model now provides typed constructors,
  shared reference identity, identity equality, field reads/updates, generic
  classes, and optional fields. Runtime checks reject reference cycles and
  parallel mutation; JSON/API/SQL boundaries reject class references. Behavior
  uses ordinary functions with explicit receiver parameters. Methods, closures,
  and inheritance syntax remain outside the 0.9.9 scope.
- Exit criteria: no open implementation, security, database, migration,
  packaging, or documentation blocker remains. If one remains, 0.9.9 is not
  complete. See the [0.9.9 plan](release-plans/0.9.9.en.md).

A general queue platform remains beyond 1.0.0. The 0.8 outbox is a bounded,
local MariaDB feature and does not imply a scheduler, distributed workers, or
exactly-once delivery. Complete SQL parity, arbitrary client hydration,
compiler self-hosting, native backend, mandatory cloud/AI services, telemetry,
and unsupported performance claims remain excluded.
## First productive release 1.0.0

`v1.0.0` is the first productive publication and the mandatory target for all
independent human onboarding and acceptance studies deferred from 0.3.0,
0.4.0, and 0.5.0. No earlier release may imply those studies were completed.
Before stable `v1.0.0`, publish an immutable release candidate after the
technical gates pass, have independent non-developer participants use the
candidate and shipped documentation, fix and re-verify any blockers, and record
redacted observations and the owner decision against the exact tested commit.
The study scope must match the final 1.0.0 product; automated CI, internal
rehearsals, and owner feedback do not substitute for participant testing.

## Future language, database, and ergonomics evolution (post-1.0.0)

- [x] **1.1.0 Studio and standalone LSP (released):** See the verified
  implementation summary in **Current milestones**, the bilingual
  [release notes](release-notes/1.1.0.en.md), and the detailed
  [work log](release-plans/1.1.0-studio-deep-native-progress.en.md). The
  work log records tested limits for semantic rename, preview isolation,
  analysis cancellation, bundle size, browser behavior, and release artifacts.

To boost developer ergonomics, flexibility, and architectural modularity without compromising
Zelyra's core tenets (static security boundaries, deterministic business arithmetic, digital
sovereignty), the following extensions are explicitly scheduled for post-1.0 development:

- [ ] **Modular database adapter architecture (`DatabaseAdapter` SPI / traits):**
  Replacing hardcoded backend branching in core crates with an extensible adapter interface.
  Each driver adapter encapsulates introspection, schema migration (`db apply`), data type mapping,
  transaction lifecycle, lock management (`FOR UPDATE`, query deadline and timeout steering),
  and dialect-specific SQL emission. This enables integrating additional relational and specialized
  databases (e.g. Microsoft SQL Server, Oracle, CockroachDB) via modular adapters without modifying
  the compiler core or web framework.
- [ ] **Multi-database integration (multiple databases / polyglot persistence):**
  Support for declaring and managing multiple independent database connections within a single
  Zelyra application (e.g. primary relational OLTP database for tenant CRUD transactions, dedicated
  read replicas, or separate databases for analytics, reporting, cold storage, or third-party legacy
  data). Declarative binding of schemas, modules, and queries to named database adapters
  (`database "secondary" { ... }`) with full static tenant isolation and capability enforcement.
- [ ] **Unified native Query AST:** Replacing residual string-interpolated query paths with
  an internal query syntax tree targeting MariaDB, MySQL, PostgreSQL, and future adapters in
  a dialect-neutral, type-checked manner.
- [ ] **Non-capturing lambdas (`|x| expr`):** Syntactic support for compact, anonymous
  transformation functions without outer environment capture. Incurs zero heap allocation or GC
  overhead and preserves the deterministic memory model.
- [ ] **Headless background tasks (`task Name { ... }`):** Dedicated syntax and runtime
  support for periodic jobs, batch pipelines, and background processing while enforcing the
  same static tenant and database capability boundaries without HTTP routing constraints.
- [ ] **Actionable compiler diagnostics ("Did you mean?"):** Enriching type and schema
  mismatch diagnostics (`E-SQL`, `E-CRUD`) with exact, source-anchored fix suggestions to
  streamline developer experience while maintaining strict type enforcement.

## Real-world acceptance applications

- [~] The machine-management application is available as a MariaDB template
  with localized machine/department views, search and category/status/area
  filters, plus an optional 30-record fictional SQL fixture. Generated-project
  MariaDB integration tests import the fixture twice and verify the records
  through HTTP; the real application is also tested in all German/English and
  Learn/Work combinations. Novice-tested clean-machine onboarding and
  production hardening remain open. Native seed/fixture commands remain
  optional roadmap work.
- [~] Customer/order acceptance application with joins, aggregates, CRUD
  forms, and a custom project shell is included and passes the reusable
  MariaDB tableview E2E path; permissions and clean CI evidence for the
  primary application remain open.
- [ ] Multi-user inventory application with transactions and concurrent edits.
- [~] A generated Docker Compose deployment with an independently configurable
  web port is tested; production hardening remains open.
- [~] Rust-free self-hosted installation is available for published Linux and
  Windows x86_64 assets; more platforms remain open.

This file must be updated whenever a milestone changes status or a design
decision creates a new required or optional work item.

**1.9.7 delivery audit:** The original scope audit added mandatory bilingual release gates; the owner amended the calendar-worker and production-snapshot items on 2026-12-05. Existing green CI alone does not establish completion. The release guard checks every retained gate in both languages.

**1.9.7 SQL set queries:** Top-level `UNION`/`UNION ALL`, including non-recursive CTEs, now verify tenant predicates and nominal parameter identity independently in every branch. Column aliases, parameter types and tableview projection checks remain branch-local. Public record-token queries still reject set operations; parenthesized sets, subqueries and `INTERSECT`/`EXCEPT` remain unsupported.

**1.9.7 diagnostic language and catalog:** The CLI accepts global `--error-language en|de`; invalid, missing, or duplicate selection fails with `E-CLI-002` (unsupported input is never echoed to the terminal). The reviewed bilingual catalog covers `E-IO-001`, `E-LEX-001`, `E-PARSE-001`, `E-NAME-001`, `E-TYPE-001`, `E-CAP-001`, `E-PRIVACY-001`, `E-TENANT-003`, `E-SQL-004`, `E-RUNTIME-001`, and `E-BUSINESS-014` with evidence-based remedies (`Solution:`/`Lösung:` and JSON `remedy`), while unrecognized messages stay intact with speculative remedies suppressed. JSON codes, files, and source spans remain invariant across languages, and `E-RUNTIME-001: division by zero` is verified across `ast`, `mir`, and `bytecode` in both languages. The dynamic four-eyes self-approval path reports `E-BUSINESS-014` with localized HTML forms and structured 422 JSON (`code`, `message`, `field`, `remedy`). The `diagnostics` release gate is complete.

**1.9.7 PostgreSQL email outbox follow-up:** Runtime `mail_queue` and the
operator outbox CLI now use the database backend's PostgreSQL dispatch. An
ignored live CLI integration test and CI job cover explicit setup, a Zelyra
transactional enqueue, and JSON inspection on a disposable PostgreSQL
database. The existing PostgreSQL outbox test covers worker retry/recovery;
the complete local TLS SMTP sink scenario, including a delivered `.ics`
attachment, runs against MariaDB and PostgreSQL. The broader shared-email gate
remains open.

**1.9.7 public HTTPS transport:** The system connector passed a live request to
`https://example.com/` with verified TLS and its public-only DNS-pinned
resolver. CI runs the same integration test; deterministic negative tests
cover unsafe URL forms, DNS answers, address ranges, and redirects. The
network release gate is checked.

**1.9.7 calendar booking notification slice:** The runnable booking example
queues confirmation, cancellation, update and reminder emails through the
project-defined typed `BookingNotificationMail` view. Applications can
customize its escaped HTML in source; the runtime strips the view's empty
content slot before queueing. Live MariaDB and PostgreSQL acceptance verifies
message rendering, no duplicate on idempotent retry, and rollback of outbox
rows with business transactions. Reminder queueing remains explicitly started
by an operator or external scheduler. Complete provider synchronization and
the worker are deferred beyond 1.9.7 by owner amendment (2026-12-05); see
the calendar corrections below.

**1.9.7 storage lifecycle (`storage-lifecycle`):** Tenant storage accounts now
support `provider_label`, `location`, `operator`, `quota_bytes`, and `active`
with operator templates for Wasabi S3, Google Drive, and Microsoft OneDrive.
Permission- and audit-gated routes (`/__zelyra/storage/account`, `/status`, and
`/versions/restore`), the persistent `_zelyra_storage_transfers` journal with
`zelyra files transfers setup|list|recover`, and S3 version restoration without
bypassing Object Lock are verified on MariaDB and PostgreSQL.

**1.9.7 privacy and retention (`privacy-retention`):** Durable privacy ledger
tables (`_zelyra_privacy_file_subjects`, `_zelyra_privacy_erasure_tombstones`,
`_zelyra_privacy_keys` via `zelyra privacy setup-ledger`), tenant- and
audit-gated endpoints (`/__zelyra/privacy/subjects/{subject_id}/export|erase`,
`/__zelyra/privacy/keys/rotate|revoke`), explicit `502` partial-failure
reporting on Object Lock writes, and tombstone-enforcing backup restores
(`zelyra files restore`) are verified on MariaDB and PostgreSQL.

**1.9.7 shared email (`email`):** Selectable tenant accounts, permission/role
enforcement, Mailjet/Mandrill adapter mocks, signed Mandrill callbacks, local
TLS SMTP sink with `.ics` attachments, graphical delivery admin UI
(`GET /__zelyra/mail/delivery/ui`), and selective terminal retention pruning
(`zelyra outbox prune-retention`) are verified on MariaDB and PostgreSQL.

**1.9.7 calendar corrections:** The booking example binds customer email to
its idempotency hash. Month counts use the declared occupying states, and
cross-day event labels include dates. Existing example hashes require upgrade
consideration; provider synchronization/worker is deferred beyond 1.9.7 by
owner amendment (2026-12-05). Chromium checks
authenticated views without JavaScript, the public JSON routes, and the public
booking/cancellation/rescheduling forms on both databases. The booking form
now offers resource-local slot suggestions; rescheduling still accepts manual
UTC intervals.

The calendar example also accepts caller-provided reminder subject and body via
`queue_booking_reminders_with_message`; this does not add a template editor.

Authenticated calendar views can export their selected window with `format=ical`;
the export uses tenant authorization and audit, omits customer data, and does
not replace the optional token-bound public feed or provider synchronization.

The calendar example can add and deactivate tenant-bound weekly availability
rules using the booking resource lock. The calling application must enforce
administrative permissions and audit; schedule HTTP/UI remains open.
The example also replaces date exceptions atomically under the same lock;
empty windows close the date, and existing bookings are retained.
An exception can also be cleared to restore the weekly schedule.
Trusted-tenant booking-token building blocks in the example use hash-only
storage, 15-minute expiry, revocation, and single-use transactional reservation.
An opt-in public booking endpoint resolves the tenant from the token hash and
checks token consumption, booking and audit in one transaction on MariaDB and
PostgreSQL. Separate trusted-tenant cancellation-token building blocks bind one
booking and atomically consume the token with cancellation, audit and outbox.
Operators can issue, list and revoke cancellation tokens locally by ID; local
commands do not authenticate the operator. A server-rendered action page now
provides a token-bound slot picker for public booking plus cancellation and
rescheduling forms. Authenticated, audited issue/revoke now covers booking,
cancellation, rescheduling and feed tokens; local operator commands remain for
trusted embedding callers.
Rescheduling retains manual UTC input.
Direct feed subscriptions use a GET URL with a separately issued, revocable
30-day token.
The [provider adapter](calendar-provider.en.md) offers embedding callers
bounded Google/Microsoft event creation and conditional Google updates with
mock-host coverage. It is not yet a complete synchronized, audited worker.

An independently enabled public cancellation endpoint resolves one booking from a
single-use token and commits cancellation, token use and audit together. The
public action page now provides the cancellation form; direct feed subscriptions
are available through the GET feed endpoint.

Trusted-tenant rescheduling tokens bind one booking and commit token consumption
with the checked reschedule, audit and outbox. Local operator commands can issue,
list and revoke tokens; the public action page now provides a rescheduling form.

Rescheduling tokens now bind the resource at issuance and reject a different
resource at redemption; older unreleased example schemas require a reviewed migration.

An independently enabled public endpoint permits time-only rescheduling on the
resource bound to the single-use token; tenant, booking and resource IDs are
resolved server-side. Rescheduling still accepts manual UTC values. Booking
offers a token-bound free-slot picker using the resource time zone; persistent provider synchronization/worker is deferred
beyond 1.9.7 by owner amendment (2026-12-05).

Feed-token operator primitives issue resource-bound hash-only tokens with
15-minute request-token expiry and audited revocation. A separate operator task
issues 30-day subscription tokens. The GET URL is audited, revocable, bounded,
and omits customer data; query bearers require protection and request-target
logging must be disabled.

Optional token-authenticated POST and GET routes return a bounded, audited
iCalendar feed for one resource without customer details. The 15-minute token
supports individual requests; the separate 30-day token supports subscriptions.

Direct authenticated calendar navigation accepts narrowly checked top-level
Fetch Metadata; cross-site and mutating requests remain protected. Chromium
checks views, print and tenant isolation without JavaScript on both databases,
and checks public booking, rescheduling, cancellation and feed requests in a
real browser. Chromium also submits each public action form on both databases.
Booking uses resource-local slot suggestions and clears them if date, duration,
or capacity changes; rescheduling retains manual UTC.
