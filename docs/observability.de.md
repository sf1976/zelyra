# Lokale Observability ohne Telemetrie

Zelyras Web-Runtime kann feste HTTP-Summenzähler unter
`/__zelyra/metrics` im Prometheus-Textformat bereitstellen. Der Endpunkt ist
standardmäßig deaktiviert. Für den CLI-Webserver aktiviert ihn die explizite
Einstellung `ZELYRA_METRICS=loopback`; jeder andere gesetzte Wert beendet den
Start mit einer Konfigurationsdiagnose. Bibliotheksnutzer können
`WebApp::with_local_metrics(true)` verwenden.

Auch bei Aktivierung akzeptiert der Endpunkt ausschließlich Verbindungen von
Loopback-IP-Adressen und nur `GET` oder `HEAD`. Der Endpunkt liefert
`zelyra_web_dispatched_requests_total` sowie
`zelyra_web_responses_total`, gruppiert nach HTTP-Statusklasse. Es gibt keine
Labels für Pfad, Methode, Host, Anfrage-ID oder Benutzer. Anfrageinhalte,
Geschäftsdaten und Datenbankverbindungen werden nicht gelesen. Antworten
verwenden `Cache-Control: no-store`.

Die Prüfung wertet die tatsächliche TCP-Peer-Adresse aus; weitergereichte
`X-Forwarded-For`-Header ändern sie nicht. Ein lokaler Reverse-Proxy kann
öffentliche Anfragen dennoch als Loopback an Zelyra weiterleiten. Betreiber
müssen `/__zelyra/metrics` deshalb am Proxy ausdrücklich authentifizieren und
sperren oder nur lokal bereitstellen.

Der CI-Gate `scripts/check_no_telemetry.py` blockiert bekannte
Telemetrie-SDKs in Cargo- und npm-Manifests/Lockdateien sowie explizite
Vendor-/Exporter-Konfigurationsmarker in Rust-, JavaScript-, TypeScript-, Python-
und PHP-Quellcode. Sein Negativ- und Positivverhalten wird
durch `scripts/test_no_telemetry.py` getestet. Der statische Check ist ein
Regression-Schutz; er analysiert keine beliebige Anwendungsnetzwerklogik.
