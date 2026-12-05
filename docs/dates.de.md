# Datum, Uhrzeit und UTC-Dauern

Stand: aktuelles stabiles Release Zelyra 1.0.4.
[English](dates.en.md)

```zelyra
issued: Date = date("2026-10-12")
match date_add_days_result(issued, 14) {
    Ok(due) => { print(due) }
    Err(reason) => { print(reason) }
}
```

Das Ergebnis ist `2026-10-26`. `date_days_between_result(start, end)` liefert
`end - start` in Kalendertagen. Negative Werte und Rückwärtsrechnung sind
zulässig. Der proleptische gregorianische Kalender unterstützt die Jahre
0001 bis 9999; 1900 und 2100 sind keine Schaltjahre, 2000 und 2400 dagegen
schon. Monat, Tag und Schaltjahr werden geprüft. Außerhalb des Bereichs liefern
die Rechenfunktionen `Err`; es gibt keine automatische Monatskorrektur.

## Monatsarithmetik im lokalen 1.9.6-Arbeitskandidaten

`date_add_months_result(date, months)` ergänzt Monate als Kalenderarithmetik.
Der Kalendertag wird auf den letzten gültigen Tag des Zielmonats begrenzt:
`2026-01-31` plus einen Monat ergibt `2026-02-28`; im Schaltjahr ergibt
`2024-01-31` plus einen Monat `2024-02-29`. Negative Monatsschritte sind
zulässig. Ungültige Eingaben und Ergebnisse außerhalb der Jahre 0001 bis 9999
liefern `Err`. Diese Funktion ist im lokalen 1.9.6-Kandidaten für native
Vertragsverlängerungen ergänzt; sie ist keine Aussage über das veröffentlichte
Release.

`Date` benutzt ausschließlich `YYYY-MM-DD`, `Time` ausschließlich `HH:MM:SS`
von `00:00:00` bis `23:59:59`. Constructoren `date`/`time` und JSON-Eingaben
prüfen diese Werte. Schaltsekunden, Zeitzonen, Sommerzeit und lokale
Uhrzeitumrechnung sind nicht implementiert. Kalender-Tagesrechnung ist von
UTC-Dauerrechnung getrennt.

## Lokale Uhrzeiten im 1.9.7-Arbeitsstand

Der unveröffentlichte Kalenderbaustein ergänzt
`resolve_local_datetime_result(date, time, zone, policy) -> Result<Timestamp,
String>`. `zone` ist ein unterstützter IANA-Zeitzonenname, zum Beispiel
`"Europe/Berlin"`; die Runtime-Zeitzone des Servers wird nie verwendet.
`"reject"` lehnt doppelte und nicht existierende Ortszeiten ab. Bei einer
doppelten Uhrzeit wählt `"earlier"` bzw. `"later"` den früheren bzw. späteren
UTC-Instant. `"next_valid"` rückt eine Uhrzeit in einer Sommerzeitlücke
minutenweise bis zur ersten gültigen lokalen Minute vor; trifft der Weg auf
eine doppelte Uhrzeit, liefert die Funktion einen Fehler. Ungültige IANA-Namen,
Strategien und Zeitwerte liefern ebenfalls `Err`. Das Ergebnis ist ein UTC-
Timestamp in Millisekunden. Der eingebaute Resolver ist ein Sprachbaustein,
noch kein vollständiges Kalender-, Wiederholungs- oder Buchungssystem und ist
vor Veröffentlichung der 1.9.7 noch keine stabile Release-Zusage.

Der Arbeitszweig 1.9.7 ergänzt außerdem
`calendar_free_windows_result(start, ende, belegt, puffer_vor,
puffer_nach) -> Result<Tuple<Timestamp, Timestamp>[], String>`. Die Funktion
nimmt ein nichtleeres halboffenes UTC-Suchintervall und höchstens 100.000
bereits ausgewählte belegte `(start, ende)`-Intervalle an. Nichtnegative
Puffer in Millisekunden erweitern die Belegungen; Ergebnisse werden begrenzt,
sortiert und zusammengeführt. Ungültige oder außerhalb des Zeitbereichs
liegende Intervalle sowie Pufferüberläufe ergeben `Err`. Die Funktion fragt
keine Datenbank ab und erzwingt keine Mandanten-, Ressourcen-, Rechte- oder
Statusfilter: Aufrufende müssen ausschließlich autorisierte Kalenderdaten
übergeben. Das ist ein gemeinsamer Verfügbarkeitsbaustein, noch keine
vollständige Kalenderabfrage oder Buchungsoperation.

