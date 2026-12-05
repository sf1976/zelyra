# Beispiel für native Kalenderbuchungen (iTIP-Terminmeldungen in 1.9.8)

Diese Anleitung beschreibt `examples/native_calendar_booking.zyl`. Das
ausführbare, typisierte Beispiel verbindet die Kalenderbausteine zu einem
Reservierungsablauf. Es ist keine allgemeine Kalender-API. Es verbindet die
typsicheren iTIP-Sprachbausteine aus 1.9.8 mit den Kalenderfunktionen aus 1.9.7.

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
- `calendar_icalendar_request_result` und
  `calendar_icalendar_cancel_result` sind typsichere Sprach-Builtins für
  Terminanforderungen und Stornos nach RFC 5546. Sie enthalten Organisator- und
  Teilnehmer-Mailboxen, eine stabile UID und eine Sequenz. Die Tupel verwenden
  UTC-Zeitstempel; Text wird escaped und physische Zeilen werden gemäß RFC 5545
  gefaltet.
- Neue Buchungen senden `METHOD:REQUEST` mit Sequenz 0. Umbuchungen senden eine
  aktualisierte `REQUEST` mit derselben Mandanten-/Buchungs-UID und höherer
  persistierter Sequenz. Beim Storno wird dieselbe UID mit der nächsten Sequenz
  als `METHOD:CANCEL` gesendet. Outbox-Nachricht und Buchungszustand teilen eine
  Transaktion. `mail_queue` setzt den passenden MIME-Parameter
  `text/calendar; method=...`.
- `booking_rooms.organizer_email` enthält die Organisatoradresse. Der
  Standardwert `calendar@example.test` ist nur für die wegwerfbare Demo
  vorgesehen; in der Anwendung muss eine kontrollierte Adresse passend zum
  konfigurierten Mail-Absender eingetragen werden. Die Teilnehmeradresse des
  Kunden steht im iTIP-Objekt; weitere Kundendaten werden weggelassen.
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
Koordination teil. Das Demo besitzt keine Benutzeranmeldung; der optionale
öffentliche Buchungsendpunkt ist standardmäßig deaktiviert
und darf nur mit einer Wegwerfdatenbank verwendet werden.

## Authentifizierte Planverwaltung

Wenn das Hostprojekt Authentifizierung eingerichtet hat und das geprüfte Plan-
und Auditschema sowie die Funktionen des Beispiels vorhanden sind, stellt
Zelyra `GET /__zelyra/calendar/manage` und die JSON-API
`GET|POST /__zelyra/calendar/manage/schedule` bereit. Der angemeldete Betreiber
benötigt `calendar.manage`, eine verifizierte Mandantensitzung und eine
Sitzungsbenutzer-ID. Das Beispiel selbst enthält keine Anmeldung; das
Hostprojekt liefert Authentifizierung, Mitgliedschaftsprüfung und
Berechtigungszuweisungen. Ein `tenant_id`-Querywert ist nur eine gewünschte
Mandantenauswahl und durchläuft die normale Mitgliedschaftsprüfung. Die
Ressourcenzugehörigkeit stammt immer aus dem verifizierten Mandanten;
Änderungsanfragen können keinen Mandanten im Body setzen.

Die Seite zeigt aktivierte/deaktivierte Wochenregeln und die 100 neuesten
Datums-Ausnahmen. Sie kann Wochenregeln hinzufügen/deaktivieren sowie
Datums-Ausnahmen setzen/löschen; eine leere Ersatzliste markiert den Tag als
geschlossen. Zeiten werden in der lokalen Zeitzone der Ressource angezeigt und
eingegeben. Jede Änderung ruft die geprüften Planfunktionen des Beispiels auf
und schreibt verifizierten Betreiber, Mandant, Ressource und Änderung in
`booking_schedule_audit` innerhalb derselben Transaktion. Fehlt der Audit-
Nachweis, wird auch die Planänderung zurückgerollt. Anfragen sind begrenzt und
rate-limitiert. Die Browser-/Serverabnahme prüft Berechtigungsverweigerung,
Mandantenisolation, Konfliktregeln, Audit und Rollback bei Auditfehlern auf
MariaDB und PostgreSQL. Die verlinkte Tokenverwaltung unter
`GET /__zelyra/calendar/manage/tokens` gibt Buchungs-, Storno-, Umbuchungs- und
Feed-Tokens ausschließlich für den verifizierten Mandanten aus und widerruft
sie; sie erfordert `calendar.manage`. Den rohen Aktionslink oder Feed-Bearer
zeigt sie nur einmal, Listen enthalten keine Bearer-Werte. Ausgabe und Widerruf
werden gemeinsam mit dem jeweiligen Token-Audit und dem Audit des verifizierten
Betreibers gespeichert; fehlt ein Auditnachweis, wird der Vorgang
zurückgerollt. Browser-/Serverabnahme prüft Berechtigung, Mandantentrennung,
einmalige Anzeige, Widerruf und Audit-Rollback auf beiden Datenbanken. Lokale
Betreiberaufgaben bleiben für vertrauenswürdige Embedding-Aufrufer verfügbar.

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

