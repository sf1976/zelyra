# Sicherheitsupdate- und Kompatibilitätsrichtlinie

Diese verbindliche Maintainer-Richtlinie gilt ab dem finalen Release `v1.9.0`.
Entwicklungs- und Draft-Builds sind nicht unterstützt. Die Richtlinie ist kein
individuelles Support- oder Verfügbarkeits-SLA.

## Unterstützte Versionen

- Für die jeweils aktuelle stabile Minor-Version des aktiven Major-Zweigs
  werden Fehlerkorrekturen und Sicherheitsupdates bereitgestellt.
- Die vorherige stabile Minor-Version erhält kritische und hohe
  Sicherheitskorrekturen für 90 Kalendertage nach Veröffentlichung ihres
  Nachfolgers, sofern ein sicherer Backport ohne Änderung veröffentlichter
  Verträge möglich ist.
- Die in der Roadmap vorgesehene `2.0.0`-Sprachlinie erhält drei Jahre
  Sicherheitswartung ab ihrem finalen Release.
- Entwicklungszweige, nicht unterstützte Versionen und Drittanbieter-Module
  erhalten keine zugesicherten Backports. Für sie wird auf ein Upgrade auf
  eine unterstützte Version verwiesen.

## Bearbeitung gemeldeter Sicherheitsprobleme

- Meldungen werden vertraulich behandelt und nicht zuerst als öffentliches
  Issue veröffentlicht. Private Vulnerability Reporting ist im GitHub-
  Repository aktiviert; der Repository-Endpunkt bestätigt den Status
  `enabled: true`. Meldungen können über „Report a vulnerability“ im
  Security-Bereich des Repositories eingereicht werden.
- Maintainer bestätigen den Eingang innerhalb von fünf Arbeitstagen und
  veröffentlichen eine erste Einschätzung innerhalb weiterer fünf
  Arbeitstage.
- Ziel für einen kritischen Fix ist die Veröffentlichung innerhalb von 14
  Kalendertagen, für einen hohen Fix innerhalb von 30 Kalendertagen.
  Mittlere und niedrige Befunde werden in den nächsten geeigneten
  Wartungsrelease aufgenommen.
- Ist das Ziel nicht erreichbar, veröffentlicht das Projekt nach abgestimmter
  Offenlegung den betroffenen Versionsbereich, eine Mitigation und den
  aktualisierten Fix-Zeitplan. Ein ungelöster kritischer oder hoher Befund
  blockiert einen Release im betroffenen Umfang.

## Kompatibilität und Abhängigkeiten

- Sicherheitskorrekturen erhalten die veröffentlichte Sprachlinie `0.1` und
  ändern stabile JSON-, Proof-, Paket- oder Deployment-Verträge nicht
  stillschweigend. Erforderliche inkompatible Änderungen benötigen einen
  neuen Formatvertrag und einen dokumentierten Upgrade-Pfad.
- Cargo-Abhängigkeiten werden über `Cargo.lock` fixiert und mit `cargo deny
  check` auf Advisories, Lizenzen, Versionen und Quellen geprüft. Die
  Browser-Editor-Abhängigkeiten werden mit `npm ci` und `npm audit` gegen ihre
  Lockdatei geprüft. Änderungen müssen den Dependency-Audit-Gate bestehen.
- Veröffentlichte Release-Artefakte werden mit Prüfsummen und den im Release
  beschriebenen Signaturen ausgeliefert. Eine gültige Signatur belegt die
  Freigabe durch den verwendeten Schlüssel, nicht die Fehlerfreiheit des
  Artefakts.
- Sicherheitskorrekturen erscheinen als Patch-Release innerhalb der jeweils
  unterstützten Minor-Version. Nutzer sollen den neuesten Patch dieser Linie
  einspielen.

## Release-Gates

Ein Release darf nicht als sicherheitsgeprüft bezeichnet werden, wenn der
Dependency-Audit fehlschlägt, ein bekannter kritischer oder hoher Befund offen
ist, die private Meldemöglichkeit nicht eingerichtet wurde oder eine
erforderliche unabhängige Sicherheitsprüfung fehlt. Eine interne Prüfung ist
kein Ersatz für einen unabhängigen Reviewer.
