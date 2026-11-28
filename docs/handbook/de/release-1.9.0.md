# Ergänzung zum Zelyra-Handbuch: Entwicklungsstand 1.9.0

> **Status:** Diese Ergänzung beschreibt den Arbeitszweig `release/v1.9.0`. Das zuletzt veröffentlichte stabile Release ist `1.8.0`. Die hier beschriebenen 1.9-Funktionen sind bis zu Release und Tag nicht als allgemein verfügbar zu behandeln. Die Sprachkompatibilitätslinie bleibt `0.1`.

Diese Ergänzung erweitert die historischen Grundlagen- und Referenzkapitel um die aktuell entwickelten Betriebs-, Sicherheits- und Studio-Funktionen. Die verbindlichen Grenzen und offenen Nachweise stehen im [1.9-Implementierungsplan](../../release-plans/1.9.0.de.md) und in der [Roadmap](../../ROADMAP.de.md).

## Optionale SMT-Vorbedingungenprüfung

`zelyra verify` kann ein begrenztes `requires`-Fragment an einen ausdrücklich gewählten SMT-LIB-2.6-Solver übergeben:

```sh
zelyra verify main.zyl \
  --smt-solver z3 \
  --smt-solver-arg -in \
  --smt-solver-version 4.13 \
  --smt-timeout-ms 1000 \
  --json
```

Ohne `--smt-solver` startet Zelyra keinen Solver. Unterstützt werden Boolesche Parameter und Vergleiche über `Int`-/`UInt`-Parameter sowie boolesche Verknüpfungen. SAT und UNSAT beruhen auf der Solverantwort und werden als `ASSUMED` ausgewiesen, nicht als unabhängiger Beweis. UNKNOWN, Timeout, Solverfehler, ungültige Antwort und nicht unterstützte Syntax bleiben `UNVERIFIED`. Das Ergebnis beweist weder die Korrektheit des Funktionsrumpfs noch Nachbedingungen. Details und genaue Grenzen: [Kernsemantik und SMT-Fragment](../../formal-core-semantics.de.md).

## Idempotenz und transaktionale Outbox/Inbox

Ein expliziter Inbox-Ereignisschlüssel verhindert die doppelte lokale Mutation bei wiederholter Zustellung. Empfangsbeleg und lokale Handler-Mutation werden in einer gemeinsamen MariaDB- oder PostgreSQL-Transaktion gespeichert. Die Zusage ist mindestens-einmalige Zustellung mit idempotenter Verarbeitung, nicht exakt einmalige Ausführung beliebiger externer Effekte.

Die Outbox reiht Ereignisse gemeinsam mit der auslösenden Datenbankänderung ein. Ein ausdrücklich gestarteter Worker verwendet Handler-Zuordnungen und erneuerbare Leases:

```sh
zelyra outbox setup main.zyl
zelyra outbox list main.zyl --limit 50 --format json
zelyra outbox run main.zyl \
  --handler invoice.created=send_invoice \
  --once
```

Erneutes Einreihen erschöpfter Ereignisse erfordert eine ausdrückliche Aktion. Externe Empfänger können eine bereits ausgeführte Aktion trotz Lease-Ablauf erneut sehen; Handler müssen deshalb idempotent sein. Siehe [Outbox](../../outbox.de.md) und [Resilienzvertrag](../../resilience.de.md).

## Phasenweise Zero-Downtime-Migration

Der Planbefehl bleibt schreibgeschützt. Erst nach Prüfung von Voraussetzungen, Plan-ID, Sicherung und Betreibergrenzen wird jede Phase einzeln angewendet:

```sh
zelyra db plan main.zyl --zero-downtime --format json
zelyra db apply main.zyl --zero-downtime \
  --phase expand --plan-id sha256:<plan-id>
zelyra db apply main.zyl --zero-downtime \
  --phase backfill --plan-id sha256:<plan-id>
zelyra db apply main.zyl --zero-downtime \
  --phase contract --plan-id sha256:<plan-id> --confirm-contract
```

Der Plan unterstützt in 1.9.0 nur neue Tabellen, nullable Spalten und erforderliche neue Spalten mit einfachen SQL-Literaldefaults. Ein Backfill verarbeitet höchstens 100 Batches zu je 500 Zeilen pro Aufruf; Fortschritt und Datenänderung werden gemeinsam committed und mit derselben Plan-ID wiederaufgenommen. `contract` prüft vorher auf NULL-Werte. Ausdrucksdefaults, Schlüssel- und Indexumbauten, Löschungen, Umbenennungen und nicht erkannte Änderungen schlagen geschlossen fehl. Zeilenzahl, Sperrdauer und Kompatibilität laufender Anwendungsversionen werden nicht gemessen oder automatisch garantiert. Für produktive Migrationen sind weiterhin Sicherung, Wartungsplanung, Prüfung der Anwendungsversionen und ein getesteter Wiederherstellungsweg nötig.

