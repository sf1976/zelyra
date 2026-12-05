# Calendar provider runtime adapter — 1.9.7 scope and limits

`zelyra_runtime::calendar_provider::write_event` is an explicit embedding API
for one outbound calendar write. It is not a Zelyra-language builtin, CLI
command, scheduler, outbox worker, or complete synchronization service.

The embedding application supplies an already verified positive tenant ID,
calendar ID, stable local event ID, event content, an OAuth bearer token, a
`NetworkPolicy`, and a `HostServices` implementation. It must authorize the
tenant and account, store and protect credentials, and pass `true` for network
authorization only after checking the caller's `Network` capability. The
policy must explicitly allow `www.googleapis.com` or `graph.microsoft.com`;
timeouts and response limits are required. The system host uses fixed HTTPS
destinations and rejects redirects. An alternate host must enforce the same
transport boundary. Sending an event transmits its content to the selected
provider; this operation never changes local bookings.

Google event creation uses a stable tenant-, calendar-, and local-ID-derived
identifier. Google updates require a concrete ETag in `If-Match`; wildcard
updates are rejected. Microsoft creation uses a stable `transactionId` and
requests immutable IDs. Microsoft updates require a concrete event ID and ETag
in `If-Match`; wildcard updates are rejected. Mock tests check successful
updates and stale-version conflicts. See the [Google insert](https://developers.google.com/workspace/calendar/api/v3/reference/events/insert),
[Google conditional modification](https://developers.google.com/workspace/calendar/api/guides/version-resources),
and [Microsoft event](https://learn.microsoft.com/en-us/graph/api/resources/event?view=graph-rest-1.0)
documentation for provider behavior.

`Applied` returns the provider ID and optional ETag. `Conflict` means the
provider rejected a version or identifier. `Rejected` reports other explicit
provider rejections without returning their body. `Reconcile` means the outcome
is ambiguous, including timeouts, 408, 429, server errors, redirects, invalid
responses, and unexpected IDs: inspect provider state before retrying. The
caller must persist mapping, status, audit, and retry decisions separately and
must not assume a failed request had no effect.

Mock-host tests cover request construction, network policy, conditional Google
and Microsoft updates, provider conflicts, tenant/calendar-scoped identifiers,
and ambiguous responses. No live Google or Microsoft account was exercised.
Automatic synchronization, reconciliation, a persistent worker, retries and
audit are explicitly outside 1.9.7 scope by the project-owner amendment of
2026-12-05. They remain follow-up work; this adapter must not be described as
a complete synchronization service. Public calendar token endpoints are separate
from this provider adapter and are described in the [booking guide](calendar-booking.en.md).
