# Mandantenadministration: Konfiguration und Transaktionsschutz in 1.9.7

Diese Anleitung beschreibt den implementierten Schreibpfad der eingebauten
Mandantenadministration. Der vollständige 1.9.7-Release ist noch in Arbeit.
Offene Grenzfälle und die Produktionsdaten-Upgrade-Abnahme werden im
[Releaseplan](release-plans/1.9.7-tenant-authorization.de.md) nachverfolgt.

## Vollständiges Beispiel

[examples/tenant_administration/main.zyl](../examples/tenant_administration/main.zyl)
ist ein eigenständiges, compilergeprüftes Schema mit nativer Administration.
Das Beispiel legt weder Benutzerkonten an noch vergibt es Rechte automatisch.
Die Datenbanktests verwenden genau dieses Schema mit synthetischen Konten.

```sh
zelyra check examples/tenant_administration/main.zyl
zelyra db create examples/tenant_administration/main.zyl
```

`db create` gibt SQL aus. Vor Schemaänderungen an einer bestehenden Datenbank
zuerst deren Schema und den Änderungsplan prüfen. `DATABASE_URL` wird über die
bekannte Prozessumgebung bzw. projektlokale `.env` konfiguriert; Prozesswerte
haben Vorrang. Zugangsdaten gehören nicht in die Quelldatei oder Git.

```sh
zelyra db plan examples/tenant_administration/main.zyl
```

Für das erste Konto einen Hash mit `zelyra auth hash-password --stdin` erzeugen
und das Konto samt ausdrücklich gewähltem globalem oder lokalem Geltungsbereich
über eine geprüfte Betreiber-Provisionierung anlegen. Es gibt kein voreingestelltes
Passwort und keinen automatisch berechtigten Erstbenutzer. Die [CLI-Rollenbefehle](auth-role-cli.de.md) sind jetzt auf globale
NULL-Zuordnungen begrenzt und mit echten MariaDB-/PostgreSQL-Prozessen geprüft;
lokale Vergaben werden über die Mandantenadministration verwaltet.

## Deklarationen und sichere Ausgangswerte

| Einstellung | Bedeutung und Voraussetzung |
| --- | --- |
| `auth.table` | Benutzertabelle mit `id`, `email` und `password_hash`. |
| `auth.sessions` | Persistente Sitzungstabelle mit `user_id`, eindeutigem `token_hash` und `expires_at`; für den geschützten Mandantenadmin-Schreibpfad erforderlich. Nur der Hash wird zur erneuten Autorisierung verwendet. |
| `auth.login_enabled` | Optionaler Name einer erforderlichen Boolean-Spalte. Im Beispiel `enabled`; die Admintransaktion verlangt true. Ohne diese Option wird keine zusätzliche Freigabespalte ausgewertet. |
| Benutzerfeld `active` | Wenn vorhanden, muss es zur Adminautorisierung true sein. Das Beispiel setzt es ausdrücklich auf true als Schema-Default; bestehende Tabellen werden nicht umgeschrieben. |
| `auth.memberships` | Mitgliedschaftstabelle mit Benutzer- und Mandanten-ID. Eine vorhandene Spalte `active` muss true sein. Das Beispiel verwendet Fremdschlüssel und ein eindeutiges Benutzer-/Mandantenpaar. |
| `auth.permissions` | Optionale Tabelle direkter Rechte. `tenant: Tenant?` wird als `tenant_id` gespeichert. NULL ist eine ausdrücklich globale Vergabe. |
| `auth.roles` und `auth.role_permissions` | Gemeinsam konfigurieren. Benutzer-Rollen und Rollenrechte werden an denselben Mandanten gebunden; globale Rollen verwenden NULL auf beiden Seiten. Ein globaler Rollenname übernimmt keine gleichnamigen lokalen Rollenrechte. |
| `auth.admin_path` | Pfad der eingebauten Administration, im Beispiel `/admin/access`. |
| `auth.admin_permission` | Ausdrücklich global benötigtes Recht für globale Administration, im Beispiel `auth.manage`. Eine lokale Vergabe desselben Namens wird nicht global. |
| `auth.admin_role` | Name der konfigurierten globalen Adminrolle, im Beispiel `admin`; diese Deklaration weist niemandem die Rolle zu. |
| `auth.audit` | Optionale Audittabelle. Änderung und Audit werden gemeinsam committed oder zurückgerollt. Ohne Audittabelle bleibt die erneute Autorisierung aktiv. |
| `auth.audit_chain` | Verkettetes Audit ist separat konfiguriert und nur auf MariaDB/MySQL unterstützt. PostgreSQL verwendet das unverkettete Audit; kein stiller Rückfall bei nicht unterstützter Verkettung. |