Die Reservierung reiht eine Bestätigungsmail samt `booking.ics`-Anhang an die
angegebene Adresse in derselben Transaktion ein. Eine Umbuchung reiht ein
aktualisiertes Ereignis mit derselben UID und dem neuen UTC-Zeitraum ein. Das
Ereignis enthält keine Kundendaten. Das Beispiel verwendet die reservierte
`.test`-Domain. Für den SMTP-Versand sind serverseitige Mail-Einstellungen und
ein ausdrücklich gestarteter Outbox-Worker erforderlich.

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
nominalen Typen bei. Bei authentifiziertem HTTP kommt die Mandantenidentität
aus der verifizierten Sitzung, beim optionalen öffentlichen Buchungsendpunkt
aus dem Bearer-Token.

Die authentifizierte Kalenderansicht lässt sich direkt in Browsern öffnen, die
Fetch Metadata für eine Navigation auf oberster Ebene senden, auch wenn Origin
und Referer fehlen. Fremde Anfragen unterliegen weiter der Origin-Prüfung.
Browser ohne diese Header benötigen weiterhin einen gleichursprünglichen
Referer. Die Chromium-Abnahme prüft Monat, Woche, Tag, Liste, Druck und
Mandantentrennung ohne JavaScript auf beiden Datenbanken. Öffentliche Buchungs-,
Umbuchungs-, Stornierungs- und Feed-Anfragen laufen ebenfalls in Chromium auf
beiden Datenbanken. Eine öffentliche Aktionsseite bietet für Buchungen eine
Auswahl aus lokalem Datum und Dauer sowie Formulare für Storno und Umbuchung.
Chromium prüft die Terminauswahl und übermittelt alle drei Formulare auf beiden
Datenbanken. Umbuchungen verwenden weiterhin ausdrückliche UTC-Zeitfenster.
Die Planverwaltung und Ausgabe/Widerruf von Buchungs-, Storno-, Umbuchungs-
und Feed-Tokens sind authentifiziert und werden mit der verifizierten
Betreiber-ID auditiert. Lokale Betreiberaufgaben bleiben für vertrauenswürdige
Embedding-Aufrufer verfügbar.

## Optionaler öffentlicher Buchungsendpunkt

Für dieses Beispiel aktiviert `[calendar] public_booking = true` in der
`zelyra.toml` den Endpunkt `POST /__zelyra/calendar/book`. Die Features `web`
und `api` sowie die Fähigkeiten für Datenbank, E-Mail, Uhr und Zufall müssen
aktiviert sein. Der Quelltext muss Token-, Audit- und Buchungsschema sowie den
Handler-Vertrag des Beispiels beibehalten; `zelyra check` und `zelyra serve`
weisen unpassende Schema- und Handler-Signaturen zurück. Der
Anwendungseigentümer muss das tatsächliche Handler-Verhalten und seine
Berechtigungsgrenzen prüfen; die Signaturprüfung ist kein Verhaltensbeweis.

