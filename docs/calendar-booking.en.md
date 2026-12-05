# Native calendar booking example (1.9.8 iTIP scheduling)

This guide documents `examples/native_calendar_booking.zyl`. It is a runnable,
typed example that composes the calendar primitives into a reservation flow.
It is not a general-purpose calendar API. It composes the Zelyra 1.9.8 typed
iTIP scheduling builders with the released 1.9.7 calendar primitives.

## What the example demonstrates

- Explicit tenant-scoped `booking_rooms`, `booking_windows`, and
  `booking_events` tables. The example creates no hidden tables.
- A reservation requires one enabled UTC availability window to contain the
  requested interval. Each event consumes its requested positive number of units
  from the room's persisted capacity.
- `calendar_reserve_lock_intervals` locks the tenant-owned room and overlapping
  events. The conflict check, idempotency lookup, capacity check, and insert run
  in the same transaction. PostgreSQL uses `READ COMMITTED`.
- A request key is stored as a SHA-256 hash, is case-sensitive, and is limited
  to 1–128 characters. The request payload hash binds it to the room, UTC
  interval, and requested capacity units. Repeating the same key and payload returns the original ID;
  reusing it for different input fails. A retry of a cancelled booking returns
  its original ID and does not reactivate it.
- `reserve_then_rollback` demonstrates that an outer business error rolls back
  the nested reservation and its idempotency record.
- `calendar_icalendar_request_result` and
  `calendar_icalendar_cancel_result` are typed language builtins that generate
  RFC 5546 scheduling requests and cancellations. They include organizer and
  attendee mailboxes, a stable UID and a sequence. Their event tuples use UTC
  timestamps; text is escaped and physical lines are folded to RFC 5545 limits.
- New booking confirmation sends `METHOD:REQUEST` with sequence 0. Rescheduling
  sends an updated `REQUEST` using the same tenant/booking UID and a higher
  persisted sequence. Cancellation sends `METHOD:CANCEL` using that UID and
  the next sequence. The outbox message and booking state change share one
  transaction. `mail_queue` sets the matching `text/calendar; method=...`
  attachment MIME parameter.
- `booking_rooms.organizer_email` supplies the organizer address. Its default
  `calendar@example.test` is only for the disposable demo; configure an address
  controlled by the application and aligned with the mail sender. The
  customer's attendee address is included in the iTIP object; other customer
  details are omitted.
- `cancel_booking` locks a tenant-owned booking, transitions `Confirmed` to
  `Cancelled` in a transaction, and returns `false` on a repeated cancellation.
  A foreign tenant or missing authenticated session is rejected. The operator
  task `cancel` accepts `[tenant_id, booking_id]` on a disposable demo database.
- `queue_booking_reminders` locks up to 100 confirmed tenant bookings in a UTC
  start-time range, sets a persisted queued marker, and queues one generic
  reminder per booking in the same transaction. Concurrent or repeated runs
  do not enqueue duplicates. The operator task `remind` accepts
  `[tenant_id, from_millis, until_millis]`; an external scheduler must invoke
  it. Reminder templates and automatic scheduling are not included.
- `reschedule_booking` moves a confirmed booking to a target resource and time.
  It locks the old and target resources in ascending ID order, rechecks target
  availability and weighted capacity, then updates both resource and interval
  in one transaction and queues one generic update email. Repeating the same
  target returns `false` without another email; a foreign or disabled target
  is rejected. Update templates and localized content are not implemented.
  The operator task `reschedule` accepts
  `[tenant_id, booking_id, target_room_id, start_millis, end_millis]`.
- `reserve_booking` persists a positive `units` weight for each event and
  checks the sum of overlapping weights against the room capacity. A same-
  resource reschedule keeps that weight and includes it in the target check.