Die `auth`-Zuordnungen sind Quelldeklarationen, keine Secrets und nicht durch
Requestparameter oder `.env` umkonfigurierbar. Ihre Namen und Tabellen müssen
beim Kompilieren zusammenpassen (`E-AUTH-043` für inkompatible Rechtetabellen).
Die vorherige Tabelle beschreibt Optionen, die bereits existieren; es wurde
kein Schalter zum Abschalten der transaktionalen Prüfung hinzugefügt.
Das Sitzungsfeld `mfa_verified` im Beispiel allein aktiviert keine MFA.
Bei ausdrücklich aktivierter MFA verlangt auch die erneute Prüfung eine
bestätigte MFA-Sitzung.

## Lokale und globale Administration

Nach Anmeldung öffnet `/admin/access?tenant_id=11` die Verwaltung des
Mandanten 11, sofern der Benutzer dafür autorisiert ist. Die ID ist ein
Selektor, keine Berechtigung. Formular- und URL-Kontext müssen übereinstimmen.
`auth.tenant.manage` ist das feste Recht der Mandantenadministration; lokale
Rollenzuweisung und aktive Mitgliedschaft bzw. ein konfigurierter gültiger
Mandantenzugang werden erneut geprüft. Ein ausdrücklich globales
`auth.admin_permission` darf Mandanten administrieren, erteilt aber keine
Mitgliedschaft und keinen allgemeinen Zugriff auf deren Geschäftsdaten.

Direkte Rechte und Rollenrechte werden gemeinsam aufgelöst. Tabellen ohne
Mandantenspalte behalten ihre dokumentierte globale Bedeutung. Ein Upgrade
macht bestehende globale Vergaben nicht automatisch lokal oder umgekehrt.
Die Eindeutigkeit nullable globaler Zuordnungen erfordert eine gesonderte
Upgrade-/Constraint-Prüfung; diese Anleitung erklärt nicht alle Altmodelle
allein durch das Beispiel für abgenommen.

Bei mandantengebundenem Rollen-, Rollenrechte- und Mitgliedschaftsentzug prüft
die Transaktion jetzt den gültigen Administratorzustand **nach** der Änderung.
Aktive Konten und Mitgliedschaften sowie direkte und rollenbasierte Rechte
zählen. Ein zusätzliches Recht oder eine zweite Rolle derselben Person
verhindert keine zulässige Änderung; der Entzug des tatsächlich letzten
Mandantenadministrators wird zurückgerollt. Kandidatenkonten und
Mitgliedschaften werden vor der Prüfung gesperrt. Globale Kontodeaktivierung
und andere Adminpfade müssen noch in denselben Schutz aufgenommen werden.

Globale Rollen- und Rollenrechteänderungen über `/admin/access` verwenden in
1.9.7 ausdrücklich `tenant_id IS NULL`, falls die Spalte nullable ist. Grants
schreiben ebenfalls ausdrücklich NULL. Eine rein lokale, nicht-nullbare
Rollen-/Rechtetabelle wird abgewiesen. Vor dem Schreiben vergleicht der Pfad
die tatsächliche Spalte mit dem geprüften Quellmodell und prüft Sitzung,
Kontostatus und globales `auth.admin_permission` erneut unter Sperren.
Änderung und Audit sind eine Transaktion; konkurrierende Web-/CLI-Schreiber
derselben Rollentabelle teilen ihren Advisory Lock. Der Lock benötigt keine
zweite Poolverbindung. MariaDB/MySQL und PostgreSQL sind geprüft; verkettetes
Audit bleibt auf MariaDB/MySQL begrenzt. Ein gültiger Zielbenutzer ist für
Rollen-Grants erforderlich.

Globale Rollen- und Rollenrechteentzüge prüfen zusätzlich unter Sperren den
wirksamen Zustand nach dem Schreiben. Mindestens ein aktives, freigegebenes
Konto mit globalem `auth.admin_permission` muss verbleiben, wenn vor der
Änderung eines vorhanden war. Ein Entzug des letzten globalen Admins liefert
HTTP 409 und wird mit dem Audit zurückgerollt. Direkte Rechte und andere
Rollen zählen als Ersatz; inaktive Konten zählen nicht. Betreiber-CLI-Entzüge
sind noch nicht in diese Endzustandsprüfung eingebunden.
Der globale Entzug sperrt derzeit alle aktiven Konten für die Endzustandsprüfung;
die Last bei großen Benutzerbeständen ist vor der Release-Abnahme zu messen.

