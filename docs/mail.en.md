# Application email (since 0.9.5, PDF attachments in 1.0.7)

Zelyra's first-party email API queues messages through the transactional
MariaDB or PostgreSQL outbox. Enqueueing happens in the same transaction as the
business write. A separate, explicit outbox worker performs SMTP delivery, so
a web request never waits for the relay.

## Configure a project

Grant email and database writes in `zelyra.toml`, and allow the exact SMTP
hostname in the network policy:

```toml
[capabilities]
email = true
database = true

[network]
allowed_hosts = ["smtp.example.test"]
```

Set these values in the local `.env` or the process environment:

```dotenv
ZELYRA_SMTP_HOST=smtp.example.test
ZELYRA_SMTP_SECURITY=starttls
ZELYRA_SMTP_PORT=587
ZELYRA_SMTP_FROM="Zelyra <noreply@example.test>"
ZELYRA_SMTP_USERNAME=app-user
ZELYRA_SMTP_PASSWORD=replace-with-a-secret
# Optional when the relay uses a private certificate authority:
ZELYRA_SMTP_CA_CERT=certs/smtp-ca.pem
```

The default security mode is `implicit_tls` on port 465. `starttls` uses port
587. TLS certificate checks are enabled and a failed TLS handshake never falls
back to plaintext. `local_plaintext` is accepted only for `localhost`,
`127.0.0.1`, or `::1` and cannot use authentication. The SMTP host must also
appear in `[network].allowed_hosts`. Keep `.env` out of version control.
`ZELYRA_SMTP_CA_CERT` may point to a PEM root certificate, relative to the
project directory or at an absolute path. It must be a regular non-symlink file
of at most 128 KiB. The certificate is added to the normal trust store; hostname
verification remains enabled.

### Tenant-bound SMTP accounts

Operators can load multiple SMTP accounts per tenant. Copy the example file, protect
the real file, and set only its path instead of `ZELYRA_SMTP_*`:

```sh
cp secrets/mail-accounts.example.toml secrets/mail-accounts.toml
chmod 600 secrets/mail-accounts.toml
```

```dotenv
ZELYRA_MAIL_ACCOUNTS_FILE=secrets/mail-accounts.toml
```

Each TOML account accepts `tenant_id` (positive integer), `account_id` (optional
stable ID, defaults to `default`), `provider` (optional `smtp`, `mailjet`, or
`mandrill`; defaults to `smtp`), `host` (required for SMTP only),
hostname), `from` (required sender address), `port` (optional integer from 1 to
65535), `security` (optional `implicit_tls`, `starttls`, or `local_plaintext`),
`username` and `password` (optional strings, but set together), and
`ca_certificate` (optional PEM file path). `provider` defaults to `smtp`.
Account IDs are unique per tenant.
Omitting `account_id` assigns `default` for backward compatibility. The file
must contain 1 to 1,000 accounts and be no larger than 64 KiB. Unknown fields,
symlinks, and group/world-readable modes are rejected. Without `port`, defaults
are 465 for `implicit_tls`, 587 for `starttls`, and 25 for `local_plaintext`;
without `security`, `implicit_tls` is used. The optional CA certificate
follows `ZELYRA_SMTP_CA_CERT` rules: a regular non-symlink file up to 128 KiB.
Every SMTP host must appear exactly in `[network].allowed_hosts`.

```toml
[[accounts]]
tenant_id = 7
account_id = "default"
host = "smtp.example.test"
security = "starttls"
username = "tenant-seven-user"
password = "replace-with-a-secret"
from = "Company <mail@example.test>"

[[accounts]]
tenant_id = 7
account_id = "billing"
host = "smtp-billing.example.test"
security = "starttls"
username = "tenant-seven-billing"
password = "replace-with-a-secret"
from = "Billing <billing@example.test>"

[[accounts]]
tenant_id = 8
host = "smtp.example.test"
security = "starttls"
username = "tenant-eight-user"
password = "replace-with-a-secret"
from = "Company <mail@example.test>"
```

Accounts remain in the server-owned file and are not stored in the database.
Debug output redacts usernames and passwords. Processes load the file at
startup, so restart the web process and outbox worker after changes. Password
recovery continues to use the individual `ZELYRA_SMTP_*` variables. For API
requests, the outbox tenant ID comes from the verified session; the worker uses
that stored value for account selection. Missing, unknown, or mismatched
tenants are rejected without falling back to a global account. `mail_queue(...)`
continues to use `default`. `mail_queue_account(account_id, recipient,
subject, text, ...)` selects another account only when the function declares
the corresponding `Email(accounts: ["billing"])` capability and the account is
configured for the verified tenant. The capability limits which functions may
select it; the API route must still enforce the appropriate role permission.
Declare the API with `validates` against a table `scoped by tenant_id`; the web
layer verifies the session's active membership and supplies that trusted tenant
context. It rejects a tenant ID submitted as API input. Role permissions are
resolved for that verified tenant on each request, so revocation takes effect
without waiting for a session refresh.