- Rooms store an IANA `time_zone` and explicit `dst_policy` (`reject`,
  `earlier`, `later`, or `next_valid`). `booking_weekly_rules` stores ISO
  weekdays 1-7 and same-day local time ranges. `booking_date_exceptions`
  replaces the weekly schedule for a local date: `closed = true` closes that
  recurring day; `closed = false` uses child `booking_date_exception_windows`
  as the replacement schedule, supporting multiple windows. Booking and
  rescheduling expand persisted rules inside their transaction using the
  resource timezone and DST policy. Existing `booking_windows` remain
  additional explicit UTC windows. Expansion fails closed above 1,000 weekly
  rules, 366 date exceptions, 100,000 exception rows, or 1,000 manual windows;
  duplicate exceptions for one local date are rejected. The example provides
  `add_weekly_availability` and `disable_weekly_availability` for weekly
  rules. They validate input, bind the tenant and resource, and serialize with
  bookings using the resource lock. Disable is idempotent and existing bookings
  are retained. The authenticated schedule manager described below calls these
  functions with the verified tenant and operator identity.
  `set_date_exception` replaces one local date's windows in a transaction: an
  empty list closes the date; otherwise up to 1,000 nonempty same-day windows
  replace its recurring schedule. Existing bookings are retained. Changes made
  through the authenticated manager are audited in the same transaction.
  `clear_date_exception` removes the override so weekly rules apply again;
  repeating it returns false and existing bookings remain unchanged.
- Tenant-scoped queries and API-session tenant binding are checked by the
  runtime. The live acceptance test exercises concurrent last-slot requests,
  tenant isolation, duplicate retries, cancellation, weighted-capacity
  contention, rescheduling, and rollback on MariaDB and PostgreSQL.

## Authenticated schedule management

When the project has authentication configured and the example's checked
schedule and audit schema and functions are present, Zelyra serves
`GET /__zelyra/calendar/manage` and the JSON API at
`GET|POST /__zelyra/calendar/manage/schedule`. The signed-in operator needs
`calendar.manage`, a verified tenant session, and a session user ID. The
example itself has no login system; the host project supplies authentication,
tenant membership checks, and permission grants. A `tenant_id` query value is
only a tenant selector passed through the normal membership check. Resource
ownership always comes from the verified tenant, and mutation bodies cannot
choose a tenant.

The page lists enabled and disabled weekly rules and the 100 most recent date
overrides. It can add or disable a weekly rule, set or clear a date override,
and mark a date closed by saving an empty replacement schedule. Times are shown
and entered in the selected resource's local time zone. Every mutation invokes
the example's checked schedule functions and records the verified operator,
tenant, resource, and change in `booking_schedule_audit` in the same transaction;
missing audit evidence rolls the change back. Requests are bounded and
rate-limited. Browser/server acceptance covers permission denial, tenant
isolation, overlapping-rule rejection, audit, and audit-failure rollback on
MariaDB and PostgreSQL. The linked booking-token manager is served at
`GET /__zelyra/calendar/manage/tokens`; its data API issues and revokes booking
tokens only for the verified tenant and requires `calendar.manage`. The raw
booking link is shown once, while list responses contain no bearer values.
Issuance and revocation commit with both booking-token and verified-operator
audit rows; missing audit evidence rolls the operation back. Browser/server
acceptance covers authorization, tenant scope, one-time display, revocation,
and audit-failure rollback on both databases. The same manager issues and
revokes cancellation, rescheduling and feed tokens, including 15-minute feed
request tokens and 30-day subscriptions. All four token families are tenant-
scoped, audited with the verified operator, and covered by live Chromium
acceptance on both databases. Existing local operator tasks remain available
for trusted embedding callers.

All code paths that create reservations must use the same resource-row lock.
Writers that bypass this application and issue direct SQL are outside this
coordination guarantee. The demo has no user authentication and must be used
only with a disposable database. Its public booking endpoint is disabled by
default and requires the explicit project setting below.

## Run against a disposable database

Use a fresh, empty database that you own. Never point these commands at
production data. Configure the database through the CLI's existing
`ZELYRA_DATABASE_MAIN_URL` setting; use the documented PostgreSQL engine option
when connecting to PostgreSQL. The example introduces no environment setting.
Copy the example into a project directory and enable its required effects in
the adjacent `zelyra.toml`:

