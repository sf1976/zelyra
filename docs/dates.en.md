# Dates, clock times, and UTC durations

Scope: current stable Zelyra 1.0.4 release.
[Deutsch](dates.de.md)

```zelyra
issued: Date = date("2026-10-12")
match date_add_days_result(issued, 14) {
    Ok(due) => { print(due) }
    Err(reason) => { print(reason) }
}
```

The result is `2026-10-26`. `date_days_between_result(start, end)` returns
`end - start` in calendar days. Negative values and backward arithmetic are
allowed. The proleptic Gregorian calendar supports years 0001 through 9999;
1900/2100 are not leap years, while 2000/2400 are. Month, day, and leap-year
rules are validated. Out-of-range arithmetic returns `Err`; invalid dates
are not normalized to another month.

## Calendar-month arithmetic in the local 1.9.6 working candidate

`date_add_months_result(date, months)` adds calendar months and clamps the day
to the final valid day in the target month: `2026-01-31` plus one month is
`2026-02-28`, while `2024-01-31` plus one month is `2024-02-29` in a leap
year. Negative month steps are allowed. Invalid inputs and results outside
years 0001 through 9999 return `Err`. This function was added to the local
1.9.6 candidate for native contract renewals; this does not describe the
published release.

`Date` uses only `YYYY-MM-DD`; `Time` uses only `HH:MM:SS` between `00:00:00`
and `23:59:59`. The `date`/`time` constructors and JSON decoding validate them.
Leap seconds, time zones, DST, and local wall-clock conversions are not
implemented. Calendar-day arithmetic is separate from UTC duration arithmetic.

## Local wall times in the 1.9.7 working branch

The unreleased calendar foundation adds
`resolve_local_datetime_result(date, time, zone, policy) -> Result<Timestamp,
String>`. `zone` is a supported IANA time-zone name such as `"Europe/Berlin"`;
the server runtime timezone is never consulted. `"reject"` rejects repeated
and nonexistent wall times. For a repeated time, `"earlier"` or `"later"`
selects the earlier or later UTC instant. `"next_valid"` advances a wall time
inside a DST gap minute by minute to the first valid local minute; if that
advance encounters a repeated time, it returns an error. Invalid IANA names,
policies, and time values also return `Err`. The result is a UTC Timestamp in
milliseconds. This resolver is a language building block, not a complete
calendar, recurrence, or booking system, and it is not a stable release promise
before Zelyra 1.9.7 is published.

The 1.9.7 working branch also adds
`calendar_free_windows_result(start, end, occupied, buffer_before,
buffer_after) -> Result<Tuple<Timestamp, Timestamp>[], String>`. It accepts a
non-empty half-open UTC search interval and up to 100,000 already-selected
occupied `(start, end)` intervals. Non-negative millisecond buffers expand
each occupied interval; results are clipped, sorted, and merged. Invalid or
out-of-range intervals and buffer overflow return `Err`. This calculation
does not query the database or enforce tenant, resource, permission, or state
filters: its caller must supply only the authorized calendar's occupied rows.
It is a shared availability building block, not yet a complete calendar query
or booking operation.

Calendar declarations can also load the occupied intervals safely through
`calendar_occupied_intervals("Appointments", tenant_id, resource_id, start,
end) -> Tuple<Timestamp, Timestamp>[]`. The calendar name must be a literal
compiler-checked binding. The query always binds the event table's tenant
column, resource, occupying states, and half-open time overlap; all values are
parameters. The caller needs `Database(read)` or a matching table-scoped
read capability. In an authenticated API, `tenant_id` must equal the verified
session tenant. MariaDB/MySQL and PostgreSQL are supported; SQLite is rejected.
The query returns sorted event intervals and rejects results above 100,000.
Passing these rows to `calendar_free_windows_result` provides the shared
buffered free-window calculation. Weekly schedules, exceptions, capacity,
atomic reservations, and browser views remain outside this query operation.

