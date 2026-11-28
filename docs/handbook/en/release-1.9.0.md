# Zelyra Handbook Supplement: 1.9.0 Development Status

> **Status:** This supplement describes the `release/v1.9.0` work branch. The latest published stable release is `1.8.0`. Treat the 1.9 features below as unreleased until the release and tag exist. The language compatibility line remains `0.1`.

This supplement extends the historical foundations and reference chapters with the current operational, security, and Studio work. Binding limits and outstanding evidence are recorded in the [1.9 implementation plan](../../release-plans/1.9.0.en.md) and the [roadmap](../../ROADMAP.md).

## Optional SMT precondition checking

`zelyra verify` can send a bounded `requires` fragment to an explicitly selected SMT-LIB 2.6 solver:

```sh
zelyra verify main.zyl \
  --smt-solver z3 \
  --smt-solver-arg -in \
  --smt-solver-version 4.13 \
  --smt-timeout-ms 1000 \
  --json
```

Without `--smt-solver`, Zelyra starts no solver. The supported fragment covers Boolean parameters, comparisons over `Int`/`UInt` parameters, and Boolean connectives. SAT and UNSAT rely on the solver response and are reported as `ASSUMED`, not as independently checked proofs. UNKNOWN, timeout, solver errors, malformed output, and unsupported syntax remain `UNVERIFIED`. This result proves neither function-body correctness nor postconditions. See [core semantics and the SMT fragment](../../formal-core-semantics.en.md) for the exact scope.

## Idempotency and transactional Outbox/Inbox

An explicit Inbox event key prevents a duplicate local mutation when delivery is repeated. The receipt and local handler mutation are stored in one MariaDB or PostgreSQL transaction. The guarantee is at-least-once delivery with idempotent processing, not exactly-once execution of arbitrary external effects.

The Outbox enqueues events with the database change that caused them. An explicitly started worker uses declared handler mappings and renewable leases:

```sh
zelyra outbox setup main.zyl
zelyra outbox list main.zyl --limit 50 --format json
zelyra outbox run main.zyl \
  --handler invoice.created=send_invoice \
  --once
```

Requeueing exhausted events is an explicit operator action. An external recipient may see an action again after lease expiry, so handlers must be idempotent. See the [Outbox guide](../../outbox.en.md) and [resilience contract](../../resilience.en.md).

## Phased zero-downtime migrations

Planning is read-only. After reviewing prerequisites, plan id, backup, and operator limits, apply each phase separately:

```sh
zelyra db plan main.zyl --zero-downtime --format json
zelyra db apply main.zyl --zero-downtime \
  --phase expand --plan-id sha256:<plan-id>
zelyra db apply main.zyl --zero-downtime \
  --phase backfill --plan-id sha256:<plan-id>
zelyra db apply main.zyl --zero-downtime \
  --phase contract --plan-id sha256:<plan-id> --confirm-contract
```

The 1.9.0 implementation supports only new tables, nullable columns, and required new columns with simple SQL literal defaults. A backfill processes at most 100 batches of 500 rows per invocation; progress and data changes commit together and resume under the same plan id. `contract` checks for NULL values first. Expression defaults, key/index changes, drops, renames, and unrecognized changes fail closed. Row count, lock duration, and compatibility with deployed application versions are neither measured nor automatically guaranteed. Production migrations still require backups, maintenance planning, application-version review, and a tested recovery path.

## Offline verification of installed package dependencies

```sh
zelyra package lock --check
zelyra package verify --dependencies
```

The second command checks installed source checksums, stored Ed25519 signatures, and explicitly trusted publishers without contacting a registry. Older provenance entries without stored signatures fail closed. The original `.zpkg` download is not retained, so its container hash cannot be recomputed offline. Verification authenticates the source checksum and package identity; it does not rehash a retained download container. See the [package guide](../../packages.en.md) for trust and storage boundaries.

## Local metrics without telemetry

The local Prometheus endpoint `/__zelyra/metrics` is disabled by default. Only the process variable `ZELYRA_METRICS=loopback` enables it; a project `.env` is not loaded for this setting and any other set value stops startup. The endpoint checks the TCP peer address and emits fixed aggregate counters without URLs, request bodies, identities, or business records. A local reverse proxy can forward public requests as loopback and must explicitly block this path or keep it local. The endpoint sends no data to a provider. The static CI check blocks known telemetry SDKs and exporter markers, but cannot semantically assess arbitrary application networking. See the [observability contract](../../observability.en.md).

## Zelyra Studio: business-model explorer

The new local explorer presents compiler declarations for tables and columns, privacy classifications, state transitions, required roles, four-eyes boundaries, workflow timers, and capability names. It is read-only and loads no database rows. SQL defaults, values from `@secret`/`@pii` fields, guard text, and hook function bodies are omitted. If project analysis fails or is incomplete, the explorer does not claim completeness. It does not assess whether runtime data was changed outside the compiler.

## Proof and execution boundaries

The bilingual core semantics v1 describes evaluation order, short-circuit operators, numeric ranges, errors, contracts, early return, capabilities, and bounded transaction atomicity. It is not a machine-checked equivalence proof and does not cover the complete language or host environment. The external security review and independent checks of formal proof artifacts remain separate release gates.

AST remains the default execution path. Bytecode is not the default until full parity and measured benefit are demonstrated for the relevant scope. Switching to bytecode is explicit, and unsupported functions may be rejected. A passing test on one backend does not prove parity across all backends.

## Release status

A 1.9 candidate is released only after mandatory CI, database, security, reproducibility, benchmark, translation, and upgrade gates pass. This supplement alone is neither approval nor evidence that outstanding external reviews have happened. See the [1.9.0 release plan](../../release-plans/1.9.0.en.md) for the current status.
