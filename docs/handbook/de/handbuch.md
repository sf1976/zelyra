# Das Zelyra-Handbuch

**Von den Grundlagen bis zur datenbankgestützten Webanwendung. Absicht beschreiben. Korrektheit beweisen.**

[English edition](/handbook) · Deutsch

Willkommen beim vollständigen Zelyra-Handbuch. Es umfasst sowohl das didaktische Lehrbuch **»Zelyra lernen – Verständlich programmieren von den Grundlagen bis zur eigenen Anwendung«** (Teil I bis X, Kapitel 1 bis 43) als auch das **technische Referenzhandbuch** (Abschnitte 1 bis 36), ausführliche **Anhänge** (A bis K) und eine aktuelle Ergänzung zu Funktionen und Grenzen der 1.9.0-Entwicklung.

## Versionsstand

**Zelyra 1.8.0 ist das letzte veröffentlichte stabile Release.** Version 1.9.0
ist ein Entwicklungszweig und noch nicht freigegeben. Die Sprachkompatibilitäts-
linie bleibt `0.1`. Versionsnummern in den Lernbeispielen bezeichnen teilweise
das Beispielprojekt; sie sind nicht automatisch Zelyra-Compiler-Versionen.
Der experimentelle Laravel-Migrator (`zelyra migrate laravel`) wurde mit
Zelyra 1.1.2 aus dem Produkt entfernt.

### Chronologische Release-Folge

Die folgende Übersicht richtet sich nach den stabilen, veröffentlichten
GitHub-Releases und -Tags, Stand 28. November 2026. Vorabversionen wie `rc`
oder `alpha` sind nicht enthalten. Patch-Releases sind zusammengefasst;
übersprungene Versionsnummern erscheinen nicht als Releases.