Ein Betreiber erzeugt ein kurzlebiges Token lokal mit `zelyra task run main.zyl
issue_token --args '[7,11]'`. Die Ausgabe ist das JSON-Paar `[token_id,
bearer_token]`: Der zweite Wert ist geheim, muss über einen geschützten Kanal
übermittelt werden und gehört nicht in Logs. `zelyra task run main.zyl
list_tokens --args '[7]'` listet
höchstens 200 neueste Token-Datensätze ohne Geheimwerte oder Hashes. Der Widerruf
erfolgt mit `zelyra task run main.zyl revoke_token --args '[7,TOKEN_ID]'`; das
Ergebnis ist false, wenn das Token fehlt, verbraucht oder widerrufen ist. Diese
Befehle sind nur für Betreiber bestimmt; die Anwendung muss Betriebssystem- und
Datenbankzugriff schützen. Das Beispiel-Audit protokolliert Mandant, Token-Hash,
Raum, Aktion und Buchungs-ID, aber keine verifizierte Betreiberidentität.

Für den JSON-Endpunkt gehört das Bearer-Token ausschließlich in den HTTPS-
Request-Body, nicht in Query, Pfad oder Kommandoargumente. Die unten
beschriebene Browser-Aktionsseite verwendet stattdessen einen privaten Link mit
Token im URL-Fragment. Der Body enthält `token` (String),
`starts_at` und `ends_at` (UTC-Epoch-Millisekunden), `request_key` (String),
`customer_email` (String) und `units` (positive Ganzzahl). Unbekannte Felder,
darunter eine übergebene Mandanten-ID, werden abgewiesen. Erfolg liefert `201`
mit `booking_id`; ein korrekt geformtes Token, das bei der Prüfung fehlt,
abgelaufen, verbraucht oder widerrufen ist, liefert `404`, eine nicht mögliche
Buchung `409`. Ungültige Eingaben liefern `400`; bei Fehler oder Ablauf während
der Verarbeitung sind `503` oder `409` möglich und die Transaktion rollt zurück.
Antworten des Handlers
verwenden `no-store`. Pro Prozess und verbindender IP gelten 30 Anfragen pro
Minute; für öffentliche Installationen sind ein passender Proxy und eine
verteilte Ratenbegrenzung erforderlich. TLS muss vorgeschaltet und die
Request-Body-Protokollierung in Proxy und Monitoring deaktiviert sein. Host-
und Datenbankuhr müssen synchron laufen; beide prüfen den Ablauf.

Bei aktivierter öffentlicher Buchung nimmt `POST /__zelyra/calendar/slots`
zusätzlich dasselbe Buchungstoken, `local_date` (`JJJJ-MM-TT`),
`duration_minutes` (1–720) und positive `units` entgegen. Der Server ermittelt
Mandant, Raum und IANA-Zeitzone aus dem unverbrauchten Token. Wochenregeln,
Datums-Ausnahme, manuelle Fenster und gewichtete Belegung des Raums ergeben bis
zu 256 Vorschläge auf einem 15-Minuten-Raster. Das JSON enthält `time_zone`,
UTC-Epoch-Millisekunden für `starts_at`/`ends_at` und `more_available`. Zulässig
sind Jahre von 1970 bis 2200; unbekannte Felder, ungültige Daten und verbrauchte
oder widerrufene Tokens werden abgewiesen. Der Endpunkt ist schreibgeschützt
und auf 30 Anfragen pro Minute begrenzt. Vorschläge können veralten; vor dem
Commit prüft der Buchungsendpunkt Verfügbarkeit und Kapazität erneut unter der
Ressourcensperre.

Der Token-Hash löst einen Mandanten auf und wird während der Buchung gesperrt.
Tokenzustand, zugehörige Buchung und Auditzeile werden vor dem Commit der
gemeinsamen Transaktion geprüft. Ein Auditfehler rollt Buchung und Tokenverbrauch
zurück. Tokens sind einmalig: Nach Erfolg liefert ein Retry `404`. Das
Buchungstoken selbst berechtigt zu keiner Verwaltungsoperation. Separate
Storno- und Umbuchungstokens und Endpunkte sind unten beschrieben.

## Optionale öffentliche Stornierung

`[calendar] public_cancellation = true` aktiviert unabhängig von der öffentlichen
Buchung `POST /__zelyra/calendar/cancel`. Der Endpunkt akzeptiert ausschließlich
`application/json` mit `{"token":"<bearer>"}`. Mandant und Buchung werden aus
dem Token-Hash ermittelt; übergebene Mandanten- oder Buchungs-IDs werden
abgelehnt. Erfolg liefert `200` und `{"cancelled":true}`, ungültige oder
verbrauchte Tokens `404`, eine abgelehnte Stornierung `409` und interne Fehler
`503`. Antworten verwenden `no-store` und `no-referrer`. Die Begrenzung auf 30
Anfragen pro Minute und verbindender IP gilt je Serverprozess; für gemeinsame
Limits und TLS ist ein betreiberverwalteter Proxy nötig. Request-Bodies dürfen
nicht protokolliert werden.

