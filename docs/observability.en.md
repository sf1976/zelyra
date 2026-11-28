# Local observability without telemetry

Zelyra's web runtime can expose fixed HTTP counters at
`/__zelyra/metrics` in Prometheus text format. The endpoint is disabled by
default. The CLI web server enables it only with the explicit setting
`ZELYRA_METRICS=loopback`; any other set value stops startup with a
configuration diagnostic. Library users can call
`WebApp::with_local_metrics(true)`.

Even when enabled, the endpoint accepts connections only from loopback IP
addresses and only `GET` or `HEAD`. It exposes
`zelyra_web_dispatched_requests_total` and `zelyra_web_responses_total`, grouped
by HTTP status class. It has no labels for path, method, host, request ID, or
user. It does not read request contents, business data, or database
connections. Responses use `Cache-Control: no-store`.

The check uses the actual TCP peer address; forwarded `X-Forwarded-For`
headers do not change it. A local reverse proxy can still forward public
requests to Zelyra over a loopback connection. Operators must explicitly
authenticate and block `/__zelyra/metrics` at the proxy or keep that route
local.

The `scripts/check_no_telemetry.py` CI gate blocks known telemetry SDKs in Cargo
and npm manifests/lockfiles, along with explicit vendor/exporter configuration
markers in Rust, JavaScript, TypeScript, Python, and PHP source. Positive and negative behavior is covered by
`scripts/test_no_telemetry.py`. This static check is a regression guard; it
does not analyze arbitrary application networking.
