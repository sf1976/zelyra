## Unreleased

## 1.9.8 — Functional Calendar Scheduling

- Add typed RFC 5546 booking requests and cancellations with persisted
  sequence numbers and transactional outbox delivery. / Typsichere
  RFC-5546-Buchungsanforderungen und Stornos mit gespeicherten Sequenznummern
  und transaktionaler Outbox ergänzen.
- Complete bilingual CLI help for storage transfers and the privacy ledger. /
  Zweisprachige CLI-Hilfe für Speichertransfers und Privacy-Ledger ergänzen.

## 1.9.7 — Shared Business Capabilities

- Add calendar bindings, availability and capacity primitives, tenant-scoped
  views, and a transactional booking example. / Kalenderbindungen,
  Verfügbarkeits- und Kapazitätsfunktionen, mandantengebundene Ansichten und
  ein transaktionales Buchungsbeispiel ergänzen.
- Add opt-in token-bound JSON endpoints for public booking, cancellation,
  rescheduling, and bounded iCalendar feeds. The interactive public calendar
  UI, direct feed subscriptions, and complete provider worker remain open. /
  Optionale, tokengebundene JSON-Endpunkte für öffentliche Buchung, Stornierung,
  Umbuchung und begrenzte iCalendar-Feeds ergänzen. Öffentliche Kalender-UI,
  direkte Feed-Abonnements und vollständiger Provider-Worker bleiben offen.
- Extend tenant storage, privacy and retention operations, email delivery
  administration, tenant authorization, SQL checking, and bilingual
  diagnostics. / Mandantenspeicher, Datenschutz und Aufbewahrung,
  E-Mail-Verwaltung, Mandantenrechte, SQL-Prüfung und zweisprachige Diagnosen
  erweitern.

## 1.9.6 — Tenant-Aware Business Actions and Public Pages

- Add read-only public-token pages with verified tenant and record identity,
  strict SQL predicates, and cache protection. /
  Schreibgeschützte Public-Token-Seiten mit geprüfter Mandanten- und
  Datensatzidentität, strengen SQL-Bedingungen und Cache-Schutz ergänzen.
- Add transaction-only `validated_insert<Table>` for checked server-side
  computed fields and table rules in domain actions. /
  Transaktionsgebundenes `validated_insert<Table>` für geprüfte berechnete
  Felder und Tabellenregeln in Fachaktionen ergänzen.
- Pass the server-verified session user ID to authenticated API handlers and
  preserve tenant-boundary checks for business operations. /
  Die serverseitig geprüfte Sitzungs-Benutzer-ID an authentifizierte
  API-Handler übergeben und Mandantengrenzen für Fachaktionen sichern.
- Support verified upload references in typed form actions and add
  calendar-month date arithmetic. /
  Geprüfte Upload-Referenzen in typisierten Formularaktionen und
  monatsgenaue Kalenderdatumsrechnung ergänzen.

## 1.9.5 — Transactional Auto-Sequence Validation

- Validate table rules against generated `auto_sequence` values inside the
  create transaction; a rejected value rolls back its allocation. /
  Tabellenregeln mit generierten `auto_sequence`-Werten innerhalb der
  Erstelltransaktion prüfen; bei Ablehnung wird auch die Nummernvergabe
  zurückgerollt.

## 1.9.4 — Typed CRUD Relationship Actions

- Pass relationship keys as `Id` or `Id?` to typed CRUD actions and load action
  rows through checked database column names. / Beziehungsschlüssel als
  `Id` oder `Id?` an typisierte CRUD-Aktionen übergeben und deren Datensätze
  über geprüfte Datenbankspaltennamen laden.

## 1.9.3 — Optional Form Relationships

- Render nullable relationships as selects in generated forms and validate
  submitted options within the active tenant. Empty selections continue to
  store SQL NULL. / Optionale Beziehungen in generierten Formularen als
  Auswahlliste anzeigen und Eingaben im aktiven Mandanten prüfen. Leere
  Auswahlen bleiben SQL NULL.

## 1.9.2 — Built-in Name Resolution

- Fix user-declared functions and local function values that share names with
  built-ins across AST, MIR, and Bytecode; preserve ordinary built-in calls and
  declaration-specific type errors. / Benutzerfunktionen und lokale
  Function-Values mit Built-in-Namen über AST, MIR und Bytecode korrekt
  auflösen; normale Built-in-Aufrufe und deklarationsbezogene Typfehler erhalten.

## 1.9.1 — Interactive Console Output & Project Initialization

- Fix interactive `print()` output so AST, MIR, and Bytecode applications show
  each line immediately and preserve ordering around console input. Add the
  official number-guessing example and regression coverage. /
  Interaktive `print()`-Ausgabe korrigieren: AST-, MIR- und Bytecode-Programme
  zeigen Zeilen sofort und behalten die Reihenfolge rund um Konsoleneingaben.
  Offizielles Zahlenratespiel und Regressionstests ergänzen.
- Preserve source order for console output from concurrent branches, including
  output before an error. Run branches with interactive console input in
  source order. / Konsolenausgaben nebenläufiger Zweige in Quellreihenfolge
  ausgeben, auch bei Fehlern. Interaktive Zweige nacheinander ausführen.
- Add safe `zelyra init` project files, optional MariaDB/PostgreSQL setup,
  project `.env` loading, and read-only `zelyra db check`; keep app database
  credentials out of diagnostics and PostgreSQL client arguments. /
  Sichere Projektdateien für `zelyra init`, optionale MariaDB-/PostgreSQL-
  Konfiguration, projektweites `.env`-Laden und schreibgeschütztes
  `zelyra db check` ergänzen; Zugangsdaten aus Diagnosen und PostgreSQL-
  Prozessargumenten heraushalten.
- Disable terminal echo before displaying the database password prompt. /
  Das Terminal-Echo vor der Passwortaufforderung abschalten.
- Honor `zelyra doctor --env-file` when a project also has `.env`; keep explicit
  process variables at higher precedence and cover the behavior in CLI tests. /
  `zelyra doctor --env-file` bei zusätzlicher Projekt-`.env` beachten;
  Prozessvariablen behalten Vorrang und CLI-Tests sichern das Verhalten.
- Resolve Zelyra's generated MariaDB host-port template in native `.env`
  database URLs for direct CLI use, while keeping arbitrary shell expansion
  disabled. / Den generierten MariaDB-Portplatzhalter in nativen `.env`-
  Datenbank-URLs für direkte CLI-Aufrufe auflösen; beliebige Shell-Expansion
  bleibt deaktiviert.
- Parse bare `None` as the `Option` constructor and exhaustively check nested
  finite payload patterns, so missing `None` cases are rejected instead of
  being treated as bindings. / Das einzelne Muster `None` als `Option`-
  Konstruktor parsen und endliche verschachtelte Payload-Muster vollständig
  prüfen; fehlende `None`-Fälle werden nicht als Bindungen fehlinterpretiert.

## 1.8.0 — Independent Proof Verification, Proof-Carrying Deployment & Explainable Decisions

- Add deterministic source-bound evidence documents and the standalone
  `zelyra-proof-check` checker. / Deterministische quellgebundene
  Evidenzdokumente und eigenständigen Checker ergänzen.
- Add `zelyra diff-verify` and the strict privilege-escalation gate. /
  Semantischen Vergleich mit striktem Gate für Rechteausweitungen ergänzen.
- Add reproducible source deployment bundles with an SPDX SBOM, SHA-256
  checksums and Ed25519 attestation. / Reproduzierbare Quellcode-Deployments
  mit SPDX-SBOM, SHA-256-Prüfsummen und Ed25519-Attestierung ergänzen.
- Add value-free `zelyra explain` trace and a capability-free opt-in Wasm
  profile. AST stays the default. / Wertefreie Entscheidungsprotokolle und
  explizit aktiviertes Wasm-Profil ohne Host-Capabilities ergänzen. AST bleibt Standard.

## 1.7.0 — Information Flow Control, Tenant SQL & Verified Authorization v1

- Add language-wide sensitivity annotations (`@pii`, `@secret`, `@redact`) and
  `redact(value: String) -> String` across lexer, parser, AST, HIR, MIR,
  Bytecode, and runtime, backed by inter-procedural fixed-point taint analysis
  (`E-PRIVACY-001`) blocking unredacted leaks to logs, errors, external HTTP
  calls, or unauthenticated public APIs/pages. / Sprachweite
  Sensitivitäts-Annotationen (`@pii`, `@secret`, `@redact`) und `redact(...)`
  mit interprozeduraler Taint-Prüfung (`E-PRIVACY-001`).
- Add compiler-derived GDPR catalog commands `zelyra privacy map|export-plan|erase-plan <file.zyl> [--format human|json|md]`
  with explicit `ASSUMED` boundaries for organizational/legal compliance. /
  Compiler-abgeleiteter DSGVO-Katalog (`zelyra privacy`) mit expliziter
  `ASSUMED`-Abgrenzung.
- Expand fail-closed tenant SQL verification to support non-recursive `WITH`
  CTEs, `GROUP BY`/`HAVING`, and tenant-safe single-table `UPDATE`, `DELETE`,
  and multi-row batch `INSERT` statements in functions while continuing to reject
  `WITH RECURSIVE`, subqueries, `UNION`, `OR`, and mismatched `TenantId` bindings. /
  Erweiterte Mandanten-SQL-Algebra (nicht-rekursive `WITH`-CTEs, `GROUP BY`/`HAVING`,
  mandantensichere `UPDATE`/`DELETE`/Batch-`INSERT`).
- Add resource-scoped capabilities for `Database(read: [...])`,
  `Database(write: [...])`, `Network(allow: [...])`, and `FileSystem(scope: "...")`, checked statically
  (`E-CAP-001`) and at runtime. Template-bound mail delivery remains open. /
  Ressourcengenaue Capabilities mit statischer und Laufzeitprüfung. Der
  vorlagengebundene Mailversand ist offen.
- Add Verified Authorization v1 (`zelyra verify` privacy and authorization checks
  with all six binding evidence classes `PROVEN`–`UNVERIFIED`) and export
  `privacy`/`redact` metadata plus `authorization` summary in `zelyra reflect`. /
  Verified Authorization v1 sowie die sechs Evidenzklassen (`PROVEN`–`UNVERIFIED`).

## 1.6.0 — Financial & Temporal Integrity (`Money<Currency>`, append-only `ledger`, `auditable` tables, and EN 16931 E-Invoicing)

- Add currency-safe `Money<Currency>` parameterized by ISO-4217 currency tags
  (`EUR`, `USD`, `CHF`, `GBP`, `JPY`, `CAD`, `AUD`, `SEK`, `NOK`, `DKK`, `PLN`,
  `CZK`, or user-defined types) with `money<C>(amount)`, `convert_money<From, To>(amount, rate)`
  (exact `Decimal` half-even rounding), and `money_decimal<C>(amount)`.
  Addition, subtraction, and comparisons require matching currencies; mixing
  currencies (e.g. `Money<EUR> + Money<USD>`) fails at compile time. /
  Währungssicheres `Money<Currency>` mit ISO-4217-Währungs-Tags (`EUR`, `USD`,
  `CHF`, `GBP`, `JPY`, `CAD`, `AUD`, `SEK`, `NOK`, `DKK`, `PLN`, `CZK` oder
  eigene Typen) inkl. `money<C>(betrag)`, `convert_money<Von, Nach>(betrag, kurs)`
  (exakte `Decimal`-Half-Even-Rundung) und `money_decimal<C>(betrag)` ergänzen.
  Addition, Subtraktion und Vergleiche erfordern identische Währungen; das
  Mischen von Währungen (z. B. `Money<EUR> + Money<USD>`) schlägt zur
  Compile-Zeit fehl.
- Add append-only `ledger <name> { ... }` declarations and bitemporal
  `table <name> auditable { ... }` modifiers. Schema validation requires `debit`
  and `credit` columns on `ledger` tables and synthesizes `valid_from`,
  `valid_to`, `recorded_at`, and `recorded_by` columns on `auditable` tables.
  Any SQL `UPDATE` or `DELETE` targeting a `ledger` table is rejected at
  compile time with **`E-LEDGER-001`**. Add `verify_ledger_balance(debits, credits)`
  across AST, MIR, and Bytecode v30, and export `is_ledger` and `is_auditable`
  in `zelyra reflect --format=json`. / Append-only `ledger <name> { ... }`-Deklarationen
  und bitemporale `table <name> auditable { ... }`-Tabellen ergänzen. Die
  Schemaprüfung verlangt `debit`- und `credit`-Spalten bei `ledger`-Tabellen
  und erzeugt `valid_from`, `valid_to`, `recorded_at` und `recorded_by` bei
  `auditable`-Tabellen. Jedes SQL-`UPDATE` oder `-DELETE` auf einer
  `ledger`-Tabelle schlägt zur Compile-Zeit mit **`E-LEDGER-001`** fehl.
  `verify_ledger_balance(debits, credits)` läuft über AST, MIR und Bytecode v30;
  `zelyra reflect --format=json` exportiert `is_ledger` und `is_auditable`.
- Add typed, zero-dependency, XXE-safe EN 16931 / Factur-X / XRechnung
  CrossIndustryInvoice XML generation (`einvoice_xml(...)`) and validation
  (`einvoice_validate(xml)`) across AST, MIR, and Bytecode v30, enforcing XML
  escaping, ISO date/currency validation, `net + tax == gross` arithmetic
  consistency, and `<!DOCTYPE`/`<!ENTITY` rejection. / Typisierte,
  abhängigkeitsfreie und XXE-sichere EN-16931-/Factur-X-/XRechnung-XML-Erzeugung
  (`einvoice_xml(...)`) und -Prüfung (`einvoice_validate(xml)`) über AST, MIR
  und Bytecode v30 ergänzen (inkl. XML-Escaping, ISO-Datums-/Währungsprüfung,
  `net + tax == gross`-Invariante und Abweisung von `<!DOCTYPE`/`<!ENTITY`).

## 1.5.0 — Living Business Processes (`states` v2, `four_eyes`, declarative `workflow`, and `zelyra doc --workflows`)

- Extend declarative table state machines (`states` v2) with per-transition role
  requirements (`requires role("approver")`) and native four-eyes enforcement
  (`requires four_eyes(<creator_column>)`), composable with `when` guards on the
  same transition line. The schema checker statically verifies that
  `<creator_column>` exists on the table, is not the state column itself, and
  has an identity-compatible type (`Id`, `Uuid`, `Int`, `UInt`, or `String`).
  The web runtime enforces both role and four-eyes rules fail-closed under the
  `SELECT ... FOR UPDATE` row lock (rejecting self-approvals, unauthenticated
  actors, missing creator columns, and missing roles). / Deklarative
  Tabellen-Zustandsmaschinen (`states` v2) um Rollenanforderungen
  (`requires role("approver")`) und natives Vier-Augen-Prinzip
  (`requires four_eyes(<ersteller_spalte>)`) je Übergang erweitern, kombinierbar
  mit `when`-Guards. Die Schemaprüfung stellt statisch sicher, dass die
  Ersteller-Spalte existiert, nicht die Zustandsspalte selbst ist und einen
  Identitätstyp (`Id`, `Uuid`, `Int`, `UInt` oder `String`) besitzt. Die
  Web-Laufzeit prüft Rollen und Vier-Augen-Prinzip fail-closed unter
  `SELECT ... FOR UPDATE` (Selbstfreigaben, unauthentifizierte Nutzer, fehlende
  Ersteller-Spalten und fehlende Rollen werden abgewiesen).
- Add declarative top-level `workflow <Name> on <Table>.<column> { ... }`
  declarations supporting timer rules (`after <N><s|m|h|d> in <state> -> <target>`),
  `on enter <state> [uses ...] { ... }`, and `compensate [on <state>] [uses ...] { ... }`.
  Workflows are statically type-checked (`E-WORKFLOW-001`), capability-checked
  via lowered hook functions, and verified by `zelyra verify` for timer-cycle
  freedom (`ContractKind::Workflow`). / Deklarative Top-Level-Blöcke
  `workflow <Name> on <Table>.<column> { ... }` mit Zeitregeln
  (`after <N><s|m|h|d> in <state> -> <target>`), `on enter <state> [uses ...] { ... }`
  und `compensate [on <state>] [uses ...] { ... }` ergänzen. Workflows werden
  statisch typ- (`E-WORKFLOW-001`) und capability-geprüft sowie in
  `zelyra verify` auf Timer-Zyklenfreiheit (`ContractKind::Workflow`) verifiziert.
- Add `zelyra doc <file.zyl> --workflows` to generate deterministic Mermaid
  `stateDiagram-v2` process diagrams including `[role: ...]`,
  `[four-eyes: <col>]`, `[guarded]`, `[after <dur>]`, and hook notes; export
  `required_roles`, `four_eyes_column`, and `workflows` in
  `zelyra reflect --format=json`; and surface `workflow` symbols, completions,
  and enriched hover details in `zelyra lsp`. / `zelyra doc <datei.zyl> --workflows`
  für deterministische Mermaid-`stateDiagram-v2`-Prozessdiagramme (inkl.
  `[role: ...]`, `[four-eyes: <col>]`, `[guarded]`, `[after <dur>]` und
  Hook-Notizen), Export von `required_roles`, `four_eyes_column` und `workflows`
  in `zelyra reflect --format=json` sowie `workflow`-Symbole, Completions und
  angereichertes Hover in `zelyra lsp` ergänzen.

## 1.4.0 — Production Core & Developer Joy (`zelyra test`, rich assertions, DB rollback sandbox, LSP formatting & hover)

- Add first-class declarative `test "description" [uses ...] { ... }` blocks and
  the `zelyra test [path] [--filter <substring>] [--format human|json]` CLI
  runner. Test blocks are statically type-checked and capability-checked through
  the same compiler rules as regular functions, support standalone test files
  without requiring `fn main()`, discover `tests/*.zyl`, `tests.zyl`, or
  `main.zyl`, emit deterministic machine-readable JSON (`schema_version: "1"`),
  and automatically wrap `uses Database` tests in a rollback-only transaction
  sandbox (`with_rollback_transaction`) on MariaDB/MySQL and PostgreSQL so test
  mutations are never persisted. / Erstklassige deklarative
  `test "Beschreibung" [uses ...] { ... }`-Blöcke und den CLI-Runner
  `zelyra test [pfad] [--filter <teilstring>] [--format human|json]` ergänzen.
  Testblöcke durchlaufen dieselbe statische Typ- und Capability-Prüfung wie
  reguläre Funktionen, funktionieren in eigenständigen Testdateien ohne
  `fn main()`, entdecken `tests/*.zyl`, `tests.zyl` oder `main.zyl`, liefern
  deterministisches JSON (`schema_version: "1"`) und kapseln `uses Database`-
  Tests auf MariaDB/MySQL und PostgreSQL automatisch in einer reinen
  Rollback-Transaktion (`with_rollback_transaction`), sodass Testdaten niemals
  dauerhaft geschrieben werden.
- Add `assert_eq`, `assert_ne`, `assert_ok`, and `assert_err` assertion builtins
  with full parity across the type checker, AST runtime, HIR/MIR lowering, MIR
  interpreter, and Bytecode v30 VM. `assert_ok` and `assert_err` return the
  unwrapped `Ok`/`Err` payload directly for ergonomic test assertions. / Die
  Assertions `assert_eq`, `assert_ne`, `assert_ok` und `assert_err` mit voller
  Parität über Typechecker, AST-Laufzeit, HIR/MIR-Lowering, MIR-Interpreter und
  Bytecode-v30-VM ergänzen. `assert_ok` und `assert_err` geben den entpackten
  `Ok`- bzw. `Err`-Wert direkt zurück.
- Upgrade `zelyra lsp` with `textDocument/formatting` (backed by the
  deterministic token-based Zelyra formatter; syntactically invalid buffers
  return empty edits without corrupting code), enriched `textDocument/hover`
  displaying table `states` transitions (including `[guarded]` markers) and
  function `uses`/`requires`/`ensures` metadata, `test` blocks in
  `textDocument/documentSymbol`, and completions for `assert_eq`, `assert_ne`,
  `assert_ok`, `assert_err`, `test`, `states`, and `when`. / `zelyra lsp` um
  `textDocument/formatting` (auf Basis des deterministischen Zelyra-Formatters;
  syntaktisch ungültige Puffer liefern leere Edits ohne Code zu beschädigen),
  angereichertes `textDocument/hover` mit Tabellen-`states`-Übergängen (inkl.
  `[guarded]`) und Funktions-`uses`/`requires`/`ensures`-Metadaten,
  `test`-Blöcke in `textDocument/documentSymbol` sowie Completions für
  `assert_eq`, `assert_ne`, `assert_ok`, `assert_err`, `test`, `states` und
  `when` erweitern.

## 1.3.6 — `?` error propagation, guarded state transitions, and verified multi-table tenant SQL

- Add the postfix `?` error-propagation operator for `Result<T, E>` and
  `Option<T>` across the parser, type checker, formatter, AST interpreter, MIR
  interpreter, and Bytecode VM (compatible with Bytecode v30 without changing
  the wire format). Using `?` inside `transaction { ... }` on a `Result::Err`
  triggers an early `Err` return and automatically rolls back the pinned
  database transaction across AST and MIR. / Den Postfix-Operator `?` zur
  Fehlerpropagierung für `Result<T, E>` und `Option<T>` in Parser,
  Typechecker, Formatter, AST-Interpreter, MIR-Interpreter und Bytecode-VM
  (kompatibel mit Bytecode v30 ohne Formatbruch) ergänzen. Bei `Result::Err`
  innerhalb von `transaction { ... }` führt `?` zu einem frühen `Err`-Return
  und rollt die gebundene Datenbanktransaktion in AST und MIR automatisch
  zurück.
- Extend declarative table state machines (`states`) with guarded transitions
  (`from -> to when <expr> : "message"`) and multi-line rules per source state.
  Guard predicates are statically type-checked (`Bool`) and capability-checked
  as pure expressions, enforced at runtime under the `SELECT ... FOR UPDATE`
  row lock with HTTP 422 and the declared business message, exported in
  `zelyra reflect --format=json` (`"guarded": true`), labeled on Mermaid
  arrows in `zelyra doc --states`, and reported honestly in `zelyra verify`. /
  Deklarative Tabellen-Zustandsmaschinen (`states`) um bewachte Übergänge
  (`from -> to when <expr> : "Meldung"`) und mehrzeilige Regeln je
  Quellzustand erweitern. Guard-Prädikate werden statisch typgeprüft (`Bool`)
  und als reine Ausdrücke ohne Effekte geprüft, zur Laufzeit unter
  `SELECT ... FOR UPDATE` mit HTTP 422 und der deklarierten Fachmeldung
  durchgesetzt, in `zelyra reflect --format=json` (`"guarded": true`)
  exportiert, in `zelyra doc --states` auf Mermaid-Pfeilen beschriftet und in
  `zelyra verify` klar ausgewiesen.
- Add compiler-verified, fail-closed multi-table tenant-scoped `SELECT` queries
  (`verify_tenant_scoped_select`) across CLI validation, AST runtime, and MIR
  verification/execution. Read-only `SELECT` queries joining `tenant_scope`
  tables via `INNER JOIN` or `LEFT [OUTER] JOIN` (such as campaign-recipient
  exclusion queries) are permitted when every referenced tenant-scoped table
  is constrained by a top-level conjunctive equality predicate
  `<alias>.<tenant_col> = :<param>` (in `LEFT JOIN ... ON` for outer joins)
  bound to one shared function parameter with the exact nominal `tenant_type`.
  Writes, subqueries, CTEs, set operations (`UNION`/`INTERSECT`/`EXCEPT`),
  `RIGHT`/`FULL`/`CROSS` joins, top-level `OR`/`NOT`, non-equality operators,
  mismatched tenant parameters, raw `Int` parameters, quoted/schema-qualified
  tables, membership tables, and recipient-scoped tables continue to fail
  closed with `E-TENANT-003` / `E-CRUD-008`. / Compilergeprüfte, fail-closed
  mandantengefilterte Mehrtabellen-`SELECT`-Abfragen
  (`verify_tenant_scoped_select`) über CLI-Prüfung, AST-Laufzeit und
  MIR-Verifikation/-Ausführung ergänzen. Reine `SELECT`-Abfragen über
  `tenant_scope`-Tabellen mit `INNER JOIN` oder `LEFT [OUTER] JOIN` (z. B.
  Kampagnen-Ausschlussabfragen) sind zulässig, wenn jede referenzierte
  Mandantentabelle über eine konjunktive Gleichheitsbedingung auf oberster
  Ebene (`<alias>.<tenant_col> = :<param>`, bei `LEFT JOIN` direkt in der
  `ON`-Klausel) an denselben Funktionsparameter mit exakt dem nominalen
  `tenant_type` gebunden ist. Schreibabfragen, Subqueries, CTEs,
  Mengenoperationen, `RIGHT`/`FULL`/`CROSS`-Joins, `OR`/`NOT` auf oberster
  Ebene, Nicht-Gleichheitsoperatoren, gemischte Mandantenparameter, rohes
  `Int`, quotierte/schemaqualifizierte Tabellen sowie Membership- und
  Recipient-Tabellen scheitern weiterhin geschlossen mit `E-TENANT-003` /
  `E-CRUD-008`.