Betreiber geben Tokens mit `issue_cancel_token` aus und übermitteln den
Bearer-Wert vertraulich. Nie in Query, Pfad, Kommandoargument oder Log ablegen.
Für Browsernutzung nur den unten beschriebenen privaten Fragment-Link teilen.
Tokens
gelten 15 Minuten und sind einmal nutzbar. Tokenverbrauch, Stornierung, Outbox
und Audit committen gemeinsam; Fehler rollen sie zurück. Der Projekteigentümer
muss Handler und Berechtigungsgrenzen prüfen: Schema- und Signaturprüfung
beweisen kein beliebiges Anwendungsverhalten. Die authentifizierte Verwaltung auditiert Token-Ausgabe und -Widerruf mit der
verifizierten Betreiber-ID. Getrennte lokale CLI-Aufgaben authentifizieren
ihren Aufrufer nicht. Live-Tests prüfen
Mandantenfälschung, parallele Einlösung und Auditfehler auf MariaDB und
PostgreSQL. Die öffentliche Aktionsseite unten bietet das Stornoformular.

Das Beispiel bietet zusätzlich die Funktionen `issue_reschedule_token`,
`reschedule_with_token` und `revoke_reschedule_token` für geprüfte Mandanten.
Jedes Token bindet eine Buchung und deren Ressource bei der Ausgabe, wird als
SHA-256-Hash gespeichert, läuft nach
15 Minuten ab und wird höchstens einmal gemeinsam mit der geprüften Umbuchung,
Outbox und Audit verbraucht. Ein nicht verfügbares Ziel oder Auditfehler rollt
den Tokenverbrauch zurück. Ein Token ändert nur die Zeit, wenn die Buchung bei der Einlösung
auf dieser Ressource liegt; ein Ressourcenwechsel erfordert einen berechtigten
Betreiber und ein neues Token. Datenbanken älterer unveröffentlichter
Beispielrevisionen benötigen eine geprüfte Migration der neuen Pflichtspalte
`booking_reschedule_tokens.room_id`; alte ungebundene Tokens dürfen nicht still
übernommen werden. Die authentifizierte Tokenverwaltung auditiert Ausgabe und Widerruf mit der
verifizierten Betreiber-ID. Direkte Funktionsaufrufe und lokale CLI-Befehle
benötigen weiterhin eine Berechtigungsprüfung und einen geprüften Mandanten.
Die Betreiberbefehle `issue_reschedule_token [tenant_id, booking_id]`,
`list_reschedule_tokens [tenant_id]` und `revoke_reschedule_token [tenant_id,
token_id]` verwenden dieselbe `task run ... --args`-Syntax wie bei der
Stornierung. Die Ausgabe enthält `[token_id, bearer_token]`; stdout ist zu
schützen und der Bearer nur vertraulich zu übertragen. Die Liste zeigt maximal
200 aktuelle Einträge ohne Bearer-Werte oder Hashes; der Widerruf nutzt die ID.
Lokale Befehle authentifizieren den Betreiber nicht. Der optionale öffentliche Endpunkt wird unten beschrieben.

## Optionale öffentliche Umbuchung

`[calendar] public_rescheduling = true` aktiviert unabhängig von den anderen
Routen `POST /__zelyra/calendar/reschedule`. Der `application/json`-Body enthält
`{"token":"<bearer>","starts_at":1704070800000,"ends_at":1704074400000}`;
Zeitstempel sind Unix-Millisekunden. Mandanten-, Buchungs- und Ressourcen-IDs
dürfen nicht übergeben werden. Der Server leitet sie aus dem Token ab und
erlaubt nur eine Zeitänderung auf der gebundenen Ressource. Verfügbarkeit und
Kapazität werden geprüft; eine bei Einlösung abweichende Ressource wird abgelehnt.
Erfolg liefert `200` und `{"rescheduled":true}`, ein ungültiges Token `404`,
eine abgelehnte Änderung `409`, interne Fehler `503`. Antworten verwenden
`no-store` und `no-referrer`; das Limit von 30 Anfragen pro Minute und
verbindender IP gilt je Prozess. Ein betreiberverwalteter Proxy muss TLS und
gemeinsame Limits bereitstellen; Request-Bodies dürfen nicht geloggt werden.
Tokens gelten 15 Minuten, sind einmalig und dürfen nur vertraulich übertragen
werden. Nie in Query, Pfad, Kommandoargument oder Log ablegen; zur
Browsernutzung nur den privaten Fragment-Link unten teilen.