```sh
cargo build --locked -p zelyra-cli
mkdir -p /tmp/zelyra-calendar-demo
cp examples/native_calendar_booking.zyl /tmp/zelyra-calendar-demo/main.zyl
```

```toml
[capabilities]
database = true
email = true
clock = true
random = true
```

Save that TOML as `/tmp/zelyra-calendar-demo/zelyra.toml`, then run:

```sh
export ZELYRA_DATABASE_MAIN_URL='mariadb://USER:PASSWORD@127.0.0.1:3306/EMPTY_DEMO_DB'
./target/debug/zelyra check /tmp/zelyra-calendar-demo/main.zyl
./target/debug/zelyra db plan /tmp/zelyra-calendar-demo/main.zyl
```

Review the plan against that empty demo database, then apply it using the
project's normal migration approval flow:

```sh
./target/debug/zelyra db apply /tmp/zelyra-calendar-demo/main.zyl
```

Do not bypass a risky migration review. The following commands create synthetic
tenant `7`, room `11`, and a four-hour UTC availability window on 2024-01-01.
They refuse duplicate room IDs; run them only once in the disposable database.

Reservation transactionally queues a confirmation email and a `booking.ics`
attachment to the supplied address. Rescheduling queues an updated event with
the same UID and new UTC interval. The event contains no customer details. This
example uses the reserved `.test` domain; actual SMTP delivery requires
server-side mail configuration and an explicitly started outbox worker.

```sh
./target/debug/zelyra task run /tmp/zelyra-calendar-demo/main.zyl prepare_demo --args '[7,11]'
./target/debug/zelyra task run /tmp/zelyra-calendar-demo/main.zyl reserve --args '[7,11,1704067200000,1704070800000,"demo-request","customer@example.test",1]'
./target/debug/zelyra task run /tmp/zelyra-calendar-demo/main.zyl reserve --args '[7,11,1704067200000,1704070800000,"demo-request","customer@example.test",1]'
./target/debug/zelyra task run /tmp/zelyra-calendar-demo/main.zyl occupied --args '[7,11,1704067200000,1704070800000]'
# Use the booking ID returned by reserve to move it by one hour:
./target/debug/zelyra task run /tmp/zelyra-calendar-demo/main.zyl reschedule --args '[7,BOOKING_ID,ROOM_ID,1704070800000,1704074400000]'
# Use the same booking ID to cancel it:
./target/debug/zelyra task run /tmp/zelyra-calendar-demo/main.zyl cancel --args '[7,BOOKING_ID]'
```

The last argument is the requested number of capacity units; this example requests one.
The two `reserve` calls print the same booking ID. A changed interval with the
same key returns an error; a different key for an already-full room returns a
capacity error. Timestamps in the CLI arguments are Unix epoch milliseconds.
The demo operator commands accept primitive JSON numbers and perform explicit
conversions to the nominal `TenantId`, `Id`, and `Timestamp` types. Application
functions keep those nominal types; authenticated HTTP calls use verified
session identity, while the optional public booking route derives the tenant
from the bearer token.

The authenticated calendar view can be opened directly in browsers that send
Fetch Metadata for a top-level navigation, even when Origin and Referer are
absent. Cross-site requests remain subject to origin checks. Browsers without
those headers still need a same-origin Referer. Chromium acceptance covers
month, week, day, list, print and tenant isolation with JavaScript disabled on
both databases. Public booking, rescheduling, cancellation and feed requests
also run in Chromium on both databases. A server-rendered public action page
provides a resource-local date and duration picker for booking plus cancellation
and rescheduling forms. Chromium checks the slot picker and submits all three
forms on both databases. Rescheduling still uses explicit UTC intervals.
Schedule administration and issue/revoke operations for booking, cancellation,
rescheduling and feed tokens are authenticated and audited with the verified
operator. Local operator tasks remain available for embedding callers.

## Optional public booking endpoint