- Modularize hot paths out of `cli/src/main.rs` and `web/src/lib.rs` into
  dedicated modules (`cli/src/canonical_templates.rs`,
  `cli/src/tenant_boundary.rs`, `web/src/state_guards.rs`) without behavioral
  changes. / Zentrale Bereiche ohne Verhaltensänderung aus `cli/src/main.rs`
  und `web/src/lib.rs` in eigenständige Module
  (`cli/src/canonical_templates.rs`, `cli/src/tenant_boundary.rs`,
  `web/src/state_guards.rs`) auslagern.

## 1.3.5 — Control-flow decision transactions, declarative table state machines, and strict-architecture forms

- Add first-class declarative table state machines (`states <column> { ... }`)
  inside `table` declarations: schema validation of state sets, defaults, and
  `String(N)` bounds; static SQL literal checks with typo suggestions; static
  graph verification in `zelyra verify` (reachability from initial state,
  no non-final dead ends, reachable `final` states); state-aware `<select>`
  rendering on create and edit forms; server-side enforcement under row lock
  with HTTP 422 on illegal transitions; JSON metadata in `zelyra reflect`;
  OpenAPI `enum` schemas; and Mermaid `stateDiagram-v2` export via
  `zelyra doc <file.zyl> --states`. / Erstklassige deklarative
  Tabellen-Zustandsmaschinen (`states <spalte> { ... }`) in `table`-
  Deklarationen ergänzen: Schemaprüfung von Zuständen, Standardwerten und
  `String(N)`-Grenzen; statische Prüfung von SQL-Zustandsliteralen samt
  Tippfehlervorschlägen; statische Graphverifikation in `zelyra verify`
  (Erreichbarkeit ab Startzustand, keine nicht-finalen Sackgassen,
  erreichbare `final`-Zustände); zustandsbewusste `<select>`-Ausgabe in
  Create- und Edit-Formularen; serverseitige Durchsetzung unter Zeilensperre
  mit HTTP 422 bei unzulässigen Übergängen; JSON-Metadaten in `zelyra reflect`;
  OpenAPI-`enum`-Schemas und Mermaid-`stateDiagram-v2`-Export über
  `zelyra doc <file.zyl> --states`.
- Upgrade `transaction { ... }` blocks to full control-flow decision
  transactions across the AST and MIR runtimes (`let`, `if`, `match`, `for`,
  `while`, `loop`, `sql_decode`, helper calls, `mail_queue`, and early
  `return`) on one pinned database connection with automatic rollback on
  runtime errors or `return Err(...)`; simple bare-SQL transactions keep their
  single-batch fast path, and the experimental Bytecode backend fails closed
  with `E-MIR-UNSUPPORTED-001` for control-flow decision transactions. /
  `transaction { ... }`-Blöcke im AST- und MIR-Laufzeitpfad zu vollwertigen
  Entscheidungstransaktionen mit Kontrollfluss (`let`, `if`, `match`, `for`,
  `while`, `loop`, `sql_decode`, Hilfsfunktionen, `mail_queue` und frühem
  `return`) auf einer gebundenen Datenbankverbindung samt automatischem
  Rollback bei Laufzeitfehlern oder `return Err(...)` ausbauen; einfache
  SQL-Batches behalten ihren bisherigen Pfad, und das experimentelle
  Bytecode-Backend lehnt Kontrollfluss-Transaktionen geschlossen mit
  `E-MIR-UNSUPPORTED-001` ab.
- Support schema-checked SQL upserts (`ON DUPLICATE KEY UPDATE`,
  `ON CONFLICT (...) DO UPDATE SET`, `VALUES(col)`, `EXCLUDED.col`), row locks
  (`FOR UPDATE [NOWAIT | SKIP LOCKED]`, `FOR NO KEY UPDATE`), improved English
  table pluralization (`Address` -> `addresses`, `OrderStatus` ->
  `order_statuses`, `TaxBatch` -> `tax_batches`, `ApiKey` -> `api_keys`), and
  deterministic Levenshtein typo hints (`did you mean ...?`) for unknown tables
  and columns while keeping computed-column upsert safety fail-closed. /
  Schemageprüfte SQL-Upserts (`ON DUPLICATE KEY UPDATE`,
  `ON CONFLICT (...) DO UPDATE SET`, `VALUES(col)`, `EXCLUDED.col`),
  Zeilensperren (`FOR UPDATE [NOWAIT | SKIP LOCKED]`, `FOR NO KEY UPDATE`),
  verbesserte englische Tabellenpluralisierung (`Address` -> `addresses`,
  `OrderStatus` -> `order_statuses`, `TaxBatch` -> `tax_batches`,
  `ApiKey` -> `api_keys`) sowie deterministische Levenshtein-Tippfehlerhinweise
  (`did you mean ...?`) für unbekannte Tabellen und Spalten ergänzen; die
  Schutzprüfung für berechnete Spalten bleibt bei Upserts fail-closed.
- Enable typed `execute { ... }` and `uses` blocks on standalone `form` actions
  (with form fields, action fields, route parameters, and `session` in scope)
  and expose declared action `field` inputs inside typed CRUD action blocks;
  add `zelyra new --layout standard --strict` and lift direct-SQL write actions
  in canonical database templates into `domain/actions.zyl` so all standard
  starters pass `strict_architecture = true` out of the box; allow `tests/*.zyl`
  and built-in `zelyra/ui.zyl` modules under `strict_architecture = true`. /
  Typisierte `execute { ... }`- und `uses`-Blöcke für eigenständige
  `form`-Aktionen (mit Formularfeldern, Aktionsfeldern, Routenparametern und
  `session` im Scope) freischalten und deklarierte Aktionsfelder auch in
  typisierten CRUD-Aktionen bereitstellen; `zelyra new --layout standard --strict`
  ergänzen und direkte Schreib-SQL-Aktionen in kanonischen Datenbankvorlagen
  nach `domain/actions.zyl` auslagern, sodass alle Standard-Starter ab Werk
  `strict_architecture = true` bestehen; `tests/*.zyl` sowie das eingebaute
  `zelyra/ui.zyl`-Modul unter `strict_architecture = true` zulassen.
- Report imported module file paths accurately in MIR, Bytecode, and runtime
  diagnostics (`diagnostic_with_span`) instead of attributing imported-module
  errors to the entry file, and remove a duplicate `files` line in the German
  CLI usage text. / Importierte Modulpfade in MIR-, Bytecode- und
  Laufzeitdiagnosen korrekt über `diagnostic_with_span` melden statt Fehler
  importierter Module der Einstiegsdatei zuzuschreiben, und eine doppelte
  `files`-Zeile in der deutschen CLI-Kurzübersicht entfernen.

## 1.3.1 — Strict architecture test entry and snake_case SQL result mapping

- Allow root `tests.zyl` as a valid entry module when `strict_architecture = true`
  is enabled while continuing to reject arbitrary root-level modules with
  `E-ARCH-001`. / `tests.zyl` im Projektroot bei aktiviertem
  `strict_architecture = true` als gültigen Testeinstieg zulassen, während
  sonstige Root-Module weiterhin mit `E-ARCH-001` abgewiesen werden.
- Map PascalCase SQL result record names such as `StockLevel`, `SalesOrder`,
  `SalesOrderItem`, and `SalesInvoice` to snake_case table names (`stock_levels`,
  `sales_orders`, `sales_order_items`, `sales_invoices`) in `table_for_type`. /
  PascalCase-SQL-Ergebnistypen wie `StockLevel`, `SalesOrder`,
  `SalesOrderItem` und `SalesInvoice` in `table_for_type` auf
  snake_case-Tabellennamen abbilden.
- Require `rustc >= 1.95.0` in `install.sh` and automatically install or update
  user-local `rustup` `stable` when an older system Rust toolchain is found. /
  In `install.sh` `rustc >= 1.95.0` prüfen und bei älterer System-Installation
  automatisch `rustup` `stable` benutzerlokal installieren oder aktualisieren.

## 1.3.0 — Compiler and Studio foundations

- Add the opt-in standard project layout with compiler-checked MariaDB
  minimal, CRUD, auth, and business starters; preserve explicit imports and
  legacy project behavior. / Das optionale Standardlayout mit compiler-
  geprüften MariaDB-Minimal-, CRUD-, Auth- und Business-Vorlagen ergänzen;
  explizite Importe und das Verhalten bestehender Projekte erhalten.
- Extend `strict_architecture` to follow statically resolved API, form, and
  CRUD calls through local and typed callback values to the `domain/` boundary.
  Report route write SQL, unresolved database calls, and direct `routes/` to
  `domain/` imports with source locations. / `strict_architecture` so erweitern,
  dass statisch aufgelöste API-, Formular- und CRUD-Aufrufe über lokale und
  typisierte Callback-Werte bis zur `domain/`-Grenze verfolgt werden. Schreib-
  SQL, ungelöste Datenbankaufrufe und direkte `routes/`-zu-`domain/`-Importe
  quellbezogen melden.
- Add a deterministic, declaration-level, read-only layout migration preview
  with source positions, rule identifiers, reasons, and candidate destinations.
  / Eine deterministische, deklarationsbezogene, schreibgeschützte
  Layoutmigrationsvorschau mit Quellpositionen, Regelkennungen, Gründen und
  Zielvorschlägen ergänzen.
- Add compiler-guided CRUD/form suggestions and expression-hole suggestions
  based on known inferred types; require explicit selection before source is
  inserted. / Compilergeführte CRUD-/Formular- und Ausdruckslückenvorschläge
  aus bekannten inferierten Typen ergänzen; Quelltext erst nach ausdrücklicher
  Auswahl einfügen.
- Persist the Cargo binary path from source installers and offer interactive
  Compose v2 installation for supported MariaDB setup paths. / Den Cargo-
  Binärpfad durch Quellcode-Installer dauerhaft einrichten und Compose v2 bei
  unterstützter interaktiver MariaDB-Einrichtung anbieten.
- Add the pure `markdown_toc(source, label)` builtin with escaped links and
  heading IDs compatible with the bounded Markdown renderer. / Das reine
  Builtin `markdown_toc(source, label)` mit escaped Links und zum begrenzten
  Markdown-Renderer passenden Überschriften-IDs ergänzen.

## 1.2.56 — Zelyra Studio SQL workbench and editor usability

- Add a Studio SQL workbench with schema-aware completion and local query
  history. Run one read-only `SELECT`/`WITH` query against MariaDB or PostgreSQL;
  recognized side-effecting functions are rejected and results are capped.
  / Einen SQL-Arbeitsplatz mit schemaabhängigen Vorschlägen und lokaler
  Abfragehistorie in Studio ergänzen. Einzelne Nur-Lese-`SELECT`-/`WITH`-
  Abfragen gegen MariaDB oder PostgreSQL ausführen; erkannte nebenwirkende
  Funktionen werden abgewiesen und Ergebnisse begrenzt.
- Show the original Zelyra logo on Studio's startup and welcome screens using a
  locally served asset, so branding is present without an internet connection.
  / Das originale Zelyra-Logo auf Start- und Begrüßungsbildschirm von Studio
  zeigen und lokal ausliefern, damit das Branding keine Internetverbindung
  benötigt.
- Use compiler-inferred local initializer types and the compiler's known-type
  compatibility rule for expression-hole suggestions; never advertise values
  with unknown types. / Compilerinferenz für lokale Initialisierungen und die
  bekannte Typkompatibilitätsregel auch für Ausdruckslücken verwenden; Werte
  mit unbekanntem Typ nie als Vorschlag anbieten.
- Offer a compiler-guided CRUD block with explicit Ctrl+Space for a uniquely
  named declared table that has no CRUD, only at a blank top-level position;
  selecting the suggestion inserts code, while incomplete and ambiguous maps
  are skipped. / Einen compilergeführten CRUD-Block mit ausdrücklichem
  Strg+Leertaste für eine eindeutig benannte deklarierte Tabelle ohne CRUD
  anbieten, nur an einer leeren Position auf oberster Ebene; Code wird erst
  durch Auswahl eingefügt, unvollständige und mehrdeutige Projektkarten werden
  ausgelassen.
- Use SQL-type-aware Boolean/enum/date/time inputs and validated JSON values
  in the Studio record editor; JSON remains a bound JSON parameter on the
  server. / Im Studio-Datensatzeditor typgerechte Eingaben für Boolean/Enum/
  Datum/Uhrzeit und geprüfte JSON-Werte verwenden; JSON bleibt serverseitig ein
  gebundener JSON-Parameter.
- Raise the default font sizes of Studio menus, toolbars, and the file sidebar
  to a comfortable standard reading size while preserving the optional medium
  and large settings. / Die Standardschrift in Studio-Menüs, Werkzeugleisten
  und Dateileiste auf eine gut lesbare Größe anheben; die optionalen mittleren
  und großen Einstellungen bleiben erhalten.
- Add standard File and Edit menu actions, including document search and
  replace, while keeping project-wide search available separately. / Übliche
  Aktionen in den Menüs Datei und Bearbeiten ergänzen, einschließlich Suchen
  und Ersetzen im Dokument; die projektweite Suche bleibt separat verfügbar.
- Raise the default font sizes across Studio menus, toolbars, and the file
  sidebar, while preserving the optional medium and large settings. / Die
  Standardschrift in Studio-Menüs, Werkzeugleisten und Dateileiste auf eine
  gut lesbare Größe anheben; mittlere und große Einstellungen bleiben erhalten.

## 1.2.55 — Zelyra Studio und professionelles UI-Designsystem

- Refine the default Zelyra UI theme and version its generated design-system
  bundle as CSS 1.1.0, with responsive CRUD, form, table, navigation, and
  light/dark theme tokens. / Das Zelyra-Standarddesign überarbeiten und das
  generierte Designsystem-Bundle als CSS 1.1.0 versionieren – mit responsivem
  CRUD-, Formular-, Tabellen- und Navigationsdesign sowie Hell-/Dunkel-Tokens.
- Add a dedicated Project menu for Studio project capabilities, path review,
  and package/module settings. / Ein eigenes Projektmenü für Projektfähigkeiten,
  Pfadprüfung und Paket-/Moduleinstellungen ergänzen.
- Suggest public declarations after an imported module namespace and expose
  experimental MIR/Bytecode execution in Studio settings; AST remains the
  default, and web previews remain AST-only. / Nach einem importierten
  Modulnamespace öffentliche Deklarationen vorschlagen und experimentelle
  MIR-/Bytecode-Ausführung in den Studio-Einstellungen anbieten; AST bleibt
  Standard, Webvorschauen verwenden weiterhin ausschließlich AST.

## 1.2.54 — Studio import guidance

- Suggest matching project `.zyl` modules after `import "`, excluding the active
  file, duplicate imports, non-Zelyra files, and comment text. / Nach `import
  "` passende Projektmodule mit `.zyl`-Endung vorschlagen; aktive Datei,
  doppelte Imports, andere Dateitypen und Kommentartext auslassen.