For a transactional reservation check, use
`calendar_reserve_lock_intervals("Appointments", tenant_id, resource_id,
start, end)`. This builtin is allowed only inside an active
`transaction { ... }` block or a caller-provided active transaction. It first
locks the tenant-owned resource row, then reads overlapping occupying events
with a current `FOR UPDATE` query. The lock remains until that same transaction
ends. It requires read access to the calendar and resource tables and write
access to the calendar table. An authenticated API must pass the verified
session tenant.

The builtin does not decide conflicts or insert an event. The application must
check conflicts and insert the event in the same transaction before it ends.
It serializes callers that reserve the same resource through this builtin.
PostgreSQL transactions are accepted only at `READ COMMITTED`, because higher
isolation levels can retain a stale snapshot for the following conflict check.
Capacity rules, idempotency, and a complete booking flow remain separate work.

`calendar_capacity_available_result(start, end, occupied_intervals, capacity,
requested_units) -> Result<Bool, String>` checks a half-open request against a
positive resource capacity. Each supplied occupied event interval consumes
one unit; adjacent intervals do not consume capacity at the same instant. The
pure builtin accepts at most 100,000 valid UTC intervals, does not query the
database, and does not enforce permissions. Load capacity and events first
from an authorized tenant and resource context.

`calendar_weighted_capacity_available_result(start, end, occupied_events,
capacity, requested_units) -> Result<Bool, String>` accepts preloaded
`(start, end, units)` tuples. Each event's positive `units` value contributes
to capacity while it overlaps the request. It uses the same interval and
100,000-event limits and does not load or authorize records. The runnable
booking example persists these weights and includes them in both reservation
and rescheduling checks.