Process environment takes precedence over `.env`; relative config and
certificate paths resolve from the project directory. In the generated Compose project, `./secrets` is mounted read-only at
`/run/zelyra-secrets`, and the account-file variable maps to
`/run/zelyra-secrets/mail-accounts.toml`. Private CA files in that mount need an
absolute in-container path such as `/run/zelyra-secrets/smtp-ca.pem`.

## SMTP relays

Relays that expose SMTP use the same transport configuration. Mailjet lists
`in-v3.mailjet.com`; use port `587` with `starttls` or port `465` with
`implicit_tls`. The username is the Mailjet API key and the password is the
secret key. Mailchimp Transactional (formerly Mandrill) uses
`smtp.mandrillapp.com`; use port `587` with `starttls` or `465` with
`implicit_tls`. The SMTP username may be the account contact email, and the
password is an active Transactional API key. Marketing campaigns are outside
this transactional SMTP path. Configure sending domains and relay permissions
with the provider separately.

Both profiles use the SMTP parameters shown above. Keep real credentials only
in the local/server `.env` or a secret store. Tenant-specific accounts use
`ZELYRA_MAIL_ACCOUNTS_FILE` instead. The fixed HTTP API adapters and signed
Mandrill delivery callbacks are described below; the tenant-authorized delivery
overview and manual retry routes are described below. Real-provider acceptance
and a graphical administration page remain open.

