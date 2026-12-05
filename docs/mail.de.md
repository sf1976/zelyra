# Anwendungs-E-Mail (seit 0.9.5, PDF-Anhänge in 1.0.7)

Zelyras eigene E-Mail-API reiht Nachrichten über die transaktionale
MariaDB- oder PostgreSQL-Outbox ein. Das Einreihen geschieht in derselben
Transaktion wie die Geschäftsänderung. Ein separater, ausdrücklich gestarteter
Outbox-Worker übernimmt den SMTP-Versand; eine Webanfrage wartet daher nicht
auf das Relay.

## Projekt konfigurieren

Erlaube E-Mail und Datenbankschreibzugriffe in `zelyra.toml` und trage den
genauen SMTP-Host in die Netzwerkfreigabe ein:

```toml
[capabilities]
email = true
database = true

[network]
allowed_hosts = ["smtp.example.test"]
```

Setze diese Werte in der lokalen `.env` oder Prozessumgebung:

```dotenv
ZELYRA_SMTP_HOST=smtp.example.test
ZELYRA_SMTP_SECURITY=starttls
ZELYRA_SMTP_PORT=587
ZELYRA_SMTP_FROM="Zelyra <noreply@example.test>"
ZELYRA_SMTP_USERNAME=app-user
ZELYRA_SMTP_PASSWORD=durch-ein-secret-ersetzen
# Optional bei einem Relay mit privater Zertifizierungsstelle:
ZELYRA_SMTP_CA_CERT=certs/smtp-ca.pem
```

Standardmäßig gilt `implicit_tls` auf Port 465. `starttls` verwendet Port
587. TLS-Zertifikate werden geprüft; ein fehlgeschlagener TLS-Handshake führt
niemals zu einer unverschlüsselten Rückstufung. `local_plaintext` ist nur für
`localhost`, `127.0.0.1` oder `::1` und ohne Authentifizierung erlaubt. Der
SMTP-Host muss zusätzlich in `[network].allowed_hosts` stehen. `.env` darf
nicht eingecheckt werden.
`ZELYRA_SMTP_CA_CERT` darf auf ein PEM-Wurzelzertifikat zeigen, relativ zum
Projektverzeichnis oder mit absolutem Pfad. Erlaubt ist eine reguläre Datei
ohne Symlink mit höchstens 128 KiB. Das Zertifikat ergänzt den normalen
Vertrauensspeicher; die Hostnamenprüfung bleibt aktiv.

### Mandantengebundene SMTP-Konten

Die Betreiberkonfiguration kann je Mandant mehrere SMTP-Konten laden. Kopiere die
Beispieldatei, schütze die echte Datei und setze statt `ZELYRA_SMTP_*` nur den
Dateipfad:

```sh
cp secrets/mail-accounts.example.toml secrets/mail-accounts.toml
chmod 600 secrets/mail-accounts.toml
```

```dotenv
ZELYRA_MAIL_ACCOUNTS_FILE=secrets/mail-accounts.toml
```

Die TOML-Datei unterstützt je Eintrag `tenant_id` (positive Ganzzahl),
`account_id` (optionale stabile Kennung, standardmäßig `default`),
`provider` (optional `smtp`, `mailjet` oder `mandrill`, standardmäßig `smtp`),
`host` (nur für SMTP erforderlich), `from` (erforderliche Absenderadresse),
`port` (optionale Ganzzahl von 1 bis 65535), `security` (optional
`implicit_tls`, `starttls` oder `local_plaintext`), `username` und `password`
(optionale Zeichenketten, aber nur gemeinsam), sowie `ca_certificate` (optionaler
Pfad zu PEM-Datei). Das Paar aus `tenant_id` und `account_id` muss eindeutig
sein. Es sind 1 bis 1.000
Einträge und höchstens 64 KiB erlaubt; unbekannte Felder, Symlinks und
Dateimodi mit Gruppen-/Weltzugriff werden abgewiesen. Ohne `port` gelten 465
für `implicit_tls`, 587 für `starttls` und 25 für `local_plaintext`; ohne
`security` gilt `implicit_tls`. Das optionale CA-Zertifikat folgt den Regeln
von `ZELYRA_SMTP_CA_CERT`: reguläre Datei ohne Symlink bis 128 KiB. Alle
SMTP-Hosts müssen exakt in `[network].allowed_hosts` stehen.