`calendar_icalendar_result(events, generated_at) -> Result<String, String>`
builds a read-only UTC feed from prechecked `(uid, start, end, summary,
description)` tuples. UIDs must be unique; TEXT values are escaped and UTF-8
lines are folded to at most 75 octets per physical line. Limits are 10,000
events, 16 KiB per summary and description, and 8 MiB total output. The builtin
does not load or authorize records and does not manage feed tokens. It emits
UTC event data in the format defined by [RFC 5545](https://www.rfc-editor.org/rfc/rfc5545.html).

`calendar_icalendar_request_result(events, generated_at) -> Result<String, String>`
and `calendar_icalendar_cancel_result(events, generated_at) -> Result<String, String>`
create outgoing RFC 5546 iTIP scheduling messages. Each message accepts exactly
one preauthorized event tuple `(uid, start, end, summary, description,
organizer_email, attendees, sequence)`. `attendees` is a `String[]` with 1–100
unique ASCII mailbox addresses, and `sequence` is between 0 and 2,147,483,647.
Multiple event tuples are rejected. Requests include `METHOD:REQUEST`, organizer,
attendees, and `STATUS:CONFIRMED`; cancellations include `METHOD:CANCEL` and
`STATUS:CANCELLED`. Both preserve UID and caller-supplied sequence and use the
same bounds, UTC formatting, escaping, and line folding as the feed renderer.
They do not load events or authorize organizer/attendee addresses. When queued
by `mail_queue`, the MIME `method` parameter is set to match the generated
calendar method. Attendee mailboxes are personal data and belong only in
messages sent to those attendees.

## Timestamp and Duration

`Timestamp` is a UTC instant expressed in integer Unix milliseconds.
`Duration` is a signed integer millisecond duration (the `Int` range).
Timestamp ranges from `-62135596800000` (`0001-01-01T00:00:00.000Z`) through
`253402300799999` (`9999-12-31T23:59:59.999Z`). `json_decode<Timestamp>` requires
a JSON integer in that range; out-of-range values now fail in a controlled
way with a source position. The previously accepted entire i64 range is not
retained as a valid ISO calendar range.

`timestamp_add_result(stamp, duration)` and
`timestamp_difference_result(end, start)` return checked `Result` values.
Chronological comparisons use millisecond values. `format_timestamp` renders
UTC with three fractional digits and `Z`, including pre-1970 values.
No computation uses Float.

## Forms, HTTP, and generated clients

Date/Time form inputs are validated against calendar/clock rules independently
of the browser. Table-bound aliases retain validation. Timestamp forms accept
Unix milliseconds or explicit UTC ISO text with `Z`; local times and offset
zones are not inferred. Whole seconds or up to three fractional digits are
accepted. Duration forms require integer milliseconds.

HTTP APIs construct real Date, Time, Timestamp, and Duration runtime values
instead of passing generic strings to handlers. Invalid inputs produce HTTP
400. Date/Time remain JSON strings; Timestamp/Duration remain JSON integers
in milliseconds. Timestamp API inputs may additionally use explicit UTC ISO
text or integer text. OpenAPI/TypeScript now correctly describe existing
output wire formats. The language JSON codec is not silently changed.

## Verification and remaining data paths

`scripts/check_calendar_references.py` independently uses Python `datetime`
to test 1,008 date pairs, 200 UTC-duration pairs, and 200 UTC formatting values
across the full calendar range. See runnable
[calendar_due_date.zyl](../examples/calendar_due_date.zyl).
`tests/temporal-api-e2e.py` tests real HTTP round trips, Date aliases, optional
values, year boundaries, and 13 invalid inputs.

## Native SQL storage

| Zelyra | MariaDB/MySQL | PostgreSQL |
| --- | --- | --- |
| Date | DATE, years 1000–9999 | DATE, years 0001–9999 |
| Time | TIME, whole seconds only | TIME(0), whole seconds only |
| Timestamp | DATETIME(3), UTC convention, years 1000–9999 | TIMESTAMPTZ(3), years 0001–9999 |
| Duration | signed BIGINT milliseconds | signed BIGINT milliseconds |

Date/Time/Timestamp parameters use native driver values. PostgreSQL receives
binary days, microseconds of clock time, or UTC epoch values, with explicit
validation instead of generic strings or Float. PostgreSQL readers reject
infinity, sub-millisecond timestamps, fractional clock seconds, and timestamp
without time zone. MariaDB/MySQL date and timestamp parameters below year 1000
fail before statement execution; this storage limit does not narrow the
language calendar.

Native runtime connections start in UTC, including a PostgreSQL database whose
default timezone differs. PostgreSQL URL startup options are preserved, with
UTC appended. This defines the application connection convention; it does not
provide local-zone/DST conversion. DATETIME itself has no timezone marker, so
external writers must also use UTC.

Before `serve` or the first interpreter SQL operation, a read-only metadata
check verifies declared DATE, whole-second TIME, and millisecond Timestamp
storage. A missing column, wrong SQL kind, or incompatible time precision is
rejected. `serve` reports `E-DB-TEMPORAL` at the declared source column; runtime
execution reports a source-located runtime error. Metadata access is required.
No database is silently created or migrated by this check.

Older TIMESTAMP/TIMESTAMPTZ columns and scales need a reviewed migration. Use
`zelyra db plan`, back up the database, and inspect the generated SQL before
applying it. Converting an old MariaDB TIMESTAMP to DATETIME requires an
explicit decision about the old connection timezone and stored instants.
`Timestamp default now` emits CURRENT_TIMESTAMP(3), matching the column and
retaining milliseconds. Schema inspection retains time precision so a current schema has no false
migration drift. The storage change also affects auth/reset Timestamp tables.

See [calendar_storage.zyl](../examples/calendar_storage.zyl) and the
[SQL package evidence](release-readiness/0.9.9-calendar-sql.en.md).
`tests/temporal-sql-e2e.py` exercises real storage, forms, filters, native function
parameters, NULLs, pre-1970/post-2038 values, milliseconds, and old-schema errors.
It owns a separate temporary database and requires a test account able to
create/drop that database.

## Typed SQL results and compatibility

Raw `sql<T>` output keeps the existing driver text, including MySQL/MariaDB
midnight date-only text and PostgreSQL UTC timestamps with Z. Its JSON/HTTP
representation remains string-valued, including the legacy NULL marker `\N`.
Native NULL is now preserved independently from literal text in result metadata.
Use [`sql_decode<T>`](sql-results.en.md) to materialize checked scalar/record/
array/optional results. The decoded Date/Time/Timestamp values support ordinary
calendar and UTC-duration operations; exact numeric conversion does not use Float.
See [the executable example](../examples/typed_sql_results.zyl) and
[three-backend evidence](release-readiness/0.9.9-typed-sql-results.en.md).