For this example, `[calendar] public_booking = true` in `zelyra.toml` enables
`POST /__zelyra/calendar/book`. The `web` and `api` features and the database,
email, clock and random capabilities must be enabled. The source must retain
the example's checked token, audit and booking schema and handler contract;
`zelyra check` and `zelyra serve` reject incompatible schema and handler
signatures. The project owner must review the handler's actual behavior and
permission boundaries; the signature check is not a proof.

Issue a short-lived token locally with `zelyra task run main.zyl issue_token
--args '[7,11]'`. Output is a JSON pair `[token_id, bearer_token]`: treat the
second element as a secret, transmit it only over an authenticated private
channel and do not write it to logs. `zelyra task run main.zyl list_tokens
--args '[7]'` lists at most
200 newest token records without bearer values or hashes. To revoke, run
`zelyra task run main.zyl revoke_token --args '[7,TOKEN_ID]'`; its boolean
result is false if the token is absent, already consumed or already revoked.
These commands are operator-only; the application must control operating-system
and database access. The example audit records tenant, token hash, room, action
and booking ID, but does not establish a verified operator identity.

For the JSON endpoint, send the bearer token in the HTTPS request body, never
in a query, path, or command argument. The browser action page below instead
accepts a private token link in the URL fragment. The body contains `token`
(string), `starts_at` and `ends_at` (UTC
epoch milliseconds), `request_key` (string), `customer_email` (string), and
`units` (positive integer). Unknown fields, including a supplied tenant ID,
are rejected. On success the response is `201` with `booking_id`; a well-formed
token that is missing, expired, used or revoked when checked returns `404`,
and an unavailable booking returns `409`. Invalid input returns `400`; a
failure or expiry during processing can return `503` or `409` and rolls back.
Responses from the handler use `no-store`. The route has a per-process
limit of 30 requests per minute per connecting IP; configure a suitable proxy
and distributed rate limit for public deployments. Run behind TLS and disable
request-body logging in proxies and monitoring. The host and database clocks
must be synchronized; both check expiry.

With public booking enabled, `POST /__zelyra/calendar/slots` accepts the same
booking token plus `local_date` (`YYYY-MM-DD`), `duration_minutes` (1–720),
and positive `units`. The server resolves the tenant, room, and IANA time zone
from the unconsumed token. It combines that room's weekly rules, date exception,
manual windows, and weighted occupancy to return up to 256 suggestions on a
15-minute grid. The JSON includes the room's `time_zone`, UTC epoch-millisecond
`starts_at`/`ends_at` pairs, and `more_available`. Dates are restricted to
1970–2200; unknown fields, invalid dates, and used or revoked tokens are
rejected. The endpoint is read-only and rate-limited to 30 requests per minute.
Suggestions can become stale; the booking endpoint reruns availability and
capacity checks under the resource lock before it commits.

The token hash resolves one tenant and is locked during booking. Token status,
the matching reservation, and its audit row are checked before the common
transaction commits. Audit failure rolls back the booking and token use.
Tokens are single-use: after success a retry returns `404`. The booking token
itself grants no management operation. Separate cancellation and rescheduling
tokens and endpoints are described below.

## Optional public cancellation

Set `[calendar] public_cancellation = true` to enable
`POST /__zelyra/calendar/cancel` independently of public booking. The endpoint accepts
only `application/json` with a body `{"token":"<bearer>"}`. It resolves the
tenant and booking from the token hash; caller-provided tenant or booking IDs
are rejected. Success returns `200` and `{"cancelled":true}`; unavailable or
consumed tokens return `404`, a denied cancellation `409`, and internal failure
`503`. Responses use `no-store` and `no-referrer`. The endpoint limits requests
to 30 per minute per connecting IP in each server process; use an operator
managed proxy for shared limits and TLS, and disable request-body logging.