```toml
[[accounts]]
tenant_id = 7
account_id = "default"
host = "smtp.example.test"
security = "starttls"
username = "tenant-seven-user"
password = "durch-ein-secret-ersetzen"
from = "Firma <mail@example.test>"

[[accounts]]
tenant_id = 7
account_id = "billing"
host = "smtp-billing.example.test"
security = "starttls"
username = "tenant-seven-billing"
password = "durch-ein-secret-ersetzen"
from = "Abrechnung <billing@example.test>"

[[accounts]]
tenant_id = 8
host = "smtp.example.test"
security = "starttls"
username = "tenant-eight-user"
password = "durch-ein-secret-ersetzen"
from = "Firma <mail@example.test>"
```

Die Konten bleiben in der serverseitigen Datei und werden nicht in der
Datenbank gespeichert. Debug-Ausgaben redigieren Benutzername und Passwort.
Der Prozess liest die Konfiguration beim Start; nach Änderungen müssen
Webprozess und Outbox-Worker neu gestartet werden. Passwortwiederherstellung
verwendet weiterhin die einzelnen `ZELYRA_SMTP_*`-Variablen.
Bei API-Anfragen stammt die Outbox-Mandanten-ID aus der verifizierten Sitzung;
der Worker verwendet den gespeicherten Wert für die Auswahl. Fehlende,
unbekannte oder abweichende Mandanten werden abgewiesen, ohne globales
Ersatzkonto. `mail_queue(...)` nutzt weiterhin das Konto `default`.
`mail_queue_account(account_id, recipient, subject, text, ...)` wählt ein
anderes Konto nur dann aus, wenn die Funktion die passende
`Email(accounts: ["billing"])`-Berechtigung deklariert und das Konto für den
verifizierten Mandanten konfiguriert ist. Diese Funktionsberechtigung begrenzt
die Auswahl; die API-Route muss zusätzlich die passende Rollenberechtigung
prüfen. Deklariere die API mit `validates` für eine Tabelle, die mit
`scoped by tenant_id` mandantengebunden ist. Die Webschicht prüft die aktive
Mitgliedschaft der Sitzung und übergibt den vertrauenswürdigen Mandantenkontext;
eine übermittelte Mandanten-ID als API-Eingabe wird abgelehnt. Rollenrechte
werden für diesen geprüften Mandanten bei jeder Anfrage neu geladen, damit ein
Widerruf sofort gilt.

Die Prozessumgebung hat Vorrang vor `.env`; relative Konfigurations- und
Zertifikatspfade werden relativ zum Projektverzeichnis aufgelöst. Im
Compose-Projekt wird `./secrets` schreibgeschützt nach
`/run/zelyra-secrets` eingebunden und die Dateivariable auf
`/run/zelyra-secrets/mail-accounts.toml` abgebildet. Private CA-Dateien aus
diesem Verzeichnis benötigen im Container einen absoluten Pfad wie
`/run/zelyra-secrets/smtp-ca.pem`.

## SMTP-Relays

Relays mit SMTP-Zugang verwenden dieselbe Transportkonfiguration. Mailjet nennt
`in-v3.mailjet.com`; Port `587` wird mit `starttls`, Port `465` mit
`implicit_tls` verwendet. Als Benutzername dient der Mailjet-API-Key, als
Passwort der Secret Key. Mailchimp Transactional (ehemals Mandrill) verwendet
`smtp.mandrillapp.com`; Port `587` mit `starttls` oder `465` mit
`implicit_tls`. Der SMTP-Benutzername kann die Kontaktadresse des Kontos sein,
das Passwort ist ein aktiver Transactional-API-Key. Marketingkampagnen sind
kein Teil dieses SMTP-Versandwegs. Domain- und Relayfreigaben müssen beim
jeweiligen Anbieter separat eingerichtet sein.

Beide Profile verwenden die oben gezeigten SMTP-Parameter; `.env` enthält echte
Zugangsdaten nur lokal bzw. auf dem Server. Mandantenspezifische Konten nutzen
stattdessen `ZELYRA_MAIL_ACCOUNTS_FILE`. Die festen HTTP-API-Adapter und
signierten Mandrill-Zustell-Callbacks sowie die tenant-autorisierte
Zustellübersicht und Retry-Routen folgen unten. Echte Anbieterabnahme und eine
grafische Verwaltungsseite bleiben offen.

