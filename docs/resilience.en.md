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
process crash before commit. The current outbox worker remains
MariaDB-specific; PostgreSQL outbox parity and worker crash/lease fault
injection remain open 1.9 work.