Tokenverbrauch, Umbuchung, Outbox und Audit committen gemeinsam; Fehler rollen
sie zurück. Der Projekteigentümer muss Handler und Berechtigungen prüfen:
Schema- und Signaturprüfung beweisen kein Verhalten. Lokale Betreiberbefehle
authentifizieren niemanden; das Audit nennt keinen Betreiber. Dispatch-Tests auf
MariaDB/PostgreSQL prüfen gefälschte Ressourcen-IDs, parallele Einlösung und
Audit-Rollback; Server-Tests prüfen Ausgabe und Einlösung.
Der Live-Integrationstest prüft Buchung, Umbuchung, Stornierung und beide
Feed-Transporte zusätzlich in Chromium mit aktiviertem JavaScript; die CI
führt ihn auf MariaDB und PostgreSQL aus. Slot-API und Terminauswahl im Browser
sind ebenfalls auf beiden Datenbanken abgenommen, einschließlich lokaler
Zeitzonenpläne, Datums-Ausnahmen, verbrauchter Tokens und verworfener veralteter
Vorschläge. Authentifizierte Verwaltung umfasst Ausgabe und Widerruf aller vier
Tokenfamilien mit verifiziertem Betreiber-Audit auf beiden Datenbanken.
Erinnerungsmails verwenden die projektdefinierte typisierte View
`BookingNotificationMail`. Bestätigungs-, Umbuchungs- und Stornomails nutzen
`mail_queue` für iTIP-Terminanhänge; der MIME-Parameter `method` entspricht der
`METHOD`-Eigenschaft des Kalenderobjekts. `mail_queue_template` nimmt keine
Anhänge an. Anwendungen können das escaped HTML der Erinnerungs-View anpassen.
Vollständige Providersynchronisierung und Provider-Worker bleiben offen.

## Optionale öffentliche Aktionsseite

Wenn mindestens eine der Einstellungen `public_booking`,
`public_cancellation` oder `public_rescheduling` aktiviert ist, stellt der
Server zusätzlich `GET /__zelyra/calendar/public` bereit. Die Seite zeigt nur
Formulare für aktivierte Aktionen. Das Buchungsformular fragt lokales Datum,
Dauer, Kapazitätseinheiten und E-Mail ab und lädt tokengebundene Vorschläge von
`/__zelyra/calendar/slots`. Die Zeiten werden in der Zeitzone des Raums
angezeigt. Bei Änderung von Datum, Dauer oder Kapazität werden alte Vorschläge
gelöscht. Die Buchung sendet das ausgewählte UTC-Intervall; der Server prüft es
unter der Ressourcensperre erneut. Für Umbuchungen gibt der Nutzer Start und
Ende weiterhin ausdrücklich als UTC-Wert mit abschließendem `Z` ein. Die Seite
lädt keine Kundendatensätze. JavaScript ist erforderlich.

Für einen privaten Aktionslink das ausgegebene Einmal-Token als URL-Fragment
anhängen: `/__zelyra/calendar/public#booking=TOKEN`,
`/__zelyra/calendar/public#cancellation=TOKEN` oder
`/__zelyra/calendar/public#rescheduling=TOKEN`. Den Link nur vertraulich
übermitteln. Das Fragment wird weder mit der HTTP-Anfrage noch als Referer
gesendet; die Seite entfernt es nach dem Lesen aus dem aktuellen
Browser-Verlaufseintrag. Das Token wird erst nach Formularabsendung im JSON-
Request-Body gesendet und nach Erfolg aus der Seite entfernt. Die Seite nutzt
eine strikte CSP, `no-store` und `no-referrer`. Die JSON-Endpunkte behalten ihre
Ratenbegrenzung und müssen über TLS erreichbar sein; der Proxy darf keine
Request-Bodies protokollieren.

