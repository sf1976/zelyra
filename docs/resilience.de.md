# Idempotente Inbox-Verarbeitung

`zelyra_database::inbox` stellt eine Inbox für MariaDB und PostgreSQL bereit.
Die Tabelle wird ausdrücklich mit `ensure_inbox(database_url)` eingerichtet.
`process_event_once` legt den Beleg für `(consumer_key, event_id)` und die
lokale Mutation in einer gemeinsamen Decision-Transaction an:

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

`Processed` bedeutet, dass der Handler innerhalb der Transaktion ausgeführt und
committet wurde. `Duplicate` bedeutet, dass ein vorhandener Beleg den Handler
übersprungen hat. Ein Handlerfehler rollt Inbox-Beleg und lokale Änderungen
gemeinsam zurück. Schlüssel sind begrenzte ASCII-IDs; Nutzdaten werden in der
Inbox nicht gespeichert.

Das ergibt at-least-once Zustellung mit idempotenter lokaler Verarbeitung, keine
exakt-einmaligen externen Seiteneffekte. E-Mail, HTTP-Aufrufe und andere fremde
Systeme benötigen eigene Idempotenzschlüssel oder eine Outbox. Die Inbox-Tests
simulieren Prozessabbruch vor Commit. Der aktuelle Outbox-Worker bleibt
MariaDB-spezifisch; PostgreSQL-Outbox-Parität und Crash-/Lease-Fault-Injection
für den Worker bleiben offene 1.9-Arbeit.
