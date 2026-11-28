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
simulieren Prozessabbruch vor Commit.

# Dauerhafte Outbox-Zustellung

`zelyra_database::outbox` unterstützt MariaDB und PostgreSQL. Die interne
Tabelle wird ausdrücklich mit `ensure_outbox(database_url)` eingerichtet.
`enqueue_postgres_event` fügt ein validiertes Ereignis einer
`DecisionTransaction` hinzu, damit PostgreSQL-Fachänderung und Ereignis
gemeinsam committen oder zurückrollen. MariaDB-Aufrufer können
`enqueue_mariadb_event` mit der bisherigen MariaDB-Transaktions-API verwenden.
Das backendneutrale `enqueue_event_once` unterstützt stabile Ereignis-IDs und
weist eine Wiederverwendung derselben ID mit anderen Daten ab.

`run_outbox_once` und `run_outbox_once_for_project` verarbeiten auf ausdrücklichen
Aufruf höchstens ein Ereignis. Claims verwenden Zeilensperren und begrenzte
Leases; ein fehlgeschlagener Handler wird mit gedeckeltem Backoff erneut
aufgerufen, nach dem Versuchslimit als ausgeschöpft markiert und kann nach
ausdrücklicher Betreiberaktion wieder freigegeben werden. Die Zustellung erfolgt
mindestens einmal; Handler müssen deshalb idempotent bleiben.
`inspect_outbox_page` gibt begrenzte Metadaten ohne gespeicherte Nutzdaten aus.
Die MariaDB- und PostgreSQL-Integrationstests decken atomaren Commit/Rollback,
Wiederholungen, parallele oder abgestürzte Worker, Wiederaufnahme nach
Lease-Ablauf und gefilterte Zeitplanmetadaten ab.