- Update the transitive `ctutils` dependency to 0.4.5 to resolve
  [RUSTSEC-2026-0385](https://rustsec.org/advisories/RUSTSEC-2026-0385.html).
  / Die transitive Abhängigkeit `ctutils` auf 0.4.5 aktualisieren, um
  [RUSTSEC-2026-0385](https://rustsec.org/advisories/RUSTSEC-2026-0385.html)
  zu beheben.

## 1.2.53 — Zelyra-aware editing

- Add Zelyra-aware editor behavior: auto-paired brackets and quotes, four-space
  block indentation, and Tab/Shift+Tab indentation. / Zelyra-spezifische
  Editorhilfen ergänzen: automatische Klammer- und Anführungszeichenpaare,
  vier Leerzeichen Blockeinrückung sowie Einrücken mit Tab und Ausrücken mit
  Umschalt+Tab.

## 1.2.52 — Zelyra Studio contextual editing

- Show compiler-resolved Zelyra function signatures and highlight the active
  argument while editing a call, including public imported functions. / Beim
  Schreiben eines Aufrufs compileraufgelöste Zelyra-Funktionssignaturen
  anzeigen und das aktive Argument hervorheben, auch bei öffentlichen
  importierten Funktionen.
- Scope Studio completion after an imported `alias::` to that module's public
  declarations, using unsaved import changes from the active editor buffer.
  / Die Studio-Vervollständigung nach einem importierten `alias::` auf die
  öffentlichen Deklarationen dieses Moduls begrenzen und ungespeicherte
  Importänderungen aus dem aktiven Editor berücksichtigen.
- Add an optional, Zelyra-aware AI suggestion action. It is disabled by
  default, sends only the explicitly selected source and instruction after a
  visible confirmation click, and never applies generated code automatically.
  Support HTTPS endpoints and local loopback HTTP, with bounded input/output
  and environment-based credentials. / Eine optionale, Zelyra-bewusste KI-
  Vorschlagsaktion ergänzen. Sie ist standardmäßig deaktiviert, überträgt erst
  nach sichtbarer Bestätigung ausschließlich die markierte Passage und die
  Anweisung und setzt generierten Code nie automatisch ein. HTTPS-Endpunkte
  und lokales Loopback-HTTP mit begrenzten Ein-/Ausgaben und
  umgebungsbasierten Zugangsdaten unterstützen.
- Add compiler-backed record-field completion after `receiver.`. It uses
  source-mapped inferred receiver types, including unsaved editor source,
  imported public records, and concrete generic field types, and offers no
  guessed members when the type is unresolved. Partial type information remains
  advisory; normal compiler checks stay authoritative. /
  Compilerbasierte Record-Feldvervollständigung nach `empfänger.` ergänzen.
  Sie nutzt quellbezogene inferierte Empfängertypen einschließlich
  ungespeicherter Editorinhalte und rät keine Felder bei unbekanntem Typ.
  Partielle Typinformationen dienen nur als Hilfe; normale Compilerprüfungen
  bleiben maßgeblich.

## 1.2.51 — Zelyra Studio compiler-aware workflow

- Add schema-aware Zelyra SQL completion: suggest declared tables after
  `FROM`/`JOIN` and unambiguous declared columns after table names or aliases.
  Suggestions come from the local compiler project map, including open source
  overlays, and do not query the live database. / Zelyra-SQL-Vervollständigung
  um deklarierte Tabellen nach `FROM`/`JOIN` und eindeutige deklarierte Spalten
  nach Tabellenbezug oder Alias ergänzen. Die Vorschläge stammen aus der
  lokalen Compiler-Projektkarte einschließlich offener Quelltext-Overlays und
  fragen keine Live-Datenbank ab.
- Add a compiler-aware Studio welcome page that summarizes recognized project
  modules, data models, web surfaces, and SQL queries, then recommends a
  context-dependent next action. Incomplete analysis stays visible. / Eine
  compilerbewusste Studio-Startseite zeigt erkannte Projektmodule,
  Datenmodelle, Webflächen und SQL-Abfragen und empfiehlt den passenden
  nächsten Schritt. Eine unvollständige Analyse bleibt sichtbar.

## 1.2.50 — Studio-Buildabgleich

- Synchronize the Studio source modules with the shipped terminal, welcome
  screen, menus, and database record actions. Keep the generated browser assets
  reproducible from `editor/src`. Document that Zelyra's current PostgreSQL
  REPL does not support sandbox transactions; Studio reports that console
  limitation instead of treating it as a general Studio startup failure. /
  Studio-Quellmodule mit Terminal, Startansicht, Menüs und Datenbankaktionen
  abgleichen und die Browser-Assets reproduzierbar aus `editor/src` erzeugen.
  Dokumentieren, dass die aktuelle Zelyra-REPL unter PostgreSQL keine Sandbox-
  Transaktionen unterstützt; Studio weist auf diese Konsolenbegrenzung hin.

## 1.2.49 — Studio IDE für Zelyra

- Add a focused Studio menu and an optional integrated Zelyra console. The
  console runs `zelyra console` in the project directory, with bounded output,
  local secret redaction, and no operating-system shell. Add compiler-aware
  import and SQL completion with selectable next-step templates. Add confirmed
  create, update, and delete operations to the declared-table record browser,
  using bound parameters and primary-key checks. / Ein fokussiertes Studio-Menü
  und eine optionale integrierte Zelyra-Konsole ergänzen. Sie startet
  `zelyra console` im Projektordner, begrenzt die Ausgabe, blendet lokale
  Zugangsdaten aus und stellt keine Betriebssystem-Shell bereit. Import- und
  SQL-Vervollständigung nutzt Compilerwissen und bietet auswählbare nächste
  Bausteine. Der Datenbrowser erhält bestätigte Create-, Update- und Delete-
  Vorgänge für deklarierte Tabellen mit Parameterbindung und Primärschlüsselprüfung.

## 1.2.48 — 2026-10-22

- Specialize mutable array `Int` index updates with integer-literal increments
  into one verifier-checked Bytecode operation. The operation checks bounds
  before charging the right-hand source step, preserving AST/MIR error order;
  other right-hand expressions retain the general checked path. Advance the
  experimental Bytecode artifact format to v30. A 20,000-element,
  100,000-update benchmark measured a 12.8% lower pinned Bytecode median on
  this host (33.77 ms to 29.45 ms); this result is workload-specific and does
  not claim general Bytecode superiority. / Veränderbare Array-`Int`-Updates
  mit ganzzahligen Literalen in eine verifiergeprüfte Bytecode-Instruktion
  zusammenfassen. Die Instruktion prüft Grenzen vor dem Schrittbudget des
  rechten Ausdrucks und erhält so die Fehlerreihenfolge von AST/MIR; andere
  rechte Ausdrücke verwenden weiter den allgemeinen geprüften Ablauf. Das
  experimentelle Bytecode-Artefaktformat auf v30 erhöhen. Ein Benchmark mit
  20.000 Elementen und 100.000 Updates maß auf diesem Rechner einen um 12,8 %
  niedrigeren gepinnten Bytecode-Median (33,77 ms auf 29,45 ms); das gilt nur
  für diese Arbeitslast und belegt keinen allgemeinen Bytecode-Leistungsvorteil.

## 1.2.47 — 2026-10-22

- Validate host-provided arguments against resolved function parameter and
  generic types at the AST execution boundary. AST, MIR, and Bytecode share the
  same mismatch diagnostic and parameter source span. Align generated table
  validation bridges with stored relation-key and `Id` values. This improves a
  specific runtime boundary and does not claim general backend parity. /
  Hostseitige Argumente an der AST-Ausführungsgrenze anhand aufgelöster
  Parameter- und Generiktypen prüfen. AST, MIR und Bytecode verwenden dieselbe
  Typfehlerdiagnose und Parameter-Quellposition. Generierte Tabellenvalidatoren
  an gespeicherte Relationsschlüssel und `Id`-Werte angleichen. Dies verbessert
  eine konkrete Laufzeitgrenze und behauptet keine allgemeine Backend-Parität.

## 1.2.46 — 2026-10-22

- Align AST, MIR, and verified Bytecode array and tuple index diagnostics,
  including mutable indexed updates and right-hand-side evaluation order.
  Advance the versioned Bytecode artifact format to v29 for the verifier-checked
  pre-update bounds check. Bytecode remains experimental and is not the default.

## 1.2.45 — 2026-10-22

- Add a reusable billing package primitive for line net/tax/gross calculations
  with caller-selected Decimal scale, fractional tax rate, and rounding mode.
  Verify matching behavior on AST, MIR, and Bytecode; jurisdiction rules,
  numbering, and accounting workflows remain application concerns. / Eine
  wiederverwendbare Abrechnungsfunktion für Netto-, Steuer- und Bruttobeträge
  mit ausdrücklich gewählter Decimal-Skala, Steuerquote und Rundungsart
  ergänzen. Gleiches Verhalten für AST, MIR und Bytecode prüfen; Rechtsraum-
  regeln, Nummernkreise und Buchungsabläufe bleiben Anwendungssache.

## 1.2.44 — 2026-10-22

- Compare generated Laravel schema candidates with explicitly requested,
  read-only live database metadata. Classify only evidenced differences,
  retain raw mismatches and review guidance, and never apply migrations or
  read application rows. Reusable Zelyra packages remain focused on recurring
  business capabilities; one-off cases stay in application code. / Erzeugte
  Laravel-Schemakandidaten mit ausdrücklich angeforderten, schreibgeschützt
  gelesenen Live-Datenbankmetadaten vergleichen. Nur belegte Abweichungen
  einstufen, Rohbefunde und Prüfschritte beibehalten und niemals Migrationen
  anwenden oder Anwendungsdatensätze lesen. Wiederverwendbare Zelyra-Pakete
  bleiben auf wiederkehrende Geschäftsfunktionen begrenzt; Einzelfälle gehören
  in den Anwendungscode.

## 1.2.43 — 2026-10-22

- Wire narrowly recognized translated static Blade views to generated Zelyra
  page routes. Accept only ungrouped, middleware-free literal GET closures
  whose sole statement returns the exact translated view; reject occupied or
  duplicate route paths and record route provenance. Other Blade templates,
  dynamic views, protected routes, controllers, and workflow behavior remain
  manual. / Übersetzte statische Blade-Views mit eng begrenzten Prüfungen an
  erzeugte Zelyra-Seitenrouten binden. Nur nicht gruppierte, middlewarefreie
  GET-Closures mit literaler Route und genau einer Rückgabe der exakt
  übersetzten View akzeptieren; belegte und doppelte Routenpfade abweisen und
  die Herkunft dokumentieren. Andere Blade-Templates, dynamische Views,
  geschützte Routen, Controller und Ablaufverhalten bleiben manuell.

## 1.2.42 — 2026-10-22

- Resolve literal Blade layout, include, and local anonymous-component
  references into a deterministic source-positioned dependency graph. Report
  unresolved references and composition cycles in `VIEW_LINKS.json` and
  `VIEW_LAYOUTS.md`. This is static analysis only; it does not translate
  Blade behavior or connect Laravel routes to Zelyra pages. / Wörtliche
  Blade-Layout-, Include- und lokale anonyme Komponentenreferenzen zu einem
  deterministischen Abhängigkeitsgraphen mit Quellpositionen auflösen.
  Ungelöste Referenzen und Kompositionszyklen in `VIEW_LINKS.json` und
  `VIEW_LAYOUTS.md` ausweisen. Dies ist nur statische Analyse; Blade-Verhalten
  und Laravel-Routen werden nicht in Zelyra-Seiten übersetzt.

## 1.2.41 — 2026-10-22

- Map the narrowly recognized Laravel `GET` route that returns a literal
  `public_path(...)` file to a same-origin Zelyra public asset. The importer
  requires an exact URL/path match, copies the regular source file through the
  existing bounded and symlink-safe asset pipeline, and records the mapping.
  This does not translate dynamic routes, middleware, route groups, or PHP
  handlers. / Eine eng erkannte Laravel-`GET`-Route, die eine wörtliche Datei
  aus `public_path(...)` zurückgibt, auf ein gleichursprüngliches Zelyra-
  Public-Asset abbilden. Der Importer verlangt eine exakte URL-/Pfadüberein-
  stimmung, kopiert reguläre Dateien über die bestehende Größen- und Symlink-
  Prüfung und dokumentiert die Zuordnung. Dynamische Routen, Middleware,
  Routengruppen und PHP-Handler werden damit nicht übersetzt.

## 1.2.40 — 2026-10-21

- Add the constrained `public_token` form workflow for tenant-scoped public
  confirmation routes. Tokens are SHA-256 checked, updates are transactionally
  scoped by record and tenant, CSRF remains required, responses are `no-store`,
  and repeated submissions preserve the original timestamp. The Laravel
  website importer now generates this workflow for the recognized unsubscribe
  route; other application findings remain unmigrated. /
  Mandantengebundene öffentliche Bestätigungsrouten mit dem eingeschränkten
  `public_token`-Formularablauf ergänzen. Tokens werden per SHA-256 geprüft,
  Änderungen transaktional nach Datensatz und Mandant begrenzt, CSRF bleibt
  erforderlich, Antworten erhalten `no-store` und Wiederholungen behalten den
  ursprünglichen Zeitstempel. Der Laravel-Webseitenimporter erzeugt diesen
  Ablauf für die erkannte Abmelderoute; andere Anwendungsbefunde bleiben
  unportiert.

## 1.2.39 — 2026-10-21

- Add exact `parse_date` and `parse_time` results and explicit Date/Time
  conversions to the reusable CSV importer. Canonical formats are
  `YYYY-MM-DD` and `HH:MM:SS`; locale and timezone are never inferred.
  / Exaktes `parse_date` und `parse_time` mit Result-Werten sowie explizite
  Date-/Time-Konvertierung für den wiederverwendbaren CSV-Importer ergänzen.
  Die kanonischen Formate sind `YYYY-MM-DD` und `HH:MM:SS`; Locale und
  Zeitzone werden nicht abgeleitet.

## 1.2.38 — 2026-10-21

- Add `parse_decimal(String) -> Result<Decimal, String>` and explicit Decimal conversion to the reusable CSV importer. Parsing is exact base 10, accepts at most nine fractional digits, and never passes through Float; date/time conversion and database writes remain open. / `parse_decimal(String) -> Result<Decimal, String>` und explizite Decimal-Konvertierung für den wiederverwendbaren CSV-Importer ergänzen. Das Parsing erfolgt exakt zur Basis 10 mit höchstens neun Nachkommastellen und ohne Float-Zwischenschritt; Datums-/Zeitkonvertierung und Datenbankschreibvorgänge bleiben offen.

## 1.2.37 — 2026-10-21

- Add explicit text, integer, and Boolean CSV conversion to the reusable
  importer example, returning tagged values and row/column diagnostics. Fix
  qualified imported enum variants in MIR and Bytecode. Decimal/date/time
  conversion, schema inference, and database writes remain unsupported.
  / Dem wiederverwendbaren CSV-Importer explizite Text-, Integer- und Bool-Konvertierung
  mit getaggten Werten und Zeilen-/Spaltendiagnosen hinzufügen. Qualifizierte
  importierte Enum-Varianten in MIR und Bytecode korrigieren. Decimal-/Datums-/
  Zeitkonvertierung, Schemaableitung und Datenbankschreibvorgänge bleiben
  ununterstützt.

## 1.2.36 — 2026-10-21

- Reuse one AST interpreter and one derived program context when a guarded
  typed CRUD action proceeds to its handler. Rejected guards still short-circuit
  the handler; capability-limited guard execution and caller-owned SQL
  transactions remain intact. This reduces repeated setup work but makes no
  unmeasured performance claim. / Bei einer freigegebenen typisierten CRUD-
  Aktion verwenden Guard und Handler denselben AST-Interpreter und denselben
  abgeleiteten Program-Kontext. Abgewiesene Guards überspringen weiterhin den
  Handler; Capability-Grenzen der Guard-Ausführung und SQL-Transaktionen des
  Aufrufers bleiben erhalten. Das vermeidet wiederholte Einrichtung, behauptet
  aber keine ungemessene Performanceverbesserung.

## 1.2.35 — 2026-10-21

- Preserve Laravel's unsigned integer storage widths in imported schemas with
  the checked `unsigned_storage` modifier. MariaDB emits the exact native
  `UNSIGNED` width, and read-only schema inspection retains signedness and
  compares integer widths without treating legacy display widths as distinct.
  Zelyra value types are unchanged; PostgreSQL and SQLite use `NUMERIC(20,0)`
  for ordinary `UInt` fields and retain compatible native key types for
  auto-increment IDs and relations. Signed Laravel widths and full schema
  parity remain open. / Importierte Laravel-Schemas erhalten Breiten
  vorzeichenloser Integer über den geprüften Modifikator `unsigned_storage`.
  MariaDB erzeugt die exakte native `UNSIGNED`-Breite; die nur lesende
  Schemainspektion erhält Vorzeichen und vergleicht Integerbreiten, ohne alte
  Anzeigebreiten als andere Typen zu behandeln. Zelyra-Werttypen bleiben
  unverändert; PostgreSQL und SQLite verwenden für gewöhnliche `UInt`-Felder
  `NUMERIC(20,0)` und behalten für Auto-Increment-IDs und Relationen passende
  native Schlüsseltypen. Vorzeichenbehaftete Laravel-Breiten und vollständige
  Schemengleichheit bleiben offen.

## 1.2.34 — 2026-10-21

- Preserve selected Laravel `mediumText` and `longText` capacities with
  `text_storage medium|long` in MariaDB schemas; unsupported indexes on these
  unbounded columns are rejected, and PostgreSQL/SQLite size differences are
  reported. This preserves storage for supported fields without claiming full
  website migration. / Ausgewählte Laravel-`mediumText`- und `longText`-
  Kapazitäten mit `text_storage medium|long` in MariaDB-Schemas erhalten;
  nicht unterstützte Indizes auf diesen unbegrenzten Spalten werden abgewiesen
  und Größenunterschiede bei PostgreSQL/SQLite gemeldet. Dies erhält die
  Speicherung unterstützter Felder, ohne den vollständigen Webseitenimport zu
  behaupten.
- Add the allowlist- and `Process`-capability-gated `run_process_piped` host
  operation. It bounds stdin by the configured process limit, caps the
  per-call timeout at the project policy, and returns typed
  `ProcessResult { exit_code, stdout, stderr }` values consistently from AST,
  MIR, and bytecode execution. Existing `run_process` behavior is unchanged.
  / Die durch Allowlist und `Process`-Capability geschützte Host-Operation
  `run_process_piped` ergänzen. Sie begrenzt stdin durch das konfigurierte
  Prozesslimit, deckelt das Aufruf-Timeout auf die Projekt-Policy und liefert
  `ProcessResult { exit_code, stdout, stderr }` konsistent in AST-, MIR- und
  Bytecode-Ausführung. `run_process` behält sein bisheriges Verhalten.

- Statically skip a Laravel `Schema::table` callback only when the entire
  supported callback is guarded by one `!Schema::hasColumn(...)` condition
  and an earlier ordered migration already declares that column. Mixed or
  unsupported migration code remains subject to conservative review. This
  fixes schema analysis for the acceptance project's `quotes` table; it does
  not import fields that Laravel skips or complete the website migration. /
  Einen Laravel-`Schema::table`-Callback statisch nur dann überspringen, wenn
  der gesamte unterstützte Callback durch genau eine
  `!Schema::hasColumn(...)`-Bedingung geschützt ist und eine frühere geordnete
  Migration die Spalte bereits deklariert. Gemischter oder nicht unterstützter
  Migrationscode bleibt in der vorsichtigen Prüfung. Damit wird die
  Schemaanalyse der `quotes`-Tabelle im Abnahmeprojekt korrigiert; von Laravel
  übersprungene Felder werden nicht importiert und der Webseitenimport ist
  damit nicht abgeschlossen.

## 1.2.33 — 2026-10-21

- Align source-level `--max-steps` accounting across the supported AST, MIR,
  and bytecode execution paths while retaining the VM instruction safety cap.
  / Die quellbezogene `--max-steps`-Abrechnung in den unterstützten AST-, MIR-
  und Bytecode-Ausführungspfaden angleichen; die VM-Instruktionsgrenze bleibt
  als zusätzlicher Schutz bestehen.
- Add differential coverage for a bounded SQL audit insert and one queued PDF
  email across AST, MIR, and encoded/decoded bytecode. This does not claim
  general transaction or backend parity. / Differentielle Tests für einen
  begrenzten SQL-Audit-Eintrag und eine eingereihte PDF-E-Mail über AST, MIR
  und kodierten/dekodierten Bytecode ergänzen. Dies belegt keine allgemeine
  Transaktions- oder Backend-Parität.
- Keep AST as the default execution backend; MIR and bytecode remain explicit
  experimental opt-ins. / AST bleibt das Standard-Backend; MIR und Bytecode
  bleiben ausdrücklich experimentelle Opt-ins.

## 1.2.32 — 2026-10-21

- Add compiler-checked `compute(expr)` table fields for generated CRUD and
  validated API mutations. Recompute on the server before validation and
  persistence, reject client-forged computed values, and preserve tenant scope
  when merging omitted fields for partial API updates. / Compilergeprüfte
  `compute(expr)`-Tabellenfelder für generiertes CRUD und geprüfte API-Mutationen
  ergänzen. Werte serverseitig vor Validierung und Speicherung neu berechnen,
  manipulierte Clientwerte abweisen und beim Ergänzen ausgelassener Felder in
  partiellen API-Updates den Mandantenscope erhalten.
- Add schema-backed `FileRef` attachment policies to generated CRUD, with
  bounded multipart input, private storage, edit retention/replacement,
  rollback cleanup, and authorized tenant-scoped downloads. / Schema-gebundene
  `FileRef`-Anhangsregeln in generiertem CRUD ergänzen: begrenzte Multipart-
  Eingabe, privater Speicher, Erhalt/Ersetzung beim Bearbeiten,
  Rollback-Bereinigung und autorisierte mandantengebundene Downloads.
- Resolve localized master-detail legends after HTML escaping and verify
  tutorial locale keys. / Lokalisierte Master-Detail-Legenden nach dem
  HTML-Escaping auflösen und Locale-Schlüssel des Tutorials prüfen.
- Preserve a narrowly recognized Laravel account-approval guard as the native
  Zelyra authentication setting `login_enabled`; unsupported login behavior
  remains an importer finding. / Eine eng erkannte Laravel-Kontosperre als
  native Zelyra-Authentifizierungseinstellung `login_enabled` übernehmen;
  nicht unterstütztes Login-Verhalten bleibt ein Importer-Befund.
- Validate computed CRUD/API mutations and tenant isolation on MariaDB and
  PostgreSQL; exercise attachment security and the documented database/file
  restore sequence with disposable MariaDB. Tests send no real email. /
  Berechnete CRUD-/API-Mutationen und Mandantentrennung unter MariaDB und
  PostgreSQL prüfen; Anhangssicherheit und die dokumentierte Datenbank-/Datei-
  Wiederherstellung mit Wegwerf-MariaDB prüfen. Tests versenden keine echten
  E-Mails.

## 1.2.31 — 2026-10-20

- Add declared, tenant-aware business number series for generated CRUD using
  `auto_sequence("KD-{0001}")` and optional UTC-year scopes. Allocation is
  transaction-protected, ignores submitted values, checks existing values,
  and is explicitly not gapless. MariaDB and PostgreSQL are supported;
  SQLite is rejected for runtime allocation. / Deklarierte,
  mandantenbezogene Geschäftsnummernkreise für generiertes CRUD mit
  `auto_sequence("KD-{0001}")` und optionalem UTC-Jahresscope ergänzen. Die
  Vergabe ist transaktionsgeschützt, ignoriert übermittelte Werte, prüft
  vorhandene Nummern und ist ausdrücklich nicht lückenlos. MariaDB und
  PostgreSQL werden unterstützt; SQLite wird für die Laufzeitvergabe
  abgewiesen.
- Read MariaDB primary-key status from actual primary-key constraints instead
  of the ambiguous `COLUMN_KEY` summary, preventing composite unique indexes
  from producing false schema drift. / Primärschlüsselstatus in MariaDB aus
  den tatsächlichen Primärschlüssel-Constraints statt der mehrdeutigen
  `COLUMN_KEY`-Zusammenfassung lesen, damit zusammengesetzte Unique-Indizes
  keinen falschen Schema-Drift erzeugen.

## 1.2.30 — 2026-10-20

- Add typed scalar ID references with `references <table>`, preserving nominal
  tenant IDs while generating database-enforced foreign keys. Tenant-scoped
  references use composite tenant keys and reject cross-tenant links. / Typisierte
  skalare ID-Referenzen mit `references <table>` ergänzen; nominale
  Mandanten-IDs bleiben erhalten und Fremdschlüssel werden in der Datenbank
  erzwungen. Mandantenbezogene Referenzen nutzen zusammengesetzte Schlüssel
  und weisen mandantenübergreifende Verknüpfungen zurück.
- Extend the Laravel website importer with checked token routes, explicit
  tenant-aware schema references, source-file coverage reporting, and
  compiler-checked reusable package output. This remains a partial migration;
  unsupported source behavior is reported for review. / Den Laravel-Webseiten-
  Importer um geprüfte Token-Routen, ausdrückliche mandantenbewusste
  Schema-Referenzen, Quellcodedatei-Abdeckungsberichte und compilergeprüfte
  wiederverwendbare Paketausgabe erweitern. Die Migration bleibt unvollständig;
  nicht unterstütztes Quellverhalten wird zur Prüfung ausgewiesen.
- Scope generated invoice-number collision checks and updates to the active
  tenant, and preserve locale markers while escaping generated master-detail
  legends so they translate correctly. / Kollisionstests und Aktualisierung
  automatisch vergebener Rechnungsnummern auf den aktiven Mandanten
  beschränken und Locale-Marker beim Escaping generierter Master-Detail-
  Legenden erhalten, damit sie korrekt übersetzt werden.
- Update locked TLS certificate-validation and root-store dependencies to
  patched RustSec-advisory versions. / Die gesperrten Abhängigkeiten zur
  TLS-Zertifikatsprüfung und zum Zertifikatsspeicher auf gegen die
  RustSec-Advisories behobene Versionen aktualisieren.


## 1.2.29 — 2026-10-20

- Add bounded multipart uploads for compiler-checked `File` form fields,
  private tenant-scoped storage with opaque `FileRef` values, authorized
  downloads, replacement/deletion cleanup, and preview-first orphan cleanup.
  Add checksum-verified file-storage backup and restore. Storage creation is
  currently supported on Unix only; the file backup excludes the database,
  project configuration, and secrets. / Begrenzte Multipart-Uploads für
  compilergeprüfte `File`-Formularfelder, privaten mandantengebundenen Speicher
  mit opaken `FileRef`-Werten, geschützte Downloads, Bereinigung bei
  Ersetzung/Löschung und vorschaugestützte Bereinigung verwaister Dateien
  ergänzen. Prüfsummenvalidiertes Backup und Restore des Dateispeichers
  ergänzen. Speicheranlage wird derzeit nur unter Unix unterstützt; das
  Dateispeicher-Backup umfasst weder Datenbank noch Projektkonfiguration oder
  Geheimnisse.

## 1.2.28 — 2026-10-20

- Add typed CRUD action execution with compiler-checked `row` and trusted
  `session` contexts, pure guards, explicit capabilities, and a shared locked
  request transaction for SQL, audit, and outbox writes. Preserve CRUD
  permissions, tenant revalidation, CSRF, parameter binding, and rollback.
  Verify MariaDB and PostgreSQL HTTP flows, including concurrent guards and
  rollback; the MariaDB fixture also verifies a real PDF queued without SMTP
  delivery. / Typisierte CRUD-Actions mit compilergeprüften `row`- und
  vertrauenswürdigen `session`-Kontexten, reinen Guards, expliziten
  Capabilities und einer gemeinsamen gesperrten Request-Transaktion für SQL-,
  Audit- und Outbox-Schreibvorgänge ergänzen. CRUD-Berechtigungen,
  Mandantenprüfung, CSRF, Parameterbindung und Rollback erhalten. MariaDB-
  und PostgreSQL-HTTP-Abläufe einschließlich konkurrierender Guards und
  Rollback prüfen; das MariaDB-Fixture prüft außerdem ein echtes PDF in der
  Outbox, ohne SMTP-Versand zu starten.
- Harden the MariaDB/MySQL `zelyra console --sandbox` transaction boundary:
  reject DDL, transaction-control, and session-control SQL that could bypass
  rollback through implicit commits. Keep the sandbox limited to `SELECT`,
  `INSERT`, `UPDATE`, and `DELETE`; verify grant denial, rollback, and explicit
  commit. / Die MariaDB-/MySQL-Transaktionsgrenze von
  `zelyra console --sandbox` absichern: DDL sowie Transaktions- und
  Sitzungsbefehle abweisen, die den Rollback durch implizite Commits umgehen
  könnten. Die Sandbox auf `SELECT`, `INSERT`, `UPDATE` und `DELETE`
  beschränken; Grant-Ablehnung, Rollback und ausdrücklichen Commit prüfen.
- Show declared table invariant messages and source positions in the console's
  `:schema` command. / `:schema` zeigt deklarierte Tabelleninvarianten mit
  Fehlermeldung und Quellposition an.
- Declare the REPL's aggregate database effect when project database access is
  granted, while keeping runtime read/write grant checks in force. SQL in the
  REPL still requires the aggregate `Database` grant; read-only-only REPL SQL
  remains unsupported. / Den aggregierten Datenbankeffekt der REPL deklarieren,
  wenn das Projekt Datenbankzugriff freigibt; die Laufzeitprüfung der
  Lese-/Schreibrechte bleibt aktiv. SQL in der REPL benötigt weiterhin den
  aggregierten `Database`-Grant; SQL mit reinem Lese-Grant wird noch nicht
  unterstützt.

## 1.2.27 — 2026-10-20

- Add a read-only-first Laravel website importer with source graph analysis,
  explicit generation selection, schema and pure model/service candidates,
  bounded view/assets, and reusable native authentication modules. Validate
  generated package reuse from a separate consumer project. This is a tested
  foundation: Laravel routes, controller workflows, Blade behavior, active
  tenant selection, and complete deployment migration are not imported. /
  Einen zuerst schreibgeschützten Importer für Laravel-Webseiten ergänzen:
  Quellgraphanalyse, ausdrückliche Generierungsauswahl, Schema- sowie reine
  Model-/Servicekandidaten, begrenzte Views/Assets und wiederverwendbare native
  Authentifizierungsmodule. Die Paketwiederverwendung in einem separaten
  Konsumentenprojekt prüfen. Dies ist eine getestete Grundlage: Laravel-Routen,
  Controllerabläufe, Blade-Verhalten, aktive Mandantenauswahl und vollständige
  Deployment-Migration werden nicht importiert.

## 1.2.26 — 2026-10-20

- Add `zelyra console` with persistent typed bindings, incremental parsing and
  evaluation, recoverable diagnostics, terminal history/completion, project
  metadata commands, and a real MariaDB/MySQL transaction sandbox with
  per-input savepoints, explicit commit/rollback, and rollback on exit.
  PostgreSQL sandboxing and a bytecode REPL backend remain unsupported. /
  `zelyra console` mit persistenten typisierten Bindungen, inkrementellem
  Parsen und Auswerten, fortsetzbaren Diagnosen, Terminalverlauf und
  Vervollständigung, Projektmetabefehlen sowie echter MariaDB-/MySQL-
  Transaktionssandbox mit Eingabe-Savepoints, ausdrücklichem Commit/Rollback
  und Rollback beim Beenden ergänzen. PostgreSQL-Sandbox und Bytecode-REPL
  bleiben nicht unterstützt.

## 1.2.25 — 2026-10-19

- Add `zelyra db console` for host MariaDB/MySQL and PostgreSQL clients, with
  project `.env` resolution and passwords passed through client environment
  variables. Add `zelyra db query` with read-only transactions by default,
  explicit transactional DML, SQL parameter binding, and table/JSON/CSV
  output. / `zelyra db console` für MariaDB-/MySQL- und PostgreSQL-Clients auf
  dem Host ergänzen, einschließlich Projekt-`.env`-Auflösung und
  Passwortübergabe über Client-Umgebungsvariablen. `zelyra db query` mit
  standardmäßig schreibgeschützten Transaktionen, ausdrücklich freigegebenem
  transaktionalem DML, SQL-Parameterbindung sowie Tabellen-/JSON-/CSV-Ausgabe
  ergänzen.

## 1.2.24 — 2026-10-19

- Support multiple direct `has_many` collections in generated CRUD Create/Edit
  forms. Each collection has independent bounded rows and validation; all
  parent and child writes and aggregate recalculations share one transaction.
  Reject duplicate child tables and ambiguous aggregate targets. / Mehrere
  direkte `has_many`-Sammlungen in generierten CRUD-Anlegen-/Bearbeiten-
  Formularen unterstützen. Jede Sammlung hat eigene begrenzte Zeilen und
  Validierung; Eltern- und Kindschreibvorgänge sowie Aggregatberechnungen
  laufen in einer Transaktion. Doppelte Kindtabellen und mehrdeutige
  Aggregatziele werden abgewiesen.

## 1.2.23 — 2026-10-19

- Allow authenticated API validation for tenant-scoped tables. Resolve the tenant from the active session and membership table, reject client-supplied tenant keys, run table invariants with the verified tenant, and pass it as the typed final handler parameter. Missing or unauthorized tenant context fails before handler execution. / Authentifizierte API-Validierung für mandantengebundene Tabellen ermöglichen. Den Mandanten aus aktiver Sitzung und Mitgliedschaftstabelle ableiten, vom Client übergebene Mandantenschlüssel abweisen, Tabelleninvarianten mit dem verifizierten Mandanten auswerten und ihn als letzten typisierten Handlerparameter übergeben. Fehlender oder nicht autorisierter Mandantenkontext bricht vor dem Handler ab.

## 1.2.22 — 2026-10-19

- Add compiler-checked direct `has_many` child collections to generated CRUD
  Create/Edit forms, with bounded accessible rows, child-specific validation,
  and transactional parent/child writes and aggregate recomputation. One child
  collection and at most 50 rows per submission are supported. / Generierten
  CRUD-Create-/Edit-Formularen compilergeprüfte direkte `has_many`-
  Kinddatensammlungen mit barrierearmen, begrenzten Zeilen,
  kindbezogener Validierung sowie transaktionalem Speichern und
  Aggregatberechnung hinzufügen. Eine Kinddatensammlung und höchstens 50
  Zeilen pro Submit werden unterstützt.

## 1.2.21 — 2026-10-19

- Add checked table invariants to declarative forms and generated CRUD writes,
  plus explicit table validation for unscoped POST/PUT/PATCH API inputs. Failed
  checks return the declared validation message before persistence. Scoped API
  validation remains unavailable without a verified tenant context; raw SQL
  writes are outside this validation path. / Tabelleninvarianten für
  deklarative Formulare und generierte CRUD-Schreibvorgänge sowie ausdrücklich
  gebundene Validierung unscoped POST-/PUT-/PATCH-API-Eingaben ergänzen.
  Fehlgeschlagene Prüfungen liefern die deklarierte Meldung vor dem Speichern.
  Scoped APIs bleiben ohne geprüften Tenant-Kontext ausgeschlossen; rohe
  SQL-Schreibvorgänge liegen außerhalb dieses Validierungspfads.
- Add row-conditioned CRUD edit/delete permissions and lifecycle guards. The
  server checks edit POSTs under a row lock and delete requests inside the
  mutation transaction; detail views and explicitly model-bound TableView
  actions use the same policy evaluator. / Datensatzabhängige CRUD-Rechte und
  Lifecycle-Guards für Bearbeiten und Löschen ergänzen. Edit-POSTs werden unter
  Zeilensperre und Löschanfragen innerhalb der Mutationstransaktion geprüft;
  Detailseiten und ausdrücklich modellgebundene TableView-Aktionen verwenden
  denselben Policy-Auswerter.
- Resolve relation-typed form values such as `Department` as database identity
  values during invariant checks, and skip invariant evaluation for tables
  without declared rules. / Relationsfelder wie `Department` bei
  Invariantenprüfungen als Datenbank-Identitäten auswerten und Tabellen ohne
  deklarierte Regeln von der Invariantenprüfung ausnehmen.

## 1.2.17 — 2026-10-18

- Preserve optional table relations as nullable foreign keys and enforce
  tenant identity in database constraints with composite foreign keys and a
  unique `(tenant_id, id)` target key. / Optionale Tabellenrelationen als
  nullable Fremdschlüssel erhalten und Tenant-Identität mit zusammengesetzten
  Fremdschlüsseln sowie eindeutigem Zielschlüssel `(tenant_id, id)` auch auf
  Datenbankebene erzwingen.
- Keep contextual field names and the existing `storage_name` mapping; retain
  `Decimal(p,s)` and scale integer defaults without reducing builtin `Money`
  precision. / Kontextuelle Feldnamen und das vorhandene `storage_name`-Mapping
  nutzen; `Decimal(p,s)` beibehalten und ganzzahlige Standardwerte an die Skala
  anpassen, ohne die Präzision von `Money` zu verringern.

## 1.2.16 — 2026-10-18

- Let TableView templates add compiler-checked supporting content inside a
  displayed cell and explicitly select non-displayed row fields for those
  fragments or row actions. / TableView-Vorlagen können compilergeprüfte
  Zusatzinhalte in einer angezeigten Zelle darstellen und ausdrücklich
  unsichtbare Ergebnisfelder für Zelleninhalte und Zeilenaktionen auswählen.
- Localize invoice tutorial page and component text through the project
  catalogs and expose the saved system/light/dark switch in the shared header;
  cover both themes with browser accessibility checks. / Seiten- und
  Komponententexte des Rechnungstutorials werden über Projektkataloge
  lokalisiert; der gespeicherte System-/Hell-/Dunkel-Umschalter im gemeinsamen
  Kopf wird ergänzt. Browserprüfungen decken beide Themes ab.

## 1.2.15 — 2026-10-18

- Extend generated CRUD create/edit pages and TableView pages with compiler-
  checked content regions, field help content, and row actions while preserving
  generated routing, validation, permissions, CSRF, and persistence. / Generierte
  CRUD-Anlegen-/Bearbeiten-Seiten und TableView-Seiten um compilergeprüfte
  Inhaltsbereiche, Feldhinweise und Zeilenaktionen erweitern; Routing,
  Validierung, Berechtigungen, CSRF und Speicherung bleiben beim CRUD-System.
- Refresh the invoice tutorial's item cards so field labels and values align
  consistently within a shared card. / Die Artikelkarten des Rechnungstutorials
  so überarbeiten, dass Feldbeschriftungen und Werte in einer gemeinsamen Karte
  klar und einheitlich angeordnet sind.

## 1.2.14 — 2026-10-18

- Refresh the invoice tutorial with a responsive, unified Zelyra UI theme,
  structured sample invoice, consistent CRUD cards and a source-code dialog on
  every shared-shell page. / Das Rechnungstutorial erhält ein responsives,
  einheitliches Zelyra-UI-Theme, eine gegliederte Beispielrechnung, konsistente
  CRUD-Karten und einen Quelltextdialog auf jeder Seite des gemeinsamen Layouts.
- Present generated CRUD decimal values without insignificant trailing zeroes,
  localize Boolean values, and provide clearer German and English field labels.
  / Generierte CRUD-Dezimalwerte ohne bedeutungslose Nachkommastellen anzeigen,
  Wahrheitswerte lokalisieren und verständlichere deutsche und englische
  Feldbeschriftungen ergänzen.
- Add a deterministic, read-only `zelyra migrate-layout --check` preview and
  bounded `strict_architecture` declaration placement checks. The preview does
  not move project files. / Eine deterministische, schreibgeschützte Vorschau
  `zelyra migrate-layout --check` und begrenzte Prüfungen der
  Deklarationsposition über `strict_architecture` ergänzen. Die Vorschau
  verschiebt keine Projektdateien.

## 1.2.13 — 2026-10-18

- Add opt-in `zelyra new --layout standard` for a compiler-checked minimal
  project tree; validate required roots and reject symlinked or escaping
  directories while leaving legacy projects unchanged. Within that profile,
  `import "domain::sales::actions" as sales` resolves modules under the
  `domain/` root; schema and route namespaces work the same way. Strict
  architecture checks and database templates remain open. / Das mit
  `zelyra new --layout standard` aktivierbare, compilergeprüfte
  Minimalprojektlayout ergänzen; Pflichtordner validieren und Symlinks oder aus
  dem Projekt führende Verzeichnisse abweisen, ohne alte Projekte zu verändern.
  In diesem Profil löst `import "domain::sales::actions" as sales` Module unter
  `domain/` auf; Schema- und Routennamensräume funktionieren entsprechend.
  Strenge Architekturprüfungen und Datenbankvorlagen bleiben offen.

## 1.2.12 — 2026-10-18

- Add an authenticated `/__zelyra/module-settings` page to applications with
  declared package settings and `admin_permission`. Writes require permission
  and same-origin CSRF, use the shared schema validator and settings store,
  redact secret references, reject stale revisions and unsafe settings files,
  and require a restart before changed values take effect. / Eine
  authentifizierte Seite `/__zelyra/module-settings` für Anwendungen mit
  Paketeinstellungen und `admin_permission` ergänzen. Schreibvorgänge verlangen
  Berechtigung und Same-Origin-CSRF, verwenden Schema-Prüfung und Settings-Store,
  redigieren Geheimnisreferenzen, weisen veraltete Revisionen und unsichere
  Dateien ab und benötigen für Änderungen einen Neustart.
- Simplify the standard UI `Dialog` with optional IDs and close labels, stable
  per-document IDs including collection loops, localized defaults, and a
  responsive native modal with guarded focus boundaries. / Die UI-Dialog-
  Komponente durch optionale IDs und Schließbeschriftungen, stabile IDs je
  Dokument (auch in Schleifen), lokalisierte Standardwerte und ein responsives
  natives Modal mit abgesicherten Fokusgrenzen vereinfachen.
- Fix responsive Zelyra CRUD styling inside custom application shells and make
  `zelyra.theme.css` directly accessible in Studio with starter guidance for
  projects that lack the file. / Responsives Zelyra-CRUD-Styling in eigenen
  Anwendungslayouts korrigieren und `zelyra.theme.css` im Studio direkt
  zugänglich machen, einschließlich Starthinweisen für ältere Projekte ohne
  diese Datei.
- Stabilize Studio browser coverage for unsaved compiler diagnostics and add
  integration coverage for authorized application settings, CSRF, revisions,
  safe persistence, and reverse-proxy host validation. / Studio-Browsertests für
  ungespeicherte Compilerdiagnosen stabilisieren und Integrationstests für
  autorisierte Anwendungseinstellungen, CSRF, Revisionen, sichere Speicherung
  und Reverse-Proxy-Hostprüfung ergänzen.

## 1.2.11 — 2026-10-18

- Move shared generated-page, CRUD, form, filter, and table styling into the
  bundled Zelyra UI stylesheet; wrap generated CRUD forms in the same page
  frame, use shared UI classes for filters and mobile navigation, remove the
  unused legacy stylesheet, and keep only tutorial-specific branding and
  landing/print design in the project theme. Keep the scaffold theme in sync. /
  Gemeinsame Gestaltung generierter Seiten, CRUD-Ansichten, Formulare, Filter
  und Tabellen in das gebündelte Zelyra-UI-Stylesheet verschieben; generierte
  CRUD-Formulare in denselben Seitenrahmen setzen, gemeinsame UI-Klassen für
  Filter und mobile Navigation verwenden, das ungenutzte Alt-Stylesheet
  entfernen und im Projekttheme nur Tutorial-Marke sowie Start- und Druckansicht
  belassen. Die Themevorlage des Gerüsts synchron halten.
- Accept Debian/Ubuntu Docker Compose v2 version strings containing `~` package
  revisions, resolve audit and auth-role database URLs from the project `.env`,
  and restore normal Unix SIGPIPE behavior for piped CLI output. / Debian-/
  Ubuntu-Versionsangaben von Docker Compose v2 mit `~`-Paketrevisionen
  akzeptieren, Datenbank-URLs für Audit- und Auth-Rollenbefehle aus der
  Projekt-`.env` laden und das normale Unix-SIGPIPE-Verhalten für
  weitergeleitete CLI-Ausgaben wiederherstellen.

## 1.2.10 — 2026-10-18

- Serialize module-settings writes within one Studio process, reject stale
  revisions with HTTP 409, and verify that secrets stay out of editor
  responses. / Moduleeinstellungs-Speicherungen innerhalb eines
  Studio-Prozesses serialisieren, veraltete Revisionen mit HTTP 409 abweisen
  und prüfen, dass Geheimnisse nicht in Editorantworten gelangen.

## 1.2.9 — 2026-10-18

- Add durable, project-scoped scheduler occurrences backed by the MariaDB
  outbox. The active installed Linux systemd service enqueues deterministic
  occurrences; one worker revalidates current schedules, renews leases, retries
  failures, and exposes bounded payload-free inspection. Removed schedules
  cancel unleased pending jobs. Delivery is at-least-once; offline minutes are
  not backfilled. / Dauerhafte, projektbezogene Scheduler-Vorkommen in der
  MariaDB-Outbox ergänzen. Der aktive installierte Linux-systemd-Dienst reiht
  deterministische Vorkommen ein; ein Worker prüft aktuelle Zeitpläne erneut,
  erneuert Leases, wiederholt Fehler und bietet begrenzte payloadfreie
  Einsicht. Entfernte Zeitpläne brechen nicht geleaste Jobs ab. Die Zustellung
  erfolgt mindestens einmal; Offline-Minuten werden nicht nachgeholt.

## 1.2.8 — 2026-10-18

- Carry checked SQL operations, deterministic table accesses, bound local IDs,
  and inferred parameter types from HIR into MIR. The MIR verifier recomputes
  query metadata from SQL and rejects stale plans with `E-MIR-VERIFY-004`;
  tenant-scoped raw SQL remains rejected, while the existing authenticated
  tenant CRUD path remains the supported scoped read/write mechanism. / Geprüfte
  SQL-Operationen, deterministische Tabellenzugriffe, gebundene LocalIds und
  inferierte Parametertypen von HIR nach MIR übertragen. Der MIR-Verifier
  berechnet Metadaten erneut aus dem SQL und weist veraltete Pläne mit
  `E-MIR-VERIFY-004` ab. Rohes SQL auf tenant-scoped Tabellen bleibt verboten;
  das vorhandene authentifizierte Tenant-CRUD bleibt der unterstützte Pfad.
- Reject external, protocol-relative, backslash-containing, or control-character
  form-action redirects with `E-FORM-007`; accept local absolute paths and
  query strings. / Externe, protocol-relative sowie Backslash- oder
  Steuerzeichen enthaltende Formular-Redirects mit `E-FORM-007` abweisen;
  lokale absolute Pfade und Querystrings akzeptieren.

## 1.2.7 — 2026-10-18

- Resolve separately published, exact-version package dependencies recursively.
  Every artifact requires its own explicitly trusted Ed25519 publisher key and
  matching registry digest. The resolver rejects cycles, conflicting sources,
  and stale provenance, and caps closures at 128 artifacts, 256 MiB, and five
  minutes. Add and update-plan transactions journal all staging/cache paths,
  compiler-check the complete tentative project, and retain offline check/run/
  bundle behavior. Registry provenance is recorded per package in lockfile v2
  and the root manifest. Signing remains offline; registry-linked packages get
  full compiler validation during trusted installation. / Separat
  veröffentlichte Paketabhängigkeiten mit exakten Versionen werden rekursiv
  aufgelöst. Jedes Artefakt benötigt einen eigenen ausdrücklich vertrauten
  Ed25519-Herausgeberschlüssel und den passenden Registry-Hash. Der Resolver
  weist Zyklen, widersprüchliche Quellen und veraltete Herkunftsdaten zurück
  und begrenzt den Abschluss auf 128 Artefakte, 256 MiB und fünf Minuten.
  Add- und Updateplan-Transaktionen protokollieren alle Staging-/Cachepfade im
  Journal, compilerprüfen das vollständige Zwischenprojekt und erhalten
  Offline-Check/Run/Bundle. Die Herkunft wird je Paket in Lockfile v2 und dem
  Wurzelmanifest gespeichert. Signieren bleibt offline; Registry-Pakete werden
  bei der vertrauensgeprüften Installation vollständig compilergeprüft.

## 1.2.6 — 2026-10-18

- Make registry package mutations recoverable after interruption with a
  per-project operation lock, a versioned manifest/lockfile journal, and
  preview-first `zelyra package recover` with explicit `--apply`. Interrupted
  cache cleanup is quarantined and restored without overwriting existing
  packages. Recovery is not a filesystem-wide atomic transaction. /
  Registry-Paketänderungen nach Unterbrechungen mit projektweiter
  Operationssperre, versioniertem Manifest-/Lockfile-Journal und
  vorschauorientiertem `zelyra package recover` mit ausdrücklichem `--apply`
  wiederherstellbar machen. Unterbrochene Cachebereinigungen werden ohne
  Überschreiben vorhandener Pakete quarantänisiert und zurückgespielt. Die
  Recovery ist keine dateisystemweit atomare Transaktion.

## 1.2.5 — 2026-10-18

- Add a resident Linux systemd user service for Zelyra projects with explicit
  fixed-port install/change/restart/status/remove operations, readiness checks,
  occupied-port rejection, and rollback on failed changes. The resident
  scheduler runs declared schedules only while that project service is active;
  setup initializes required MariaDB outbox storage idempotently and does not
  install host cron entries. / Einen residenten Linux-systemd-Benutzerdienst
  mit ausdrücklich festgelegtem Port, Installations-/Änderungs-/Neustart-/Status-
  und Entfernungsbefehlen, Bereitschaftsprüfung, Ablehnung belegter Ports und
  Rollback bei fehlgeschlagenem Wechsel ergänzen. Deklarierte Zeitpläne laufen
  nur im aktiven Projektdienst; Setup richtet benötigte MariaDB-Outbox-Tabellen
  idempotent ein und installiert keine Host-Cronjobs.
- Add a bounded Ed25519-signed source-package registry with explicit publisher
  trust, exact-version fetch/update, digest and compatibility verification,
  provenance in `zelyra.lock`, offline use after installation, and portable
  Docker bundles. / Eine begrenzte Registry signierter Ed25519-Quellpakete mit
  ausdrücklichem Herausgebervertrauen, exaktem Versionsabruf und -update,
  Digest- und Kompatibilitätsprüfung, Herkunft in `zelyra.lock`, Offline-Nutzung
  nach Installation und portablen Docker-Bundles ergänzen.
- Serve bounded static assets from the generated `public/` directory with
  route precedence, MIME types, GET/HEAD support, and path/symlink confinement;
  add deployment guidance for Apache and Nginx reverse proxies. / Begrenzte
  statische Dateien aus dem generierten Verzeichnis `public/` mit Vorrang
  deklarierter Routen, MIME-Typen, GET/HEAD und Pfad-/Symlink-Schutz
  ausliefern; Deploymenthinweise für Apache- und Nginx-Reverse-Proxys ergänzen.
- Improve Studio's interactive run console, make schedule status observable,
  and add in-place array-index updates to MIR/Bytecode while keeping AST as the
  reference backend. / Die interaktive Studio-Programmausgabe und den
  Zeitplanstatus verbessern sowie In-place-Indexupdates für MIR/Bytecode
  ergänzen; AST bleibt Referenzbackend.
- Tenant-query HIR, the complete typed request/form lifecycle, and durable
  transactional jobs were planned for later releases and are tracked in the
  current roadmap. / Tenant-Query-HIR, der vollständige typisierte
  Request-/Form-Lifecycle und dauerhafte transaktionale Jobs wurden für spätere
  Releases eingeplant und stehen in der aktuellen Roadmap.

## 1.1.5 — 2026-10-17

- Add optional `zelyra` SemVer compatibility requirements to local package
  manifests. Check them against the running CLI before package use or lockfile
  generation and expose them through `zelyra module list`. The package manifest
  checksum makes requirement changes invalidate the lockfile. / Optionale
  SemVer-Kompatibilitätsvorgaben `zelyra` in lokalen Paketmanifesten ergänzen.
  Sie werden vor Paketverwendung und Lockfile-Erstellung gegen die laufende
  CLI geprüft und in `zelyra module list` angezeigt. Die Manifestprüfsumme
  macht das Lockfile bei Änderungen ungültig.
- Add `zelyra module init` to scaffold a versioned local package entirely
  offline. It writes a compatible manifest, an empty effect ceiling, a typed
  public starter function, and a README; it refuses to overwrite any existing
  destination and rejects duplicate options. / `zelyra module init` erstellt
  vollständig offline ein versioniertes lokales Paket. Der Befehl erzeugt ein
  kompatibles Manifest, eine leere Effektobergrenze, eine getypte öffentliche
  Startfunktion und eine README. Vorhandene Ziele und doppelte Optionen werden
  abgewiesen.
- Add a reusable, pure `csv_import` package to the business-module example.
  It validates non-empty header names and row widths without writing to a
  database. / Ein wiederverwendbares, nebenwirkungsfreies Paket `csv_import`
  zum Geschäftsmodule-Beispiel hinzufügen. Es prüft nicht leere Kopfspalten
  und Zeilenbreiten, ohne in eine Datenbank zu schreiben.
## 1.1.2 — 2026-10-17

- Remove the experimental Laravel analyzer and scaffold command from the CLI, current documentation, and shipped tests. Preserve its source and historical reports in a separate archive; this release does not include a Laravel importer. / Den experimentellen Laravel-Analysator und Gerüstbefehl aus CLI, aktueller Dokumentation und Tests entfernen. Quellcode und historische Berichte bleiben separat archiviert; dieses Release enthält keinen Laravel-Importer.

## 1.1.1 — 2026-10-15

- Select a free local port when `zelyra serve` finds its requested port busy;
  have `zelyra doctor` warn instead of fail when this fallback is available.
  Have `doctor` read the project `.env` by default, matching the database
  configuration used by `serve`.
  Report normal browser disconnects without noisy Studio errors and classify
  the successful web-server ready message as informational output. Explain
  that Canvas is a static preview and point users to the explicit Start and
  Open application workflow for the running web app. Clarify that Outbox
  requires reachable MariaDB and an initialized table only when the project
  uses mail/outbox features. / Normale
  Bei belegtem Port wählt `zelyra serve` automatisch einen freien lokalen Port;
  `zelyra doctor` warnt statt abzubrechen, wenn ein solcher Port verfügbar ist.
  `doctor` liest standardmäßig die Projekt-`.env` wie `serve`. Normale
  Browserverbindungsabbrüche erzeugen keine irreführenden Studio-Fehler mehr;
  die Bereitschaftsmeldung des Webservers erscheint als Information. Canvas
  erklärt jetzt klar, dass es eine statische Vorschau ist, und nennt den Weg
  zur gestarteten Webanwendung. Die Outbox-Meldung erklärt ihre Voraussetzungen
  und dass sie für Projekte ohne Outbox-Nutzung ignoriert werden kann.

## 1.1.0 — 2026-10-15

- Add an offline, single-binary Zelyra Studio with CodeMirror 6, compiler-backed
  diagnostics and language services, semantic navigation/refactoring, versioned
  analysis events, typed-hole assistance, verifier evidence, a project data map,
  isolated UI preview, theme editing, capability review, runtime budgets, PDF
  preview, and MariaDB outbox inspection/requeue. / Zelyra Studio als offline
  nutzbare Einzeldatei mit CodeMirror 6, compilergestützter Diagnostik und
  Sprachdiensten, semantischer Navigation/Umbenennung, versionierten
  Analyseereignissen, Typed-Hole-Hilfe, Verifier-Ergebnissen, Projekt-Datenkarte,
  isolierter UI-Vorschau, Theme-Editor, Capability-Prüfung, Laufzeitbudgets,
  PDF-Vorschau und MariaDB-Outbox-Anzeige mit erneutem Einreihen ergänzen.
- Add standalone `zelyra lsp` over JSON-RPC stdio, sharing project overlays and
  semantic analysis with Studio. / Eigenständiges `zelyra lsp` über JSON-RPC
  auf Stdio ergänzen; Studio und LSP teilen Projekt-Overlays und semantische
  Analyse.
- Improve semantic rename and multi-file file-rename plans with compiler
  validation, conflict checks, journaled application, and rollback. Unsupported
  or ambiguous references are rejected rather than edited speculatively. /
  Semantische Umbenennung und dateiübergreifende Importanpassungen mit
  Compilerprüfung, Konfliktkontrolle, Änderungsjournal und Rollback ergänzen.
  Nicht unterstützte oder mehrdeutige Referenzen werden abgewiesen.
- Add typed string interpolation and opt-in in-place mutation for mutable local
  arrays. / Typgeprüfte Stringinterpolation und ausdrücklich aktivierte
  In-place-Änderungen lokaler veränderlicher Arrays ergänzen.
- Bundle editor assets locally. Node.js and npm are required only to rebuild
  developer assets; released applications use embedded assets and work offline.
  / Editor-Assets lokal bündeln. Node.js und npm werden nur zum erneuten
  Erstellen der Entwickler-Assets benötigt; Release-Anwendungen enthalten die
  Assets eingebettet und funktionieren offline.
- Known limits: compiler analysis is bounded but not cooperatively preempted;
  rename is limited to statically resolved supported symbols; PDF rendering is
  a text-oriented renderer and does not reproduce CSS, images, or charts. The
  JavaScript bundle is subject to a 600 KiB hard ceiling, with 400 KiB retained
  as an optimization goal. Bytecode/AOT remains planned for 1.3.0. /
  Bekannte Grenzen: Compileranalysen sind begrenzt, aber nicht kooperativ
  abbrechbar; Umbenennung unterstützt statisch auflösbare Symbolarten;
  PDF-Rendering ist textorientiert und bildet CSS, Bilder oder Diagramme nicht
  nach. Für das JavaScript-Bundle gilt eine Obergrenze von 600 KiB; 400 KiB
  bleiben ein Optimierungsziel. Bytecode/AOT bleibt für 1.3.0 vorgesehen.

## 1.0.7 — 2026-10-14

- Add typed if expressions, record update syntax, lexical lambdas with typed
  `map`/`filter`/`find`/`reduce`, guarded and nested record matching, contextual
  record field names, and first-class tuples/destructuring. / Typisierte
  If-Ausdrücke, Record-Updates, lexikalische Lambdas mit geprüften
  `map`/`filter`/`find`/`reduce`, Match-Guards und verschachtelte
  Record-Muster, kontextuelle Record-Feldnamen sowie Tupel und Destrukturierung
  ergänzen.
- Add configurable bounded call depth and `zelyra run --max-steps` to stop
  runaway execution at the source expression that exceeds its budget. /
  Begrenzte Rekursionstiefe konfigurierbar machen und `zelyra run
  --max-steps` ergänzen, das überschrittene Ausführungsbudgets am verursachenden
  Ausdruck stoppt.
- Preserve nominal `Id` semantics, require API error payloads to match
  `Result<T, E>`, require a database runtime for executed transactions, and
  document the actual generated auth handlers and route conditions. / Nominale
  `Id`-Semantik erhalten, API-Fehler-Payloads an `Result<T, E>` binden,
  Datenbanklaufzeit für ausgeführte Transaktionen verlangen sowie echte
  Auth-Handler und Routenbedingungen dokumentieren.
- Add headless, local text-PDF rendering for declared views and one checked PDF
  attachment in the transactional MariaDB mail outbox. The renderer has
  explicit source/output/row/page limits and does not reproduce CSS, images,
  charts, or visual layout. / Lokales Headless-Text-PDF-Rendering deklarierter
  Views und einen geprüften PDF-Anhang in der transaktionalen MariaDB-Mail-
  Outbox ergänzen. Quelle, Ausgabe, Zeilen und Seiten sind begrenzt; CSS,
  Bilder, Diagramme und visuelles Layout werden nicht reproduziert.
- Keep named view slot fallbacks and `parallel { await ... }` scope joining
  covered by compiler/runtime regression tests; add bilingual reference
  examples and release checks. / Benannte View-Slot-Fallbacks und das
  Zusammenführen von `parallel { await ... }` im umschließenden Scope durch
  Compiler-/Runtime-Regressionstests absichern sowie zweisprachige Beispiele
  und Release-Prüfungen ergänzen.

## 1.0.6 — 2026-10-14

- Add Zelyra UI as a compiler-loaded, locally bundled component library with
  scoped, layered CSS, progressive JavaScript, project themes, and a checked
  local stylesheet replacement setting. / Zelyra UI als compilerseitig
  geladene, lokal gebündelte Komponentenbibliothek mit gekapseltem
  Layer-CSS, progressivem JavaScript, Projektthemes und geprüfter lokaler
  Stylesheet-Auswahl ergänzen.
- Add finite `default`, `success`, `warning`, and `danger` appearances for UI
  components and declarative fields, independently from server validation. /
  Endliche Varianten für UI-Komponenten und deklarative Formularfelder
  ergänzen, unabhängig vom tatsächlichen Servervalidierungszustand.
- Apply shared responsive shell, form, table, and feedback styling to generated
  CRUD pages; add Studio property metadata and an appearance editor. /
  Gemeinsame responsive Darstellung für erzeugte CRUD-Seiten sowie
  Studio-Eigenschaftsinformationen und Variantenwahl ergänzen.
- Add local print/PDF-browser actions, mail-client links, accessible server-
  rendered bar/line/donut charts, and an invoice tutorial component gallery. /
  Lokale Druck-/Browser-PDF-Aktionen, E-Mail-Client-Links, serverseitig
  gerenderte Balken-/Linien-/Ringdiagramme und eine Rechnungstutorial-
  Komponentenübersicht ergänzen.
- Prefill the local invoice email draft with its recipient, subject, and
  invoice number; save the PDF in the browser and attach it manually. The
  generic outbox still does not support attachments. / Den lokalen
  Rechnungsentwurf mit Empfänger, Betreff und Rechnungsnummer vorausfüllen;
  PDF im Browser speichern und manuell anhängen. Die Outbox unterstützt
  weiterhin keine Dateianhänge.
- Rewrite the bilingual UI and invoice references to match the tested source;
  state explicitly that PDF uses the browser and `EmailLink` opens a draft. /
  Zweisprachige UI- und Rechnungstutorialdokumentation an den geprüften
  Quellstand anpassen; Browser-PDF und E-Mail-Entwurf ausdrücklich abgrenzen.

## 1.0.5 — 2026-10-14

- Add local structured Zelyra logs for Studio runs, setup events, and web
  previews. The Studio Logs panel supports level filtering and text search;
  stored messages redact project secrets, rotate within a fixed size, and use
  owner-only permissions on Unix. / Strukturierte lokale Zelyra-Logs für
  Studio-Start, Setup und Webvorschau ergänzen. Das Logs-Fenster in Studio
  filtert nach Stufe und Text; Geheimnisse werden bereinigt, Dateien begrenzt
  rotiert und unter Unix nur für den Benutzer lesbar angelegt.
- Add `zelyra uninstall [--dry-run] [--yes]` to remove the active user-owned
  executable after confirmation, while identifying duplicate PATH entries and
  package-manager-owned installs. Project data remains untouched. /
  `zelyra uninstall [--dry-run] [--yes]` entfernt die aktive benutzereigene
  Programmdatei nach Bestätigung und erkennt weitere PATH-Kopien sowie
  paketverwaltete Installationen. Projektdaten bleiben unberührt.
- Make invoice `issued_at` a localized date-only input and assign unique
  invoice numbers on the server from the inserted record ID. Redesign the
  invoice tutorial home page as a workflow and label the list as an invoice
  overview. / `issued_at` als lokalisiertes reines Datumsfeld anzeigen und
  Rechnungsnummern serverseitig aus der gespeicherten Datensatz-ID bilden.
  Die Tutorial-Startseite führt durch den Ablauf; die Liste heißt
  Rechnungsübersicht.
- Rewrite the English and German invoice guides with command-option and
  source-line explanations, including how `crud Invoice -> invoices`
  generates `/invoices/new`. / Deutsche und englische Rechnungstutorials mit
  Erläuterungen zu Befehlsoptionen und Quellzeilen neu schreiben,
  einschließlich der Erzeugung von `/invoices/new` durch
  `crud Invoice -> invoices`.

## 1.0.4 — 2026-10-14

- Give each new invoice tutorial its own stable Compose project name so a
  recreated tutorial cannot reuse an older MariaDB volume with different local
  credentials. For older marked tutorials, recover from authentication failure
  with an isolated database and preserve the old volume. / Jedes neue
  Rechnungstutorial erhält einen eigenen stabilen Compose-Projektnamen. Ältere
  markierte Tutorials starten nach einem Authentifizierungsfehler eine isolierte
  Datenbank; das bisherige Volume bleibt erhalten.
- Accept Docker Compose v2 minor-only version strings and parse version output
  from either output stream. / Compose-v2-Versionsangaben ohne Patchnummer
  akzeptieren und die Versionsausgabe aus beiden Ausgabekanälen auswerten.

## 1.0.3 — 2026-10-14

- Expand the built-in library with checked math, Unicode-aware text helpers,
  collection and set operations, date arithmetic, conversions, encodings, and
  host-platform path helpers. Add typed pipelines, flat `else if` branches,
  tuple destructuring for `for` loops, and overflow-safe `map_increment`. /
  Eingebaute Funktionen für geprüfte Mathematik, Unicode-Text, Sammlungen,
  Mengen, Datumsrechnung, Konvertierungen, Encodings und Pfade ergänzen.
  Typisierte Pipelines, flache `else if`-Zweige, Tupel-Destrukturierung in
  `for`-Schleifen und der überlaufsichere Helfer `map_increment` kommen hinzu.
- Select available web and MariaDB ports for new local projects, retry managed
  Compose port conflicts, and report the selected application URL after
  fallback. Seed the invoice tutorial with repeatable sample data and verify
  its CLI and Studio Run workflows. /
  Für neue lokale Projekte freie Web- und MariaDB-Ports wählen, verwaltete
  Compose-Portkonflikte erneut versuchen und nach einem Wechsel die richtige
  Anwendungsadresse ausgeben. Rechnungstutorial mit wiederholbaren
  Beispieldaten ausstatten sowie CLI- und Studio-Run-Abläufe prüfen.
- Rewrite and check the bilingual invoice tutorial and standard-library
  handbook. Bound text padding/repetition output and return checked runtime
  errors for invalid math and conversion inputs. Limit nested function calls
  to a depth of 20 so excessive recursion returns a controlled error before
  exhausting a small runtime stack. /
  Zweisprachiges Rechnungstutorial und Handbuch zur Standardbibliothek
  überarbeiten und prüfen. Padding-/Wiederholungsausgaben begrenzen und
  ungültige Mathematik- und Konvertierungseingaben mit geprüften
  Laufzeitfehlern melden. Verschachtelte Funktionsaufrufe auf 20 Ebenen
  begrenzen, damit zu tiefe Rekursion einen kontrollierten Fehler liefert,
  bevor ein kleiner Laufzeit-Stack erschöpft ist.

## 1.0.2 — 2026-10-14

- Fix Studio database access for generated projects whose connection URL uses
  `${ZELYRA_DB_HOST_PORT:-3306}`. The database map, target display, row preview,
  charts, database creation, and launched application now resolve the same
  configured port. / Generierte Projekte mit `${ZELYRA_DB_HOST_PORT:-3306}` in
  der Verbindungsadresse korrigieren. Datenbankkarte, Zielanzeige,
  Datensatzvorschau, Diagramme, Datenbankanlage und gestartete Anwendung lösen
  nun denselben konfigurierten Port auf.
- Make Studio Run start the local MariaDB service and apply its schema before
  launching the web application. Retry transient startup disconnects and show
  non-retryable setup errors instead of silently opening a broken preview. /
  Studio-Ausführen startet den lokalen MariaDB-Dienst und richtet das Schema
  vor dem Webstart ein. Vorübergehende Verbindungsabbrüche beim Start werden
  wiederholt; dauerhafte Setupfehler erscheinen statt einer defekten Vorschau.
- Increase the Studio program-output text to 13 px and its status text to 12 px
  without changing the code editor font. Add real browser coverage for invoice
  Run, live schema display, row preview, and a cold Docker Compose database. /
  Programmausgabe in Studio auf 13 px und Status auf 12 px vergrößern, ohne die
  Schriftgröße des Code-Editors zu ändern. Echte Browserprüfungen für
  Rechnungsstart, Live-Schema, Datensatzvorschau und frische Docker-Compose-
  Datenbank ergänzen.
- Add `for i in 1..21 step 2` for exclusive integer ranges. The optional Int
  step defaults to 1, supports descending ranges with negative values, and
  rejects zero; `range(start, end, step)` returns the same values as an array. /
  `for i in 1..21 step 2` für exklusive Integer-Bereiche ergänzen. Die optionale
  Int-Schrittweite ist standardmäßig 1, unterstützt mit negativen Werten
  absteigende Bereiche und weist eine Schrittweite von 0 ab;
  `range(start, end, step)` liefert
  dieselben Werte als Array.

## 1.0.1 — 2026-10-13

- Require Docker Compose v2 or newer for tutorial, setup, and doctor; prefer
  the plugin and accept modern standalone binaries. Reject Python Compose v1
  before starting containers, avoiding `KeyError: 'ContainerConfig'`.
  / Docker Compose v2 oder neuer für Tutorial, Setup und Doctor voraussetzen;
  Plugin bevorzugen und moderne eigenständige Programme akzeptieren. Python
  Compose v1 vor dem Containerstart abweisen und so den Absturz vermeiden.
- Report Compose compatibility failures separately from Docker socket access
  failures. Ubuntu `/var/crash` permissions no longer trigger Docker group advice.
  Preserve project files, credentials, and database volumes for setup retry.
  / Compose-Kompatibilitätsfehler von Docker-Socket-Zugriffsfehlern unterscheiden.
  Ubuntu-Rechtefehler unter `/var/crash` lösen keinen Docker-Gruppenhinweis mehr
  aus. Projektdateien, Zugangsdaten und Datenbank-Volumes bleiben erhalten.

- Fix Studio Run entry-point selection: use the project tree instead of an
  undefined `files` variable, restoring console execution and web preview.
  / Studio-Ausführen korrigieren: Projekteinstieg anhand des Dateibaums statt
  der undefinierten Variablen `files` wählen; Konsole und Webvorschau starten.

## 1.0.0 — 2026-10-13

- First major productive release of Zelyra. All deferred human onboarding and
  acceptance studies, relational database matrices, and production gates pass.
  / Erste produktive Veröffentlichung von Zelyra. Alle vertagten menschlichen
  Einsteiger- und Abnahmestudien, relationalen Datenbankmatrizen und
  Produktions-Gates sind erfolgreich abgeschlossen.
- End-to-end foreign keys and relational integrity across MariaDB, MySQL, and
  PostgreSQL: declared references receive static verification, real schema
  constraints with preflight orphan-row rejection (`error[E-DB-005]`),
  restrictive deletion defaults, and relational join display.
  / Durchgängige Fremdschlüssel und relationale Integrität auf MariaDB, MySQL und
  PostgreSQL: deklarierte Referenzen erhalten statische Typprüfung, echte
  Datenbank-Constraints mit Preflight-Waisenabweisung (`error[E-DB-005]`),
  restriktiven Löschschutz und relationale Join-Darstellung.
- Hardened multi-tenant CRUD: verified server-side tenant isolation from active
  authenticated user membership on all reads and mutations, with relational
  dropdown filtering, forged-key tamper rejection (HTTP 422), and atomic audit.
  / Gehärtetes mandantenisoliertes CRUD: serverseitige Mandantentrennung aus aktiver
  authentifizierter Mitgliedschaft auf allen Lese- und Schreibwegen, mit
  relationaler Auswahllistenfilterung, Manipulationsabwehr fremder Schlüssel
  (HTTP 422) und atomarem Audit.
- Complete Laravel Migrator compatibility matrix: static, read-only analysis with
  strict secret and PII exclusion, 18 classified finding kinds, and compiler-
  checked runnable project scaffolding.
  / Vollständige Laravel-Migrator-Kompatibilitätsmatrix: statische, schreibgeschützte
  Analyse mit striktem Ausschluss von Geheimnissen und PII, 18 klassifizierte
  Befundarten und compilergeprüftes lauffähiges Projektgerüst.
- Completely local, offline developer experience: self-hosted Zelyra Studio IDE
  and responsive multi-file invoice tutorial with Tabler styling, live browser
  diagnostics, and automatic MariaDB stack startup and schema bootstrapping.
  / Vollständig lokale, offline-fähige Entwicklerumgebung: selbstgehostetes Zelyra
  Studio IDE und responsives mehrteiliges Rechnungstutorial mit Tabler-Design,
  Live-Browserdiagnosen und automatischem MariaDB-Dienststart samt Schemabootstrap.
- Completed independent human acceptance study on Debian 12, Ubuntu 24.04, and
  Windows 11 without blockers or unassisted interventions.
  / Erfolgreich abgeschlossene unabhängige menschliche Abnahmestudie auf Debian 12,
  Ubuntu 24.04 und Windows 11 ohne Blockaden oder manuelle Eingriffe.

## 0.9.9 — 2026-10-13

- Add generic user-defined records and enums, typed references to named
  functions, and explicit scalar display formatting with `format_text`.
  / Generische nutzerdefinierte Records und Enums, typisierte Referenzen auf
  benannte Funktionen und explizite skalare Textformatierung mit
  `format_text` ergänzen.
- Add a bounded `class` reference model with shared identity, checked field
  updates, generic classes, and optional fields. Keep `class` contextual so
  existing identifiers remain valid. Reject class references at
  JSON/API/SQL boundaries, cyclic reference graphs, and parallel mutation;
  functions use explicit receiver parameters, without method or inheritance
  syntax. / Ein begrenztes `class`-Referenzmodell mit geteilter Identität,
  geprüften Feldupdates, generischen Klassen und optionalen Feldern ergänzen.
  Klassenreferenzen an JSON-/API-/SQL-Grenzen, zyklische Referenzgraphen und
  parallele Mutation abweisen; Funktionen verwenden sichtbare Empfänger,
  ohne Methoden- oder Vererbungssyntax.
- Add opt-in terminal color controls and a short, reduced-motion-aware Studio
  startup splash while preserving the persisted light/dark theme.
  / Optionale Terminalfarben und einen kurzen, bei reduzierter Bewegung
  deaktivierten Studio-Startbildschirm ergänzen; die gespeicherte helle oder
  dunkle Darstellung bleibt erhalten.
- Continue the 0.9.7 language review against the 0.9.9 source build: all 20
  tasks, 35 controlled negative cases, 400 numeric reference comparisons, and
  100 repeated task runs pass. Four observations remain explicitly bounded;
  database and production readiness are not inferred from this corpus.
  / Die Sprachprüfung von 0.9.7 gegen den 0.9.9-Quellbuild wiederholen:
  20 Aufgaben, 35 kontrollierte Negativfälle, 400 Zahlenvergleiche und 100
  Aufgaben-Wiederholungen bestehen. Vier Beobachtungen bleiben ausdrücklich
  eingegrenzt; daraus folgt keine Datenbank- oder Produktionsfreigabe.

## 0.9.8 — 2026-10-12

- Bound function-call recursion and opt-in statement/loop execution budgets;
  require compatible return values on all reachable non-Unit paths with stable
  diagnostics. / Funktionsrekursion begrenzen und optionale Anweisungs-/
  Schleifenbudgets ergänzen; passende Rückgaben auf allen erreichbaren Pfaden
  für Nicht-Unit-Funktionen mit stabilen Diagnosen verlangen.
- Support the direct `Int::MIN` literal, calendar-day and UTC timestamp
  arithmetic, explicit Decimal quantization, payload-free enums, exclusive
  integer ranges, and value-semantic record/array updates. / Das direkte
  `Int::MIN`-Literal, Kalender-/UTC-Zeitstempelarithmetik, explizite Decimal-
  Quantisierung, payloadfreie Enums, exklusive Integer-Bereiche und
  wertsemantische Record-/Arrayänderungen unterstützen.
- Add an explicit tagged Result JSON codec while preserving existing HTTP and
  generic `json_encode` wire formats. / Einen ausdrücklich getaggten Result-
  JSON-Codec ergänzen und bestehende HTTP- und `json_encode`-Wireformate
  erhalten.
- Handle long left-associated expressions iteratively to avoid compiler and
  runtime stack exhaustion. / Lange linksassoziierte Ausdrücke iterativ
  verarbeiten, um Compiler- und Laufzeit-Stacküberläufe zu vermeiden.

## 0.9.7 — 2026-10-12

- Expand the invoice tutorial into a responsive multi-file business app with
  stored-record dashboard metrics, a local Tabler CSS baseline, and desktop,
  mobile, and print layouts. Browser checks cover its CRUD paths and ensure no
  external assets are requested. / Das Rechnungstutorial zu einer responsiven
  mehrteiligen Geschäftsanwendung mit Kennzahlen gespeicherter Datensätze,
  lokalem Tabler-CSS-Grundstil sowie Desktop-, Mobil- und Drucklayouts
  ausbauen. Browserprüfungen decken CRUD-Wege ab und sichern lokale Assets.
- Resolve project-map page and CRUD views only within their module or through
  explicit public imports, include table views, and report stable localized
  diagnostics for unresolved and limited relationships. / Seiten- und CRUD-
  Ansichten der Projektkarte nur im eigenen Modul oder über ausdrückliche
  öffentliche Importe auflösen, TableViews aufnehmen und offene sowie
  begrenzte Beziehungen mit stabilen lokalisierten Diagnosen ausgeben.
- Make Studio browser navigation wait for virtualized source lines before
  attempting editor actions. / Studio-Browsernavigation wartet auf virtuell
  gerenderte Quelltextzeilen, bevor Editoraktionen darauf zugreifen.

## 0.9.6 — 2026-10-12

- Add an opt-in Laravel scaffold preview alongside static analysis. It writes a
  separate compiler-checked Zelyra starter project with versioned mapping IDs,
  source provenance, and explicit TODOs; it does not execute Laravel or copy
  business logic, secrets, or application data. / Eine optionale
  Laravel-Gerüstvorschau neben der statischen Analyse ergänzen. Sie schreibt
  ein separates, compilergeprüftes Zelyra-Startprojekt mit versionierten
  Zuordnungs-IDs, Quellherkunft und ausdrücklichen TODOs; Laravel wird nicht
  ausgeführt und Geschäftslogik, Geheimnisse oder Anwendungsdaten werden nicht
  kopiert.
- Add a tenant-scoped shared notification feed with unread counts, expiry
  filtering, soft-delete archive, and editable preference records. Personal
  read receipts, scheduled retention, and event-triggered mail remain planned
  for 0.9.8. / Mandantengebundenen gemeinsamen Benachrichtigungsfeed mit
  ungelesener Anzahl, Ablauf-Filter, Soft-Delete-Archiv und bearbeitbaren
  Einstellungsdatensätzen ergänzen. Persönliche Lesebestätigungen, geplante
  Aufbewahrung und ereignisgesteuerte Mail bleiben für 0.9.8 vorgesehen.
- Harden generated paths and report handling against overlap, traversal,
  symlink escape, pre-existing targets, and partial output. / Generierte Pfade
  und Berichte gegen Überschneidung, Traversal, Symlink-Ausbruch, vorhandene
  Ziele und Teilausgaben absichern.

## 0.9.5 — 2026-10-12

- Add first-party typed text/HTML email with SMTP authentication, implicit TLS,
  STARTTLS, private CA roots, message bounds, explicit host allowlisting, and
  transactional MariaDB outbox delivery. Delivery remains at least once; the
  mail feature does not yet include templates, attachments, or PostgreSQL
  outbox support. / Typisierte Text-/HTML-Mail mit SMTP-Authentifizierung,
  implizitem TLS, STARTTLS, privaten CA-Wurzeln, Nachrichtengrenzen,
  ausdrücklicher Hostfreigabe und transaktionaler MariaDB-Outbox ergänzen. Die
  Zustellung erfolgt mindestens einmal; Templates, Anhänge und PostgreSQL-
  Outbox sind noch nicht enthalten.
- Extend the Laravel analyzer with versioned findings for authorization clues,
  tenant-like fields, financial calculations, and file operations. Reports
  remain static, read-only inventories and never claim behavior or security
  parity. / Laravel-Analyzer mit versionierten Hinweisen zu Autorisierung,
  mandantenähnlichen Feldern, Geldberechnungen und Dateioperationen erweitern.
  Berichte bleiben statische, schreibgeschützte Inventare und behaupten keine
  Funktions- oder Sicherheitsparität.
- Add a local MariaDB/SMTP end-to-end test for transaction enqueue, STARTTLS,
  SMTP authentication, trusted and rejected CA roots, retries, MIME content,
  and the transport greeting timeout. / Lokalen MariaDB-/SMTP-End-to-End-Test
  für transaktionales Einreihen, STARTTLS, SMTP-Authentifizierung, vertrauens-
  würdige und abgewiesene CA-Wurzeln, Wiederholung, MIME-Inhalt und
  Transport-Timeout ergänzen.

## 0.9.3 — 2026-10-11

- Add a compiler-checked Studio database workbench with a session-protected,
  read-only row browser, safe column source editing, and confirmed MariaDB
  database creation when a connection is already configured. Database schema
  application remains a separate reviewed operation. / Eine compilergeprüfte
  Studio-Datenbankwerkbank mit sitzungsgeschütztem schreibgeschütztem
  Datenbrowser, sicherer Quellspaltenbearbeitung und bestätigter MariaDB-
  Datenbankanlage bei vorhandener Verbindung ergänzen. Die Schemaanwendung
  bleibt ein separater, geprüfter Vorgang.
- Add the first static Laravel migration inventory with Markdown/JSON reports,
  source locations, explicit unresolved findings, and source-project
  protection. It does not execute PHP/Artisan, read `.env`, or connect to a
  database. / Den ersten statischen Laravel-Migrationsinventarlauf mit
  Markdown-/JSON-Berichten, Fundstellen, offenen Befunden und Schutz des
  Quellprojekts ergänzen. Er führt weder PHP/Artisan aus noch liest er `.env`
  oder verbindet sich mit einer Datenbank.
- Add native Decimal, Date, Time, Duration, Bytes, List, Tuple, and Set values;
  CSV and labyrinth examples exercise validation, persistence, and expected
  failures. The type matrix still records unsupported and partial concepts. /
  Native Werte für Decimal, Date, Time, Duration, Bytes, List, Tuple und Set
  ergänzen; CSV- und Labyrinthbeispiele prüfen Validierung, Speicherung und
  erwartete Fehler. Die Typmatrix weist weiterhin teilweise und nicht
  unterstützte Konzepte aus.
- Fix tutorial and Studio startup, add detailed nested CLI help, and improve
  local database setup and schema editing flows. Human acceptance remains
  reserved for 1.0.0. / Tutorial- und Studio-Startfehler beheben, gestaffelte
  CLI-Detailhilfe sowie lokale Datenbank- und Schemaabläufe ergänzen. Die
  menschliche Abnahme bleibt 1.0.0 vorbehalten.

## 0.9.4 — 2026-10-12

- Show live Docker Compose build and startup output in `setup`; report schema
  setup progress, final errors, and the application URL. / Docker-Compose-Build-
  und Startausgabe bei `setup` sichtbar machen; Schemafortschritt, letzte
  Fehler und Anwendungsadresse ausgeben.
- Correct CLI help for `db create`, add missing `outbox` and database history
  entries to the command overview, and provide detailed help for text edits and
  backend limits. / CLI-Hilfe für `db create` korrigieren, fehlende
  `outbox`- und Datenbankhistorien-Einträge ergänzen und Detailhilfe für
  Textänderungen und Backend-Grenzen bereitstellen.
- Test the tutorial's private `.env` and Studio-compatible customer
  create/list flow against MariaDB; show a safe database/schema hint for CRUD
  query failures. / Geschützte Tutorial-`.env` sowie Kundenanlage und -liste
  im Studio-kompatiblen MariaDB-Ablauf prüfen; einen sicheren Hinweis auf
  Datenbank und Schema bei CRUD-Abfragefehlern anzeigen.
- Treat MariaDB's default storage for unqualified `DECIMAL` as `DECIMAL(10,0)`
  so repeated schema setup is idempotent. Stop retries on non-transient or
  approval-required schema errors and explain the review path. / Den
  MariaDB-Standard für unqualifiziertes `DECIMAL` als `DECIMAL(10,0)` erkennen,
  damit wiederholtes Schema-Setup idempotent bleibt. Bei nicht vorübergehenden
  oder freigabepflichtigen Fehlern sofort abbrechen und den Prüfweg nennen.
- Explain GitHub HTTP 403/429 responses from `update --check` with a recovery
  hint. / GitHub-HTTP-403/429-Antworten von `update --check` mit einem
  verständlichen nächsten Schritt erklären.

## 0.9.2 — 2026-10-11

- Extend local Studio into an IDE with contextual command help, task discovery,
  compiler-backed completion, cross-file definition navigation, lexical
  identifier occurrences, live diagnostics, and a compiler project map. Add an
  explicit bounded run action for `main.zyl` with secret redaction.
  / Studio um Befehlshilfe, Aktionssuche, compilergestützte Vervollständigung,
  dateiübergreifende Definitionssprünge, lexikalische Bezeichnerfundstellen,
  Live-Diagnosen und Compiler-Projektkarte erweitern. Eine begrenzte, explizite
  Ausführung von `main.zyl` mit Geheimnisredaktion ergänzen.
- Install CodeMirror extensions into the active editor state so completion,
  help, navigation, and keyboard commands are available in the browser.
  / CodeMirror-Erweiterungen im aktiven Editorzustand installieren, damit
  Vervollständigung, Hilfe, Navigation und Tastaturbefehle im Browser verfügbar
  sind.
- Start the invoice tutorial's local MariaDB/web stack and schema setup from the
  guided CLI entry point; retain a no-start scaffold option.
  / Lokalen MariaDB-/Web-Stack und Schemaeinrichtung des Rechnungstutorials über
  den geführten CLI-Einstieg starten; eine Option ohne Start beibehalten.
- Cover cross-file IDE navigation, occurrence search, sidebar resizing, and
  narrow viewport behavior in the Studio browser workflow.
  / Dateiübergreifende IDE-Navigation, Fundstellensuche, Größenänderung der
  Dateiseitenleiste und schmales Browserfenster im Studio-Ablauf prüfen.

## 0.9.1 — 2026-10-11

- Fix the Studio session flow so reloads retain the local token in
  `sessionStorage`, edits update the dirty state, and compiler diagnostics are
  dispatched through the supported CodeMirror state API. / Studio-Sitzungen
  überstehen Neuladen nun mit einem Token im `sessionStorage`; Änderungen
  aktualisieren den Status und Compilerdiagnosen nutzen die CodeMirror-State-API.
- Exercise real Chromium editing, unsaved-change prompts, keyboard save,
  malformed-source diagnostics, and clean restart in the MariaDB and PostgreSQL
  Studio workflows. / Reale Chromium-Browserabläufe für ungespeicherte
  Änderungen, Tastaturspeichern, fehlerhaften Quelltext und Neustart in den
  MariaDB- und PostgreSQL-Studioläufen prüfen.
- Calculate invoice net, 19% VAT, and gross totals from linked lines and provide
  a browser print-to-PDF invoice view. / Netto, 19% Umsatzsteuer und
  Bruttobeträge aus verknüpften Rechnungspositionen berechnen und eine
  druckoptimierte Rechnungsansicht mit PDF-Ausgabe des Browsers ergänzen.
- Standardize `#` line comments and standalone `##` block delimiters while
  retaining `//` compatibility. / `#`-Zeilenkommentare und alleinstehende
  `##`-Blockkommentargrenzen als Standard festlegen und `//` kompatibel halten.

## 0.9.0 — 2026-10-11

- Add preview-bound `zelyra text edit` TOML plans with linear regexes, expected
  match counts, a SHA-256 plan ID, project-root boundaries, and explicit apply.
  / Vorschaugebundene `zelyra text edit`-TOML-Pläne mit linearer Regex-Engine,
  erwarteten Trefferzahlen, SHA-256-Plan-ID, Projektgrenze und ausdrücklichem
  Anwenden ergänzen.
- Show CRUD wizard impact in Studio: affected source file, table, declared
  relationships, and generated route paths. / Auswirkungen des CRUD-Assistenten
  in Studio anzeigen: Quelldatei, Tabelle, deklarierte Beziehungen und erzeugte
  Routen.
- Add opt-in MariaDB local TOTP MFA with encrypted factors, recovery codes,
  replay protection, and persistent audit; independent security review remains
  a 1.0.0 production gate. / Optionale
  lokale MariaDB-TOTP-MFA mit verschlüsselten Faktoren, Recovery-Codes,
  Replay-Schutz und persistentem Audit ergänzen; Prüf-Gates bleiben offen.
- Extend the 0.1 compatibility corpus with typed API errors, the invoice
  application, and Result runtime behavior. / Das 0.1-Kompatibilitätskorpus um
  typisierte API-Fehler, die Rechnungsanwendung und Result-Laufzeitverhalten
  erweitern.

## 0.8.0 — 2026-10-10

- Expand local Zelyra Studio with a clickable, read-only MariaDB/PostgreSQL
  relationship map and source/live schema comparison. / Lokales Zelyra Studio
  um eine anklickbare, schreibgeschützte MariaDB-/PostgreSQL-Beziehungskarte
  und den Vergleich von Quell- und Live-Schema erweitern.
- Add a guided CRUD source builder with compiler preview, visible diff,
  optimistic conflict checks, and atomic explicit apply. / Geführten
  CRUD-Quelltextassistenten mit Compiler-Vorschau, sichtbarem Diff,
  Konfliktprüfung und atomarem, ausdrücklichem Anwenden ergänzen.
- Add bounded transactional MariaDB outbox primitives and explicit CLI
  inspection/worker commands; keep at-least-once delivery limits clear. /
  Begrenzte transaktionale MariaDB-Outbox und ausdrückliche CLI-Befehle für
  Inspektion und Worker ergänzen; Grenzen der mindestens einmaligen Zustellung
  dokumentieren.
- Expand language line 0.1 lexer, parser, type, and formatter fixtures. / Die
  Lexer-, Parser-, Typ- und Formatter-Fixtures der Sprachlinie 0.1 erweitern.
- Keep 0.8.0 experimental. Independent human acceptance remains a required
  1.0.0 gate. / 0.8.0 bleibt experimentell; unabhängige menschliche Abnahme
  bleibt ein verpflichtendes Gate für 1.0.0.

## 0.7.0 — 2026-10-10

- Add local Zelyra Studio with a safe project file tree, syntax highlighting,
  completion, search/replace, conflict-checked writes, diagnostics, and explicit
  formatting. / Lokales Zelyra Studio mit sicherem Projektdateibaum,
  Syntaxfarben, Vervollständigung, Suche/Ersetzen, konfliktgeprüftem Speichern,
  Diagnosen und expliziter Formatierung ergänzen.
- Add the guided `zelyra --tutorial invoice` flow for customer entry, item entry,
  a dashboard, and invoice creation. / Den geführten Ablauf
  `zelyra --tutorial invoice` für Kunden, Artikel, Dashboard und
  Rechnungserstellung ergänzen.
- Add a bounded, parameterized MySQL query path tested on MySQL Server 8.4.11;
  unsupported schema/admin paths fail closed. / Begrenzten, parametrisierten
  MySQL-Abfragepfad ergänzen, geprüft auf MySQL Server 8.4.11; nicht
  unterstützte Schema-/Administrationspfade brechen sicher ab.
- Add an experimental MariaDB tenant CRUD path for one declared table, with
  per-request membership checks and scoped generated reads and writes. This is
  not full multi-tenancy. / Experimentellen MariaDB-Mandanten-CRUD-Pfad für
  eine deklarierte Tabelle mit Membership-Prüfung pro Request und gefilterten
  generierten Lese-/Schreibvorgängen ergänzen; keine vollständige Multi-Tenancy.
- Keep 0.7.0 experimental and not production-approved; defer independent human
  acceptance to 1.0.0. / 0.7.0 bleibt experimentell und nicht für Produktion
  freigegeben; unabhängige menschliche Abnahme erfolgt erst für 1.0.0.

## 0.6.0 — 2026-10-10

- Add `zelyra routes <entry.zyl>` with human and JSON output, source locations,
  generated route inventory, and `E-ROUTE-001` diagnostics for overlapping
  routes that use the same HTTP method. / `zelyra routes <entry.zyl>` mit
  menschenlesbarer und JSON-Ausgabe, Fundstellen, generierten Routen sowie
  `E-ROUTE-001` für überlappende Routen derselben HTTP-Methode ergänzen.
- Add read-only `zelyra db map <file.zyl>` output to compare declarations by
  source module with live tables, columns, and foreign keys. Module ownership is
  advisory; no schema changes or authorization rules are inferred. / Eine
  schreibgeschützte Ausgabe `zelyra db map <file.zyl>` ergänzen, die
  Deklarationen je Quellmodul mit Live-Tabellen, Spalten und Fremdschlüsseln
  vergleicht. Modulzuordnung ist unverbindlich; Schemaänderungen oder
  Autorisierungsregeln werden nicht abgeleitet.
- Include a bounded native PostgreSQL runtime for direct parameterized SQL and
  transactions. Tested scope and unsupported paths are stated in the release
  notes; this is not full PostgreSQL parity. / Eine begrenzte native
  PostgreSQL-Runtime für direkte parametrisierte SQL-Abfragen und Transaktionen
  aufnehmen. Geprüfter Umfang und nicht unterstützte Pfade stehen in den
  Release-Notizen; vollständige PostgreSQL-Parität ist nicht enthalten.
- Keep the release experimental. Human acceptance, production approval, and
  MySQL Server support are not claimed. / Das Release bleibt experimentell.
  Menschliche Abnahme, Produktivfreigabe und MySQL-Server-Unterstützung werden
  nicht behauptet.

## 0.5.0-rc.1 — 2026-10-10 (pre-release candidate)

- Add experimental Docker bundles for statically recognized module subsets.
  Each exported app uses its own schema and least-privilege database account;
  completeness flags remain false and operator review is required. Complete
  dependency/effect closure, shared schema ownership, and multiple named
  connections in one process remain out of scope. / Experimentelle Docker-
  Bundles für statisch erkannte Modul-Teilmengen ergänzen. Jede exportierte
  App nutzt ein eigenes Schema und ein Datenbankkonto mit minimalen Rechten;
  Vollständigkeitsflags bleiben `false` und eine Betreiberprüfung ist nötig.
  Vollständige Abhängigkeits-/Effektauflösung, gemeinsames Schemaeigentum und
  mehrere benannte Verbindungen in einem Prozess bleiben außerhalb des
  Umfangs.
- Verify customer/order authorization, stale and concurrent edit conflicts,
  MariaDB backup/restore, additive schema migration, and recovery after an
  interrupted business-row transaction on disposable Docker fixtures. / Die
  Kunden-/Auftragsberechtigungen, Konflikte bei veralteten/parallelen
  Formularen, MariaDB-Backup/Restore, additive Schema-Migration und Recovery
  nach einem abgebrochenen Geschäftsdatensatz-Update mit wegwerfbaren
  Docker-Fixtures prüfen.
- Defer the independent human onboarding acceptance to the published 0.5.0
  candidate; no human result is claimed by this pre-release. / Die unabhängige
  menschliche Einsteigerabnahme bleibt dem veröffentlichten 0.5.0-Kandidaten
  vorbehalten; dieses Vorab-Release behauptet kein menschliches Testergebnis.

## 0.4.0 — 2026-10-10

- Coverage-guided fuzzing found a parser stack overflow after deeply nested
  array/index input. Recursive parser calls now stop at 32 frames with a
  diagnostic; the failing input is retained in the fuzz corpus and tests cover
  arrays, unary operators, blocks, types, and match patterns. Four 60-second
  local fuzz runs passed after the fix; CI must still rerun on this revision. /
  Coverage-guided-Fuzzing fand einen Parser-Stack-Overflow bei tief
  verschachtelten Array-/Indexeingaben. Rekursive Parser-Aufrufe werden nun
  nach 32 Frames mit einer Diagnose abgewiesen; die Fehler-Eingabe bleibt im
  Fuzz-Korpus, und Tests prüfen Arrays, Unary-Operatoren, Blöcke, Typen und
  Match-Patterns. Vier lokale Fuzz-Läufe mit je 60 Sekunden bestanden nach dem
  Fix; CI muss den korrigierten Stand noch prüfen.
- Split the English and German master handbooks into linked textbook, technical-reference, and appendix files; the snippet validator covers all chapters. / Die englischen und deutschen Master-Handbücher sind in verlinkte Lehrbuch-, Referenz- und Anhangdateien aufgeteilt; der Snippet-Validator prüft alle Kapitel.
- Schema-build failures in imported modules now retain the originating file
  and source span in `db create` diagnostics; an integration regression covers
  an imported duplicate-column error. / Schemafehler in importierten Modulen
  behalten in `db create` jetzt Quelldatei und Span; ein CLI-Regressionstest
  prüft eine doppelte Spalte im importierten Modul.
- The HTTP listener now handles up to 64 connections concurrently and drops
  excess connections instead of building an unbounded queue. Socket tests cover
  a slow request alongside a fast request and the worker cap; synchronous
  handlers remain uncancellable. / Der HTTP-Listener verarbeitet jetzt bis zu
  64 Verbindungen parallel und verwirft weitere, statt eine unbegrenzte
  Warteschlange aufzubauen. Socket-Tests prüfen eine langsame neben einer
  schnellen Anfrage und die Worker-Grenze; synchrone Handler bleiben
  unabbrechbar.
- `zelyra db plan --format=json` emits a versioned schema plan with stable
  fingerprints, drift, preflights, and approval requirements. It includes a
  fingerprint-bound reverse plan ID and SQL steps when all reverse operations
  are supported; reverse DDL always remains manual and requires a verified
  backup. CLI integration tests apply a forward plan, restore the prior schema
  source, review the reverse plan ID, and apply it explicitly. Unsupported
  reversals fail closed. / `zelyra db plan --format=json` gibt einen
  versionierten Schema-Plan mit stabilen Fingerprints, Drift, Vorprüfungen und
  Freigabebedarf aus. Wenn alle Rückwärtsoperationen unterstützt werden,
  enthält er eine an Fingerprints gebundene Rückwärts-Plan-ID und SQL-Schritte;
  Rückwärts-DDL bleibt stets manuell und benötigt ein geprüftes Backup.
  CLI-Integrationstests wenden einen Vorwärtsplan an, stellen die frühere
  Schemaquelle wieder her, prüfen die Rückwärts-Plan-ID und wenden sie
  ausdrücklich an. Nicht unterstützte Umkehrungen werden fail-closed
  ausgewiesen.
- MariaDB `db apply` now journals plan fingerprints and each DDL checkpoint in
  `_zelyra_schema_history`; `db history` reports active, applied, failed, and
  interrupted runs. A database-scoped advisory lock blocks concurrent Zelyra
  migrations. An E2E test kills a migration between DDL statements and
  verifies recovery with a newly reviewed plan; ambiguity after a crash during
  active DDL remains open. Supported reverse plans are now emitted for manual
  review, but reverse DDL can discard later data and does not replace backups.
  DDL client connections also use configured verified TLS and statement
  timeouts. / MariaDB `db apply` speichert Plan-Fingerprints
  und Prüfpunkte jedes DDL-Schritts in `_zelyra_schema_history`; `db history`
  zeigt aktive, angewendete, fehlgeschlagene und unterbrochene Läufe. Eine
  datenbankweite Advisory-Sperre verhindert parallele Zelyra-Migrationen. Ein
  E2E-Test beendet eine Migration zwischen DDL-Befehlen und prüft die
  Wiederherstellung mit einem neu geprüften Plan; Mehrdeutigkeit nach einem
  Absturz während aktiver DDL bleibt offen. Unterstützte Rückwärtspläne werden
  nun manuell geprüft; Rückwärts-DDL kann spätere Daten löschen und ersetzt
  keine Backups. DDL-Clientverbindungen verwenden ebenfalls konfiguriertes,
  verifiziertes TLS und Statement-Timeouts.
- Generated authentication pages now provide `/account/sessions` for
  self-service session listing and revocation, limited to the signed-in user.
  CSRF and same-origin checks apply; revoking the current session clears its
  cookie. Memory and MariaDB-backed sessions are covered by HTTP tests and the
  protected-app MariaDB E2E. An optional, bounded `device_label` stores an
  escaped, client-controlled User-Agent value; it is not verified device
  identity. Password recovery is implemented for the experimental MariaDB
  profile: single-use token hashes, generic responses, CSRF/origin checks,
  an AES-256-GCM encrypted durable outbox, restart recovery, and due-time
  backoff are covered by unit and two-instance MariaDB/SMTP E2E tests. Delivery
  is at least once, so SMTP acknowledgement races can duplicate mail; losing
  the configured key strands pending messages. Login, reset, and API quotas
  intentionally remain process-local. The 0.4.0 human onboarding study was
  not conducted and is explicitly deferred to the mandatory 0.5.0 gate. No
  external security audit is claimed.
  / Generierte Auth-Seiten bieten jetzt `/account/sessions` zum Anzeigen und
  Beenden eigener Sitzungen. CSRF- und Same-Origin-Prüfungen gelten; beim
  Beenden der aktuellen Sitzung wird das Cookie gelöscht. HTTP-Tests und der
  MariaDB-Ende-zu-Ende-Test der geschützten Anwendung decken Speicher- und
  Datenbanksitzungen ab. Ein optionales, begrenztes `device_label` speichert
  einen escaped, clientkontrollierten User-Agent-Wert; er bestätigt keine
  Geräteidentität. Die Passwortwiederherstellung ist für das experimentelle
  MariaDB-Profil umgesetzt: Einweg-Token-Hashes, generische Antworten,
  CSRF-/Origin-Prüfung, eine AES-256-GCM-verschlüsselte dauerhafte Outbox,
  Wiederaufnahme nach Neustart und Fälligkeits-Backoff sind durch Unit- und
  Zwei-Instanzen-MariaDB-/SMTP-E2E-Tests abgedeckt. Die Zustellung erfolgt
  mindestens einmal; Rennen nach SMTP-Annahme können E-Mails duplizieren, und
  Schlüsselverlust lässt wartende Nachrichten unlesbar zurück. Login-, Reset-
  und API-Kontingente bleiben bewusst prozesslokal. Die menschliche
  Onboarding-Studie wurde für 0.4.0 nicht durchgeführt und ausdrücklich auf
  das verpflichtende 0.5.0-Gate verschoben. Ein externes Sicherheitsaudit
  wird nicht behauptet.
- Login throttle state is now capped at 4,096 keys, expired windows are cleaned,
  normalized email keys are hashed, configured lockout durations are honored
  independently of the failure window, and new keys fail closed at capacity. /
  Login-Limit-Zustand ist jetzt auf 4096 Schlüssel begrenzt, E-Mail-Schlüssel
  werden gehasht, abgelaufene Zeitfenster bereinigt und neue Schlüssel bei
  voller Tabelle abgelehnt.
- HTTP connections now have a fixed 30-second read/write deadline; late
  responses are dropped and timed-out clients no longer stop the listener.
  Synchronous handlers still cannot be interrupted. / HTTP-Verbindungen haben
  jetzt eine feste Lese-/Schreibfrist von 30 Sekunden; verspätete Antworten
  entfallen und Zeitüberschreitungen beenden den Listener nicht mehr.
  Synchrone Handler lassen sich weiterhin nicht abbrechen.
- Release builds now attach deterministic SPDX-2.3 SBOMs for Linux and Windows;
  verification binds each SBOM to its binary SHA-256 and rejects a tag/version
  mismatch. Tagged release builds are configured to add GitHub Artifact Attestations for
  both platform archives and their SBOMs. Pinned `cargo-deny` checks pass in
  CI; a published-candidate attestation rehearsal and human review of the
  remaining license and duplicate-version warnings remain open. / Release-
  Builds hängen jetzt
  deterministische SPDX-2.3-SBOMs für Linux und Windows an; die Prüfung bindet
  jedes SBOM an den SHA-256-Hash der Binärdatei. Getaggte Release-Builds sind
  so konfiguriert, dass sie beide Plattformarchive und ihre SBOMs zusätzlich
  mit GitHub Artifact Attestations versehen. Gepinntes `cargo-deny` besteht in
  CI; die Attestierungsprobe mit einem veröffentlichten Kandidaten sowie die
  menschliche Prüfung der verbleibenden Lizenz- und Versionswarnungen stehen
  noch aus.
- Login throttling can now be configured per auth definition with a bounded
  failure window and lockout duration; the limiter remains process-local. /
  Login-Limits lassen sich nun pro Auth-Definition mit begrenztem
  Fehlerzeitfenster und Sperrdauer konfigurieren; der Limiter bleibt
  prozesslokal.
- HTTP responses now include a validated `X-Request-ID` that API handlers can
  read from their request context. API declarations can add version,
  deprecation, and bounded process-local per-client rate-limit metadata, which
  is also included in OpenAPI output. / HTTP-Antworten enthalten jetzt eine
  geprüfte `X-Request-ID`, die API-Handler aus ihrem Request-Kontext lesen
  können. API-Deklarationen können Version, Deprecation und begrenzte
  prozesslokale Kontingente je Client festlegen; OpenAPI enthält dieselben
  Metadaten.
- Record the project-owner decision to defer the 0.3.0 human onboarding study
  without claiming it passed; independent human acceptance remains mandatory
  for 0.5.0. / Die Entscheidung des Projektverantwortlichen dokumentiert, die
  menschliche Einsteigerstudie für 0.3.0 zu vertagen, ohne sie als bestanden
  darzustellen; eine unabhängige menschliche Abnahme bleibt für 0.5.0 Pflicht.
- The published-release smoke test now compares prerelease installs with the
  stable CLI version reported by the binary. / Der Published-Release-
  Smoke-Test vergleicht Prerelease-Installationen nun mit der stabilen,
  von der Binärdatei gemeldeten CLI-Version.
- Release artifact verification now compares prerelease binaries with their
  stable workspace version while retaining the prerelease tag in filenames. /
  Die Release-Artefaktprüfung vergleicht Prerelease-Binärdateien nun mit ihrer
  stabilen Workspace-Version und behält das Kandidatentag in Dateinamen bei.
- The published-release installer now accepts only SemVer release tags and
  verifies that the downloaded executable reports the requested stable version
  (including prerelease tags). / Der Installer für veröffentlichte Releases
  akzeptiert nun nur SemVer-Releasetags und prüft, dass die geladene Binärdatei
  die angeforderte stabile Version meldet (einschließlich Kandidatentags).

- Prerelease candidate tags such as `v0.3.0-rc.1` now use the same metadata,
  packaging, checksum, and artifact verification path as stable releases. The
  final `v0.3.0` was published after the technical gates passed; the human
  onboarding study was explicitly deferred by the owner and is not represented
  as passed. / Prerelease-Kandidatentags wie `v0.3.0-rc.1` verwenden denselben
  Metadaten-, Packaging-, Prüfsummen- und Artefaktprüfpfad wie stabile Releases.
  Das endgültige `v0.3.0` wurde nach bestandenen technischen Gates
  veröffentlicht; die menschliche Einsteigerstudie wurde ausdrücklich durch
  den Projektverantwortlichen vertagt und wird nicht als bestanden dargestellt.
- Complete the generated project theme token template and document the CSS
  versus Zelyra view/component boundary. / Die generierte Theme-Vorlage
  enthält nun den vollständigen Token-Vertrag; die Grenze zwischen CSS sowie
  Zelyra-Views und -Komponenten ist dokumentiert.
- Unify generated CRUD, form, tableview, confirmation, loading, and error
  states with responsive design-system styles. / Erzeugte CRUD-, Formular-,
  Tableview-, Bestätigungs-, Lade- und Fehlerzustände verwenden nun ein
  einheitliches responsives Design-System.
- Verify that custom layouts preserve escaping, CSRF, authorization, and form
  validation boundaries. / Benutzerdefinierte Layouts bewahren Escaping-,
  CSRF-, Autorisierungs- und Formularvalidierungsgrenzen.
- Add a release metadata gate that keeps workspace packages, lockfile, tags,
  CLI version, and packaging checks aligned. / Ein Release-Metadaten-Gate hält
  Workspace-Pakete, Lockfile, Tags, CLI-Version und Packaging-Prüfungen
  konsistent.
- Add a Linux release-artifact smoke test covering packaging, checksums,
  archive safety, packaged CLI execution, and installer dry-run. / Ein Linux-
  Release-Artefakt-Smoke-Test prüft Packaging, Prüfsummen, Archiv-Sicherheit,
  die paketierte CLI und den Installer-Dry-Run.
- Verify Linux and Windows release outputs in the release workflow, including
  exact artifact names, SHA-256 sidecars, archive safety, and CLI versions. /
  Der Release-Workflow prüft Linux- und Windows-Ausgaben nun auf exakte
  Artefaktnamen, SHA-256-Sidecars, Archiv-Sicherheit und CLI-Versionen.
- Add a published-release smoke test for real installer, repeat-install, and
  update-check paths. / Ein Smoke-Test für veröffentlichte Releases prüft den
  echten Installer, die wiederholte Installation und den Update-Check.
- Add a protected machine-management acceptance fixture and a generated-project
  E2E covering anonymous denial, viewer access, create/edit denial, authorized
  CRUD forms, search, and deletion. / Eine geschützte
  Maschinenverwaltungs-Abnahmefixture und ein Generated-Project-E2E prüfen
  anonyme Ablehnung, Viewer-Zugriff, Ablehnung von Erstellen/Bearbeiten,
  autorisierte CRUD-Formulare, Suche und Löschen.
- Add bilingual 0.3.0 draft release notes with explicit support boundaries,
  upgrade guidance, known limitations, and candidate-gate status. / Zweisprachige
  0.3.0-Release-Notizen als Entwurf mit Supportgrenzen, Upgrade-Hinweisen,
  bekannten Einschränkungen und Kandidaten-Gatestatus ergänzt.
- The installer CI path now performs a real isolated source install, version
  check, repeat install, and executable-only uninstall in addition to dry-run
  validation. / Der Installer-CI-Pfad führt neben der Dry-Run-Prüfung jetzt
  eine echte isolierte Quellcode-Installation, Versionsprüfung, Wiederholung
  und ein Entfernen ausschließlich der Binärdatei aus.
- The clean onboarding E2E now uses the installed CLI for `new`, `check`,
  `setup`, `doctor`, application startup, and MariaDB CRUD. / Der Clean-
  Onboarding-E2E nutzt nun die installierte CLI für `new`, `check`, `setup`,
  `doctor`, Anwendungsstart und MariaDB-CRUD. The successful evidence is [CI
  run 35573616419](https://github.com/sf1976/zelyra/actions/runs/35573616419). /
  Der erfolgreiche Nachweis ist der [CI-Lauf
  35573616419](https://github.com/sf1976/zelyra/actions/runs/35573616419).
- `zelyra doctor` onboarding guidance now has an explicit bilingual
  troubleshooting path for Docker/Compose, permissions, ports, invalid
  configuration, and unreachable MariaDB; the negative database test verifies
  credential redaction. / Die zweisprachige `zelyra doctor`-Einsteigerhilfe
  beschreibt nun Docker/Compose, Berechtigungen, Ports, ungültige Konfiguration
  und nicht erreichbare MariaDB; der negative Datenbanktest prüft die
  Geheimnisbereinigung.
- Added the checked `examples/theme_customization/` project: project-local CSS,
  named layout slots, one customized CRUD resource, and one default-shell
  resource. / Das geprüfte Projekt `examples/theme_customization/` zeigt
  projektlokales CSS, benannte Layout-Slots, eine angepasste CRUD-Ressource und
  eine Ressource im Standardrahmen.
- The 0.3.0 database release audit is green in [CI run 35571692858](https://github.com/sf1976/zelyra/actions/runs/35571692858): schema safety, the four-version MariaDB matrix, SQLite regression coverage, generated applications, and the isolated customer/order workflow pass. / Das 0.3.0-Datenbank-Release-Audit ist im [CI-Lauf 35571692858](https://github.com/sf1976/zelyra/actions/runs/35571692858) grün: Schema-Sicherheit, die MariaDB-Matrix mit vier Versionen, SQLite-Regression, erzeugte Anwendungen und der isolierte Kunden-/Auftragsworkflow bestehen.
- MariaDB-`db create`- und `db setup`-DDL erzeugt Tabellen jetzt ausdrücklich
  mit InnoDB sowie utf8mb4/utf8mb4_unicode_ci; SQLite- und PostgreSQL-DDL bleibt
  unverändert.
- MariaDB `db create` and `db setup` DDL now explicitly creates tables with
  InnoDB and utf8mb4/utf8mb4_unicode_ci; SQLite and PostgreSQL DDL is unchanged.
- Added a customer/order acceptance application with a project-local shell,
  generated CRUD pages, and a checked aggregate tableview; the MariaDB E2E
  path can execute the same source as a release candidate workflow.
- Eine Kunden-/Auftrags-Akzeptanzanwendung mit projektlokaler Shell, erzeugten
  CRUD-Seiten und geprüfter Aggregat-Tableview ist enthalten; der MariaDB-E2E-
  Pfad kann denselben Quellcode als Releasekandidaten prüfen.
- JSON diagnostics and impact documents now use project-relative paths for
  project files, keeping automation and AI tooling portable across checkout
  locations. / JSON-Diagnosen und Impact-Dokumente geben für Projektdateien
  nun projektrelative Pfade aus und bleiben dadurch für Automatisierung und
  KI-Werkzeuge über verschiedene Checkout-Orte hinweg portabel.
- Fixed the shared MariaDB tableview acceptance fixture for the customer/order
  example's required unique order numbers. / Der gemeinsame MariaDB-
  Tableview-Akzeptanzfixture berücksichtigt nun die erforderlichen eindeutigen
  Auftragsnummern der Kunden-/Auftragsanwendung.
- The customer/order CI acceptance test now uses its own database, so its
  schema cannot collide with the baseline tableview example. / Der
  Kunden-/Auftrags-CI-Akzeptanztest verwendet nun eine eigene Datenbank, sodass
  sein Schema nicht mit dem Basisszenario kollidiert.
- Full CI evidence now covers Windows, the declared MariaDB compatibility
  matrix, workspace tests, Clippy, generated applications, and the isolated
  customer/order workflow. / Der vollständige CI-Nachweis umfasst nun Windows,
  die ausgewiesene MariaDB-Kompatibilitätsmatrix, Workspace-Tests, Clippy,
  erzeugte Anwendungen und den isolierten Kunden-/Auftragsworkflow.
- MariaDB CRUD E2E now covers the complete database CLI sequence: `create`,
  `setup`, repeated `bootstrap`, `inspect`, `plan`, and idempotent `apply`.
  / Der MariaDB-CRUD-E2E-Test deckt nun die vollständige Datenbank-CLI-Sequenz
  mit `create`, `setup`, wiederholtem `bootstrap`, `inspect`, `plan` und
  idempotentem `apply` ab.
- The MariaDB CRUD E2E path also verifies unavailable-database diagnostics and
  credential redaction. / Der MariaDB-CRUD-E2E-Pfad prüft zusätzlich
  Verbindungsfehler und die Geheimnisbereinigung in Datenbankdiagnosen.

- Added `read_console(prompt)` for interactive CLI input. It returns
  `String?`, reports EOF as `None`, and requires both `uses Console` and an
  explicit project grant when a capabilities allowlist is configured.
- `read_console(prompt)` ergänzt interaktive CLI-Eingabe. Die Funktion liefert
  `String?`, meldet EOF als `None` und erfordert `uses Console` sowie bei
  konfigurierter Capability-Allowlist eine ausdrückliche Projektfreigabe.
- Fixed UTF-8 handling in string and character literals so Unicode text is
  preserved; added a console example that spells out each digit of a signed
  integer.
- UTF-8-Verarbeitung in String- und Zeichenliteralen korrigiert, damit
  Unicode-Text erhalten bleibt; ein Konsolenbeispiel schreibt die Ziffern
  einer vorzeichenbehafteten Ganzzahl einzeln aus.

## 0.3.0 — 2026-10-03

Published experimental release for Linux and Windows x86_64. The tagged
workflow validated metadata and artifacts, and the published Linux
installation/update smoke test passed. The independent human onboarding study
was explicitly deferred to the mandatory 0.4.0 acceptance gate; this is not
usability evidence. The 0.4.0 study was also not conducted and is deferred to
the mandatory 0.5.0 gate. / Veröffentlichtes experimentelles Release für Linux und
Windows x86_64. Der getaggte Workflow prüfte Metadaten und Artefakte; der
Smoke-Test für Installation und Update des veröffentlichten Linux-Artefakts
war erfolgreich. Die unabhängige menschliche Einsteigerstudie wurde ausdrücklich
auf das verpflichtende Abnahme-Gate für 0.4.0 verschoben; dies ist kein
Nutzerfreundlichkeitsnachweis. Die 0.4.0-Studie wurde ebenfalls nicht
durchgeführt und auf das verpflichtende 0.5.0-Gate verschoben.

## 0.3.0-rc.2 — 2026-09-21

- Second 0.3.0 release candidate for published artifact, installer/update, and
  independent onboarding evidence. This is still experimental and is not the
  final `v0.3.0` release. / Zweiter 0.3.0-Releasekandidat für Nachweise zu
  veröffentlichten Artefakten, Installation/Update und unabhängigem Onboarding.
  Er bleibt experimentell und ist nicht das endgültige `v0.3.0`-Release.

## 0.2.0 — 2026-09-20

This release adds reusable view layouts and named component slots, project-local
German/English UI catalogs, and stronger schema-drift handling with explicit
review gates and safe preflights. It expands the MariaDB business-app test
coverage and compatibility matrix. Browser-origin checks and a configurable
host allowlist harden the web runtime. Release archives are packaged
deterministically and include SHA-256 checksums. Repeated Linux and Windows
release builds are byte-identical in the pinned CI toolchains. This remains an
experimental release; it is not production-approved and has not undergone an
independent external security audit.

Dieses Release ergänzt wiederverwendbare View-Layouts und benannte
Komponenten-Slots, projektlokale deutsche/englische UI-Sprachdateien sowie eine
strengere Erkennung von Schemaabweichungen mit ausdrücklichen Prüfgrenzen und
sicheren Vorprüfungen. Die Tests und Kompatibilitätsmatrix für
MariaDB-Businessanwendungen werden erweitert. Browser-Origin-Prüfungen und eine
konfigurierbare Host-Allowlist härten die Web-Laufzeit. Release-Archive werden
deterministisch gepackt und enthalten SHA-256-Prüfsummen. Wiederholte Linux-
und Windows-Release-Builds sind in den festgelegten CI-Toolchains byte-identisch.
Das Release bleibt experimentell, ist nicht für den Produktiveinsatz
freigegeben und wurde keinem unabhängigen externen Sicherheitsaudit
unterzogen.

## 0.1.50 — 2026-09-19

This alpha patch release fixes generated CRUD detail navigation and permission
revocation, and aligns the end-to-end suite with the current localized UI.

Diese Alpha-Patch-Version behebt die Detailnavigation in generierten CRUD-
Listen und den Entzug von Berechtigungen. Außerdem ist die End-to-End-Testsuite
an die aktuelle lokalisierte Oberfläche angepasst.

### Fixed

- Generated CRUD lists now link the first displayed field to the record detail
  page when the technical `id` column is hidden, for both table and card
  layouts.
- Bei generierten CRUD-Listen führt jetzt das erste angezeigte Feld zur
  Detailseite, wenn die technische Spalte `id` ausgeblendet ist. Das gilt für
  Tabellen- und Kartenlayouts.
- Fixed the authentication-admin permission revoke form so it submits the
  correct CSRF token and successfully removes the selected permission.
- Das Formular zum Entziehen einer Berechtigung in der
  Authentifizierungsverwaltung übermittelt jetzt das korrekte CSRF-Token und
  entfernt die ausgewählte Berechtigung erfolgreich.

### Tests

- Updated generated-project end-to-end assertions to match the default German
  interface and the current humanized tableview column labels; English-specific
  scenarios now select English explicitly.
- Die End-to-End-Prüfungen erzeugter Projekte erwarten jetzt die standardmäßig
  deutsche Oberfläche und die aktuellen lesbaren Tableview-Spaltennamen;
  englischsprachige Tests wählen Englisch ausdrücklich aus.

## 0.1.45 — 2026-09-19

This alpha release hardens the MariaDB first-run experience and fixes a valid
component-slot example that was incorrectly rejected by page-view validation.

Diese Alpha-Version härtet den MariaDB-Ersteinstieg und behebt ein gültiges
Komponenten-Slot-Beispiel, das von der Page-View-Prüfung fälschlich abgelehnt
wurde.

### Fixed

- Missing Docker/Compose now produces platform-specific official installation
  guidance in the console, `doctor`, and the local browser setup page.
- Fehlt Docker/Compose, geben Konsole, `doctor` und die lokale Browser-Setup-
  Seite jetzt plattformspezifische Hinweise auf die offiziellen
  Installationsanleitungen aus.
- New MariaDB projects automatically select free web and MariaDB host ports
  when the defaults are occupied; explicitly requested ports remain strict.
- Neue MariaDB-Projekte wählen automatisch freie Web- und MariaDB-Host-Ports,
  wenn die Standardports belegt sind; ausdrücklich gesetzte Ports bleiben
  verbindlich.
- `zelyra setup` now also selects free published web and MariaDB ports when it
  creates a missing `.env`; exact `--host-port` and `--db-host-port` values are
  validated, and existing `.env` files are never changed.
- `zelyra setup` wählt nun ebenfalls freie veröffentlichte Web- und MariaDB-
  Ports, wenn es eine fehlende `.env` erzeugt; genaue Werte für `--host-port`
  und `--db-host-port` werden geprüft, vorhandene `.env`-Dateien bleiben
  unverändert.
- Setup detects the available Compose command for its first-run instructions
  and reports Docker socket permissions and published-port conflicts without
  exposing credentials.
- Setup erkennt den verfügbaren Compose-Befehl für seine Ersteinstiegs-Hinweise
  und meldet Docker-Socket-Berechtigungen sowie veröffentlichte Portkonflikte,
  ohne Zugangsdaten preiszugeben.
- Component slots nested inside a component invocation no longer incorrectly
  require a page `view:` layout.
- Komponenten-Slots innerhalb einer Komponentenverwendung benötigen nicht mehr
  fälschlich ein Seiten-`view:`-Layout.

## 0.1.43.1 — 2026-09-19

This distribution follow-up release republishes the current `main` state after
the platform-specific Docker guidance was merged. The Cargo package and CLI
version remain `0.1.43` because Cargo package versions use the three-part
SemVer core; `0.1.43.1` is the GitHub distribution identifier.

Diese nachfolgende Distributionsversion veröffentlicht den aktuellen
`main`-Stand nach der Ergänzung der plattformspezifischen Docker-Hinweise. Die
Cargo-Paket- und CLI-Version bleibt `0.1.43`, weil Cargo einen dreiteiligen
SemVer-Kern verwendet; `0.1.43.1` ist der GitHub-Distributionsbezeichner.

## 0.1.43 — 2026-09-19

This patch release fixes a critical web setup routing error and completes the
real local browser setup flow. It remains an early alpha and is not intended
for production use.

Diese Patch-Version behebt einen kritischen Routingfehler im Web-Setup und
vervollständigt den real getesteten lokalen Browser-Setup-Ablauf. Sie bleibt
eine frühe Alpha-Version und ist nicht für den Produktiveinsatz bestimmt.

### Fixed

- Fixed API dispatch so a `POST` route is still reached when a `GET` route
  shares the same path. This restores all browser setup form actions while
  preserving deterministic `405` responses for unsupported methods.
- Die API-Zustellung prüft jetzt alle Routen mit demselben Pfad, bevor sie
  `405 Method Not Allowed` liefert. Dadurch erreichen Browser-Setup-Formulare
  ihre `POST`-Aktionen wieder korrekt.

### Added

- CRUD resources can reuse validated named page views with `layout: ViewName`;
  generated lists, details, and forms are composed into the view's default
  slot while existing security checks remain active.
- `zelyra setup` can initialize an existing MariaDB project that has
  `zelyra.toml` but no `.env.example`, using safe built-in defaults without
  overwriting an existing `.env`.
- `zelyra new --mariadb` and `zelyra init --mariadb` now create the protected
  local `.env` immediately. Required database values are active; optional
  ports, feature switches, and runtime settings are extensively commented.
- The database CLI contract is documented and covered by a direct `db create`
  test; generated setup instructions include both Compose command variants
  and explicitly load `.env` before `db setup`.
- Added shared setup actions for `zelyra setup --database`, `--schema`, and
  `--all`, plus a loopback-only `zelyra setup --web` assistant with a
  tokenized configuration URL.
- Fixed generated MariaDB environments so the selected host port is available
  before `DATABASE_URL` is evaluated, and made Compose schema setup apply the
  schema inside the application container without requiring the application
  user to create databases in the MariaDB system schema.

- CRUD-Ressourcen können geprüfte benannte Seiten-Views mit
  `layout: ViewName` wiederverwenden; erzeugte Listen, Details und Formulare
  werden in den Default-Slot eingesetzt, während die bestehenden
  Sicherheitsprüfungen aktiv bleiben.
- `zelyra setup` kann ein bestehendes MariaDB-Projekt mit `zelyra.toml` auch
  ohne `.env.example` einrichten. Sichere eingebaute Standardwerte werden
  verwendet; eine vorhandene `.env` wird nicht überschrieben.
- `zelyra new --mariadb` und `zelyra init --mariadb` erzeugen die geschützte
  lokale `.env` jetzt direkt. Notwendige Datenbankwerte sind aktiv; optionale
  Ports, Feature-Schalter und Laufzeiteinstellungen sind ausführlich
  kommentiert.
- Der Vertrag der Datenbank-CLI ist dokumentiert und durch einen direkten
  `db create`-Test abgedeckt; erzeugte Setup-Hinweise enthalten beide Compose-
  Varianten und laden `.env` vor `db setup` ausdrücklich.
- Gemeinsame Setup-Aktionen für `zelyra setup --database`, `--schema` und
  `--all` sowie ein nur lokal gebundener `zelyra setup --web`-Assistent mit
  tokenisierter Konfigurations-URL sind hinzugekommen.
- Erzeugte MariaDB-Umgebungen setzen den gewählten Host-Port jetzt vor der
  Auswertung von `DATABASE_URL`; der Compose-Schemaablauf wendet das Schema im
  Anwendungskontainer an und benötigt keine Datenbank-Erstellrechte des
  Anwendungsbenutzers im MariaDB-Systemschema.


## 0.1.42 — 2026-09-19

### Fixed

- `zelyra --version`, `zelyra -V`, and `zelyra version` now report the full
  compiler version instead of only the language line `0.1`.
- `zelyra --version`, `zelyra -V` und `zelyra version` geben jetzt die volle
  Compilerversion statt nur der Sprachlinie `0.1` aus.

## 0.1.41 — 2026-09-19

### Added

- Named page views can now declare named slots with deterministic fallback
  content; pages provide validated slot blocks without changing the existing
  authentication, capability, SQL, or escaping pipeline.
- Benannte Seiten-Views können jetzt benannte Slots mit deterministischem
  Fallback-Inhalt deklarieren; Seiten liefern geprüfte Slot-Blöcke, ohne die
  bestehende Authentifizierungs-, Capability-, SQL- oder Escaping-Pipeline zu
  umgehen.


## 0.1.40 — 2026-09-18

This release completes the declarative page web-query path for the current
alpha line. It is suitable for evaluation and development, not production.

Diese Version vervollständigt den deklarativen Web-Query-Pfad für Page-
Collections innerhalb der aktuellen Alpha-Linie. Sie ist für Erprobung und
Entwicklung, nicht für den Produktiveinsatz bestimmt.

### Added

- Page collections with declared search, typed filters, sorting, or pagination
  now render safe semantic query controls automatically. Pagination performs a
  parameterized count query and exposes `total` and `pages` as `UInt` page
  bindings; URL state remains preserved across controls and pagination links.

- Page-Collections mit deklarierter Suche, typisierten Filtern, Sortierung oder
  Pagination erzeugen jetzt automatisch sichere semantische Query-Steuerungen.
  Pagination führt eine parametrisierte Zählabfrage aus und stellt `total` und
  `pages` als `UInt`-Bindings bereit; der URL-Zustand bleibt in Steuerungen und
  Pagination-Links erhalten.

- Added compile-time view interpolation checks for route bindings, component
  properties, and dynamic component-property types, with stable `E-VIEW-010`,
  `E-VIEW-013`, `E-VIEW-014`, and `E-VIEW-015` diagnostics.

- Prüfungen für View-Interpolationen zur Compile-Zeit ergänzt: Routenbindungen,
  Component-Properties und dynamische Property-Typen werden mit stabilen
  Diagnosen `E-VIEW-010`, `E-VIEW-013`, `E-VIEW-014` und `E-VIEW-015` geprüft.

- Added deterministic typed maps with `Map<Key, Value>` types, `Map { ... }`
  literals, null-safe `get`, functional `put`, `keys`, `values`, scalar-key
  validation, and JSON conversion for string-keyed maps.
- Added API-boundary validation for map JSON compatibility, plus a verified
  string-keyed map path from request/response JSON to OpenAPI and TypeScript.

- Deterministische typisierte Maps mit `Map<Schlüssel, Wert>`-Typen,
  `Map { ... }`-Literalen, nullsicherem `get`, funktionalem `put`, `keys`,
  `values`, Validierung skalarer Schlüssel und JSON-Konvertierung für Maps mit
  String-Schlüsseln ergänzt.
- API-Grenzen prüfen jetzt die JSON-Kompatibilität von Maps; ein geprüfter Pfad
  für String-Schlüssel verbindet Request/Response-JSON, OpenAPI und TypeScript.

- Added bilingual source-authority guides that map the binding specification,
  parser, tests, standard-library status, validated examples, documentation,
  and the required uncertainty and verification workflow. This is a
  documentation-only change; compiler behavior is unchanged.

- Zweisprachige Quellenlandkarten ergänzt, die Spezifikation, Parser, Tests,
  Status der Standardbibliothek, geprüfte Beispiele, Dokumentation sowie den
  verbindlichen Umgang mit Unsicherheit und Prüfung zuordnen. Diese Änderung
  betrifft ausschließlich die Dokumentation; das Compilerverhalten bleibt
  unverändert.

- Generated CRUD and tableview filter controls now use semantic fieldsets and
  separate operator/value labels; filter processing and preserved query URLs
  use deterministic ordering.

- Erzeugte CRUD- und Tableview-Filtersteuerungen verwenden jetzt semantische
  Fieldsets und getrennte Operator-/Wertbeschriftungen; Filterverarbeitung und
  bewahrte Query-URLs verwenden eine deterministische Reihenfolge.

## 0.1.39-alpha.1 — 2026-09-18

This alpha release contains the accumulated AI-native compiler, database,
web, CRUD, configuration, and view-system work listed below. It is not
intended for production use. The release includes reproducible MariaDB and
SQLite schema checks, but the broader runtime/database support remains
explicitly documented as experimental where noted.

Diese Alpha-Version enthält die unten aufgeführten kumulierten Arbeiten an
KI-nativem Compiler, Datenbank, Web, CRUD, Konfiguration und View-System. Sie
ist nicht für den Produktiveinsatz bestimmt. Der Release enthält
reproduzierbare MariaDB- und SQLite-Schema-Prüfungen; die weitergehende
Runtime- und Datenbankunterstützung bleibt an den entsprechenden Stellen
ausdrücklich experimentell.

### Fixed

- Docker end-to-end validation now builds generated projects from the checked
  branch or tag explicitly, so pre-release CI does not depend on a tag that
  has not been published yet.

### Added

- Extended `zelyra doctor` with read-only Docker Compose availability checks
  and `--env-file <path>` support for generated projects. Database URLs are
  loaded without exposing credentials, and the selected host port is checked
  with the shared port validation rules.
- Added `zelyra setup [directory]` for safe local MariaDB first-run setup. It
  creates `.env` with OS-random credentials, never prints secrets, protects
  the file on Unix, and never overwrites an existing `.env`.
- Added beginner-friendly `--web-port <port>` and `--host-port <port>` options
  to `zelyra new` and `zelyra init`. MariaDB Compose projects now propagate
  both validated ports to `.env.example`, the web container command, published
  ports, and Dockerfile.
- Added stable `E-CLI-001` validation for invalid project web ports while
  keeping the existing default port `3000` and later `.env` overrides.
- Made function, type, and record renames AST-aware: declarations and known
  references are changed while shadowing local bindings remain untouched.
- Made multi-operation edits position-stable by sorting replacements before
  applying them from the end of the source.
- Extended AST-aware resource renames to tables, named views, forms, CRUDs,
  and structured table references; table renames update checked SQL table
  positions without changing literals, comments, parameters, or HTML.
- Component renames now update declarations and known opening/closing component
  tags in HTML bodies without treating ordinary HTML markup as symbol references.
- Extended source-only impact JSON with a deterministic `references` edge list
  for known table, view, component, handler, SQL, and function-call relations.
- Added focused impact queries with `--symbol <kind:name>` for directly
  connected known nodes and stable `E-IMPACT-001` diagnostics for unknown nodes.
- Hardened semantic edit requests with required schema version `1`, project-
  local `.zyl` entry checks, full compiler validation before and after a
  proposed rename, and explicit diagnostics for rejected boundaries.
- Added deterministic `zelyra edit --format=json` requests for validated symbol
  renames of functions, types, records, tables, tableviews, forms, CRUDs, views,
  and components. Proposed changes are reparsed atomically; writes require the
  explicit `--apply` flag, use an atomic replacement, and require a matching
  source fingerprint to prevent stale overwrites.
- Added deterministic, source-only `zelyra impact --format=json` output for
  tables, SQL, forms, CRUD resources, views, APIs, permissions, and contracts.
  Email, job, test, and live schema impact are explicit empty or unavailable
  categories until their source and runtime integrations exist.
- Added contextual typed-hole diagnostics for `_`. Buildable commands report
  the expected type, visible values and functions, active capabilities,
  contract obligations, and source location; incomplete code is rejected
  before lowering or execution.
- Added deterministic `zelyra fmt` source formatting with a non-writing
  `--check` mode for CI. Formatting preserves comments and opaque SQL/HTML
  bodies and is covered by idempotence and example-source checks.
- Added the AI-native development foundation: stable versioned JSON
  diagnostics, deterministic source spans, and a read-only structured project
  context interface for vendor-neutral tooling.
- Added bilingual AI-native architecture, specification, roadmap, handbook,
  and reproducible benchmark documentation. No benchmark results are claimed
  until they are produced by actual repeatable experiments.
- Added named web views with page-level `view: Name` composition and a
  compiler-validated `<slot />` content boundary.
- Added typed self-closing view components with declared properties and safe
  literal-property escaping.
- Added declarative MariaDB-backed `tableview` routes with checked SQL sources,
  allowlisted columns, search, sorting, pagination, URL state, and escaping.
- Added struct-backed tableview results for typed join and aggregate views.
- Added projection alias, field-presence, primitive-type, and NULL-safety
  checks for struct-backed tableview results.
- Added schema-aware CRUD filter operators for text matching, numeric
  comparisons, and null checks, with operator controls and URL state.
- Added safe CRUD list view overrides with table/cards presentation modes
  and configurable empty-state messages. Generated query, authorization, and
  escaping safeguards remain active in both modes.
- Added safe CRUD detail view overrides with standard/cards presentation modes
  and configurable headings while retaining generated action, CSRF,
  authorization, and escaping safeguards.
- Added safe CRUD form view overrides with standard/cards layouts, configurable
  headings, and submit labels while retaining validation, CSRF, parameter, and
  permission safeguards.
- Added safe CRUD delete confirmation overrides with configurable headings,
  warning messages, and submit labels while retaining POST-only, CSRF, and
  delete-authorization safeguards.
- Added reversible CRUD soft deletion with schema-validated timestamp columns,
  archived list/detail views, and CSRF-protected restore actions. Soft-delete
  markers are excluded from generated forms and default list/filter columns.
- Added audit-aware CRUD mutation events for generated forms, delete/archive,
  restore, and custom actions. Events include actor and record context plus
  field-level changes with sensitive-value redaction and share the mutation
  transaction.
- Added CRUD loading metadata and safe configurable error views. Error messages
  remain escaped and generic database details are not exposed; loading metadata
  is suitable for progressive enhancement.
- Added declarative custom CRUD actions with parameterized POST-only SQL,
  detail-view buttons, route-ID binding, CSRF, database-capability,
  authentication, and permission checks. Actions may now define escaped
  labels, browser confirmation messages, typed validated input fields, and
  MariaDB-backed relationship select fields. Action icons and escaped success
  notices are now available as well. Riskier actions can use server-rendered
  `confirm_page` views with CSRF-protected POST confirmation. Structured
  `success_page` notices and safe `error_page` responses are also available.
- Added database-backed role permission groups through `roles` and
  `role_permissions` authentication options. Direct user permissions and
  inherited role permissions are combined for protected requests.
- Added MariaDB CLI administration for idempotent role assignments and role
  permissions with `zelyra auth role` and `zelyra auth role-permission`.
- Added opt-in browser role administration with CSRF-protected grant/revoke
  forms and protection for the last assignment of the configured admin role.
- Added opt-in browser user administration for creating users, resetting
  passwords, and activating/deactivating accounts with persistent-session
  revocation and last-active-administrator protection.
- Administrative password resets now revoke all persistent sessions for the
  affected user atomically with the password change.
- Added optional append-only MariaDB audit logging for browser user and role
  administration, including the latest 100 events in the admin screen.
- Login, failed-login, and logout events are recorded when audit logging is
  enabled; logout now requires a valid CSRF token.
- CLI role and role-permission mutations now append transactional audit events
  when audit logging is enabled. Added `zelyra audit inspect` plus JSON/CSV
  `zelyra audit export` with bounded limits.
- Added structural audit verification and explicitly confirmed, transactional
  audit pruning through `zelyra audit verify` and `zelyra audit prune`.
- Added opt-in cryptographic audit chaining with canonical SHA-256 entry hashes,
  transaction-locked appends, chained verification, schema diagnostics, and a
  safe refusal to prune chained logs. Added the `examples/audit_chain.zyl`
  MariaDB example and end-to-end test.
- Added default and named slots for reusable components, including nested
  component composition and compile-time rejection of unconsumed child content.
- Added typed `tableview` filters with safe equality, text, numeric, boolean,
  and NULL operators, generated controls, URL state, and validation.
- Added a MariaDB tableview end-to-end test covering struct-backed joins,
  aggregates, escaping, search, sorting, pagination, and rejected sort fields.
- Added a combined `examples/view_showcase.zyl` example covering named views,
  typed components, default and named slots, and independently configurable
  CRUD list, detail, form, and loading views.
- Added a reproducible SQLite schema end-to-end test covering bootstrap,
  inspection, idempotent planning, and foreign-key metadata.

- Ein zusammengefasstes Beispiel `examples/view_showcase.zyl` deckt benannte
  Views, typisierte Komponenten, Default- und benannte Slots sowie unabhängig
  konfigurierbare CRUD-Listen-, Detail-, Formular- und Ladeansichten ab.
- Ein reproduzierbarer SQLite-Schema-End-to-End-Test prüft Bootstrap,
  Inspektion, idempotente Planung und Foreign-Key-Metadaten.

## 0.1.38-alpha.1 — 2026-09-18

This release establishes the AI-native compiler foundation. It adds stable,
versioned JSON diagnostics, deterministic source spans, a read-only structured
project context command, bilingual architecture and handbook documentation,
and a benchmark specification without invented results.

Diese Version schafft die KI-native Compilergrundlage. Sie ergänzt stabile,
versionierte JSON-Diagnosen, deterministische Source-Spans, einen
schreibgeschützten strukturierten Projektkontext, zweisprachige Architektur-
und Handbuchdokumentation sowie eine Benchmark-Spezifikation ohne erfundene
Ergebnisse.

## 0.1.37-alpha.8 — 2026-09-17

This release contains the changes listed under `Unreleased` above.

Diese Version enthält die oben unter `Unreleased` aufgeführten Änderungen.

## 0.1.37 — 2026-09-17

### Added

- Added tag-based GitHub release automation for Linux and Windows CLI
  archives.
- Added SHA-256 checksums to every generated release archive.
- Alpha tags now create GitHub pre-releases automatically with bilingual
  release notes.
- Extended the MariaDB CRUD end-to-end test to cover search, relationship and
  boolean filters, allowlisted sorting, pagination, invalid query fields, and
  complete cleanup.
- Added a MariaDB authentication end-to-end test covering login, persistent
  sessions, permission denial, and logout.
- Added a protected CRUD/API example and MariaDB integration test covering
  session-based authorization at both HTML and JSON endpoints.
- Added scoped CRUD permissions for `create`, `edit`, and
  `delete`; generated forms and delete routes now enforce their
  action-specific permission.
- Generated CRUD lists and detail views now hide action links and buttons that
  the current session is not permitted to use.
- Form actions can now declare their own authentication and permission
  requirements; checks run on both render and submit.

### Fixed

- Configured relationship filters now preserve their logical query names,
  such as `filter_department`, while still using the stored foreign-key column
  safely.
- Generated CRUD Create/Edit forms no longer bypass authentication and
  authorization checks.

### Compatibility

- Source installation remains available and unchanged.
- Release archives contain the CLI binary, both README files, and license
  notices; MariaDB remains the recommended application backend.

## 0.1.36 — 2026-09-17

### Added

- Added a reproducible MariaDB CRUD end-to-end test at
  `tests/mariadb-e2e.sh`.
- Added GitHub Actions CI with a MariaDB 11 service, workspace tests,
  formatting, Clippy, and the real CRUD integration test.
- Extended `examples/machine_form.zyl` with a Department CRUD resource and
  linked machine IDs for complete browser-level CRUD coverage.

### Compatibility

- The integration test requires only `DATABASE_URL`, `curl`, and a built
  `zelyra` binary; it contains no credentials.
- The GitHub workflow uses an isolated CI database and does not access
  production systems.

## 0.1.35 — 2026-09-17

### Added

- CRUD lists and detail views now render foreign-key relationships with a
  readable display value instead of the raw numeric ID.
- Relationship-aware sort and filter labels no longer expose the storage
  suffix `_id` in the generated interface.
- MariaDB CRUD regression coverage now verifies relationship rendering.

### Compatibility

- Foreign-key filtering continues to use the stored ID and remains safely
  parameterized.
- Existing CRUD configurations and form bindings remain compatible.

## 0.1.34 — 2026-09-17

### Added

- The HTTP server now reads complete requests across multiple network reads.
- Oversized bodies are rejected from their declared `Content-Length` before
  the body is read.
- Added a 64 KiB HTTP-header limit and regression coverage for incomplete and
  fragmented requests.

### Compatibility

- The public `parse_request` API remains unchanged.
- Requests without a body continue to work as before.

## 0.1.33 — 2026-09-17

### Added

- Added API media-type validation for JSON and URL-encoded request bodies.
- Added `Content-Length` validation and a one-mebibyte request-body limit.
- Added secure default response headers for content sniffing, framing, and
  referrer disclosure.
- Added Phase 12 documentation and regression tests.

### Compatibility

- Existing JSON and URL-encoded API clients remain supported.
- Unsupported body media types now receive a structured 415 response.

## 0.1.32 — 2026-09-17

### Added

- Added explicit, exact-origin CORS configuration through the `[web]` section
  in `zelyra.toml`.
- Added automatic API preflight handling with `OPTIONS`, allowed methods and
  headers, credential support, and bounded preflight caching.
- Added CORS integration tests and synchronized German and English guides.

### Security

- CORS remains disabled unless `allowed_origins` is configured; wildcard
  origins are rejected and CORS does not bypass API authorization.

## 0.1.31 — 2026-09-17

### Added

- API error declarations can now attach a checked payload type, for example
  `errors { 422 Validation: ValidationProblem }`.
- Typed API error payloads are returned under `error.details`, described in
  OpenAPI, and exposed through the generated TypeScript client.
- Added `examples/api_errors.zyl` and synchronized German and English API
  documentation.

### Compatibility

- Existing untyped declarations such as `errors { 404 NotFound }` keep their
  previous response shape.

## 0.1.30 — 2026-09-17

### Added

- Added `HttpResult<Response>` and `http_result<Request, Response>(...)` with
  status, headers, raw body, optional typed data, and structured `HttpError`.
- Non-2xx HTTP responses are now available as data through `error` instead of
  being forced into an unstructured runtime failure by this helper.
- Added typed `HttpResult` field checking, local integration coverage, and
  synchronized German and English documentation.

### Known limitations

- Transport failures and invalid JSON in a successful response remain runtime
  errors; response status and headers are available through `HttpResult`.

## 0.1.29 — 2026-09-17

### Added

- Added `http_json<Request, Response>(method, url, headers, body)` for
  automatic JSON encoding of request records and typed response decoding.
- Added automatic `Content-Type: application/json` when no content type is
  supplied, while preserving the existing Network policy and response limits.
- Added end-to-end local HTTP coverage and synchronized examples and docs.

### Known limitations

- `http_json` treats non-2xx responses as runtime errors and currently returns
  the decoded response value without exposing response headers to the caller.

## 0.1.28 — 2026-09-17

### Added

- Added `json_encode(value)` and `json_decode<Type>(text)` for checked JSON
  conversion of scalar values, arrays, options, and declared records.
- Added nested record decoding with required/optional field validation and
  rejection of unknown fields.
- Added typed-call syntax for the JSON decoder, synchronized examples, and
  German and English documentation.

### Known limitations

- JSON decoding currently supports records, arrays, options, and scalar values;
  `Result`, `Bytes`, date/time domain values, streaming JSON, and custom codec
  hooks remain future work.

## 0.1.27 — 2026-09-17

### Added

- Added `http_request(method, url, headers, body)` with typed
  `HttpResponse` values containing status, headers, and body.
- Added support for POST, PUT, PATCH, DELETE, and HEAD alongside GET, with
  safe separate header and body values.
- Added local request/response integration coverage and synchronized German
  and English documentation.

### Known limitations

- Request headers are represented as `Name: value` strings, and response
  bodies are UTF-8 strings. Multipart, streaming, and typed JSON decoding
  remain future work.

## 0.1.26 — 2026-09-17

### Added

- Added `run_process(command, args)` through the Process capability.
- Added exact command allowlists, shell-free argument passing, cleared child
  environments, closed stdin, timeouts, and bounded stdout/stderr capture.
- Added explicit runtime errors for denied commands, failed processes,
  timeouts, invalid UTF-8, and output-limit violations.
- Synchronized German and English documentation.

### Known limitations

- Working-directory selection, environment forwarding, shell pipelines, and
  process streaming remain future work.

## 0.1.25 — 2026-09-17

### Added

- Added HTTPS/TLS support to `http_get(url)` through the Rustls-backed `ureq`
  transport.
- Kept certificate verification enabled, disabled redirects, and preserved
  project host allowlists, timeouts, and response-size limits.
- Synchronized German and English documentation.

### Known limitations

- The Network API remains GET-only and returns successful UTF-8 response bodies;
  request headers, request bodies, and richer HTTP features remain future work.

## 0.1.24 — 2026-09-17

### Added

- Added the `http_get(url)` Network host API with static and runtime capability
  enforcement.
- Added project network policies with exact host allowlists, connection
  timeouts, and maximum response sizes.
- Added local HTTP integration tests and synchronized German and English
  documentation.

### Known limitations

- The first HTTP slice supports only `http://`, successful UTF-8 response
  bodies, no redirects, and no transfer-encoded responses. HTTPS/TLS and a
  richer HTTP client remain future work.

## 0.1.23 — 2026-09-17

### Added

- Added write_text(path, content), delete_file(path), and list_dir(path).
- Added project FileSystem policies with read_roots and write_roots.
- Relative paths are resolved from the project directory, and symlink targets
  are canonicalized before access.
- Extended CLI execution and API handlers with the project FileSystem policy.
- Added positive and negative tests and synchronized German and English
  documentation.

### Known limitations

- File-system roots must already exist; broader sandboxing and special file
  handling remain future work.

## 0.1.22 — 2026-09-17

### Added

- Added write_text(path, content), delete_file(path), and list_dir(path).
- Added project FileSystem policies with read_roots and write_roots.
- Relative paths are resolved from the project directory, and symlink targets
  are canonicalized before access.
- Extended CLI execution and API handlers with the project FileSystem policy.
- Added positive and negative tests and synchronized German and English
  documentation.

### Known limitations

- File-system roots must already exist; broader sandboxing and special file
  handling remain future work.

## 0.1.21 — 2026-09-17

### Added

- Added write_text(path, content), delete_file(path), and list_dir(path).
- Added project FileSystem policies with read_roots and write_roots.
- Relative paths are resolved from the project directory, and symlink targets
  are canonicalized before access.
- Extended CLI execution and API handlers with the project FileSystem policy.
- Added positive and negative tests and synchronized German and English
  documentation.

### Known limitations

- File-system roots must already exist; broader sandboxing and special file
  handling remain future work.

## 0.1.20 — 2026-09-17

### Added

- Added read_text(path) for explicit UTF-8 file reads through the FileSystem
  capability.
- Added static and runtime enforcement of the FileSystem capability.
- Added the runnable examples/filesystem_api.zyl example and synchronized the
  German and English documentation.

### Known limitations

- Writing, deleting, directory listing, and path allowlisting are not exposed
  yet.

## 0.1.19 — 2026-09-17

### Added

- Added read_text(path) for explicit UTF-8 file reads through the FileSystem
  capability.
- Added static and runtime enforcement of the FileSystem capability.
- Added the runnable examples/filesystem_api.zyl example and synchronized the
  German and English documentation.

### Known limitations

- Writing, deleting, directory listing, and path allowlisting are not exposed
  yet.

## 0.1.18 — 2026-09-17

### Added

- Added secure random_int(min, max) with inclusive bounds.
- Added static and runtime enforcement of the Random capability.
- Added the runnable examples/random_apis.zyl example and synchronized the
  German and English documentation.

### Known limitations

- Network, file-system, and process host APIs still require separate resource
  and error contracts.

## 0.1.17 — 2026-09-17

### Added

- Safe Clock and Environment host APIs: now() returns a Unix-epoch timestamp
  in milliseconds and env(name) returns an optional String.
- Static and runtime capability checks for Clock and Environment.
- Added secure random_int(min, max) with inclusive bounds and Random
  capability enforcement.
- Added the runnable examples/host_apis.zyl example and synchronized the
  German and English documentation.

### Known limitations

- Network, file-system, process, and random host APIs are still planned.
- Host APIs do not provide a complete operating-system sandbox.

## 0.1.16 — 2026-09-17

### Added

- WebApp database capability configuration through
  `with_database_capability`.
- Runtime denial of generated form, CRUD, and persistent-authentication
  database operations when the project does not grant `Database`.
- CLI `serve` now propagates the project database grant to the WebApp.
- Added WebApp capability tests and synchronized German and English
  documentation.

### Known limitations

- The OS-level capability sandbox and non-database host APIs remain future
  work.

## 0.1.15 — 2026-09-17

### Added

- Runtime capability enforcement for function calls and native SQL access.
- New runtime APIs for passing project capability grants to program and API
  execution.
- CLI `run` and `serve` now pass the grants from `zelyra.toml` into runtime
  execution, including executable API handlers.
- Added positive and negative runtime enforcement tests and synchronized the
  German and English documentation.

### Known limitations

- Network, file-system, process, clock, and random host APIs are not exposed
  yet; operating-system integration remains future work.

## 0.1.14 — 2026-09-17

### Added

- Runtime capability enforcement for function calls when project grants are
  supplied.
- Native SQL now checks the current function's `Database` capability directly
  before attempting a database connection.
- CLI `run`, `serve`, and executable API handlers now pass the grants from
  `zelyra.toml` into the runtime.
- Added positive and negative runtime capability tests and synchronized German
  and English documentation.

### Known limitations

- Network, file-system, process, clock, and random host APIs are not exposed by
  the runtime yet; operating-system integration remains future work.

## 0.1.13 — 2026-09-17

### Added

- Initial structured concurrency with `parallel` blocks and `await`
  expressions.
- Parallel branches run from immutable environment snapshots, are joined
  before execution continues, and merge their results in source order.
- Static diagnostics reject `await` outside `parallel` and invalid or duplicate
  parallel bindings.
- Added the runnable `examples/parallel.zyl` example and synchronized German
  and English documentation.

### Known limitations

- Cancellation and database connection-pool integration for parallel work are
  planned for a later release.

## 0.1.12 — 2026-09-17

### Added

- Failed logins are throttled per normalized e-mail address after five failed
  attempts within 15 minutes.
- A blocked login responds with HTTP 429 and `Retry-After: 60`.
- Successful logins rotate the session token and invalidate the previous
  token.

### Documentation

- Authentication throttling and session rotation documented in English and
  German.

## 0.1.11 — 2026-09-17

### Added

- `zelyra auth hash-password` creates Argon2 password hashes for authenticated
  user tables.
- Interactive password entry is hidden and requires confirmation; `--stdin`
  supports explicit automation without putting a password in command-line
  arguments.

### Documentation

- Authentication setup now documents the password-hash command in English and
  German.

## 0.1.10 — 2026-09-17

### Added

- `zelyra new <directory> --mariadb` generates a local MariaDB project template
  with `.env.example`, Dockerfile, and Docker Compose services for MariaDB and
  the Zelyra web server.
- `ZELYRA_WEB_PORT` selects the internal web-server port and `ZELYRA_HOST_PORT`
  selects the local port published by Docker Compose; they may differ.

### Documentation

- Local Docker/MariaDB setup documented in English and German.

## 0.1.9 — 2026-09-17

### Added

- `zelyra db setup <file.zyl>` provides a clear beginner-friendly alias for
  creating a MariaDB database and applying its initial schema.
- Missing `DATABASE_URL` now includes safe Bash and PowerShell setup hints with
  password placeholders only; credentials are never stored or printed.

### Documentation

- MariaDB setup instructions updated in English and German.

## 0.1.8 — 2026-09-17

### Added

- `zelyra doctor --json` emits machine-readable readiness checks for CI and IDE
  integrations.
- JSON output includes project, compiler version, status, warnings, and named
  checks without exposing `DATABASE_URL` credentials.

### Documentation

- JSON diagnostics documented in English and German.

## 0.1.7 — 2026-09-17

### Added

- `zelyra doctor [file.zyl] [--port <port>]` checks project validation, schema,
  database connectivity, the Rust toolchain, and web-port availability without
  changing database state.
- Missing `DATABASE_URL` is presented as a warning; invalid projects,
  unreachable configured databases, and occupied ports produce a failing exit
  status.

### Documentation

- Beginner installation and readiness checks documented in English and German.

## 0.1.6 — 2026-09-17

### Added

- Windows PowerShell and `cmd.exe` installers with user-local installation,
  automatic Rust bootstrap, and user PATH setup.
- Repeated Linux/macOS installations now replace the existing CLI binary with
  `cargo install --force`.

### Documentation

- Cross-platform installation instructions added in English and German.

## 0.1.5 — 2026-09-17

### Added

- Generated TypeScript clients now expose declared API error names through
  `ZelyraApiErrorCode`.
- `ZelyraApiError.fromResponse` extracts HTTP status, error code, and server
  message from Zelyra's structured JSON error responses and keeps the raw body.

### Documentation

- TypeScript client error handling documented in English and German.

## 0.1.3 — 2026-09-17

### Added

- `zelyra doc <file.zyl> --typescript` generates a dependency-free TypeScript
  client from API, record, type, and table declarations.
- Generated clients support standard `fetch`, path/query parameters, JSON
  request bodies, bearer tokens, typed responses, and HTTP errors.
- OpenAPI output now reports the compiler package version automatically.

### Dokumentation

- README, Getting Started, Handbook, and Phase 10 documentation updated in
  English and German.

## 0.1.2 — 2026-09-17

### Added

- Structured `for ... in` iteration over arrays.
- Immutable loop variables scoped to the loop body.
- `break` and `continue` support in array loops.
- Parser, HIR, type-checking, runtime, and integration tests for array loops.

### Dokumentation

- README, Getting Started, Handbook, and Phase 10 documentation updated in
  English and German.
- The runnable `examples/array_for.zyl` example demonstrates iteration and
  loop control.

## 0.1.1 — 2026-09-17

### Added

- Array literals, indexing, concatenation, `len`, `append`, `contains`,
  `first`, and `last`.
- Record literals and checked field access, including nested records.
- Safe `Option` results for `first` and `last` on empty arrays.
- Nested record JSON mapping at typed API boundaries and OpenAPI schemas.
- Parser, HIR, type-checking, runtime, CLI, and integration tests for these
  features.

### Documentation / Dokumentation

The README, Getting Started guide, Handbook, and Phase 10 documentation are
available in English and German and describe the new syntax and limitations.

README, Getting Started, Handbook und Phase-10-Dokumentation sind auf Deutsch
und Englisch aktualisiert und beschreiben die neue Syntax sowie die Grenzen.

## Versioning policy / Versionierungsrichtlinie

`0.1` is the language and project compatibility line. Patch releases such as
`0.1.1` contain compatible implementation improvements and additions. A change
to `0.2` will be used when the language contract or compatibility expectations
change materially.

`0.1` bezeichnet die Kompatibilitätslinie von Sprache und Projekt. Patch-
Versionen wie `0.1.1` enthalten kompatible Verbesserungen und Ergänzungen. Auf
`0.2` wird erhöht, wenn sich Sprachvertrag oder Kompatibilität wesentlich ändern.