| Reihenfolge | Veröffentlichte Versionen | Entwicklungsschwerpunkt |
| --- | --- | --- |
| Vor 1.0 | `0.1.38`, `0.1.40`–`0.1.43`, `0.1.43.1`, `0.1.45`, `0.1.50`; danach `0.2.0`, `0.3.0`, `0.4.0`, `0.5.0`, `0.6.0`, `0.7.0`, `0.8.0`, `0.9.0`–`0.9.9` | Sprachkern, Compiler, Studio und erste Anwendungsabläufe; siehe [Release `v0.9.9`](https://github.com/sf1976/zelyra/releases/tag/v0.9.9). |
| 1 | `1.0.0` | Erste produktive Veröffentlichung. |
| 2 | `1.0.1`–`1.0.7` | Installations- und Tutorialpflege, Standardbibliothek und Spracherweiterungen; siehe [1.0.7](../../release-notes/1.0.7.de.md). |
| 3 | `1.1.0`–`1.1.2`, `1.1.5` | Studio, Sprachdienste, Entfernung des Laravel-Migrators und natives Paket-/Modulsystem; siehe [1.1.5](../../release-notes/1.1.5.de.md). |
| 4 | `1.2.5`–`1.2.17`, `1.2.21`–`1.2.29`, `1.2.31`–`1.2.56` | Betrieb, Pakete, Mandantensicherheit, CRUD-Aktionen, Importwerkzeuge und Studio; siehe [1.2.56](../../release-notes/1.2.56.de.md). |
| 5 | `1.3.0`, `1.3.1`, `1.3.5`, `1.3.6` | Kanonisches Projektlayout, Architekturprüfung und anschließende Wartungsreleases; siehe [1.3.0](../../release-notes/1.3.0.de.md). |
| 6 | `1.4.0` | Deklarative Tests, LSP und Compiler-/Laufzeitparität für Assertions; siehe [Release-Notizen](../../release-notes/1.4.0.de.md). |
| 7 | `1.5.0` | Zustandsmaschinen, Rollen, Vier-Augen-Prinzip und deklarative Workflows; siehe [Release-Notizen](../../release-notes/1.5.0.de.md). |
| 8 | `1.6.0` | Währungssichere Geldwerte, Ledger, Auditdaten und E-Rechnungs-XML; siehe [Release-Notizen](../../release-notes/1.6.0.de.md). |
| 9 | `1.7.0` | Informationsfluss, Datenschutz, ressourcengenaue Capabilities und geprüfte Autorisierung; siehe [Release-Notizen](../../release-notes/1.7.0.de.md). |
| 10 | `1.8.0` | Unabhängige Proof-Prüfung, semantische Sicherheits-Diffs, signierte Deployment-Bundles, Erklärprotokolle und opt-in Wasm; siehe [Release-Notizen](../../release-notes/1.8.0.de.md). |

Die veröffentlichten Reihen überspringen `1.1.3`–`1.1.4`, `1.2.0`–`1.2.4`,
`1.2.18`–`1.2.20`, `1.2.30` und `1.3.2`–`1.3.4`; diese Nummern sind keine
veröffentlichten stabilen GitHub-Releases.
Release-Notizen zu geplanten oder unveröffentlichten Versionsständen ändern
diese Reihenfolge nicht. Die [vollständige Release-Übersicht auf GitHub](https://github.com/sf1976/zelyra/releases)
enthält die einzelnen veröffentlichten Artefakte.

### Funktionsumfang des stabilen Stands 1.8.0

- **Sprache und Typsystem:** typisierte Funktionen, unveränderliche Bindings, generische Records und Enums, payloadtragende Enums, benannte Funktionsreferenzen (`&name`), exhaustive `match`-Prüfung, exakte Dezimalrechnung, Datums-/Zeittypen, Contracts (`requires`, `ensures`) und deklarierte Capabilities.
- **Spracherweiterungen und Laufzeit:** wertliefernde `if`-Ausdrücke, Record-Updates, typisierte Lambdas und Pipelines, Match-Guards, Tupel, nominale Id-Aliase, globale Schrittbegrenzung, lokales Text-PDF-Rendering und transaktionale PDF-Mail-Anhänge.
- **Datenbanken und CRUD:** typisiertes parametrisiertes SQL, relationale Joins, Mandantenisolation, Fremdschlüssel, Validierungen, Lifecycle-Guards, transaktionale Master-Detail-Formulare und kontrollierte Schemaänderungen. Die geprüften Datenbankpfade sind in der [Datenbankmatrix](../../database-support.de.md) abgegrenzt.
- **Geschäftsprozesse:** deklarative Zustandsmaschinen und Workflows, Rollen- und Vier-Augen-Regeln, währungssichere Werte, Ledger und bitemporale Auditdaten.
- **Prüfung und Datenschutz:** `zelyra test`, LSP, `zelyra verify`, die sechs Evidenzklassen, Datenschutz- und Autorisierungsanalysen sowie der unabhängige Checker `zelyra-proof-check`.
- **Deployment und Studio:** reproduzierbare Quellcode-Bundles mit SBOM und Attestierung, `zelyra diff-verify`, erklärbare Entscheidungsprotokolle, lokales Zelyra Studio und opt-in Wasm ohne Host-Capabilities.
- **Ausführung:** Der AST-Interpreter bleibt Standard. MIR und Bytecode sind opt-in; Bytecode wird erst Standard, wenn volle Parität und ein gemessener Nutzen für den freizugebenden Umfang belegt sind.

### Entwicklungsstand 1.9.0

Die 1.9.0-Arbeit ist unveröffentlicht. Der aktuelle Umfang umfasst formale
Semantik, begrenzte SMT-Vorbedingungen, Resilienz, geprüfte additive
Schemaänderungen und Studio-Erweiterungen. Offene Grenzen und Freigaben stehen
in der [1.9-Ergänzung](release-1.9.0.md), den [Release-Notizen](../../release-notes/1.9.0.de.md)
und der [Roadmap](../../ROADMAP.de.md).

Weitere Installations-, Datenbank-, Mail- und Betriebsgrenzen stehen in der
[Studio-Anleitung](../../studio.de.md), der [Mail-Anleitung](../../mail.de.md)
und der oben verlinkten Datenbankmatrix.

### Entwicklungsstand und vereinbarte Architektur

Das letzte stabile Release ist **1.8.0**; der Arbeitszweig **1.9.0** ist noch nicht freigegeben. Den laufenden Stand hält die [Zelyra-Roadmap](../../ROADMAP.de.md) fest.

- **Residente Zeitpläne und integrierter Scheduler (✅ Implementiert):** Commands und fünfteilige numerische Zeitpläne (`schedule <name> { cron: "..."; timezone: "..."; command: ... }`) werden direkt im Zelyra-Quelltext deklariert. Eine wöchentliche Ausführung samstags um 12:00 Uhr verwendet beispielsweise `cron: "0 12 * * 6"` und `timezone: "Europe/Berlin"`. Der integrierte residente Scheduler läuft automatisch innerhalb des aktiven Zelyra-Dienstes (`zelyra service` bzw. `zelyra serve`). An jeder Minutengrenze wertet er fällige Zeitpläne aus und reiht Jobs transaktional in die MariaDB-Outbox ein. Ein serieller Lease-Worker (`zelyra schedule jobs`) verarbeitet Aufgaben zuverlässig mit automatischer Verlängerung und begrenzten Wiederholungen. Eine manuelle `crontab -e`-Konfiguration auf dem Host ist für den regulären Zelyra-Betrieb **nicht erforderlich**. Der Befehl `zelyra schedule export` dient lediglich als optionale Vorschau oder Export für externe Drittsysteme; Zelyra überschreibt niemals ungefragt fremde Crontabs.
- **Betriebssystemdienste (✅ Implementiert):** `zelyra service install --port <port>` richtet einen systemd-Benutzerdienst auf einem festen Port ein. `zelyra service status`, `restart`, `change --port <port>` und `remove` verwalten den Lebenszyklus mit atomarem Rollback bei Fehlern.
- **Kanonische Projektstruktur und Vertical Slices (✅ Implementiert):** `--layout standard` erzwingt eine getrennte Verzeichnisstruktur (`schema/`, `domain/`, `routes/`, statisches `public/`). `strict_architecture = true` prüft Architekturverletzungen (`E-ARCH-001`), und `zelyra migrate-layout --check` bietet eine deterministische Migrationsvorschau.
- **Erweiterbare CRUD- und TableView-Seiten (✅ Implementiert):** Generierte Create- und Edit-Seiten stellen typgeprüfte Erweiterungspunkte bereit (`crud.view.create`, `crud.view.edit`), und Tabellenansichten unterstützen Feldhilfen und formatierte Zeilenaktionsslots.
- **Mandantensicherheit und zusammengesetzte Fremdschlüssel (✅ Implementiert):** `table ... scoped by tenant_id: TenantId` erzwingt die Mandantentrennung auf Datenbankebene über zusammengesetzte Fremdschlüssel. `unique within tenant` verhindert Kollisionen bei mandanteneigenen Nummernfolgen.
- **Tabelleninvarianten und Validierungsregeln (✅ Implementiert):** Typgeprüfte Invarianten auf Tabellenebene (`validate`) werden in Formularen und CRUD vor jedem Schreibvorgang evaluiert.
- **Lifecycle-Guards und Master-Detail-CRUD mit mehreren Kind-Sammlungen (✅ Implementiert):** GoBD-Sperren für `edit` und `delete` (`guard`), transaktionale Erfassung mehrerer 1:N-Kinddatensammlungen (`has_many`) mit serverseitigen Aggregaten und API-Mandantenvalidierung aus geprüften Sitzungen.
- **Generierte `.env`:** Bei Projektvorlagen enthält `.env` neben aktiven Einstellungen auch auskommentierte Konfigurationsbeispiele. Kommentarzeilen dienen der Dokumentation: Sie werden weder als Shell-Skripte noch von Compose als Befehle interpretiert. Zugangsdaten gehören in die geschützte lokale `.env`, niemals in Git oder Quellcode.
- **Datenbankentwicklung:** Zelyra-Projekte beschreiben Schemata deklarativ über Zelyra-Tabellen. `zelyra db plan`, `apply` und `history` sind die maßgeblichen Werkzeuge; Laravel-Migrationsdateien sind keine Laufzeitvoraussetzung. Der frühere experimentelle Laravel-Migrator wurde aus dem Zelyra-Produkt entfernt.
- **Aktueller Entwicklungszweig 1.9.0:** optionale SMT-Schnittstelle, verifizierte Resilienzpfade, phasenweise additive Migrationen und lokale Studio-/Observability-Erweiterungen. Siehe [Ergänzung und Einschränkungen](release-1.9.0.md); aus geplanten oder laufenden Prüfungen wird keine Freigabe abgeleitet.

### Zeitpläne und Outbox im Betrieb

In Zelyra-Projekten richtet das System bei der Bereitstellung alle erforderlichen Outbox- und Scheduler-Tabellen idempotent ein. Der residente Scheduler wird automatisch gestartet, sobald das Projekt über den Dienst (`zelyra service`) oder `zelyra serve` betrieben wird.

Folgende Befehle stehen zur Inspektion und Verwaltung bereit:

~~~bash
zelyra check main.zyl
zelyra task list main.zyl
zelyra schedule list main.zyl
zelyra schedule jobs main.zyl
zelyra schedule status main.zyl
~~~

Ein manueller Cron-Eintrag auf dem Host (`crontab -e`) ist für den regulären Betrieb nicht erforderlich. Für den Fall, dass ein bestehendes externes Überwachungssystem oder ein externer Server-Scheduler die Zelyra-Befehle ansteuern soll, kann mit:

~~~bash
zelyra schedule export main.zyl --format cron --output deploy/zelyra.cron
~~~

eine exportierbare Cron-Vorschau erzeugt werden. `zelyra schedule export` überschreibt keine vorhandene Datei und greift nicht in die System-Crontab ein. Die unterstützten Umgebungsvariablen stehen in der [Environment-Referenz](https://github.com/sf1976/zelyra/blob/main/docs/env.md); die detaillierte Scheduler- und Task-Architektur wird in [Kapitel 28](#28-systemd-dienste-scheduler-und-jobs) behandelt.

## Statuszeichen

- ✅ **Implementiert und geprüft:** im dokumentierten Funktionsumfang vorhanden und durch die angegebenen Quellen belegt.
- 🧪 **Experimentell:** vorhanden, aber noch jung oder eingeschränkt.
- 🗺️ **Geplant:** Teil der Sprachvision, noch nicht zuverlässig verfügbar.
- ❌ **Derzeit nicht verfügbar:** im aktuellen CLI nicht vorhanden.

## Inhaltsverzeichnis

### Zelyra lernen – Das Lehrbuch

- **[TEIL I – ZELYRA UND PROGRAMMIERUNG VERSTEHEN](lehrbuch-grundlagen.md#teil-i-zelyra-und-programmierung-verstehen)**
  - [Kapitel 1: Willkommen bei Zelyra](lehrbuch-grundlagen.md#kapitel-1-willkommen-bei-zelyra)
  - [Kapitel 2: Wie ein Programm funktioniert](lehrbuch-grundlagen.md#kapitel-2-wie-ein-programm-funktioniert)
  - [Kapitel 3: Zelyra installieren und einrichten](lehrbuch-grundlagen.md#kapitel-3-zelyra-installieren-und-einrichten)
  - [Kapitel 4: Das erste Zelyra-Projekt](lehrbuch-grundlagen.md#kapitel-4-das-erste-zelyra-projekt)
- **[TEIL II – DIE GRUNDLAGEN DER SPRACHE](lehrbuch-grundlagen.md#teil-ii-die-grundlagen-der-sprache)**
  - [Kapitel 5: Werte und Datentypen](lehrbuch-grundlagen.md#kapitel-5-werte-und-datentypen)
  - [Kapitel 6: Variablen und Unveränderlichkeit](lehrbuch-grundlagen.md#kapitel-6-variablen-und-unveranderlichkeit)
  - [Kapitel 7: Operatoren und Ausdrücke](lehrbuch-grundlagen.md#kapitel-7-operatoren-und-ausdrucke)
  - [Kapitel 8: Ein- und Ausgaben](lehrbuch-grundlagen.md#kapitel-8-ein-und-ausgaben)
  - [Kapitel 9: Entscheidungen mit Bedingungen](lehrbuch-grundlagen.md#kapitel-9-entscheidungen-mit-bedingungen)
  - [Kapitel 10: Wiederholungen und Schleifen](lehrbuch-grundlagen.md#kapitel-10-wiederholungen-und-schleifen)
- **[TEIL III – PROGRAMME STRUKTURIEREN](lehrbuch-grundlagen.md#teil-iii-programme-strukturieren)**
  - [Kapitel 11: Funktionen und Prozeduren](lehrbuch-grundlagen.md#kapitel-11-funktionen-und-prozeduren)
  - [Kapitel 12: Verträge und Vorbedingungen (Design by Contract)](lehrbuch-grundlagen.md#kapitel-12-vertrage-und-vorbedingungen-design-by-contract)
  - [Kapitel 13: Sammlungen, Listen und Wörterbücher (Arrays & Maps)](lehrbuch-grundlagen.md#kapitel-13-sammlungen-listen-und-worterbucher-arrays-maps)
  - [Kapitel 14: Eigene Datentypen erstellen (Records & Tables)](lehrbuch-grundlagen.md#kapitel-14-eigene-datentypen-erstellen-records-tables)
  - [Kapitel 15: Module und Code-Organisation](lehrbuch-grundlagen.md#kapitel-15-module-und-code-organisation)
- **[TEIL IV – SICHERHEIT UND FEHLERBEHANDLUNG](lehrbuch-grundlagen.md#teil-iv-sicherheit-und-fehlerbehandlung)**
  - [Kapitel 16: Fehlerarten und ihre Ursachen](lehrbuch-grundlagen.md#kapitel-16-fehlerarten-und-ihre-ursachen)
  - [Kapitel 17: Fehler als Werte – Das Result-Muster](lehrbuch-grundlagen.md#kapitel-17-fehler-als-werte-das-result-muster)
  - [Kapitel 18: Das Nichts existiert nicht – Der sichere Umgang mit Option](lehrbuch-grundlagen.md#kapitel-18-das-nichts-existiert-nicht-der-sichere-umgang-mit-option)
  - [Kapitel 19: Tests und Qualitätssicherung](lehrbuch-grundlagen.md#kapitel-19-tests-und-qualitatssicherung)
- **[TEIL V – PRAKTISCHE DATENVERARBEITUNG](lehrbuch-grundlagen.md#teil-v-praktische-datenverarbeitung)**
  - [Kapitel 20: Arbeiten mit Dateien](lehrbuch-grundlagen.md#kapitel-20-arbeiten-mit-dateien)
  - [Kapitel 21: Datum, Uhrzeit, Zufall und strukturierte Daten](lehrbuch-grundlagen.md#kapitel-21-datum-uhrzeit-zufall-und-strukturierte-daten)
  - [Kapitel 22: Nebenläufigkeit und Hintergrundaufgaben](lehrbuch-grundlagen.md#kapitel-22-nebenlaufigkeit-und-hintergrundaufgaben)
- **[TEIL VI – DATENBANKEN MIT ZELYRA](lehrbuch-anwendungen.md#teil-vi-datenbanken-mit-zelyra)**
  - [Kapitel 23: Warum Zelyra die Datenbank direkt versteht](lehrbuch-anwendungen.md#kapitel-23-warum-zelyra-die-datenbank-direkt-versteht)
  - [Kapitel 24: Tabellen definieren und Daten modellieren](lehrbuch-anwendungen.md#kapitel-24-tabellen-definieren-und-daten-modellieren)
  - [Kapitel 25: Daten abfragen und verändern](lehrbuch-anwendungen.md#kapitel-25-daten-abfragen-und-verandern)
- **[TEIL VII – WEBANWENDUNGEN UND FORMULARE](lehrbuch-anwendungen.md#teil-vii-webanwendungen-und-formulare)**
  - [Kapitel 26: Webseiten ausgeben](lehrbuch-anwendungen.md#kapitel-26-webseiten-ausgeben)
  - [Kapitel 27: Formulare und Benutzereingaben](lehrbuch-anwendungen.md#kapitel-27-formulare-und-benutzereingaben)
  - [Kapitel 28: Das vollständige CRUD-Muster](lehrbuch-anwendungen.md#kapitel-28-das-vollstandige-crud-muster)
  - [Kapitel 29: Benutzer, Passwörter und Sitzungen](lehrbuch-anwendungen.md#kapitel-29-benutzer-passworter-und-sitzungen)
  - [Kapitel 30: APIs und Datenaustausch](lehrbuch-anwendungen.md#kapitel-30-apis-und-datenaustausch)
- **[TEIL VIII – DIE BESONDERHEITEN VON ZELYRA](lehrbuch-anwendungen.md#teil-viii-die-besonderheiten-von-zelyra)**
  - [Kapitel 31: Lesbarkeit als oberstes Gebot](lehrbuch-anwendungen.md#kapitel-31-lesbarkeit-als-oberstes-gebot)
  - [Kapitel 32: KI-Nativität – Warum Zelyra perfekt für KI-Assistenten ist](lehrbuch-anwendungen.md#kapitel-32-ki-nativitat-warum-zelyra-perfekt-fur-ki-assistenten-ist)
  - [Kapitel 33: Sicherheit durch Fähigkeiten (Capabilities)](lehrbuch-anwendungen.md#kapitel-33-sicherheit-durch-fahigkeiten-capabilities)
  - [Kapitel 34: Zelyra im Vergleich](lehrbuch-anwendungen.md#kapitel-34-zelyra-im-vergleich)
- **[TEIL IX – VOM ENTWURF ZUR FERTIGEN ANWENDUNG](lehrbuch-anwendungen.md#teil-ix-vom-entwurf-zur-fertigen-anwendung)**
  - [Kapitel 35: Software planen – Von der Idee zum Entwurf](lehrbuch-anwendungen.md#kapitel-35-software-planen-von-der-idee-zum-entwurf)
  - [Kapitel 36: Architektur und saubere Codestruktur](lehrbuch-anwendungen.md#kapitel-36-architektur-und-saubere-codestruktur)
  - [Kapitel 37: Konfiguration und Umgebungsvariablen](lehrbuch-anwendungen.md#kapitel-37-konfiguration-und-umgebungsvariablen)
  - [Kapitel 38: Fehlersuche und Optimierung](lehrbuch-anwendungen.md#kapitel-38-fehlersuche-und-optimierung)
  - [Kapitel 39: Bereitstellung und Betrieb](lehrbuch-anwendungen.md#kapitel-39-bereitstellung-und-betrieb)
- **[TEIL X – ABSCHLUSSPROJEKT UND WEITERFÜHRUNG](lehrbuch-anwendungen.md#teil-x-abschlussprojekt-und-weiterfuhrung)**
  - [Kapitel 40: Das große Abschlussprojekt: Vollständige Aufgabenverwaltung](lehrbuch-anwendungen.md#kapitel-40-das-grosse-abschlussprojekt-vollstandige-aufgabenverwaltung)
  - [Kapitel 41: Funktionsumfang und sicherer Betrieb](lehrbuch-anwendungen.md#kapitel-41-funktionsumfang-und-sicherer-betrieb)
  - [Kapitel 42: Dein Weg als Zelyra-Entwickler](lehrbuch-anwendungen.md#kapitel-42-dein-weg-als-zelyra-entwickler)
  - [Kapitel 43: Mit Zelyra Studio arbeiten](lehrbuch-anwendungen.md#kapitel-43-mit-zelyra-studio-arbeiten)

### Technisches Referenzhandbuch

- [1. Was Zelyra anders macht](technisches-referenzhandbuch.md#1-was-zelyra-anders-macht)
- [2. Installation](technisches-referenzhandbuch.md#2-installation)
- [3. Das erste Programm](technisches-referenzhandbuch.md#3-das-erste-programm)
- [4. Neues Projekt anlegen und CLI](technisches-referenzhandbuch.md#4-neues-projekt-anlegen-und-cli)
- [5. Variablen, Typen und Funktionen](technisches-referenzhandbuch.md#5-variablen-typen-und-funktionen)
- [6. Option, Result und Pattern Matching](technisches-referenzhandbuch.md#6-option-result-und-pattern-matching)
- [7. MariaDB und Tabellen](technisches-referenzhandbuch.md#7-mariadb-und-tabellen)
- [8. Schema prüfen und anwenden](technisches-referenzhandbuch.md#8-schema-prufen-und-anwenden)
- [9. Natives SQL](technisches-referenzhandbuch.md#9-natives-sql)
- [10. Webseiten](technisches-referenzhandbuch.md#10-webseiten)
- [11. Formulare](technisches-referenzhandbuch.md#11-formulare)
- [12. CRUD](technisches-referenzhandbuch.md#12-crud)
- [13. Authentifizierung und Berechtigungen](technisches-referenzhandbuch.md#13-authentifizierung-und-berechtigungen)
- [14. Capabilities](technisches-referenzhandbuch.md#14-capabilities)
- [15. Contracts und Verify](technisches-referenzhandbuch.md#15-contracts-und-verify)
- [16. Konfiguration und Geheimnisse](technisches-referenzhandbuch.md#16-konfiguration-und-geheimnisse)
- [17. Diagnosen und Fehlersuche](technisches-referenzhandbuch.md#17-diagnosen-und-fehlersuche)
- [18. Testen und Mitentwickeln](technisches-referenzhandbuch.md#18-testen-und-mitentwickeln)
- [19. Was als Nächstes kommt](technisches-referenzhandbuch.md#19-was-als-nachstes-kommt)
- [20. Zelyra im Vergleich zu Rust](technisches-referenzhandbuch.md#20-zelyra-im-vergleich-zu-rust)
- [21. Positionierung und aktueller Entwicklungsstand](technisches-referenzhandbuch.md#21-positionierung-und-aktueller-entwicklungsstand)
- [22. Unterstützung und technische Nachweise](technisches-referenzhandbuch.md#22-unterstutzung-und-technische-nachweise)
- [23. KI-native Entwicklung](technisches-referenzhandbuch.md#23-ki-native-entwicklung)
- [24. Verbindliche Quellen und Compiler-Prüfung (Source Authority)](technisches-referenzhandbuch.md#24-verbindliche-quellen-und-compiler-prufung-source-authority)

- [25. Anwendungs-Mail und SMTP](technisches-referenzhandbuch.md#25-anwendungs-mail-und-smtp)
- [26. Mandantengebundene Benachrichtigungen](technisches-referenzhandbuch.md#26-mandantengebundene-benachrichtigungen)
- [27. Sprache, Laufzeit und PDF-Mail](technisches-referenzhandbuch.md#27-sprache-laufzeit-und-pdf-mail)
- [28. Systemd-Dienste, Scheduler und Jobs](technisches-referenzhandbuch.md#28-systemd-dienste-scheduler-und-jobs)
- [29. Kanonische Projektstruktur und Vertical Slices](technisches-referenzhandbuch.md#29-kanonische-projektstruktur-und-vertical-slices)
- [30. Erweiterbare CRUD- und TableView-Seiten](technisches-referenzhandbuch.md#30-erweiterbare-crud-und-tableview-seiten)
- [31. Dual-Tier-Ausführungsmodell: AST, MIR und Bytecode-VM](technisches-referenzhandbuch.md#31-dual-tier-ausfuhrungsmodell-ast-mir-und-bytecode-vm)
- [32. Mandantensicherheit und zusammengesetzte Fremdschlüssel](technisches-referenzhandbuch.md#32-mandantensicherheit-und-zusammengesetzte-fremdschlussel)
- [33. Tabelleninvarianten und Validierungsregeln](technisches-referenzhandbuch.md#33-tabelleninvarianten-und-validierungsregeln)
- [34. Lifecycle-Guards, Policies und Master-Detail-CRUD](technisches-referenzhandbuch.md#34-lifecycle-guards-policies-und-master-detail-crud)
- [35. Das Zelyra-Ökosystem: Pakete, Module und Einstellungen](technisches-referenzhandbuch.md#35-das-zelyra-okosystem-pakete-module-und-einstellungen)
- [36. CSS-Designsystem und Oberflächengestaltung für CRUD und TableViews](technisches-referenzhandbuch.md#36-css-designsystem-und-oberflachengestaltung-fur-crud-und-tableviews)

### Anhänge

- [Anhang A: Schnelleinstieg / Spickzettel (Syntax-Cheat-Sheet)](anhaenge.md#anhang-a-schnelleinstieg-spickzettel-syntax-cheat-sheet)
- [Anhang B: Alle Fehlermeldungen von Zelyra auf einen Blick](anhaenge.md#anhang-b-alle-fehlermeldungen-von-zelyra-auf-einen-blick)
- [Anhang C: Zelyra-CLI-Referenz](anhaenge.md#anhang-c-zelyra-cli-referenz)
- [Anhang D: Die Standardbibliothek im Überblick](anhaenge.md#anhang-d-die-standardbibliothek-im-uberblick-zelyra-103)
- [Anhang E: SQL-Spickzettel für Zelyra-Entwickler](anhaenge.md#anhang-e-sql-spickzettel-fur-zelyra-entwickler)
- [Anhang F: HTML- und Web-Referenz in Zelyra](anhaenge.md#anhang-f-html-und-web-referenz-in-zelyra)
- [Anhang G: Glossar der Fachbegriffe](anhaenge.md#anhang-g-glossar-der-fachbegriffe)
- [Anhang H: Lösungen zu den Übungsaufgaben der Kapitel](anhaenge.md#anhang-h-losungen-zu-den-ubungsaufgaben-der-kapitel)
- [Anhang I: Häufige Fragen und Antworten (FAQ)](anhaenge.md#anhang-i-haufige-fragen-und-antworten-faq)
- [Anhang J: Weiterführende Ressourcen und Community](anhaenge.md#anhang-j-weiterfuhrende-ressourcen-und-community)
- [Anhang K: Das Zelyra-Cookbook (Praxisrezepte)](anhaenge.md#anhang-k-das-zelyra-cookbook-praxisrezepte)
