# Beispiel für native Kalenderbuchungen (unveröffentlichter Zweig 1.9.7)

Diese Anleitung beschreibt `examples/native_calendar_booking.zyl`. Das
ausführbare, typisierte Beispiel verbindet die vorhandenen Kalenderbausteine
zu einem Reservierungsablauf. Es ist noch keine allgemeine Kalender-API und
noch nicht Bestandteil eines stabilen Releases.

## Was das Beispiel zeigt

- Explizite mandantengebundene Tabellen für Räume, UTC-Zeitfenster,
  Wochenregeln, Datums-Ausnahmen, Ausnahmefenster und Buchungen. Das Beispiel
  erzeugt kein verborgenes Schema.
- Ein Raum speichert `time_zone` als IANA-Zeitzone und eine explizite
  `dst_policy`: `reject`, `earlier`, `later` oder `next_valid`.
  `booking_weekly_rules` speichert ISO-Wochentage 1–7 und lokale Zeitfenster,
  die am selben lokalen Tag enden müssen.
- `booking_date_exceptions` ersetzt für ein lokales Datum den Wochenplan.
  `closed = true` schließt den wiederkehrenden Tag. Bei `closed = false`
  ersetzen die untergeordneten `booking_date_exception_windows` den Plan; ein
  Datum darf mehrere Fenster enthalten. Buchungs- und Umbuchungstransaktionen
  expandieren diese Regeln mit der Zeitzone und DST-Strategie des Raums.
  Vorhandene `booking_windows` bleiben zusätzliche explizite UTC-Fenster. Über
  1.000 Wochenregeln, 366 Datums-Ausnahmen, 100.000 Ausnahmezeilen oder 1.000
  manuelle Fenster führen zu einem Fehler; doppelte Ausnahmen für einen
  lokalen Tag werden abgewiesen.
- Eine Buchung braucht ein aktiviertes UTC- oder erweitertes lokales Fenster,
  das den Zeitraum vollständig enthält. Jedes Ereignis speichert positive
  `units`; deren Summe darf die persistierte Raumkapazität nicht überschreiten.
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
- `queue_booking_reminders` sperrt bis zu 100 bestätigte Buchungen eines
  Mandanten im UTC-Zeitbereich und reiht je Buchung genau eine generische Mail
  ein. Parallele oder wiederholte Läufe erzeugen keine Duplikate. Die Aufgabe
  `remind` akzeptiert `[tenant_id, from_millis, until_millis]`; ein externer
  Scheduler muss sie aufrufen.
- `reschedule_booking` verschiebt eine bestätigte Buchung auf einen Zielraum
  und -zeitpunkt. Alte und neue Ressource werden in aufsteigender ID-Reihenfolge
  gesperrt; Verfügbarkeit und gewichtete Zielkapazität werden erneut geprüft.
  Ressource, Zeit und eine generische Aktualisierungs-Mail werden atomar
  gespeichert. Derselbe Zielzustand liefert bei Wiederholung `false` und reiht
  keine zweite Mail ein. Die Aufgabe `reschedule` akzeptiert
  `[tenant_id, booking_id, target_room_id, start_millis, end_millis]`.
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
clock = true
random = true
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
./target/debug/zelyra task run /tmp/zelyra-calendar-demo/main.zyl reschedule --args '[7,BOOKING_ID,11,1704070800000,1704074400000]'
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

Die Token-Funktionen des Beispiels binden ein aus zwei kryptografisch zufälligen
UUIDs erzeugtes Token an Mandant und Raum und speichern nur dessen SHA-256-Hash.
Es läuft nach 15 Minuten anhand der Serveruhr ab und kann widerrufen werden.
`reserve_with_booking_token` sperrt und verbraucht es atomar mit der Buchung;
eine fehlgeschlagene Buchung rollt den Verbrauch zurück. Der Token wird nach
der Reservierung erneut auf Ablauf geprüft, falls er während
des Wartens auf die Ressourcensperre abläuft; Buchung und Outbox werden dann
zurückgerollt. Ein erfolgreicher Token ist auch beim Retry nur einmal nutzbar.
`Clock` und `Random` müssen
ausdrücklich aktiviert sein. Die aufrufende Anwendung muss Ausgabe und Widerruf
mit Administratorrechten und Audit schützen. Die Funktionen setzen einen
serverseitig geprüften Mandanten voraus; sie sind keine öffentlichen Routen,
lösen keinen Mandanten aus ungeprüften Eingaben auf und bieten keine Tokens
für die Buchungsverwaltung.

