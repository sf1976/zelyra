# Mandantenadministration: Konfiguration und Transaktionsschutz in 1.9.7

Diese Anleitung beschreibt den implementierten Schreibpfad der eingebauten
Mandantenadministration. Der vollständige 1.9.7-Release ist noch in Arbeit.
Die übrigen globalen Adminoperationen und die Produktionsdaten-Upgrade-Abnahme
werden im [Releaseplan](release-plans/1.9.7-tenant-authorization.de.md) nachverfolgt.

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
Passwort und keinen automatisch berechtigten Erstbenutzer. Die bestehenden CLI-
Rollenbefehle brauchen vor der 1.9.7-Freigabe noch eine gesonderte Prüfung ihres
Geltungsbereichs bei Tabellen mit `tenant_id`; für dieses Mischmodell wird hier
noch kein CLI-Bootstrap als freigegeben empfohlen.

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

Vor Release bleiben die übrigen globalen Adminoperationen, das vollständige
Letzter-Admin-Verhalten, Upgrade bestehender Produktionsdaten und die gesamte
HTTP-/Browser-Abnahme offen. Die oben beschriebenen Teilnachweise ersetzen
keine vollständige Freigabe von 1.9.7.