Chromium prüft erfolgreiche Buchung, Umbuchung und Stornierung über diese
Formulare auf MariaDB und PostgreSQL. Die Buchungsabnahme umfasst freie
Terminsuche, Zeitzonendarstellung, strikte lokale Datumsprüfung und das Löschen
alter Vorschläge nach einer Änderung der Kapazität. Die separate
Planverwaltung hat eine eigene authentifizierte Browserabnahme auf beiden
Datenbanken. Die Aktionsseite ist nicht standardmäßig aktiv und erscheint nur,
wenn mindestens ein zugehöriger öffentlicher Endpunkt aktiviert ist.

Das Beispiel bietet zusätzlich die Betreiberbefehle `issue_feed_token`,
`issue_feed_subscription_token`, `list_feed_tokens` und `revoke_feed_token`.
Sie geben ressourcengebundene, wiederverwendbare Bearer-Tokens aus; gespeichert
wird nur ein SHA-256-Hash. `issue_feed_token` läuft nach 15 Minuten ab,
`issue_feed_subscription_token` nach 30 Tagen für Kalenderprogramme mit
GET-Abonnement-URL. Beide Tokens lassen sich vorher widerrufen. Die
Task-Argumente entsprechen mit
`[tenant_id, room_id]`, `[tenant_id]` und `[tenant_id, token_id]` den
Buchungstokens. Die Ausgabe enthält `[token_id, bearer_token]`; stdout ist zu
schützen und der Bearer vertraulich zu übertragen. Die Liste zeigt maximal 200
aktuelle Einträge ohne Bearer-Werte oder Hashes; der Widerruf nutzt die ID.
Die authentifizierte Verwaltung auditiert Feed-Token-Ausgabe und -Widerruf mit
der verifizierten Betreiber-ID; lokale CLI-Aufgaben authentifizieren ihren
Aufrufer nicht. Auditfehler rollen Ausgabe oder Widerruf zurück. Die Token-Tabelle
verleiht selbst keine Buchungs- oder Verwaltungsrechte; der optionale öffentliche Feed-Endpunkt ist unten beschrieben.

## Optionaler öffentlicher Feed

`[calendar] public_feed = true` aktiviert `POST` und `GET`
`/__zelyra/calendar/feed`. Für POST enthält der `application/json`-Body
`{"token":"<bearer>","starts_at":1704067200000,
"ends_at":1704153600000}`. Für GET-Abonnements stehen dieselben Werte in den
Query-Parametern `token`, `starts_at` und `ends_at`. Zeitstempel sind
Unix-Millisekunden. Der Server ermittelt Mandant und Ressource aus dem Token;
übergebene IDs werden abgelehnt.
Das halboffene Zeitfenster muss nicht leer und höchstens 366 Tage lang sein.
Die Antwort ist `text/calendar` und enthält höchstens 1.000 überlappende
bestätigte Termine mit generischem Titel `Busy` und ohne Kundendaten. Jeder
Termin wird mit seinem vollständigen Zeitraum auf Sekundengenauigkeit
ausgegeben. Event-UIDs sind opak, für dasselbe Token stabil und geben keine
fortlaufenden Buchungs-IDs preis. Mehr als 1.000 Termine oder ein Auditfehler
liefern `503`,
abgelaufene oder widerrufene Tokens `404`. Antworten verwenden `no-store` und
`no-referrer`. Jeder erfolgreiche Abruf wird auditiert; Widerruf und Ablauf
werden vor dem Commit erneut geprüft. Das Limit von 30 Anfragen pro Minute und
verbindender IP gilt je Prozess. Ein betreiberverwalteter Proxy muss TLS und
gemeinsame Limits bereitstellen; Request-Bodies und Request-Ziele dürfen nicht
geloggt werden. Tokens sind vertraulich zu übertragen; das Abonnement-Token
läuft nach 30 Tagen ab und kann vorher widerrufen werden.

