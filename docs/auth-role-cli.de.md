# Globale Rollenbefehle der CLI (1.9.7)

Die Befehle `zelyra auth role` und `zelyra auth role-permission` ändern globale
Vergaben. Mandantenspezifische Vergaben werden über die native
[Mandantenadministration](tenant-administration.de.md) verwaltet. Diese
CLI-Befehle haben keinen versteckten aktiven Mandanten und keinen `--tenant`-Schalter.

## Konfiguration und Aufruf

Die erste `auth`-Deklaration der angegebenen Datei bestimmt `table`, `roles`,
`role_permissions` und optional `audit`/`audit_chain`. Das Projekt wird einmal
validiert; Tabellen und Datenbankzuordnung stammen aus diesem Quellstand.
Die bestehende Datenbankkonfiguration unterstützt MariaDB/MySQL und nun auch
PostgreSQL: benannte Projekt-URLs und `DATABASE_URL` werden nach der
[Umgebungsreferenz](env.md) aufgelöst. Die CLI erstellt dabei keine Tabellen.
DB-Zugangsdaten sind Betreiberrechte, keine Anmeldung eines App-Benutzers.

```sh
zelyra auth role grant main.zyl 42 global_admin
zelyra auth role-permission grant main.zyl global_admin auth.manage
zelyra auth role revoke main.zyl 42 global_admin
zelyra auth role-permission revoke main.zyl global_admin auth.manage
```

42 ist eine Beispiel-ID eines bereits angelegten Kontos. Es gibt keine
automatische Kontoanlage und keine implizite Mitgliedschaft. Das erste Konto
wird separat mit einem Hash aus `zelyra auth hash-password --stdin` provisioniert.
Eine Rollenvergabe an einen unbekannten Benutzer schlägt ohne Daten-/Auditänderung fehl.
Ein Entzug darf vorhandene verwaiste globale Altzuordnungen bereinigen.

## Bedeutung von `tenant_id`

- Ohne `tenant_id` bleibt die bisherige globale Tabellenbedeutung erhalten.
- Mit nullable `tenant_id` schreiben globale Vergaben ausdrücklich NULL,
  selbst wenn das Datenbankschema einen anderen Default enthält. Existenzprüfung
  und Entzug verwenden `tenant_id IS NULL`.
- Gleichnamige lokale Rollen/Rechte unterdrücken kein globales Grant. Ein
  globaler Revoke entfernt keine lokalen Zuordnungen oder Rechte anderer Benutzer.
- Nicht-nullbare `tenant_id` bedeutet ein rein mandantengebundenes Zielmodell.
  Die CLI lehnt globale Operationen vor Verbindungsaufbau mit `E-AUTH-044` ab;
  verwende die Mandantenadministration. Es gibt keine automatische Schemaänderung.
- Ein bereits vorhandenes globales Grant wird nicht nochmals angelegt. Jeder
  explizite Aufruf erzeugt weiterhin seinen bisherigen Audit-Eintrag, sofern
  Audit konfiguriert ist; ein No-op ist keine Audit-Deduplizierung.

Vor dem Schreiben wird die reale `tenant_id`-Spalte unter einer in der
Transaktion geöffneten Tabellenreferenz mit dem geprüften Quellmodell
abgeglichen. Ein veraltetes globales Modell gegen eine bereits mandantenfähige
Tabelle wird abgewiesen. Die CLI errät keinen neuen Geltungsbereich und ändert
weder Daten noch Audit bei dieser Abweichung. Tabellenzugriff und Kataloglesung
benötigen die entsprechenden Betreiber-DB-Rechte; Rollen-Grants sperren außerdem
das bestehende Benutzerkonto gegen konkurrierendes Löschen.

## Parallelität und Fehler

Jede globale CLI-Mutation verwendet eine Datenbanksperre für die tatsächlich
veränderte Tabelle, bis Commit/Rollback abgeschlossen sind. Andere Zuordnungen
in einer zweiten Projektkonfiguration teilen dieselbe Sperre, wenn das
physische Ziel gleich bleibt. Die Sperre benötigt keine zusätzliche Tabelle
und funktioniert mit `ZELYRA_DB_POOL_MAX_SIZE=1`.

MariaDB/MySQL verwenden einen verbindungsgebundenen Named Lock. Fehler,
Panic und abgelaufenes Anfragebudget rollen zurück und lösen die Sperre bzw.
verwerfen die Verbindung. PostgreSQL verwendet einen transaktionsgebundenen
Advisory Lock und ausdrücklich READ COMMITTED; nach dem Warten sieht der
nächste Existenztest den Commit des vorherigen Aufrufs, auch wenn der
Serverstandard REPEATABLE READ ist. Normale DecisionTransactions behalten
ihre bisherige Isolationswahl.

`ZELYRA_DB_QUERY_TIMEOUT_SECS` (Standard 30 Sekunden, Prozessumgebung) begrenzt
auch das Warten auf die Sperre. Vorhandene Anfragebudgets können strenger sein.
Es gibt keinen automatischen Wiederholungsversuch. Änderung und Audit werden
gemeinsam committed oder zurückgerollt; bei Auditfehlern bleibt kein Grant zurück.
Verkettetes Audit bleibt MariaDB/MySQL vorbehalten; PostgreSQL fällt nicht still
auf ein anderes Auditverfahren zurück.

`E-AUTH-018` bezeichnet eine ungültige oder nicht positive Benutzer-ID,
`E-AUTH-016` einen nicht unterstützten Datenbanktyp, `E-AUTH-019`/`E-AUTH-020` einen
fehlgeschlagenen Schreibvorgang und `E-AUTH-044` das rein lokale Zielmodell.
Diese Befehle geben weder Datenbankpasswörter noch App-Sitzungstoken aus.

## Nachweise und Grenzen

Die echten CLI-Prozesse werden auf Wegwerf-MariaDB/PostgreSQL getestet:
Mischmodell mit einem Nicht-NULL-Default, veraltetes Quellmodell gegen eine
aktualisierte Datenbank, lokale Namensgleichheit, Grant/Revoke,
acht parallele Vergaben, gemeinsam genutztes Ziel bei unterschiedlichen
Projektzuordnungen, unbekannter Benutzer, Audit-Rollback, reine lokale Modelle
und globale Alttabellen. Betreiber-CLI-Entzüge weisen den letzten globalen
oder Mandantenadministrator zurück und erlauben einen Entzug mit gültigem
Ersatz; beide Datenbanktypen sind abgedeckt. Eine separate Regression prüft Rollback/Sperrfreigabe
bei Fehler, Panic, ignoriertem SQL-Fehler und Budgetablauf mit einem Verbindungspool
von Größe eins. Die Testdatenbank heißt zwingend `zelyra_auth_cli197_test`.

Globale Rollen- und Rollenrechte-Entzüge der Betreiber-CLI verwenden denselben
gesperrten Poststate-Schutz wie die Webverwaltung. Mutation und Audit werden
gemeinsam zurückgerollt, wenn der letzte globale oder zuvor vorhandene
Mandantenadministrator verloren ginge. Beliebige SQL-Schreiber außerhalb
dieses Protokolls werden nicht serialisiert. Bestehende doppelte globale
NULL-Zuordnungen werden nicht still bereinigt. Vor Release bleiben
Produktionsdaten-Upgrade, Lastmessung bei großen Konto-/Mandantenbeständen und
breite HTTP-/Browser-Abnahme offen.
