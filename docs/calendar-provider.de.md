# Kalenderanbieter-Runtime-Adapter — Umfang und Grenzen von 1.9.7

`zelyra_runtime::calendar_provider::write_event` ist eine ausdrückliche
Embedding-API für einen ausgehenden Kalenderschreibvorgang. Sie ist kein
Zelyra-Sprach-Builtin, CLI-Befehl, Scheduler, Outbox-Worker oder vollständiger
Synchronisationsdienst.

Die einbettende Anwendung liefert geprüfte positive Mandanten-ID, Kalender-ID,
stabile lokale Termin-ID, Termininhalt, OAuth-Bearer-Token, `NetworkPolicy` und
eine `HostServices`-Implementierung. Sie muss Mandant und Konto autorisieren,
Zugangsdaten schützen und `true` für Netzwerkautorisierung erst nach Prüfung
der `Network`-Berechtigung übergeben. Die Policy muss `www.googleapis.com`
beziehungsweise `graph.microsoft.com` ausdrücklich erlauben; Timeout und
Antwortlimit sind erforderlich. Der System-Host verwendet feste HTTPS-Ziele
und weist Weiterleitungen ab. Ein anderer Host muss dieselbe Transportgrenze
einhalten. Der Aufruf überträgt Termininhalt an den gewählten Anbieter und
ändert keine lokalen Buchungen.

Google-Anlage nutzt eine stabile Kennung aus Mandant, Kalender und lokaler ID.
Google-Änderungen verlangen ein konkretes ETag in `If-Match`; ein Platzhalter
wird abgelehnt. Microsoft-Anlage verwendet eine stabile `transactionId` und
fordert unveränderliche IDs an. Microsoft-Änderungen verlangen eine konkrete
Termin-ID und ein ETag in `If-Match`; Platzhalter werden abgelehnt. Mock-Tests
prüfen erfolgreiche Änderungen und Konflikte mit veralteten Versionen. Siehe
die Anbieter-Dokumentation zu
[Google-Anlage](https://developers.google.com/workspace/calendar/api/v3/reference/events/insert),
[bedingten Google-Änderungen](https://developers.google.com/workspace/calendar/api/guides/version-resources)
und [Microsoft-Terminen](https://learn.microsoft.com/en-us/graph/api/resources/event?view=graph-rest-1.0).

`Applied` liefert Anbieter-ID und optional ETag. `Conflict` meldet eine
abgelehnte Version oder Kennung. `Rejected` meldet andere ausdrückliche
Ablehnungen ohne deren Inhalt. `Reconcile` bezeichnet einen unklaren Ausgang,
etwa bei Timeout, 408, 429, Serverfehlern, Weiterleitungen, ungültigen Antworten
oder unerwarteten IDs: Vor einem Retry muss der Anbieterzustand abgeglichen
werden. Zuordnung, Status, Audit und Wiederholungsentscheidung muss der
Aufrufer separat speichern; ein Fehler beweist keine ausgebliebene Änderung.

Mock-Host-Tests prüfen Anfragen, Netzwerkpolicy, bedingte Google- und
Microsoft-Änderungen, Konflikte, mandanten-/kalendergebundene Kennungen und
unklare Antworten. Es wurde kein echtes Google- oder Microsoft-Konto verwendet.
Automatische Synchronisierung, Abgleich, dauerhafter Worker, Retries und Audit
sind gemäß Umfangsänderung des Projektverantwortlichen vom 05.12.2026
ausdrücklich nicht Teil von 1.9.7. Sie bleiben Folgearbeit; dieser Adapter darf
nicht als vollständiger Synchronisationsdienst beschrieben werden. Öffentliche
Kalender-Tokenendpunkte sind vom Provideradapter getrennt und in der
[Buchungsanleitung](calendar-booking.de.md) beschrieben.
