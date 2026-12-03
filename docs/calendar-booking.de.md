# Beispiel für native Kalenderbuchungen (unveröffentlichter Zweig 1.9.7)

Diese Anleitung beschreibt `examples/native_calendar_booking.zyl`. Das
ausführbare, typisierte Beispiel verbindet die vorhandenen Kalenderbausteine
zu einem Reservierungsablauf. Es ist noch keine allgemeine Kalender-API und
noch nicht Bestandteil eines stabilen Releases.

## Was das Beispiel zeigt

- Explizite mandantengebundene Tabellen `booking_rooms`, `booking_windows` und
  `booking_events`. Das Beispiel erzeugt kein verborgenes Schema.
- Eine Buchung benötigt ein aktiviertes UTC-Zeitfenster, das den angefragten
  Zeitraum vollständig enthält. Jedes Ereignis belegt eine Einheit der
  persistierten positiven Raumkapazität.
- `calendar_reserve_lock_intervals` sperrt den mandanteneigenen Raum und
  überschneidende Ereignisse. Konfliktprüfung, Idempotenzsuche,
  Kapazitätsprüfung und Einfügen laufen in derselben Transaktion. PostgreSQL
  verwendet `READ COMMITTED`.
- Der Anfrage-Schlüssel wird als SHA-256-Hash gespeichert, unterscheidet
  Groß-/Kleinschreibung und ist auf 1–128 Zeichen begrenzt. Ein Payload-Hash
  bindet ihn an Raum, UTC-Zeitraum und angeforderte Kapazitätseinheiten. Derselbe Schlüssel mit derselben Anfrage
  liefert erneut dieselbe ID; abweichende Eingaben werden abgelehnt. Ein Retry
  einer stornierten Buchung liefert ihre ursprüngliche ID und aktiviert sie
  nicht erneut.
- `reserve_then_rollback` zeigt, dass ein Geschäftsfehler in einer äußeren
  Transaktion auch Buchung und Idempotenzeintrag zurückrollt.
- `cancel_booking` sperrt eine mandanteneigene Buchung, wechselt `Confirmed`
  innerhalb einer Transaktion zu `Cancelled` und liefert bei einer
  wiederholten Stornierung `false`. Ein fremder Mandant oder eine fehlende
  authentifizierte Sitzung wird abgewiesen. Die Betreiberaufgabe `cancel`
  akzeptiert `[tenant_id, booking_id]` in einer Wegwerf-Demodatenbank.
- `reschedule_booking` verschiebt eine bestätigte Buchung innerhalb derselben
  Ressource. Die Funktion sperrt erst die Ressource und dann überlappende
  Termine, prüft Verfügbarkeit und Kapazität erneut und ändert den Termin in
  einer Transaktion. Dieselbe Zielzeit liefert bei Wiederholung `false`; ein
  Ressourcenwechsel und Umbuchungsbenachrichtigungen sind nicht umgesetzt. Die
  Betreiberaufgabe `reschedule` akzeptiert
  `[tenant_id, booking_id, start_millis, end_millis]`.
- `reserve_booking` speichert ein positives `units`-Gewicht je Termin und
  prüft die Summe überlappender Gewichte gegen die Raumkapazität. Eine
  Umbuchung innerhalb derselben Ressource behält dieses Gewicht und
  berücksichtigt es bei der Zielprüfung.
- Mandantenabfragen und die Bindung an den Mandanten einer API-Sitzung werden
  zur Laufzeit geprüft. Der Live-Abnahmetest prüft parallele Anfragen auf den
  letzten Platz, Mandantenisolation, Wiederholungen, Stornierung, gewichtete
  Kapazitätskonflikte, Umbuchung und Rollback mit MariaDB und PostgreSQL.

Alle Pfade, die Buchungen anlegen, müssen dieselbe Ressourcensperre verwenden.
Direkte SQL-Schreibzugriffe außerhalb dieser Anwendung nehmen nicht an dieser
Koordination teil. Das Demo besitzt weder Authentifizierung noch HTTP-Endpunkt
und darf nur mit einer Wegwerfdatenbank verwendet werden.

## Mit einer Wegwerfdatenbank ausführen

Verwende eine neue, leere Datenbank, die dir gehört. Diese Befehle dürfen nie
auf Produktionsdaten zeigen. Die Datenbank wird über die bereits vorhandene
CLI-Einstellung `ZELYRA_DATABASE_MAIN_URL` konfiguriert; für PostgreSQL ist die
dokumentierte PostgreSQL-Engineoption zu setzen. Das Beispiel führt keine neue
Umgebungsvariable ein. Kopiere das Beispiel in ein Projektverzeichnis und
aktiviere die benötigten Effekte in der danebenliegenden `zelyra.toml`:

```sh
cargo build --locked -p zelyra-cli
mkdir -p /tmp/zelyra-calendar-demo
cp examples/native_calendar_booking.zyl /tmp/zelyra-calendar-demo/main.zyl
```