Die POST-Schnittstelle hält den Bearer aus URLs heraus. Für Kalenderprogramme
gibt es zusätzlich eine GET-Abonnement-URL; darin ist der Bearer sichtbar und
er kann in Clients oder Infrastruktur-Logs gespeichert werden. Schütze ihn
wie ein Passwort und deaktiviere das Logging des Request-Ziels. `no-store` und
`no-referrer` verringern Browser-Caching und Referrer-Lecks, schützen aber
nicht Server-Logs. `issue_feed_token` läuft nach 15 Minuten ab;
`issue_feed_subscription_token` gilt 30 Tage für Kalenderabonnements.
Chromium prüft den direkten Aufruf und den Feed-Download auf
MariaDB und PostgreSQL. Die authentifizierte Verwaltung speichert Token-Ausgabe und -Widerruf mit der
verifizierten Betreiber-ID. Lokale Betreiberbefehle authentifizieren ihren
Aufrufer weiterhin nicht. Der Projekteigentümer muss Schema,
Berechtigungen und Transport prüfen.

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
serverseitig geprüften Mandanten voraus; der optionale Endpunkt gewinnt diesen
aus dem Token-Hash. Für geprüfte Mandanten enthält das Beispiel zusätzlich
`issue_cancel_token`, `cancel_with_token` und `revoke_cancel_token`. Ein
Stornotoken bindet genau eine Buchung, läuft nach 15 Minuten ab und wird nur als
SHA-256-Hash gespeichert. Verbrauch, Stornierung, Outbox und Audit erfolgen
atomar; ein Fehler rollt die Transaktion zurück. Der Aufrufer muss
Betreiberrechte und einen geprüften Mandanten durchsetzen; das Audit nennt
keinen Betreiber. Separate Umbuchungstokens sind oben beschrieben. Rohe Tokens
sind geheim und gehören weder in Kommandoargumente noch in Query, Pfad oder
Logs. Für die Browseroberfläche nur den privaten Fragment-Link oben verwenden.
Betreiberbefehle `issue_cancel_token`
mit `[tenant_id, booking_id]`, `list_cancel_tokens` mit `[tenant_id]` und
`revoke_cancel_token` mit `[tenant_id, token_id]` unterstützen Ausgabe und
Widerruf auf der Beispieldatenbank. Die Ausgabe enthält `[token_id, bearer_token]`;
stdout ist geheim zu behandeln. Die Liste enthält höchstens 200 aktuelle
Einträge ohne Hashes oder Bearer-Werte; der Widerruf anhand der ID benötigt
keinen Bearer-Wert. Diese lokalen Befehle authentifizieren den Betreiber nicht.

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
Zeichen begrenzt. Erinnerungen verwenden die projektdefinierte View
`BookingNotificationMail`, die Anwendungen in ihrem Quelltext anpassen können.
Der Aufrufer oder ein externer Scheduler muss die Aufgabe starten; einen
Mandanten-Vorlageneditor gibt es nicht.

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

Dieses Beispiel ist insgesamt teilweise umgesetzt. Eine erfolgreiche Buchung
reiht eine RFC-5546-`REQUEST` mit Sequenz 0 in derselben Transaktion ein;
Umbuchungen senden eine weitere `REQUEST` mit derselben UID und nächster
Sequenz; Stornierungen senden eine RFC-5546-`CANCEL`-Meldung mit derselben UID
und nächster Sequenz. Idempotente Wiederholungen erzeugen keine Duplikate;
Rollback entfernt Buchungsänderung und Outbox-Eintrag gemeinsam.
Erinnerungen werden transaktional und idempotent eingereiht, verwenden aber
einen generischen Standardtext und benötigen einen externen Scheduler. Die
Plattform bietet eine mandantenautorisierte native Kalenderansicht und
authentifizierte Verwaltung von Wochenplänen und Datums-Ausnahmen. Optionale
Routen ermöglichen öffentliche Buchungen mit tokengebundenen freien Vorschlägen,
Stornierungen, zeitliche Umbuchungen und einen begrenzten iCalendar-Feed. Die
authentifizierte Verwaltung umfasst Ausgabe und Widerruf von Buchungs-, Storno-,
Umbuchungs- und Feed-Tokens mit verifiziertem Betreiber-Audit. Projektdefinierte
typsichere Nachrichtenvorlagen sind implementiert und durch Live-Tests auf
MariaDB und PostgreSQL abgedeckt. Dauerhafte Google-/Microsoft-Synchronisierung
bleibt ein separates Arbeitspaket. Umfassendere Browser-Abnahme und
Upgrade-Prüfung bleiben Release-Gates.