Kalenderdeklarationen können belegte Intervalle außerdem sicher mit
`calendar_occupied_intervals("Appointments", tenant_id, resource_id, start,
ende) -> Tuple<Timestamp, Timestamp>[]` laden. Der Kalendername muss eine
literale, compilergeprüfte Bindung sein. Die Abfrage bindet immer die
Mandantenspalte der Ereignistabelle, Ressource, belegende Zustände und die
halboffene Zeitüberschneidung; alle Werte sind SQL-Parameter. Der Aufrufer
benötigt `Database(read)` oder eine passende tabellenbeschränkte Leseberechtigung.
In einer authentifizierten API muss `tenant_id` dem verifizierten
Session-Mandanten entsprechen. MariaDB/MySQL und PostgreSQL werden unterstützt;
SQLite wird abgewiesen. Die Abfrage liefert sortierte Ereignisintervalle und
lehnt Ergebnisse über 100.000 ab. Zusammen mit
`calendar_free_windows_result` berechnet sie gepufferte freie Zeitfenster.
Wochenpläne, Ausnahmen, Kapazität, atomare Buchungen und Browseransichten sind
noch nicht Teil dieser Abfrageoperation.

Für eine transaktionale Reservierungsprüfung gibt es außerdem
`calendar_reserve_lock_intervals("Appointments", tenant_id, resource_id,
start, ende)`. Das Builtin ist nur in einem aktiven `transaction { ... }`-
Block oder einer vom Aufrufer bereitgestellten aktiven Transaktion erlaubt.
Es sperrt zuerst die mandantengebundene Ressourcenzeile und liest anschließend
die überlappenden belegenden Termine mit einer aktuellen `FOR UPDATE`-Abfrage.
Die Sperre bleibt bis zum Ende derselben Transaktion bestehen. Dafür sind
Leserechte auf Kalender- und Ressourcentabelle sowie Schreibrecht auf die
Kalendertabelle erforderlich. In einer authentifizierten API muss der
Mandantenwert dem verifizierten Session-Mandanten entsprechen.

Das Builtin führt selbst keine Konfliktentscheidung und kein INSERT aus. Die
Anwendung muss Konflikte prüfen und den Termin in derselben Transaktion
einfügen, bevor sie endet. Es serialisiert Aufrufer, die dieselbe Ressource
über dieses Builtin reservieren. Bei PostgreSQL wird die Transaktion nur mit
`READ COMMITTED` akzeptiert, weil höhere Isolationsstufen einen veralteten
Snapshot für die anschließende Konfliktprüfung behalten können. Kapazitätsregeln,
Idempotenz und der vollständige Buchungsablauf bleiben separate Arbeiten.

`calendar_capacity_available_result(start, ende, belegte_intervalle,
kapazitaet, angeforderte_einheiten) -> Result<Bool, String>` prüft eine
halboffene Anfrage gegen eine positive Ressourcenkapazität. Jedes übergebene
belegte Terminintervall zählt als eine Einheit; aneinandergrenzende Intervalle
belegen nicht gleichzeitig Kapazität. Das pure Builtin akzeptiert höchstens
100.000 validierte UTC-Intervalle, fragt keine Datenbank ab und erzwingt keine
Rechte. Kapazität und Termine müssen zuvor aus dem autorisierten Mandanten- und
Ressourcenkontext geladen worden sein.

`calendar_weighted_capacity_available_result(start, ende, belegte_ereignisse,
kapazitaet, angeforderte_einheiten) -> Result<Bool, String>` verarbeitet
vorgeladene Tupel `(start, ende, einheiten)`. Der positive Wert `einheiten`
zählt während der Überschneidung zur Kapazität. Intervall- und Limit von
100.000 Ereignissen entsprechen dem ungewichteten Builtin; Datensätze werden
nicht geladen oder autorisiert. Das ausführbare Buchungsbeispiel speichert die
Gewichte und prüft sie bei Reservierung und Umbuchung.

