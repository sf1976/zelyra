# The Zelyra Handbook

**From foundations to database-backed web applications. State intent. Prove correctness.**

English · [Deutsche Ausgabe](/handbuch)

Welcome to the complete Zelyra Handbook. It includes both the introductory textbook **"Learning Zelyra – Understandable Programming from the Foundations to Your Own Application"** (Parts I to X, Chapters 1 to 43), the **Technical Reference Manual** (Sections 1 to 36), comprehensive **Appendices** (A to K), and a current supplement on the capabilities and limits of 1.9.0 development.

## Version status

**Zelyra 1.8.0 is the latest published stable release.** Version 1.9.0 is
still under development and has not been approved for release. The language
compatibility line remains `0.1`. Version numbers in learning examples may
refer to the sample application; they are not necessarily compiler versions.
The experimental Laravel migrator (`zelyra migrate laravel`) was removed from
the product in Zelyra 1.1.2.

### Published versions in chronological order

This sequence follows stable published GitHub releases and tags as of
28 November 2026. Pre-releases such as `rc` and `alpha` are omitted. Patch
releases are grouped; skipped version numbers are not presented as releases.

| Sequence | Published versions | Development focus |
| --- | --- | --- |
| Before 1.0 | `0.1.38`, `0.1.40`–`0.1.43`, `0.1.43.1`, `0.1.45`, `0.1.50`; then `0.2.0`, `0.3.0`, `0.4.0`, `0.5.0`, `0.6.0`, `0.7.0`, `0.8.0`, `0.9.0`–`0.9.9` | Language and compiler foundations, Studio, and early application workflows; see the [`v0.9.9` release](https://github.com/sf1976/zelyra/releases/tag/v0.9.9). |
| 1 | `1.0.0` | First productive release. |
| 2 | `1.0.1`–`1.0.7` | Installer and tutorial improvements, standard library, and language extensions; see [1.0.7](../../release-notes/1.0.7.en.md). |
| 3 | `1.1.0`–`1.1.2`, `1.1.5` | Studio, language services, removal of the Laravel migrator, and native package/module support; see [1.1.5](../../release-notes/1.1.5.en.md). |
| 4 | `1.2.5`–`1.2.17`, `1.2.21`–`1.2.29`, `1.2.31`–`1.2.56` | Operations, packages, tenant isolation, CRUD actions, import tools, and Studio; see [1.2.56](../../release-notes/1.2.56.en.md). |
| 5 | `1.3.0`, `1.3.1`, `1.3.5`, `1.3.6` | Canonical project layout, architecture checks, and maintenance releases; see [1.3.0](../../release-notes/1.3.0.en.md). |
| 6 | `1.4.0` | Declarative tests, LSP, and compiler/runtime assertion parity; see [release notes](../../release-notes/1.4.0.en.md). |
| 7 | `1.5.0` | State machines, roles, four-eyes rules, and declarative workflows; see [release notes](../../release-notes/1.5.0.en.md). |
| 8 | `1.6.0` | Currency-safe money, ledger, audit data, and e-invoice XML; see [release notes](../../release-notes/1.6.0.en.md). |
| 9 | `1.7.0` | Information flow, privacy, resource-scoped capabilities, and verified authorization; see [release notes](../../release-notes/1.7.0.en.md). |
| 10 | `1.8.0` | Independent proof checking, semantic security diffs, signed deployment bundles, explainable decision traces, and opt-in Wasm; see [release notes](../../release-notes/1.8.0.en.md). |

The published sequence skips `1.1.3`–`1.1.4`, `1.2.0`–`1.2.4`,
`1.2.18`–`1.2.20`, `1.2.30`, and `1.3.2`–`1.3.4`; these are not stable
published GitHub releases. Notes for planned or unreleased versions do not
change this sequence. The [complete GitHub release list](https://github.com/sf1976/zelyra/releases)
contains the individual published artifacts.

### Stable feature scope in 1.8.0

- **Language and type system:** typed functions, immutable bindings, generic records and enums, payload-carrying enums, named function values (`&name`), exhaustive `match` checking, exact decimal arithmetic, temporal types, contracts (`requires`, `ensures`), and declared capabilities.
- **Language and runtime:** value-producing `if`, record updates, typed lambdas and pipelines, match guards, tuples, nominal Id aliases, execution step limits, local text-PDF rendering, and transactional PDF mail attachments.
- **Databases and CRUD:** typed parameterized SQL, relational joins, tenant isolation, foreign keys, validations, lifecycle guards, transactional master-detail forms, and controlled schema changes. Tested database paths are defined in the [database matrix](../../database-support.en.md).
- **Business processes:** declarative state machines and workflows, roles and four-eyes rules, currency-safe values, ledger, and bitemporal audit data.
- **Verification and privacy:** `zelyra test`, LSP, `zelyra verify`, the six evidence classes, privacy and authorization analysis, and the independent `zelyra-proof-check` checker.
- **Deployment and Studio:** reproducible source bundles with SBOM and attestation, `zelyra diff-verify`, explainable decision traces, local Zelyra Studio, and opt-in Wasm without host capabilities.
- **Execution:** The AST interpreter remains the default. MIR and bytecode are opt-in; bytecode becomes the default only after full parity and measured benefit are demonstrated for the release scope.

### 1.9.0 development status

The 1.9.0 work is unreleased. Its current scope includes formal semantics,
bounded SMT preconditions, resilience, reviewed additive schema changes, and
Studio improvements. Open limits and approval gates are documented in the
[1.9 supplement](release-1.9.0.md), the [release notes](../../release-notes/1.9.0.en.md),
and the [roadmap](../../ROADMAP.md).

Additional installation, database, mail, and operations limits are described
in the [Studio guide](../../studio.en.md), the [mail guide](../../mail.en.md),
and the database matrix linked above.

### Development status and agreed architecture

The latest stable release is **1.8.0**; the **1.9.0** work branch is not approved for release. The [Zelyra roadmap](../../ROADMAP.md) is the source of truth for ongoing progress.

- **Resident schedules and integrated scheduler (✅ Implemented):** Commands and five-field numeric schedules (`schedule <name> { cron: "..."; timezone: "..."; command: ... }`) are declared directly in Zelyra source code. For instance, a weekly run at noon on Saturday uses `cron: "0 12 * * 6"` and `timezone: "Europe/Berlin"`. The built-in resident scheduler runs automatically within the active Zelyra service (`zelyra service` or `zelyra serve`). At each minute boundary, it evaluates pending schedules and enqueues jobs transactionally into the MariaDB outbox. A serial lease worker (`zelyra schedule jobs`) processes pending tasks with lease renewals and bounded retries. Manual host `crontab -e` configuration is **not required** for regular operation. The `zelyra schedule export` command serves only as an optional preview or export for external third-party systems; Zelyra never silently touches external crontabs.
- **Operating system services (✅ Implemented):** `zelyra service install --port <port>` configures a systemd user service on an explicitly selected fixed port. `zelyra service status`, `restart`, `change --port <port>`, and `remove` manage its lifecycle with atomic rollback on failure.
- **Canonical project structure and vertical slices (✅ Implemented):** `--layout standard` enforces a structured layout (`schema/`, `domain/`, `routes/`, static `public/`). `strict_architecture = true` validates architectural boundaries (`E-ARCH-001`), and `zelyra migrate-layout --check` provides deterministic layout migration previews.
- **Extensible CRUD and TableView pages (✅ Implemented):** Generated create and edit pages provide compiler-checked extension points (`crud.view.create`, `crud.view.edit`), while table views support field help and row actions.
- **Tenant isolation and composite foreign keys (✅ Implemented):** `table ... scoped by tenant_id: TenantId` enforces multi-tenant boundaries at the database level using composite foreign keys. `unique within tenant` prevents numbering sequence clashes per tenant.
- **Table invariants and validation rules (✅ Implemented):** Typed table invariants (`validate`) are evaluated before database writes in forms and CRUD.
- **Lifecycle guards and master-detail CRUD with multiple child collections (✅ Implemented):** Mutation guards for `edit` and `delete` (`guard`), transactional forms for multiple 1:N child collections (`has_many`) with server-side aggregates, and tenant validation for APIs from verified sessions.
- **Generated `.env` files:** Supported project templates include commented optional configuration examples alongside active values. Comment lines are documentation only and are never executed as shell scripts or Docker commands. Keep credentials in the protected local `.env`, never in Git or source code.
- **Database development:** Zelyra projects describe schema declaratively with Zelyra tables. `zelyra db plan`, `apply`, and `history` are the primary tools; Laravel migration files are not a runtime requirement. The former experimental Laravel migrator was removed from the Zelyra product.
- **Current 1.9.0 development:** Optional SMT interface, verified resilience paths, phased additive migrations, and local Studio/observability additions. See the [supplement and its limits](release-1.9.0.md); planned or ongoing reviews do not imply approval.

### Schedules and outbox in operations

In Zelyra projects, the system idempotently ensures all required outbox and scheduler tables during setup. The resident scheduler starts automatically whenever the project runs under its service (`zelyra service`) or `zelyra serve`.

The following commands are available for inspection and management:

~~~bash
zelyra check main.zyl
zelyra task list main.zyl
zelyra schedule list main.zyl
zelyra schedule jobs main.zyl
zelyra schedule status main.zyl
~~~

A manual host crontab entry (`crontab -e`) is not required for Zelyra operation. If an external monitoring system or third-party server scheduler needs to trigger declared commands, you can generate an exportable preview with:

~~~bash
zelyra schedule export main.zyl --format cron --output deploy/zelyra.cron
~~~

`zelyra schedule export` does not overwrite existing files or modify the host crontab. See the [environment reference](https://github.com/sf1976/zelyra/blob/main/docs/env.en.md) for supported variables, and refer to [Chapter 28](technical-reference.md#28-systemd-services-scheduler-and-jobs) for the complete scheduler and task architecture.

## Status marks

- ✅ **Implemented and verified:** present in the documented scope and supported by the cited sources.
- 🧪 **Experimental:** present, but early or constrained.
- 🗺️ **Planned:** part of the language vision, not yet reliably available.
- ❌ **Currently unavailable:** not present in the current CLI.

## Table of Contents

### Learning Zelyra – The Textbook

- **[PART I – UNDERSTANDING ZELYRA AND PROGRAMMING](textbook-foundations.md#part-i-understanding-zelyra-and-programming)**
  - [Chapter 1: Welcome to Zelyra](textbook-foundations.md#chapter-1-welcome-to-zelyra)
  - [Chapter 2: How a Program Works](textbook-foundations.md#chapter-2-how-a-program-works)
  - [Chapter 3: Installing and Setting Up Zelyra](textbook-foundations.md#chapter-3-installing-and-setting-up-zelyra)
  - [Chapter 4: The First Zelyra Project](textbook-foundations.md#chapter-4-the-first-zelyra-project)
- **[PART II – LANGUAGE FUNDAMENTALS](textbook-foundations.md#part-ii-language-fundamentals)**
  - [Chapter 5: Values and Data Types](textbook-foundations.md#chapter-5-values-and-data-types)
  - [Chapter 6: Variables and Immutability](textbook-foundations.md#chapter-6-variables-and-immutability)
  - [Chapter 7: Operators and Expressions](textbook-foundations.md#chapter-7-operators-and-expressions)
  - [Chapter 8: Input and Output](textbook-foundations.md#chapter-8-input-and-output)
  - [Chapter 9: Decisions with Conditions](textbook-foundations.md#chapter-9-decisions-with-conditions)
  - [Chapter 10: Repetition and Loops](textbook-foundations.md#chapter-10-repetition-and-loops)
- **[PART III – STRUCTURING PROGRAMS](textbook-foundations.md#part-iii-structuring-programs)**
  - [Chapter 11: Functions and Procedures](textbook-foundations.md#chapter-11-functions-and-procedures)
  - [Chapter 12: Contracts and Preconditions (Design by Contract)](textbook-foundations.md#chapter-12-contracts-and-preconditions-design-by-contract)
  - [Chapter 13: Collections, Lists, and Dictionaries (Arrays & Maps)](textbook-foundations.md#chapter-13-collections-lists-and-dictionaries-arrays-maps)
  - [Chapter 14: Creating Custom Data Types (Records & Tables)](textbook-foundations.md#chapter-14-creating-custom-data-types-records-tables)
  - [Chapter 15: Modules and Code Organization](textbook-foundations.md#chapter-15-modules-and-code-organization)
- **[PART IV – SAFETY AND ERROR HANDLING](textbook-foundations.md#part-iv-safety-and-error-handling)**
  - [Chapter 16: Error Types and Their Causes](textbook-foundations.md#chapter-16-error-types-and-their-causes)
  - [Chapter 17: Errors as Values – The Result Pattern](textbook-foundations.md#chapter-17-errors-as-values-the-result-pattern)
  - [Chapter 18: Nothingness Does Not Exist – Working Safely with Option](textbook-foundations.md#chapter-18-nothingness-does-not-exist-working-safely-with-option)
  - [Chapter 19: Testing and Quality Assurance](textbook-foundations.md#chapter-19-testing-and-quality-assurance)
- **[PART V – PRACTICAL DATA PROCESSING](textbook-foundations.md#part-v-practical-data-processing)**
  - [Chapter 20: Working with Files](textbook-foundations.md#chapter-20-working-with-files)
  - [Chapter 21: Date, Time, Randomness, and Structured Data](textbook-foundations.md#chapter-21-date-time-randomness-and-structured-data)
  - [Chapter 22: Concurrency and Background Tasks](textbook-foundations.md#chapter-22-concurrency-and-background-tasks)
- **[PART VI – DATABASES WITH ZELYRA](textbook-applications.md#part-vi-databases-with-zelyra)**
  - [Chapter 23: Why Zelyra Understands Databases Directly](textbook-applications.md#chapter-23-why-zelyra-understands-databases-directly)
  - [Chapter 24: Defining Tables and Data Modeling](textbook-applications.md#chapter-24-defining-tables-and-data-modeling)
  - [Chapter 25: Querying and Modifying Data](textbook-applications.md#chapter-25-querying-and-modifying-data)
- **[PART VII – WEB APPLICATIONS AND FORMS](textbook-applications.md#part-vii-web-applications-and-forms)**
  - [Chapter 26: Rendering Web Pages](textbook-applications.md#chapter-26-rendering-web-pages)
  - [Chapter 27: Forms and User Inputs](textbook-applications.md#chapter-27-forms-and-user-inputs)
  - [Chapter 28: The Complete CRUD Pattern](textbook-applications.md#chapter-28-the-complete-crud-pattern)
  - [Chapter 29: Users, Passwords, and Sessions](textbook-applications.md#chapter-29-users-passwords-and-sessions)
  - [Chapter 30: APIs and Data Exchange](textbook-applications.md#chapter-30-apis-and-data-exchange)
- **[PART VIII – THE DISTINCTIVE FEATURES OF ZELYRA](textbook-applications.md#part-viii-the-distinctive-features-of-zelyra)**
  - [Chapter 31: Readability as the Highest Priority](textbook-applications.md#chapter-31-readability-as-the-highest-priority)
  - [Chapter 32: AI-Nativity – Why Zelyra Is Built for AI Assistants](textbook-applications.md#chapter-32-ai-nativity-why-zelyra-is-built-for-ai-assistants)
  - [Chapter 33: Safety through Capabilities](textbook-applications.md#chapter-33-safety-through-capabilities)
  - [Chapter 34: Zelyra in Comparison](textbook-applications.md#chapter-34-zelyra-in-comparison)
- **[PART IX – FROM DESIGN TO FINISHED APPLICATION](textbook-applications.md#part-ix-from-design-to-finished-application)**
  - [Chapter 35: Planning Software – From Idea to Design](textbook-applications.md#chapter-35-planning-software-from-idea-to-design)
  - [Chapter 36: Architecture and Clean Code Structure](textbook-applications.md#chapter-36-architecture-and-clean-code-structure)
  - [Chapter 37: Configuration and Environment Variables](textbook-applications.md#chapter-37-configuration-and-environment-variables)
  - [Chapter 38: Debugging and Optimization](textbook-applications.md#chapter-38-debugging-and-optimization)
  - [Chapter 39: Deployment and Operations](textbook-applications.md#chapter-39-deployment-and-operations)
- **[PART X – CAPSTONE PROJECT AND LOOKING AHEAD](textbook-applications.md#part-x-capstone-project-and-looking-ahead)**
  - [Chapter 40: The Grand Capstone Project: Complete Task Management](textbook-applications.md#chapter-40-the-grand-capstone-project-complete-task-management)
  - [Chapter 41: Functionality and safe operation](textbook-applications.md#chapter-41-functionality-and-safe-operation)
  - [Chapter 42: Your Journey as a Zelyra Developer](textbook-applications.md#chapter-42-your-journey-as-a-zelyra-developer)
  - [Chapter 43: Working with Zelyra Studio](textbook-applications.md#chapter-43-working-with-zelyra-studio)

### Technical Reference Manual

- [1. What makes Zelyra different](technical-reference.md#1-what-makes-zelyra-different)
- [2. Installation](technical-reference.md#2-installation)
- [3. Your first program](technical-reference.md#3-your-first-program)
- [4. Create a project and use the CLI](technical-reference.md#4-create-a-project-and-use-the-cli)
- [5. Variables, types, and functions](technical-reference.md#5-variables-types-and-functions)
- [6. Option, Result, and pattern matching](technical-reference.md#6-option-result-and-pattern-matching)
- [7. MariaDB and tables](technical-reference.md#7-mariadb-and-tables)
- [8. Inspecting and applying schemas](technical-reference.md#8-inspecting-and-applying-schemas)
- [9. Native SQL](technical-reference.md#9-native-sql)
- [10. Web pages](technical-reference.md#10-web-pages)
- [11. Forms](technical-reference.md#11-forms)
- [12. CRUD](technical-reference.md#12-crud)
- [13. Authentication and permissions](technical-reference.md#13-authentication-and-permissions)
- [14. Capabilities](technical-reference.md#14-capabilities)
- [15. Contracts and verification](technical-reference.md#15-contracts-and-verification)
- [16. Configuration and secrets](technical-reference.md#16-configuration-and-secrets)
- [17. Diagnostics and troubleshooting](technical-reference.md#17-diagnostics-and-troubleshooting)
- [18. Testing and contributing](technical-reference.md#18-testing-and-contributing)
- [19. What comes next](technical-reference.md#19-what-comes-next)
- [20. Zelyra compared with Rust](technical-reference.md#20-zelyra-compared-with-rust)
- [21. Positioning and current development status](technical-reference.md#21-positioning-and-current-development-status)
- [22. Support and technical evidence](technical-reference.md#22-support-and-technical-evidence)
- [23. AI-native development](technical-reference.md#23-ai-native-development)
- [24. Authoritative Sources and Compiler Verification (Source Authority)](technical-reference.md#24-authoritative-sources-and-compiler-verification-source-authority)

- [25. Application mail and SMTP](technical-reference.md#25-application-mail-and-smtp)
- [26. Tenant-scoped notifications](technical-reference.md#26-tenant-scoped-notifications)
- [27. Language, Runtime, and PDF Mail](technical-reference.md#27-language-runtime-and-pdf-mail)
- [28. Systemd Services, Scheduler, and Jobs](technical-reference.md#28-systemd-services-scheduler-and-jobs)
- [29. Canonical Project Layout and Vertical Slices](technical-reference.md#29-canonical-project-layout-and-vertical-slices)
- [30. Extensible CRUD and TableViews](technical-reference.md#30-extensible-crud-and-tableviews)
- [31. Dual-Tier Execution Pipeline: AST, MIR, and Bytecode VM](technical-reference.md#31-dual-tier-execution-pipeline-ast-mir-and-bytecode-vm)
- [32. Tenant Isolation and Composite Foreign Keys](technical-reference.md#32-tenant-isolation-and-composite-foreign-keys)
- [33. Table Invariants and Validation Rules](technical-reference.md#33-table-invariants-and-validation-rules)
- [34. Lifecycle Guards, Policies, and Master-Detail CRUD](technical-reference.md#34-lifecycle-guards-policies-and-master-detail-crud)
- [35. The Zelyra Ecosystem: Packages, Modules, and Settings](technical-reference.md#35-the-zelyra-ecosystem-packages-modules-and-settings)
- [36. CSS Design System and UI Styling for CRUD and TableViews](technical-reference.md#36-css-design-system-and-ui-styling-for-crud-and-tableviews)

### Appendices

- [Appendix A: Quickstart / Cheat Sheet (Syntax Cheat Sheet)](appendices.md#appendix-a-quickstart-cheat-sheet-syntax-cheat-sheet)
- [Appendix B: Complete Zelyra Diagnostic & Error Code Reference](appendices.md#appendix-b-complete-zelyra-diagnostic-error-code-reference)
- [Appendix C: Zelyra CLI Command Reference](appendices.md#appendix-c-zelyra-cli-command-reference)
- [Appendix D: Standard Library Overview](appendices.md#appendix-d-standard-library-overview-zelyra-103)
- [Appendix E: SQL Cheat Sheet for Zelyra Developers](appendices.md#appendix-e-sql-cheat-sheet-for-zelyra-developers)
- [Appendix F: HTML and Web Reference in Zelyra](appendices.md#appendix-f-html-and-web-reference-in-zelyra)
- [Appendix G: Glossary of Technical Terms](appendices.md#appendix-g-glossary-of-technical-terms)
- [Appendix H: Solutions to Chapter Exercises](appendices.md#appendix-h-solutions-to-chapter-exercises)
- [Appendix I: Frequently Asked Questions (FAQ)](appendices.md#appendix-i-frequently-asked-questions-faq)
- [Appendix J: Next Resources and Community](appendices.md#appendix-j-next-resources-and-community)
- [Appendix K: The Zelyra Cookbook (Practical Recipes)](appendices.md#appendix-k-the-zelyra-cookbook-practical-recipes)