## Offline-Prüfung installierter Paketabhängigkeiten

```sh
zelyra package lock --check
zelyra package verify --dependencies
```

Der zweite Befehl prüft installierte Quellprüfsummen, gespeicherte Ed25519-Signaturen und ausdrücklich vertraute Herausgeber ohne Registry-Zugriff. Ältere Herkunftseinträge ohne gespeicherte Signatur schlagen geschlossen fehl. Der ursprüngliche `.zpkg`-Download wird nicht aufbewahrt; deshalb lässt sich sein Container-Hash offline nicht neu berechnen. Die Prüfung bestätigt Quellprüfsumme und Paketidentität, nicht einen erneut geprüften Download-Container. Vollständige Vertrauens- und Speichergrenzen: [Paketdokumentation](../../packages.de.md).

## Lokale Metriken ohne Telemetrie

Der lokale Prometheus-Endpunkt `/__zelyra/metrics` ist standardmäßig deaktiviert. Nur die Prozessvariable `ZELYRA_METRICS=loopback` aktiviert ihn; eine Projekt-`.env` wird dafür nicht geladen und andere gesetzte Werte beenden den Start. Der Endpunkt prüft die TCP-Peer-Adresse und liefert fest begrenzte Summenzähler ohne URLs, Anfragekörper, Identitäten oder Geschäftsdatensätze. Ein lokaler Reverse-Proxy kann öffentliche Anfragen als Loopback weiterleiten und muss diesen Pfad ausdrücklich sperren oder lokal halten. Der Endpunkt sendet keine Daten an einen Anbieter. Der statische CI-Check blockiert bekannte Telemetrie-SDKs und Exporter-Marker, kann aber beliebige Anwendungsnetzwerklogik nicht semantisch beurteilen. Siehe [Observability-Vertrag](../../observability.de.md).

## Zelyra Studio: Fachmodell-Explorer

Der neue lokale Explorer zeigt Compilerdeklarationen für Tabellen und Spalten, Datenschutzklassifizierungen, Zustandsübergänge, erforderliche Rollen, Vier-Augen-Grenzen, Workflow-Timer und Capability-Namen. Die Ansicht ist schreibgeschützt und lädt keine Datenbankzeilen. SQL-Defaults, Werte aus `@secret`-/`@pii`-Feldern, Guard-Texte und Hook-Funktionskörper werden nicht ausgegeben. Bei fehlerhafter oder unvollständiger Projektanalyse wird keine Vollständigkeit behauptet. Der Explorer prüft nicht, ob Laufzeitdaten außerhalb des Compilers manipuliert wurden.

## Beweis- und Ausführungsgrenzen

Die zweisprachige Kernsemantik v1 beschreibt die Auswertungsreihenfolge, Kurzschlussoperatoren, Zahlenbereiche, Fehler, Contracts, frühe Rückgabe, Capabilities und begrenzte Transaktionsatomarität. Sie ist kein maschinengeprüfter Äquivalenzbeweis und umfasst nicht die vollständige Sprache oder Hostumgebung. Die externe Sicherheitsprüfung und unabhängige Prüfungen formaler Nachweise bleiben separate Release-Gates.

AST bleibt der Standardpfad. Bytecode ist kein Standard, solange vollständige Parität und messbarer Nutzen nicht für den relevanten Umfang belegt sind. Ein Wechsel zu Bytecode muss ausdrücklich erfolgen und kann bei nicht unterstützten Funktionen abgelehnt werden. Ein erfolgreicher Test auf einem Backend ist kein Paritätsbeweis für alle Backends.

## Release-Status

Ein 1.9-Kandidat gilt erst nach bestandenen verpflichtenden CI-, Datenbank-, Sicherheits-, Reproduzierbarkeits-, Benchmark-, Übersetzungs- und Upgrade-Gates als veröffentlicht. Diese Ergänzung allein ist weder Freigabe noch Beweis der noch offenen externen Prüfungen. Aktueller Stand: [1.9.0-Releaseplan](../../release-plans/1.9.0.de.md).