Das Beispiel enthält `add_weekly_availability` und
`disable_weekly_availability` zum Anlegen und Deaktivieren von Wochenregeln.
Die Funktionen prüfen Eingaben und Mandanten-/Ressourcenbindung und verwenden
dieselbe Ressourcensperre wie Buchungen. Deaktivieren ist idempotent und lässt
bestehende Buchungen erhalten. Der Aufrufer muss Administratorrechte und Audit
durchsetzen; ein geschützter HTTP-Endpunkt oder Planeditor entsteht dadurch
nicht. `set_date_exception` ersetzt die Fenster eines lokalen Datums in einer
Transaktion: Eine leere Liste schließt den Tag, sonst ersetzen bis zu 1.000
nichtleere Zeitfenster die Wochenregel. Bestehende Buchungen bleiben erhalten;
auch hier muss der Aufrufer Rechteprüfung und Audit sicherstellen.
`clear_date_exception` entfernt die Ausnahme, sodass wieder die Wochenregeln
gelten. Eine Wiederholung liefert false; bestehende Buchungen bleiben erhalten.

Anwendungen können `queue_booking_reminders_with_message` mit Betreff und Text
aufrufen. Beide müssen nicht leer sein und sind auf 200 beziehungsweise 10.000
Zeichen begrenzt. Die Standardfunktion behält ihren generischen Text. Der
Aufrufer liefert den Text; ein Vorlageneditor oder Scheduler entsteht dadurch
nicht.

Die Idempotenz bindet neben Ressource, Zeitraum und Einheiten auch die
Kundenadresse. Zeilen aus früheren unveröffentlichten Versionen dieses
Beispiels verwenden einen anderen Anfrage-Hash; ihre Wiederholungen werden
abgewiesen. Bestehende Installationen benötigen eine Migration oder den alten
Handler; Hashes dürfen nicht ohne ursprüngliche Eingaben umgeschrieben werden.

Der zustandsbehaftete Datenbank-Reservierungspfad wird mit der normalen
AST-Runtime und echten MariaDB-/PostgreSQL-Treibern geprüft. Die deterministischen
Datum-, Uhrzeit-, Dauer-, Zeitstempel-, Freifenster-, Kapazitäts-, Wochenfenster-
und iCalendar-Helfer werden mit AST, MIR und Bytecode geprüft. Das ist keine
Aussage, dass Datenbankeffekte auf MIR oder Bytecode laufen.

Dieses Paket ist weiterhin teilweise umgesetzt. Eine erfolgreiche Buchung reiht
eine Bestätigungsmail in derselben Transaktion ein; ein Idempotenz-Retry erzeugt
keine zweite Mail, und Rollback entfernt sie. Stornierungen reihen nach dem
ersten Zustandswechsel eine Stornierungsmail ein. Umbuchungen zwischen
Ressourcen prüfen Kapazität und Verfügbarkeit atomar und senden eine generische
Aktualisierungs-Mail. Erinnerungen sind je Buchung idempotent, verwenden aber
einen generischen Text und benötigen einen externen Scheduler. Wochenregeln und
Datums-Ausnahmen werden im Beispiel persistiert und angewendet. Weiterhin fehlen
Verwaltungs-UI/API für Pläne, eigene Vorlagen, öffentliche Buchungs-/
Verwaltungs-Tokens und die Synchronisierung mit externen Anbietern. Die
Plattform bietet eine mandantenautorisierte native Kalenderansicht. Die offenen
Punkte bleiben zusammen mit breiter Browser- und Upgrade-Abnahme Release-Gates.