Globale Kontoanlage, Passwortzurücksetzung, Aktivierung/Deaktivierung und
Sitzungsentzug prüfen die handelnde Sitzung und das globale Adminrecht nun
ebenfalls in ihrer Schreibtransaktion; Änderung und Audit werden gemeinsam
abgeschlossen. Passwortzurücksetzung und Deaktivierung löschen die betroffenen
Sitzungen in derselben Transaktion. Eine Deaktivierung des letzten aktiven
globalen Administrators liefert HTTP 409 und wird zurückgerollt. Ein unbekanntes
Zielkonto wird vor Änderung/Audit abgewiesen. Die globale Mitgliedschaftsvergabe
benutzt die gesperrte Mandantentransaktion; sie prüft Mandant und Zielkonto.
Diese Pfade sind auf MariaDB/PostgreSQL getestet. Die Kontoanlage erteilt keine
Mitgliedschaft oder Rolle automatisch.

Globale Rollenentzüge und Kontodeaktivierung prüfen ebenfalls den
Mandantenadmin-Endzustand: Der Vorgang sperrt die Mandantenzeilen in stabiler
Reihenfolge, prüft aktive Konten/Mitgliedschaften und Rechte vor sowie nach der
Änderung und rollt zurück, wenn ein zuvor verwalteter Mandant keinen aktiven
Administrator mehr hat. Globale Rollen- und Rollenrechte-Entzüge über die
Betreiber-CLI verwenden dieselbe Prüfung; MariaDB- und PostgreSQL-Fälle decken
den letzten Admin und einen gültigen Ersatz ab. Beliebige SQL-Schreiber
außerhalb des Lock-Protokolls werden nicht serialisiert.

## Zeitpunkt der Prüfung und Fehler

Die Änderung sperrt den betroffenen Mandanten und prüft auf derselben Verbindung:
Sitzungshash und Benutzerbindung, Ablauf, Kontostatus, optionale Freigabe und
MFA, globale Rechte oder gültigen Mandantenzugang und lokale Rechte.
Bei Rollenzuweisungen werden Zielmitgliedschaft und lokale Rolle unter Sperre
erneut gelesen. Anschließend erfolgen Änderung und Audit in dieser Transaktion.
Es gibt keinen externen HTTP-Aufruf, Cloud-Dienst oder neue Abhängigkeit dafür.

Eine bereits korrekt autorisierte Transaktion kann fertig werden. Ein
konkurrierender Sitzungs-/Rechteentzug wartet auf ihre Zeilensperren; nach dem
Entzug wird eine erneute Änderung abgewiesen. Es wird kein rückwirkender
Abbruch bereits autorisierter Transaktionen zugesagt.

- Fehlender Sitzungsnachweis: HTTP 401; ungültiges CSRF: HTTP 403.
- Zwischenzeitlich entzogener Zugriff: HTTP 403 ohne Schreib-/Audit-Eintrag.
- Zwischenzeitlich entfernte Zielmitgliedschaft/Rolle, letzter Admin oder
  nicht anwendbare Änderung: HTTP 409; Datenbankfehler rollen die Änderung zurück.
- Unbekannte Mandanten werden nicht durch Schreibversuche angelegt.
- Fehlgeschlagene Sitzungssuche oder Rechteprüfung erteilt niemals Ersatzrechte.

## Nachweise und Grenzen

Der isolierte MariaDB-/PostgreSQL-Test prüft Rechte- und Sitzungsentzug,
Ablauf, MFA/Kontostatus, Mandantenwechsel, globale/lokale Rechte,
Zielrollen/-mitgliedschaften, HTTP-POST-Dispatch, fehlendes Audit und Rollback.
Ein zusätzlicher Parallelfall beobachtet den Lock-Wait direkt über die
Datenbank und prüft die Ablehnung nach dem Sitzungsentzug. MariaDB prüft auch
den verketteten Auditpfad. Die Tests akzeptieren ausschließlich die
Wegwerf-Datenbank `zelyra_admin197_test` über `ZELYRA_TEST_DATABASE_URL`.
Sie senden keine E-Mail und verwenden keine produktiven Konten.

Vor Release bleiben Upgrade bestehender Produktionsdaten, Lastmessung der
globalen Sperren bei großen Konto-/Mandantenbeständen und die breite
HTTP-/Browser-Abnahme offen. Die oben beschriebenen Teilnachweise ersetzen
keine vollständige Freigabe von 1.9.7.