The operator issues a token with `issue_cancel_token`; deliver its bearer value
privately. Never put it in a query, path, command argument, or log. For browser
use, share only the private fragment link described below. The token is
valid for 15 minutes and is single-use. The token, cancellation, outbox, and
audit commit together; failures roll them back. The owner must review the
example handler and permission boundaries: matching the checked schema and
signature does not prove arbitrary application code. The authenticated manager records issue/revoke actions with the verified
operator. Separate local operator CLI tasks do not authenticate their caller. Live tests
cover tenant forgery, simultaneous redemption and audit failure on MariaDB and
PostgreSQL. The public action page below provides the cancellation form.

The example also exposes trusted-tenant `issue_reschedule_token`,
`reschedule_with_token`, and `revoke_reschedule_token` functions. Each token is
bound to one booking and its resource at issuance, stored as a SHA-256 hash, expires after 15 minutes and is
consumed at most once in the same transaction as the checked reschedule, outbox
and audit. An unavailable target or audit failure rolls back token consumption.
A token permits changing the time only if the booking is on that resource
at redemption; a resource change requires an authorized operator and a new token.
Existing databases from earlier unreleased example revisions need a reviewed
migration for the new required `booking_reschedule_tokens.room_id` column;
previous unbound tokens must not be silently upgraded. The caller must enforce
operator permissions and provide the verified tenant; the audit does not
identify an operator. The authenticated manager also issues and revokes rescheduling tokens with
verified-operator audit. The operator commands `issue_reschedule_token
[tenant_id, booking_id]`, `list_reschedule_tokens [tenant_id]` and
`revoke_reschedule_token [tenant_id, token_id]` remain available to trusted
embedding callers. Issuance
prints `[token_id, bearer_token]`; protect stdout and transmit the bearer only
privately. Listing returns at most 200 recent entries without bearer values or
hashes, and revocation uses the ID. Local commands do not authenticate the
operator. The optional public endpoint is described below.

## Optional public rescheduling

`[calendar] public_rescheduling = true` enables `POST /__zelyra/calendar/reschedule` independently of the other routes. Send
`application/json` with `{"token":"<bearer>","starts_at":1704070800000,
"ends_at":1704074400000}`; timestamps are Unix milliseconds. The caller
cannot supply tenant, booking, or resource IDs. The server derives these from
the token and only permits changing the time on its bound resource. Availability
and capacity are checked, and a resource that differs from the issued binding is rejected.
Success returns `200` and `{"rescheduled":true}`; an unavailable token returns
`404`, a denied change `409`, and internal failure `503`. Responses use
`no-store` and `no-referrer`; the per-process connecting-IP rate limit is 30 per
minute. Use TLS and shared limits at an operator-managed proxy and disable
request-body logs. Tokens are confidential, valid 15 minutes and single-use;
transmit them privately. Never put them in query parameters, paths, command
arguments or logs; for browser use, share only the private fragment link below.

Token consumption, rescheduling, outbox and audit commit together; failures
roll them back. The project owner must review the handler and permission
boundaries: schema/signature validation is not a behavior proof. The authenticated manager uses the verified operator ID for issue/revoke audit
across all token families. Separate local operator CLI tasks do not authenticate
their caller.
MariaDB/PostgreSQL dispatch tests cover forged resource IDs, parallel use and
audit rollback; real-server tests cover operator issuance and redemption.
The live integration test exercises booking, rescheduling, cancellation and
both feed transports from Chromium with JavaScript enabled; CI runs it on both
MariaDB and PostgreSQL. The slot API and browser picker are also accepted on
both databases, including local time-zone schedules, date exceptions, consumed
tokens, and stale-suggestion invalidation. Authenticated management covers
issue/revoke for booking, cancellation, rescheduling and feed tokens, with
verified-operator audit on both databases. Reminder messages use the
project-defined typed `BookingNotificationMail` view. Confirmation,
rescheduling and cancellation use `mail_queue` for their iTIP event attachment;
its MIME `method` parameter matches the calendar object's `METHOD` property.
`mail_queue_template` does not accept attachments. Applications can customize
the reminder view's escaped HTML in source. Complete provider synchronization
and the provider worker remain open.

## Optional public action page

