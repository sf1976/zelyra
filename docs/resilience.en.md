# Idempotent Inbox processing

`zelyra_database::inbox` provides an inbox for MariaDB and PostgreSQL. Set up
its table explicitly with `ensure_inbox(database_url)`. `process_event_once`
creates the receipt for `(consumer_key, event_id)` and performs the local
mutation in the same decision transaction:

```rust,ignore
ensure_inbox(database_url)?;
let outcome = process_event_once(database_url, "orders.v1", &event.id, |tx| {
    tx.execute(&Query {
        sql: "INSERT INTO processed_orders (event_id) VALUES (:event_id)".into(),
        params: vec![("event_id".into(), QueryValue::String(event.id.clone()))],
    })?;
    Ok(())
})?;
```

`Processed` means the handler ran and committed inside the transaction.
`Duplicate` means an existing receipt caused the handler to be skipped. A
handler error rolls back both the receipt and local writes. Keys are bounded
ASCII identifiers; payloads are not stored in the inbox.

This provides at-least-once delivery with idempotent local processing, not
exactly-once external side effects. Email, HTTP calls, and other external
systems need their own idempotency keys or an outbox. Inbox tests simulate a
process crash before commit.

# Durable Outbox delivery

`zelyra_database::outbox` supports MariaDB and PostgreSQL. Set up the internal
table explicitly with `ensure_outbox(database_url)`. `enqueue_postgres_event`
adds a validated event to a `DecisionTransaction` so a PostgreSQL business
mutation and its event commit or roll back together. MariaDB callers can use
`enqueue_mariadb_event` with the existing MariaDB transaction API. The
backend-neutral `enqueue_event_once` supports stable event IDs and rejects an
ID reused with different event data.

Call `run_outbox_once` or `run_outbox_once_for_project` explicitly to process
at most one event. Claims use row locks and bounded leases; a failed handler is
retried with capped backoff, eventually marked exhausted, and can be released
by an explicit operator action. Delivery is at least once, so handlers must
remain idempotent. `inspect_outbox_page` returns bounded metadata and omits the
stored payload. MariaDB and PostgreSQL integration coverage includes atomic
commit/rollback, retries, concurrent or crashed workers, expired lease
recovery, and schedule metadata filtering.