```toml
[capabilities]
database = true
email = true
```

Speichere diese TOML-Datei als `/tmp/zelyra-calendar-demo/zelyra.toml`. Danach:

```sh
export ZELYRA_DATABASE_MAIN_URL='mariadb://USER:PASSWORD@127.0.0.1:3306/EMPTY_DEMO_DB'
./target/debug/zelyra check /tmp/zelyra-calendar-demo/main.zyl
./target/debug/zelyra db plan /tmp/zelyra-calendar-demo/main.zyl
```

Prüfe den Plan für diese leere Demodatenbank. Wende ihn danach über den
regulären Freigabeablauf für Migrationen an:

```sh
./target/debug/zelyra db apply /tmp/zelyra-calendar-demo/main.zyl
```

Eine riskante Migrationsprüfung darf nicht umgangen werden. Die folgenden
Befehle legen den synthetischen Mandanten `7`, Raum `11` und ein vierstündiges
UTC-Zeitfenster am 01.01.2024 an. Doppelte Raum-IDs werden abgelehnt; führe die
Befehle nur einmal in der Wegwerfdatenbank aus.

Die Reservierung reiht eine Bestätigungsmail an die angegebene Adresse in
derselben Transaktion ein. Das Beispiel verwendet die reservierte `.test`-
Domain. Für den SMTP-Versand sind serverseitige Mail-Einstellungen und ein
ausdrücklich gestarteter Outbox-Worker erforderlich.

```sh
./target/debug/zelyra task run /tmp/zelyra-calendar-demo/main.zyl prepare_demo --args '[7,11]'
./target/debug/zelyra task run /tmp/zelyra-calendar-demo/main.zyl reserve --args '[7,11,1704067200000,1704070800000,"demo-request","customer@example.test",1]'
./target/debug/zelyra task run /tmp/zelyra-calendar-demo/main.zyl reserve --args '[7,11,1704067200000,1704070800000,"demo-request","customer@example.test",1]'
./target/debug/zelyra task run /tmp/zelyra-calendar-demo/main.zyl occupied --args '[7,11,1704067200000,1704070800000]'
# Verwende die Buchungs-ID aus reserve, um den Termin um eine Stunde zu verschieben:
./target/debug/zelyra task run /tmp/zelyra-calendar-demo/main.zyl reschedule --args '[7,BOOKING_ID,1704070800000,1704074400000]'
# Verwende dieselbe Buchungs-ID zum Stornieren:
./target/debug/zelyra task run /tmp/zelyra-calendar-demo/main.zyl cancel --args '[7,BOOKING_ID]'
```

Das letzte Argument ist die angeforderte Anzahl Kapazitätseinheiten; das Beispiel fordert eine an.
Beide `reserve`-Aufrufe geben dieselbe Buchungs-ID aus. Ein geänderter
Zeitraum mit demselben Schlüssel erzeugt einen Fehler; ein anderer Schlüssel
bei vollem Raum einen Kapazitätsfehler. Zeitstempel in den CLI-Argumenten sind
Unix-Epoch-Millisekunden. Die Demo-Betreiberbefehle akzeptieren primitive
JSON-Zahlen und konvertieren sie ausdrücklich in die nominalen Typen
`TenantId`, `Id` und `Timestamp`. Anwendungsfunktionen behalten diese
nominalen Typen bei; bei HTTP muss die Mandantenidentität aus der verifizierten
Sitzung stammen.

## Grenzen

Der zustandsbehaftete Datenbank-Reservierungspfad wird mit der normalen
AST-Runtime und echten MariaDB-/PostgreSQL-Treibern geprüft. Die deterministischen
Datum-, Uhrzeit-, Dauer-, Zeitstempel-, Freifenster-, Kapazitäts-, Wochenfenster-
und iCalendar-Helfer werden mit AST, MIR und Bytecode geprüft. Das ist keine
Aussage, dass Datenbankeffekte auf MIR oder Bytecode laufen.

Dieses Paket ist weiterhin teilweise umgesetzt. Eine erfolgreiche Buchung reiht
eine Bestätigungsmail in derselben Transaktion ein; ein Idempotenz-Retry erzeugt
keine zweite Mail, und Rollback entfernt sie. Eine Stornierung ändert den
Buchungsstatus, versendet aber keine Mail. Die Umbuchung innerhalb derselben
Ressource prüft Kapazität und Verfügbarkeit transaktional, versendet aber keine
Benachrichtigung. Storno-/Erinnerungsmails und ihre Vorlagen sind nicht
umgesetzt. Außerdem fehlen persistente Wochenwiederholungen und Datums-Ausnahmen,
Umbuchungen auf andere Ressourcen, native Kalenderansichten,
öffentliche Buchungs-/Verwaltungs-Tokens und die Synchronisierung mit externen
Anbietern. Diese Punkte bleiben zusammen mit
breiter Browser- und Upgrade-Abnahme Release-Gates.