Anbieterhinweise: [Mailjet SMTP-Parameter](https://documentation.mailjet.com/hc/en-us/articles/360043229473-How-can-I-configure-my-SMTP-parameters),
[Mailchimp Transactional SMTP](https://mailchimp.com/developer/transactional/docs/smtp-integration/).

## Transaktionale HTTPS-API-Konten (Kandidat 1.9.7)

Die Mandantenkonten-Datei unterstützt außerdem HTTPS-Adapter mit festen
Endpunkten. Sie verwenden dieselbe geprüfte Nachricht und dieselben
Anhangsgrenzen wie SMTP. Erlaube `email` und `database` in den Projekt-
Capabilities und exakt den Anbieterhost in `[network].allowed_hosts`. Weder
Nachricht noch Kontendatei können Endpunkt oder Weiterleitung bestimmen.

```toml
[[accounts]]
tenant_id = 8
account_id = "transactional"
provider = "mailjet"
api_key = "mailjet-oeffentlicher-key-ersetzen"
api_secret = "mailjet-geheimer-key-ersetzen"
from = "Firma <mail@example.test>"

[[accounts]]
tenant_id = 9
provider = "mandrill"
api_key = "mailchimp-transactional-api-key-ersetzen"
mandrill_webhook_url = "https://mail.example.test/__zelyra/mail/webhooks/mandrill"
mandrill_webhook_key = "mandrill-webhook-signierschluessel-ersetzen"
from = "Firma <mail@example.test>"
```

`tenant_id` ist die erforderliche nichtnegative Mandanten-ID. `provider` ist
`mailjet` oder `mandrill`; `account_id` ist optional (Standard `default`) und
muss je Mandant eindeutig sein. `api_key` ist für beide Anbieter erforderlich;
Mailjet benötigt zusätzlich `api_secret`. Die beiden Webhook-Felder sind
optional und nur für Mandrill erlaubt:

| Feld | Typ, Standard und Bedingung | Sicherheit und Präzedenz |
|---|---|---|
| `mandrill_webhook_url` | HTTPS-URL mit festem Pfad `/__zelyra/mail/webhooks/mandrill`, maximal 2.048 Byte; kein Standardwert. Zusammen mit dem Schlüssel setzen. Ein Query-String ist erlaubt und muss exakt der Anbieterregistrierung entsprechen. | Betreiberkontrollierte Mandantenkonten-Datei (`ZELYRA_MAIL_ACCOUNTS_FILE`); Requests können den Wert nicht überschreiben. Reguläre Datei ohne Symlink, Modus `0600` oder strenger. Wird von `zelyra serve` gelesen. |
| `mandrill_webhook_key` | Zeichenfolge mit 1–512 Byte; kein Standardwert. Zusammen mit der URL erforderlich. | Geheimer Signierschlüssel, getrennt von `api_key`; Debug-Ausgaben redigieren ihn, beim Verwerfen wird er überschrieben. Nur gültige Providersignaturen autorisieren Callback-Verarbeitung. |

Beide Felder fehlen standardmäßig. Sie haben keine eigene Projekt-/Umgebungs-
Präzedenz; allein die serverseitige Kontendatei ist ihre Quelle. Die Callback-
Route benötigt keine Benutzerrolle, weil jede Anfrage mit der konfigurierten
HMAC-Signatur authentifiziert wird. Führe nach einem Upgrade einer bestehenden
Outbox `zelyra outbox setup main.zyl` aus, damit die Provider-Ereignistabelle
angelegt wird.

Mailjet verwendet die Send API v3.1 mit HTTPS-Basic-Authentifizierung
(`api_key` als Benutzername und `api_secret` als Passwort) am festen Endpunkt
`https://api.mailjet.com/v3.1/send`. Mailchimp Transactional sendet API-Key und
Nachricht an `https://mandrillapp.com/api/1.4/messages/send.json`. Host, Port
und TLS-Modus können in der Kontendatei nicht geändert werden. Zugangsdaten
bleiben in der privaten Datei und werden in Debug-Ausgaben redigiert. Der
Worker verwendet den Public-only-HTTPS-Transport, prüft Zertifikate, schaltet
Proxys und Weiterleitungen ab, setzt ein Timeout von 10 Sekunden und begrenzt
Antworten auf 32 KiB. Anbieterfehlertexte und Zugangsdaten werden nicht in
Anwendungsfehler übernommen.
Jeder API-Versand überträgt außerdem die opake Zelyra-Outbox-Ereignis-ID als
Mailjet-`CustomID` oder im Mandrill-Feld
`metadata.zelyra_outbox_event_id`. Dieser Zuordnungswert enthält keine
Nachrichten-Payload und bestätigt selbst keine Empfängerzustellung. Siehe die
Anbieterdokumentation zu [Mailjet Custom IDs](https://dev.mailjet.com/docs/email-api/send-api-v31/tag-email-messages)
und [Mailchimp-Transactional-Metadaten](https://mailchimp.com/developer/transactional/docs/tags-metadata/).
Das Callback-Verfahren steht in der Dokumentation zu
[Mailchimp-Transactional-Webhooks](https://mailchimp.com/developer/transactional/guides/track-respond-activity-webhooks/).
Mailjet empfiehlt HTTPS mit Basic-Authentifizierung für Callbacks
([Webhook-Überblick](https://dev.mailjet.com/docs/email-api/webhooks/webhooks-overview));
Zelyra nimmt diese unsignierten Callbacks nicht an.

Der Outbox-Status `delivered` bedeutet, dass der Anbieter den Sendeversuch
angenommen hat; er beweist keine Zustellung beim Empfänger. Für Mailchimp
Transactional (Mandrill) können `mandrill_webhook_url` und
`mandrill_webhook_key` gemeinsam konfiguriert werden. Registriere exakt diese
HTTPS-URL bei Mandrill, einschließlich eines etwaigen Query-Strings. Der
Schlüssel stammt aus der Webhook-Konfiguration und ist getrennt von `api_key`;
er wird redigiert und beim Freigeben des Kontospeichers überschrieben. Der feste
Callback `POST /__zelyra/mail/webhooks/mandrill` prüft
`X-Mandrill-Signature` anhand der konfigurierten URL und der URL-dekodierten
Form-Felder nach Mandrills HMAC-SHA1-Verfahren. Der eingehende Host-Header wird
nicht als URL-Grundlage verwendet. Requests sind auf 1 MiB und Batches auf
1.000 Ereignisse begrenzt. Gespeichert werden nur finale Ereignisse
`delivered`, `hard_bounce`/`soft_bounce`, `reject` und `spam` samt Anbieterzeit.
Die Korrelation über `metadata.zelyra_outbox_event_id` prüft Tenant, Konto und
Empfänger; Wiederholungen sind idempotent. Ereignis-Payload und Empfängeradresse
werden nicht in die Provider-Ereignistabelle kopiert. Nach einem Upgrade einer
bestehenden Outbox führe `zelyra outbox setup main.zyl` erneut aus, damit die
Tabelle angelegt wird. Mailjet-Callbacks werden nicht angenommen, weil Mailjet
keine signierten Requests dafür bereitstellt.

Provider-Callback-Metadaten lassen sich löschen, ohne die Outbox-Nachricht zu
entfernen. `zelyra outbox prune-provider-events main.zyl --before
<RFC3339-UTC-Zeit>` zeigt zuerst die Anzahl der Callback-Zeilen anhand ihrer
serverseitigen `received_at`-Zeit. Füge `--confirm` erst nach Prüfung der
Vorschau hinzu. Es gibt keine automatische Standardfrist; wähle den Stichtag
gemäß der freigegebenen Aufbewahrungsregel der Installation. Zum Anwenden ist
eine unverknüpfte Audit-Tabelle aus der ersten `auth`-Definition des Projekts
erforderlich. Löschung und Audit-Eintrag laufen in derselben Datenbanktransaktion;
`mail.delivery.provider_events.pruned` speichert Stichtag und Zeilenzahl ohne
Benutzer-ID. Verkettete Audit-Tabellen werden nicht unterstützt.

Eine tenant-autorisierte, payloadfreie Zustellübersicht ist unter
`GET /__zelyra/mail/delivery` verfügbar, wenn das Projekt tenant-scoped Tabellen
und eine `auth`-Route mit Audit-Tabelle definiert. Weise der Tenant-Rolle
`mail.delivery.view` zu. Wähle den Tenant über den verifizierten Query-Parameter
`tenant_id` oder den Header `X-Zelyra-Tenant`; Zelyra prüft die aktive
Mitgliedschaft vor der Abfrage. `limit` ist standardmäßig 50 und auf 1..100
begrenzt; `offset` ist standardmäßig 0 und auf 1.000.000 begrenzt. Die Antwort
enthält nur Ereignis-ID, Outbox-Status, Versuchszahl, Provider-Callbackstatus
und Zeitstempel; Empfänger,
Betreff, Nachrichtentext, Anhänge und Anbieterehlertexte fehlen. Erfolgreiche
Abrufe werden als `mail.delivery.view` in der konfigurierten Audit-Tabelle
protokolliert. Jede Antwort nutzt `Cache-Control: no-store`. Das Feld
`providerStatus` erscheint erst nach einem unterstützten signierten Callback
und unterscheidet Zustellung, Bounce, Ablehnung und Spam von der Annahme durch
den Anbieter. Diese
API erfordert unter PostgreSQL eine unverknüpfte Audit-Tabelle; verkettetes
PostgreSQL-Audit wird weiterhin nicht unterstützt. Die Übersicht bleibt
schreibgeschützt; Wiederholungen verwenden eine separate Route, eine grafische
Verwaltungsseite gibt es nicht. Ein erschöpftes Mail-Ereignis kann über
`POST /__zelyra/mail/delivery/{event_id}/retry` manuell erneut eingereiht werden.
Weise dafür getrennt vom Lesezugriff `mail.delivery.retry` zu. Die Route verlangt
einen verifizierten Tenant und eine Sitzung, protokolliert die Retry-Anfrage in
der Audit-Tabelle und setzt den Zähler nur zurück, wenn das Ereignis erschöpft,
unverleast und diesem Tenant zugeordnet ist. Sie liefert `202` bei Einreihung
und dasselbe `404` bei fehlender, nicht geeigneter oder fremder Ereignis-ID.
Anschließend gilt die normale begrenzte Worker-Retry-Policy.
Echte Anbieterabnahme bleibt offen. Automatische Tests kontaktieren keine
echten Anbieter-Konten.
Maßgeblich sind die offiziellen Dokumente zur
[Mailjet Send API](https://dev.mailjet.com/docs/email-api/send-api-v31/send-basic-email),
[Mailjet-Authentifizierung](https://dev.mailjet.com/docs/email-api/email-api-overview/authentication)
und zur [Mailchimp Transactional Send API](https://mailchimp.com/developer/transactional/api/messages/send/).

## Einreihen und zustellen

`mail_queue` ist eine Anweisung, die nur direkt in einer Datenbank-
`transaction` vorkommen darf. Sie erwartet Empfänger, Betreff, Text und
optional einen HTML-Text. Header-Injection und zu große Nachrichten werden
vor dem Einfügen abgewiesen. Argumente müssen Werte oder nebenwirkungsfreie
Ausdrücke sein.

```zelyra
pub fn deliver_mail(event_id: String, event_type: String, payload_json: String) -> Bool uses Email {
  if event_type == "zelyra.mail.send" {
    match mail_deliver(event_id, payload_json) {
      Ok(_) => { return true }
      Err(_) => { return false }
    }
  }
  return false
}

fn main() uses Email, Database(write) {
  transaction {
    mail_queue("kunde@example.test", "Willkommen", "Willkommen bei Zelyra", "<p>Willkommen bei Zelyra</p>")
  }
}
```

Richte die Outbox-Tabelle einmalig ein und stelle dann ausdrücklich eine
fällige Nachricht zu oder starte den Worker, bis kein zugeordnetes Ereignis
mehr fällig ist:

```sh
zelyra outbox setup main.zyl
zelyra outbox run main.zyl --handler zelyra.mail.send=deliver_mail --once
```

Die Outbox-CLI verwendet die im Projekt deklarierte Datenbank und unterstützt
MariaDB, MySQL und PostgreSQL. `zelyra outbox setup` legt die passende Tabelle
ausdrücklich an. Einreihung von PostgreSQL-Mail, Worker-Wiederholung/-Recovery
und CLI-Inspektion werden in CI mit einer echten Wegwerfdatenbank geprüft.
Fehlgeschlagene Zustellungen werden wiederholt; die Zustellung
erfolgt mindestens einmal. Ein Worker kann ausfallen, nachdem das Relay die
Nachricht angenommen hat, aber bevor die Outbox die Quittierung speichert.
Dadurch sind Duplikate möglich. Zelyra verwendet die stabile Outbox-Ereignis-ID
als Nachrichten-ID. Das erleichtert die Diagnose, garantiert aber keine
genau-einmalige Zustellung. Die Outbox ist keine allgemeine Queue-Plattform.

Der SMTP-Ende-zu-Ende-Test sendet nur an eine Loopback-Senke und läuft in CI
mit MariaDB und PostgreSQL. Er prüft Text/HTML, einen zugestellten `.ics`-
Anhang, TLS-Ablehnung mit Retry, vertrauenswürdige Zustellung und Timeouts:

```sh
DATABASE_URL=mariadb://user:password@127.0.0.1:3306/app \
  bash tests/mail-outbox-e2e.sh
```

## Serverseitige PDF-Dateien (1.0.7)

`render_pdf("ViewName", datensatz)` liefert `Bytes`. Der View-Name muss als
Stringliteral auf einen im selben Programm deklarierten `view` zeigen; die
Daten sind ein Record oder eine `Map<String, T>`. `{feld}`-Platzhalter werden
mit HTML-Escaping eingesetzt. View-Collection-Blöcke wie `for line in lines {
... }` werden für Arrays von Records ausgewertet. Unbekannte Views und falsche
Datentypen scheitern beim Prüfen beziehungsweise bei der Ausführung.

Der lokale Renderer benötigt weder Browser noch CDN oder Systemprogramm. Er
erstellt ein paginiertes, durchsuchbares PDF aus dem sichtbaren Text der View.
HTML-Tags und CSS werden nicht als Layout-Engine interpretiert; Bilder,
Diagramme, Schriften, Farben und präzise Tabellenlayouts werden nicht in die
PDF-Geometrie übernommen. Für eine originalgetreue grafische Druckansicht
bleibt die browserbasierte Druckansicht der Anwendung zuständig. Die
serverseitige Variante ist für schlichte textbasierte Geschäftsdokumente
gedacht. Sie begrenzt HTML-Eingabe und expandierte View auf jeweils 2 MiB,
Collection-Blöcke auf 10.000 Datensatzzeilen und das Dokument auf 200 Seiten.
Zeichen außerhalb der unterstützten WinAnsi-Schrift werden als `?` ausgegeben.

Für einen Versand ohne HTML-Text nimmt `mail_queue` fünf Argumente an:
Empfänger, Betreff, Text und Dateiname plus Inhalt. `Bytes` muss ein durch
`render_pdf` erzeugtes PDF sein; ein `String` ist nur mit einem literalen
`.ics`-Dateinamen zulässig und wird als `text/calendar` validiert. Enthält das
Kalenderobjekt genau eine unterstützte `METHOD`-Eigenschaft (`PUBLISH`,
`REQUEST` oder `CANCEL`), erhält der MIME-Typ denselben `method`-Parameter. Mit
HTML-Alternative sind es sechs Argumente; der HTML-Text steht an vierter
Stelle. Je Nachricht ist höchstens ein PDF oder iCalendar-Anhang mit maximal
2 MiB erlaubt. Dateinamen dürfen keine Pfade enthalten. Die Outbox-Payload ist
auf 3 MiB begrenzt. Der Versand bleibt eine Transaktion der gewählten
MariaDB-/PostgreSQL-Datenbank und erfolgt
über den vorhandenen, ausdrücklich gestarteten Worker:

```zelyra
transaction {
    mail_queue(
        "kunde@example.test",
        "Rechnung " + invoice.number,
        "Ihre Rechnung ist beigefügt.",
        "rechnung-" + invoice.number + ".pdf",
        render_pdf("InvoicePrint", invoice)
    )
}
```

Einen iCalendar-Anhang kann die Anwendung mit dem nativen Kalender-Renderer
erstellen und in derselben fachlichen Transaktion einreihen:

```zelyra
match calendar_icalendar_result(events, generated_at) {
    Ok(invitation) => {
        transaction {
            mail_queue("kunde@example.test", "Kalendertermine", "Die Kalenderdatei ist beigefügt.", "termine.ics", invitation)
        }
    }
    Err(message) => { print(message) }
}
```

Für interaktive Terminmeldungen erzeugt `calendar_icalendar_request_result`
neue Anforderungen und Änderungen; `calendar_icalendar_cancel_result`
erzeugt Stornos. Beide liefern einen Kalender-`String`, der als `.ics`-Inhalt
an `mail_queue` übergeben werden kann. Der MIME-Parameter `method` entspricht
dem eingebetteten `METHOD`-Wert. Für Kalenderabonnements bleibt der reine
Feed-Renderer `calendar_icalendar_result` verfügbar.

Das vollständige prüfbare Beispiel steht in
[`examples/pdf_mail_outbox/main.zyl`](../examples/pdf_mail_outbox/main.zyl). Diese
API fügt keinen untrusted HTML-Mailtext ein; der optionale HTML-Body muss
weiterhin vom Anwendungscode sicher erstellt werden.