When any of `public_booking`, `public_cancellation`, or
`public_rescheduling` is enabled, the server also serves
`GET /__zelyra/calendar/public`. It includes only forms for enabled actions.
The booking form asks for a resource-local date, duration, capacity units, and
email, then loads token-scoped suggestions from `/__zelyra/calendar/slots`.
Times are displayed in the room's time zone. Changing the date, duration, or
units clears previous suggestions. Booking submits the selected UTC interval;
the server rechecks it under the resource lock. Rescheduling still asks for
explicit UTC start/end values ending in `Z`. The page does not load customer
records. JavaScript is required.

Create a private action link by appending the issued single-use token as a URL
fragment: `/__zelyra/calendar/public#booking=TOKEN`,
`/__zelyra/calendar/public#cancellation=TOKEN`, or
`/__zelyra/calendar/public#rescheduling=TOKEN`. Send the link only through a
private channel. The fragment is not sent in the HTTP request or a Referer;
the page removes it from the current browser history entry after reading it.
The token is sent in the JSON request body only when the matching form is
submitted, then cleared from the page after success. The page uses a strict CSP,
`no-store`, and `no-referrer`. The JSON endpoints retain their rate limits and
must be served over TLS; disable request-body logging at the proxy.

Chromium exercises successful booking, rescheduling and cancellation through
these forms on MariaDB and PostgreSQL. Booking acceptance covers free-slot
lookup, resource time-zone display, strict local-date validation, and clearing
stale suggestions after changing capacity. The separate schedule manager has
its own authenticated MariaDB/PostgreSQL browser acceptance. The action page is
not enabled by default and appears only when at least one corresponding public
endpoint is enabled.

The example also provides `issue_feed_token`, `issue_feed_subscription_token`,
`list_feed_tokens` and `revoke_feed_token` operator tasks. They issue
resource-bound, reusable bearer tokens; storage contains only a SHA-256 hash.
`issue_feed_token` expires after 15 minutes, while
`issue_feed_subscription_token` expires after 30 days for calendar clients
that poll a GET subscription URL. Both can be revoked early. Use the same
`[tenant_id, room_id]`, `[tenant_id]` and
`[tenant_id, token_id]` task arguments as booking tokens. Issuance prints
`[token_id, bearer_token]`; protect stdout and transmit the bearer privately.
Listing returns at most 200 recent entries without bearer values or hashes;
revocation uses the ID. The authenticated manager records feed-token issue/revoke with the verified
operator. Local CLI tasks remain available to trusted embedding callers. Audit failure rolls back issuance or
revocation. The token table grants no booking or management access by itself;
the optional public feed endpoint is described below.

## Optional public feed

`[calendar] public_feed = true` enables `POST` and `GET`
`/__zelyra/calendar/feed`. For POST, send `application/json` with
`{"token":"<bearer>","starts_at":1704067200000,
"ends_at":1704153600000}`. For GET subscriptions, pass the same values as
`token`, `starts_at` and `ends_at` query parameters. Timestamps are Unix
milliseconds. The server resolves tenant and resource from the token;
caller-supplied IDs are rejected.
The requested half-open interval must be nonempty and at most 366 days. The
response is `text/calendar`, includes up to 1,000 confirmed overlapping events
with generic `Busy` summaries and no customer details, and returns each event's
whole interval at second precision. Event UIDs are opaque and stable for the
same token; they do not expose sequential booking IDs. More than 1,000 events
or an audit failure returns `503`; expired or revoked tokens return `404`.
Responses use `no-store` and `no-referrer`. Each successful request records an audit event;
revocation and expiry are checked again before commit. Rate limiting is 30 per
minute per connecting IP in each server process. Use TLS and shared limits at
an operator-managed proxy and disable request-body and request-target logs.
Tokens must be transmitted privately; the subscription token expires after 30
days and can be revoked earlier.