`calendar_icalendar_result(ereignisse, generiert_am) -> Result<String, String>`
erstellt einen reinen Lese-Feed mit UTC-Zeiten aus vorgeprüften Tupeln
`(uid, start, ende, titel, beschreibung)`. UIDs müssen eindeutig sein;
TEXT-Werte werden escaped und UTF-8-sicher auf höchstens 75 Oktette pro
physischer Zeile gefaltet. Limits: 10.000 Ereignisse, je 16 KiB Titel und
Beschreibung sowie 8 MiB Gesamtausgabe. Das Builtin lädt oder autorisiert
keine Datensätze und verwaltet keine Feed-Token. Es implementiert die
UTC-Ereignisdarstellung aus [RFC 5545](https://www.rfc-editor.org/rfc/rfc5545.html).

`calendar_icalendar_request_result(ereignisse, generiert_am) -> Result<String, String>`
und `calendar_icalendar_cancel_result(ereignisse, generiert_am) -> Result<String, String>`
erstellen ausgehende iTIP-Terminmeldungen nach RFC 5546. Jede Meldung akzeptiert
genau ein vorautorisiertes Ereignis-Tupel `(uid, start, ende, titel,
beschreibung, organizer_email, teilnehmer, sequenz)`. `teilnehmer` ist ein
`String[]` mit 1–100 eindeutigen ASCII-Mailboxadressen; `sequenz` liegt zwischen
0 und 2.147.483.647. Mehrere Ereignistupel werden abgewiesen. Anforderungen
enthalten `METHOD:REQUEST`, Organisator, Teilnehmer und `STATUS:CONFIRMED`;
Stornos enthalten `METHOD:CANCEL` und `STATUS:CANCELLED`. Beide übernehmen UID
und Sequenz vom Aufrufer und nutzen dieselben Limits, UTC-Formatierung, Escaping-
und Faltungsregeln wie der Feed-Renderer. Sie laden keine Termine und autorisieren
Organisator-/Teilnehmeradressen nicht. Beim Einreihen mit `mail_queue` entspricht
der MIME-Parameter `method` der Kalendermethode. Teilnehmeradressen sind
personenbezogene Daten und gehören nur in Nachrichten an diese Teilnehmer.

## Timestamp und Duration

`Timestamp` ist ein UTC-Instant in ganzzahligen Unix-Millisekunden.
`Duration` ist eine vorzeichenbehaftete ganzzahlige Millisekunden-Dauer (`Int`-
Wertebereich). Timestamp reicht von `-62135596800000`
(`0001-01-01T00:00:00.000Z`) bis `253402300799999`
(`9999-12-31T23:59:59.999Z`). `json_decode<Timestamp>` verlangt eine JSON-
Ganzzahl innerhalb dieses Bereichs; Werte außerhalb werden nun kontrolliert
mit Quellposition abgewiesen. Der zuvor akzeptierte ganze i64-Bereich wird
nicht als gültiger ISO-Kalenderbereich weitergeführt.

`timestamp_add_result(stamp, duration)` und
`timestamp_difference_result(end, start)` liefern geprüfte `Result`-Werte.
Chronologische Vergleiche verwenden die Millisekundenwerte.
`format_timestamp` gibt UTC mit genau drei Nachkommastellen und `Z` aus,
auch vor 1970. Keine dieser Berechnungen verwendet Float.

## Formulare, HTTP und Codegenerierung

Date-/Time-Formularwerte werden unabhängig vom Browser gegen den Kalender
und die Uhrzeit geprüft. Auch an Tabellen gebundene Aliasse behalten diese
Prüfung. Timestamp-Formulare akzeptieren Unix-Millisekunden oder einen
expliziten UTC-ISO-Wert mit `Z`; lokale Uhrzeiten und Offsetzonen werden nicht
erraten. Zulässig sind ganze Sekunden oder bis zu drei Nachkommastellen.
Duration-Formulare verlangen ganzzahlige Millisekunden.

Die HTTP-API erzeugt echte Runtime-Werte für Date, Time, Timestamp und Duration;
sie übergibt diese nicht mehr als allgemeine Strings an Handler. Ungültige
Daten werden mit HTTP 400 abgefangen. Date und Time bleiben JSON-Strings;
Timestamp und Duration bleiben JSON-Ganzzahlen in Millisekunden. Timestamp-
API-Eingaben können zusätzlich explizites UTC-ISO-Textformat oder numerischen
Text verwenden. OpenAPI und TypeScript beschreiben die vorhandenen Ausgabe-
Wireformate korrekt. Der Sprach-JSON-Codec wird nicht still geändert.

## Prüfungen und verbleibende Datenpfade

`scripts/check_calendar_references.py` prüft unabhängig mit Python `datetime`:
1.008 Datumspaare, 200 UTC-Dauerpaare und 200 UTC-Formatwerte über den ganzen
Kalenderbereich. Ein ausführbares Beispiel ist
[calendar_due_date.zyl](../examples/calendar_due_date.zyl).
`tests/temporal-api-e2e.py` prüft reale HTTP-Rundläufe, Date-Aliasse, optionale
Werte, die Jahresgrenzen und 13 ungültige Eingaben.

## Native SQL-Speicherung

| Zelyra | MariaDB/MySQL | PostgreSQL |
| --- | --- | --- |
| Date | DATE, Jahre 1000–9999 | DATE, Jahre 0001–9999 |
| Time | TIME, ausschließlich ganze Sekunden | TIME(0), ausschließlich ganze Sekunden |
| Timestamp | DATETIME(3), UTC-Konvention, Jahre 1000–9999 | TIMESTAMPTZ(3), Jahre 0001–9999 |
| Duration | vorzeichenbehaftete BIGINT-Millisekunden | vorzeichenbehaftete BIGINT-Millisekunden |

Date-/Time-/Timestamp-Parameter verwenden native Treiberwerte. PostgreSQL erhält
binäre Tage, Mikrosekunden der Uhrzeit oder UTC-Epochenwerte mit expliziter
Prüfung. Es werden keine allgemeinen Strings oder Float-Zwischenwerte benutzt.
PostgreSQL-Leser weisen Unendlichkeit, Zeitstempel unter Millisekundenauflösung,
Bruchteile bei Uhrzeitsekunden und Timestamp ohne Zeitzone ab. MariaDB-/MySQL-
Datums- und Zeitstempelparameter vor Jahr 1000 scheitern vor der Anweisung;
diese Speichergrenze verkleinert den Kalenderbereich der Sprache nicht.

Native Runtime-Verbindungen starten in UTC, auch wenn die PostgreSQL-Datenbank
eine andere Standardzeitzone hat. Bestehende PostgreSQL-URL-Startoptionen bleiben
erhalten; UTC wird ergänzt. Das ist die Konvention der Anwendungsverbindung;
es gibt weiterhin keine lokale Zeitzonen-/Sommerzeitumrechnung. DATETIME besitzt
selbst keine Zeitzonenmarkierung, daher müssen externe Schreiber ebenfalls UTC
verwenden.

Vor `serve` oder der ersten Interpreter-SQL-Operation prüft ein schreibfreier
Metadatenzugriff die deklarierten DATE-, ganzsekündigen TIME- und millisekündigen
Timestamp-Spalten. Fehlende Spalten, falsche SQL-Typen oder unpassende
Zeitpräzision werden abgewiesen. `serve` meldet `E-DB-TEMPORAL` an der
Quellposition der Spalte; bei Programmausführung entsteht ein Runtime-Fehler
mit Fundstelle. Metadatenrechte sind nötig. Die Prüfung legt keine Datenbank
still an und führt keine Migration aus.

Ältere TIMESTAMP-/TIMESTAMPTZ-Spalten und Skalen benötigen eine geprüfte
Migration. Mit `zelyra db plan` beginnen, die Datenbank sichern und das erzeugte
SQL vor Anwendung prüfen. Bei MariaDB-TIMESTAMP → DATETIME muss die bisherige
Verbindungszeitzone und Bedeutung der gespeicherten Zeitpunkte ausdrücklich
berücksichtigt werden. `Timestamp default now` erzeugt CURRENT_TIMESTAMP(3), passend zur Spalte und
mit Millisekunden. Die Schema-Inspektion erhält die Zeitpräzision; ein
aktuelles Schema zeigt keine falsche Migrationsabweichung. Die Änderung betrifft
auch Timestamp-Spalten für Authentifizierung und Passwort-Reset.

Siehe [calendar_storage.zyl](../examples/calendar_storage.zyl) und die
[SQL-Paketnachweise](release-readiness/0.9.9-calendar-sql.de.md).
`tests/temporal-sql-e2e.py` prüft reale Speicherung, Formulare, Filter, native
Funktionsparameter, NULL, Werte vor 1970/nach 2038, Millisekunden und alte
Schemas. Die Probe besitzt eine eigene temporäre Datenbank; der Testzugang
muss diese Datenbank anlegen und löschen dürfen.

## Typisierte SQL-Ergebnisse und Kompatibilität

Die Rohzeilen von `sql<T>` behalten ihren bisherigen Treibertext: MariaDB/MySQL
verwenden bei Mitternacht auch reine Datumsausgabe, PostgreSQL UTC-Zeitstempel
mit Z. JSON-/HTTP-Werte bleiben Strings einschließlich des alten NULL-Markers
`\N`. Native NULL-Werte werden nun in Metadaten getrennt vom Literaltext erhalten.
[`sql_decode<T>`](sql-results.de.md) erzeugt geprüfte Skalar-/Record-/Array-/
Option-Ergebnisse. Die decodierten Date-/Time-/Timestamp-Werte unterstützen
normale Kalender- und UTC-Daueroperationen; exakte Zahlen verwenden keinen Float.
Siehe [ausführbares Beispiel](../examples/typed_sql_results.zyl) und
[Drei-Backend-Nachweise](release-readiness/0.9.9-typed-sql-results.de.md).