Provider references: [Mailjet SMTP parameters](https://documentation.mailjet.com/hc/en-us/articles/360043229473-How-can-I-configure-my-SMTP-parameters),
[Mailchimp Transactional SMTP](https://mailchimp.com/developer/transactional/docs/smtp-integration/).

## Transactional HTTP API accounts (1.9.7 candidate)

The tenant-account file also supports fixed-endpoint HTTPS adapters. These
adapters use the same validated message and attachment limits as SMTP. Enable
`email` and `database` in project capabilities and explicitly allow the exact
provider host in `[network].allowed_hosts`; no endpoint or redirect can be
selected by a message or account file.

```toml
[[accounts]]
tenant_id = 8
account_id = "transactional"
provider = "mailjet"
api_key = "replace-with-mailjet-public-key"
api_secret = "replace-with-mailjet-private-key"
from = "Company <mail@example.test>"

[[accounts]]
tenant_id = 9
provider = "mandrill"
api_key = "replace-with-mailchimp-transactional-api-key"
mandrill_webhook_url = "https://mail.example.test/__zelyra/mail/webhooks/mandrill"
mandrill_webhook_key = "replace-with-mandrill-webhook-signing-key"
from = "Company <mail@example.test>"
```

`tenant_id` is the required non-negative tenant identifier. `provider` is
`mailjet` or `mandrill`; `account_id` is optional (defaults to `default`) and
must be unique within its tenant. `api_key` is required for
both providers; Mailjet also requires `api_secret`. The two webhook fields are
optional and accepted only for Mandrill:

| Field | Type, default and requirement | Security and precedence |
|---|---|---|
| `mandrill_webhook_url` | HTTPS URL with fixed path `/__zelyra/mail/webhooks/mandrill`, at most 2,048 bytes; no default. Set together with the key. A query string is allowed and must match the provider registration exactly. | Operator-controlled tenant account file (`ZELYRA_MAIL_ACCOUNTS_FILE`); requests cannot override it. The file must be a regular non-symlink file with mode `0600` or stricter. Used by `zelyra serve`. |
| `mandrill_webhook_key` | String of 1–512 bytes; no default. Required with the URL. | Secret signing key, separate from `api_key`; debug output redacts it and drop zeroizes it. Only a valid provider signature authorizes callback ingestion. |

Both fields are absent by default. They do not use project/environment
precedence individually: the server-owned account file is their sole source.
The callback route needs no user role because it authenticates each request
with the configured HMAC signature. Run `zelyra outbox setup main.zyl` after
upgrading an existing outbox to create the provider event table.

For Mailjet, the adapter uses Send API v3.1 with HTTPS Basic authentication
(`api_key` as username and `api_secret` as password) at the fixed
`https://api.mailjet.com/v3.1/send` endpoint. For Mailchimp Transactional, it
posts the API key and message to the fixed
`https://mandrillapp.com/api/1.4/messages/send.json` endpoint. Account files
cannot override host, port, or TLS mode. Provider credentials remain in the
private account file and are redacted from debug output. The worker uses the
public-only HTTPS transport, validates certificates, disables proxies and
redirects, applies a 10-second timeout, and caps response bodies at 32 KiB.
Provider error bodies and credentials are not copied into application errors.
Each API send also carries the opaque Zelyra outbox event ID as Mailjet
`CustomID` or the Mandrill `metadata.zelyra_outbox_event_id` field. This
provider-side correlation value contains no message payload and does not itself
mark recipient delivery. See the provider documentation for
[Mailjet custom IDs](https://dev.mailjet.com/docs/email-api/send-api-v31/tag-email-messages)
and [Mailchimp Transactional metadata](https://mailchimp.com/developer/transactional/docs/tags-metadata/).
The callback protocol is documented in
[Mailchimp Transactional webhooks](https://mailchimp.com/developer/transactional/guides/track-respond-activity-webhooks/).
Mailjet currently recommends HTTPS with Basic authentication for callbacks
([webhook overview](https://dev.mailjet.com/docs/email-api/webhooks/webhooks-overview));
Zelyra does not accept those unsigned callbacks.

An outbox status of `delivered` means the provider accepted the send attempt; it
does not prove final recipient delivery. Mailchimp Transactional (Mandrill)
accounts may configure both `mandrill_webhook_url` and
`mandrill_webhook_key`. Register that exact HTTPS URL in Mandrill, including
any query string. The key is the webhook signing key from Mandrill and is
separate from `api_key`; it is redacted and zeroized. The fixed callback
`POST /__zelyra/mail/webhooks/mandrill` checks `X-Mandrill-Signature` against
the configured URL and URL-decoded form fields using Mandrill's HMAC-SHA1
scheme. It does not trust the incoming Host header. Requests are limited to
1 MiB and batches to 1,000 events. The handler records only final `delivered`,
`hard_bounce`/`soft_bounce`, `reject`, and `spam` results with provider
timestamps. It correlates the opaque `metadata.zelyra_outbox_event_id` to the
stored tenant, account, and recipient; repeated callbacks are idempotent, and
event payloads and recipient addresses are not copied into the provider-event
table. Run `zelyra outbox setup main.zyl` after upgrading an existing outbox to
create that table. Mailjet callbacks are not accepted because its callback
authentication is not a signed request.

Provider callback metadata can be pruned without removing its outbox message.
`zelyra outbox prune-provider-events main.zyl --before <RFC3339-UTC-time>`
previews the number of callback rows by their server-side `received_at` time;
append `--confirm` only after reviewing the count. The operation retains no
automatic default period: choose the cutoff to match the deployment's approved
retention policy. Applying the prune requires an unchained audit table from the
project's first `auth` definition. Deletion and audit insertion are one database
transaction; the `mail.delivery.provider_events.pruned` record contains the
cutoff and deleted row count, with no user actor ID. Chained audit tables are
not supported for this operation.

A tenant-authorized, payload-free delivery overview API is available at
`GET /__zelyra/mail/delivery` when the project
defines tenant-scoped tables and an `auth` route with an audit table. Grant
`mail.delivery.view` to the tenant role. Select a tenant with the verified
`tenant_id` query parameter or `X-Zelyra-Tenant` header; Zelyra verifies active
membership before querying. `limit` defaults to 50 and is bounded to 1..100;
`offset` defaults to 0 and is bounded to 1,000,000. The response includes only
event ID, outbox status, attempt count, provider callback status and timestamps; it omits recipient,
subject, message body, attachments, and provider error text. Successful reads
are recorded as `mail.delivery.view` in the configured audit table, and every
response is `Cache-Control: no-store`. The `providerStatus` field appears only
after a supported signed callback and distinguishes final delivery, bounce,
rejection, and spam from provider acceptance. PostgreSQL projects must use an unchained audit table for this API;
PostgreSQL chained audit remains unsupported. This API has no requeue action or
graphical administration page; retry is a separate permission-checked route.
An exhausted mail event can be manually retried with
`POST /__zelyra/mail/delivery/{event_id}/retry`. Grant `mail.delivery.retry`
separately from view access. The route requires a verified tenant and session,
records the retry request in the configured audit table, and resets the
attempt counter only when the event is exhausted, unleased, and bound to that
tenant. It returns `202` when queued and the same `404` for missing, ineligible,
or other-tenant event IDs. The normal bounded worker retry policy then applies.
Real-provider acceptance remains open; automated tests do not contact real
provider accounts. See the official
[Mailjet Send API](https://dev.mailjet.com/docs/email-api/send-api-v31/send-basic-email),
[Mailjet authentication](https://dev.mailjet.com/docs/email-api/email-api-overview/authentication),
and [Mailchimp Transactional send API](https://mailchimp.com/developer/transactional/api/messages/send/)
documentation.

## Queue and deliver

`mail_queue` is a statement that may appear only directly inside a database
`transaction`. It accepts recipient, subject, text body, and optional HTML
body. Header injection and oversized messages are rejected before insertion.
Its arguments must be values or side-effect-free expressions.

```zelyra
pub fn deliver_mail(event_id: String, event_type: String, payload_json: String) -> Bool uses Email {
  if event_type == "zelyra.mail.send" {
    match mail_deliver(event_id, payload_json) {
      Ok(_) => { return true }
      Err(_) => { return false }
    }
  }
  return false
}

fn main() uses Email, Database(write) {
  transaction {
    mail_queue("customer@example.test", "Welcome", "Welcome to Zelyra", "<p>Welcome to Zelyra</p>")
  }
}
```

Prepare the outbox table once, then explicitly dispatch one due message or run
the worker until no mapped event is due:

```sh
zelyra outbox setup main.zyl
zelyra outbox run main.zyl --handler zelyra.mail.send=deliver_mail --once
```

The outbox CLI uses the database declared by the project and supports MariaDB,
MySQL, and PostgreSQL. `zelyra outbox setup` creates the backend-specific table
explicitly. PostgreSQL queue insertion, worker retry/recovery, and operator CLI
inspection are exercised against a disposable live database in CI. The worker retries
failed deliveries and delivery is at least once. A worker can fail after the
relay accepted a message but before the outbox acknowledgement was stored, so
duplicates are possible. Zelyra reuses the stable outbox event ID as the
message ID; this helps diagnose duplicates but does not provide exactly-once
delivery. The application must not treat the outbox as a general purpose queue.

The SMTP end-to-end test sends only to a loopback sink and runs in CI against
both MariaDB and PostgreSQL. It checks text/HTML, a delivered `.ics`
attachment, TLS rejection/retry, trusted delivery, and timeout handling:

```sh
DATABASE_URL=mariadb://user:password@127.0.0.1:3306/app \
  bash tests/mail-outbox-e2e.sh
```

## Server-side PDF files (1.0.7)

`render_pdf("ViewName", record)` returns `Bytes`. The view name must be a
string literal naming a `view` declared in the same program; data must be a
record or `Map<String, T>`. `{field}` placeholders are inserted with HTML
escaping. View collection blocks such as `for line in lines { ... }` are
evaluated for arrays of records. Unknown views and invalid data types fail
during checking or execution.

The local renderer needs no browser, CDN, or system executable. It creates a
paginated, searchable PDF from the visible text in the view. HTML tags and CSS
are not interpreted as a layout engine: images, charts, fonts, colors, and
precise table geometry are not reproduced in the PDF. Use the browser print
view when a graphical, layout-faithful printout is required. The server-side
renderer is intended for simple text-based business documents. It limits view
HTML and expanded output to 2 MiB each, collection blocks to 10,000 record
rows, and output to 200 pages; characters outside its supported WinAnsi font
are written as `?`.

For mail without an HTML body, `mail_queue` takes five arguments: recipient,
subject, text, filename, and content. `Bytes` must be a PDF produced by
`render_pdf`; a `String` is allowed only with a literal `.ics` filename and is
validated as `text/calendar`. If its calendar object has one supported
`METHOD` (`PUBLISH`, `REQUEST`, or `CANCEL`), the MIME `method` parameter is
set to the same value. With an HTML alternative it takes six arguments; the
HTML body is fourth. Each message can contain at most one PDF or iCalendar
attachment up to 2 MiB. Filenames cannot include paths. The outbox payload
limit is 3 MiB. Queueing remains part of the selected MariaDB/PostgreSQL
transaction and delivery uses the existing explicitly started worker:

```zelyra
transaction {
    mail_queue(
        "customer@example.test",
        "Invoice " + invoice.number,
        "Your invoice is attached.",
        "invoice-" + invoice.number + ".pdf",
        render_pdf("InvoicePrint", invoice)
    )
}
```

An application can render an iCalendar attachment with the native calendar
renderer and enqueue it in the same business transaction:

```zelyra
match calendar_icalendar_result(events, generated_at) {
    Ok(invitation) => {
        transaction {
            mail_queue("customer@example.test", "Calendar events", "The calendar file is attached.", "events.ics", invitation)
        }
    }
    Err(message) => { print(message) }
}
```

For interactive scheduling, use `calendar_icalendar_request_result` for new
requests and updates and `calendar_icalendar_cancel_result` for cancellations.
Both return a calendar `String` that can be passed as the `.ics` content to
`mail_queue`; its MIME `method` parameter matches the embedded `METHOD` value.
The read-only feed renderer `calendar_icalendar_result` remains available for
calendar subscriptions.

The complete checkable example is
[`examples/pdf_mail_outbox/main.zyl`](../examples/pdf_mail_outbox/main.zyl). This API
does not insert an untrusted HTML mail body; application code must still
construct the optional HTML body safely.