The POST interface keeps the bearer out of URLs. A GET subscription URL is
available for calendar clients, but the bearer is visible in that URL and may
be retained by clients or infrastructure logs; protect it like a password and
disable request-target logging. `no-store` and `no-referrer` reduce browser
caching and referrer leakage but do not protect server logs. The
`issue_feed_token` bearer expires after 15 minutes; use the 30-day
`issue_feed_subscription_token` for calendar subscriptions. Chromium checks
direct navigation and the downloaded feed on MariaDB and PostgreSQL. Local
operator commands do not authenticate the operator, and the audit does not
identify one. The project owner must review the example schema, permissions
and transport.

## Boundaries

The example's trusted-tenant token functions use two cryptographically random
UUIDs per bearer token and persist only its SHA-256 hash. The token is bound
to a tenant and room, expires after 15 minutes using the server clock, and may
be revoked. `reserve_with_booking_token` locks the token and atomically consumes
it with the reservation; a failed reservation rolls consumption back. A
token is checked again after reservation in case it expired while waiting for
the resource lock; expiry rolls back the booking and outbox entry. A successful
token is single-use, including on retry. `Clock` and `Random` are
explicitly required. Issuance and revocation require an administrator check
and audit supplied by the calling application. These functions require a
server-verified tenant; the optional route establishes that context from the
token hash. The example also provides trusted-tenant `issue_cancel_token`,
`cancel_with_token`, and `revoke_cancel_token` building blocks. Cancellation
tokens bind one booking, expire after 15 minutes, store only a SHA-256 hash,
and are consumed atomically with the cancellation, outbox, and audit. Failed
cancellation or audit rolls back the transaction. The authenticated manager wraps issue/revoke with verified-operator audit.
Direct calls and local CLI tasks still require caller-enforced permissions and
a verified tenant; their audit does not identify the operator. Separate rescheduling tokens are described above. Raw
tokens are secrets and must not be put in command arguments, URL queries,
paths, or logs. For the browser action page, use only a private fragment link.
Operator commands `issue_cancel_token`
with `[tenant_id, booking_id]`, `list_cancel_tokens` with `[tenant_id]`, and
`revoke_cancel_token` with `[tenant_id, token_id]` support issuance and
revocation on the example database. Issuance prints `[token_id, bearer_token]`;
treat stdout as secret. Listing returns at most 200 recent entries without
hashes or bearer values, and revocation by ID never requires the bearer value.
These local commands do not authenticate the operator.

Applications may call `queue_booking_reminders_with_message` with a subject
and body; each must be nonempty and is limited to 200 and 10,000 characters
respectively. The default reminder function retains its generic message. The
caller supplies the text; this does not add a template editor or scheduler.

Idempotency binds the customer email as well as resource, interval and units.
Rows created by earlier unreleased versions of this example use a different
request hash; their retries are rejected. Migrate or preserve the old handler
for existing deployments rather than rewriting hashes without the original inputs.

The example's effectful database reservation path is exercised through the
normal AST runtime and real MariaDB/PostgreSQL drivers. The deterministic date,
time, duration, timestamp, free-window, capacity, weekly-window, and iCalendar
helpers are checked through AST, MIR, and bytecode. This does not claim that
database effects run on MIR or bytecode.

This example remains partial overall. A successful booking queues an RFC 5546
`REQUEST` with sequence 0 in the same transaction; rescheduling queues a new
`REQUEST` with the same UID and next sequence; cancellation queues an RFC 5546
`CANCEL` with that UID and next sequence. Idempotent retries do not duplicate
these messages, and rollback removes both booking changes and outbox rows.
Reminder queueing is transactional and idempotent, but uses a generic default
message and requires an external scheduler.
The platform has a tenant-authorized native calendar view and authenticated
weekly/date schedule management. Optional routes provide public booking with
token-scoped free-slot suggestions, cancellation, time-only rescheduling, and a
bounded iCalendar feed. Authenticated management covers issue/revoke for
booking, cancellation, rescheduling and feed tokens, with verified-operator
audit. Project-defined typed message templates are implemented and covered by
the MariaDB/PostgreSQL live tests. Persistent Google/Microsoft synchronization
remains a separate work package. Broader browser acceptance and upgrade review
remain release-gate requirements.
