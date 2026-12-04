#!/usr/bin/env bash
set -euo pipefail

script_dir="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
repo_dir="$(cd -- "${script_dir}/.." && pwd)"
zelyra_bin="${ZELYRA_BIN:-${repo_dir}/target/debug/zelyra}"
database_url="${DATABASE_URL:-}"
address="127.0.0.1:38529"
base_url="http://${address}"
suffix="$(date +%s%N)"
email="mail-account-${suffix}@example.test"
tenant_a_name="mail-account-a-${suffix}"
tenant_b_name="mail-account-b-${suffix}"
subject="mail-account-authorization-${suffix}"
session_token="mail-account-session-${suffix}"
mandrill_webhook_url="https://mail.example.test/__zelyra/mail/webhooks/mandrill"
mandrill_webhook_key="mandrill-webhook-test-only-${suffix}"
temp_dir="$(mktemp -d "${TMPDIR:-/tmp}/zelyra-mail-account-e2e.XXXXXX")"
server_pid=""

if [[ "${database_url}" != mariadb://* && "${database_url}" != mysql://* \
   && "${database_url}" != postgres://* && "${database_url}" != postgresql://* ]]; then
    echo "error: DATABASE_URL must point to a disposable MariaDB or PostgreSQL test database" >&2
    exit 1
fi
mapfile -t database_parts < <(python3 - "${database_url}" <<'PY'
from urllib.parse import unquote, urlsplit
import sys
url = urlsplit(sys.argv[1])
for value in (url.scheme, unquote(url.username or ""), unquote(url.password or ""),
              url.hostname or "127.0.0.1", str(url.port or (5432 if url.scheme.startswith("postgres") else 3306)),
              url.path.lstrip("/")):
    print(value)
PY
)
db_scheme="${database_parts[0]}"
db_user="${database_parts[1]}"
db_password="${database_parts[2]}"
db_host="${database_parts[3]}"
db_port="${database_parts[4]}"
db_name="${database_parts[5]}"
if [[ "${db_name}" != "zelyra_mail_account_test" ]]; then
    echo "error: this acceptance script refuses databases other than zelyra_mail_account_test" >&2
    exit 1
fi
if [[ "${db_scheme}" == postgres* ]]; then
    db_engine=postgres
else
    db_engine=mariadb
fi

sql() {
    if [[ "${db_scheme}" == postgres* ]]; then
        PGPASSWORD="${db_password}" psql --host="${db_host}" --port="${db_port}" \
            --username="${db_user}" --dbname="${db_name}" --tuples-only --no-align \
            --set=ON_ERROR_STOP=1 --command="$1"
    else
        MYSQL_PWD="${db_password}" mariadb --protocol=tcp --host="${db_host}" \
            --port="${db_port}" --user="${db_user}" --database="${db_name}" \
            --batch --skip-column-names --execute="$1"
    fi
}

cleanup() {
    local status=$?
    if [[ -n "${server_pid}" ]]; then
        kill "${server_pid}" 2>/dev/null || true
        wait "${server_pid}" 2>/dev/null || true
    fi
    sql "DELETE FROM _zelyra_mail_delivery_events WHERE outbox_event_id IN (SELECT event_id FROM _zelyra_outbox WHERE payload LIKE '%${subject}%');
DELETE FROM _zelyra_outbox WHERE payload LIKE '%${subject}%';
DELETE FROM auth_sessions WHERE user_id IN (SELECT id FROM users WHERE email = '${email}');
DELETE FROM role_permissions WHERE role = 'mail_account_operator';
DELETE FROM user_roles WHERE role = 'mail_account_operator';
DELETE FROM tenant_user WHERE user_id IN (SELECT id FROM users WHERE email = '${email}');
DELETE FROM tenants WHERE name IN ('${tenant_a_name}', '${tenant_b_name}');
DELETE FROM users WHERE email = '${email}';" >/dev/null 2>&1 || true
    rm -rf "${temp_dir}"
    return "${status}"
}
trap cleanup EXIT

for command in curl python3; do
    command -v "${command}" >/dev/null || { echo "error: ${command} is required" >&2; exit 1; }
done
if [[ "${db_scheme}" == postgres* ]]; then
    command -v psql >/dev/null || { echo "error: psql is required" >&2; exit 1; }
else
    command -v mariadb >/dev/null || { echo "error: mariadb is required" >&2; exit 1; }
fi
[[ -x "${zelyra_bin}" ]] || { echo "error: Zelyra binary not found at ${zelyra_bin}" >&2; exit 1; }

mkdir -p "${temp_dir}/project/secrets"
cat >"${temp_dir}/project/main.zyl" <<'ZYL'
auth users {
    table: users
    sessions: auth_sessions
    memberships: tenant_user
    permissions: user_permissions
    roles: user_roles
    role_permissions: role_permissions
    audit: auth_audit_log
}

table users {
    id: Id primary auto
    email: Email required unique
    password_hash: String(255) required
    active: Bool required default true
}

table auth_sessions {
    id: Id primary auto
    user: User required
    token_hash: String(64) required unique
    expires_at: Timestamp required
}

table tenant_user {
    id: Id primary auto
    user_id: Id required
    tenant_id: Id required
    role: String(64) required
    active: Bool required default true
}

table tenants {
    id: Id primary auto
    name: String(128) required unique
}

table user_permissions {
    id: Id primary auto
    user_id: Id required
    tenant_id: Id?
    permission: String(100) required
}

table user_roles {
    id: Id primary auto
    user_id: Id required
    tenant_id: Id?
    role: String(100) required
}

table role_permissions {
    id: Id primary auto
    tenant_id: Id?
    role: String(100) required
    permission: String(100) required
}

table auth_audit_log {
    id: Id primary auto
    actor_user_id: Id?
    event: String(100) required
    target_user_id: Id?
    details: String(1000) required
    created_at: Timestamp default now
}

table mail_requests scoped by tenant_id: Id {
    id: Id primary auto
    tenant_id: Id required
    validate { tenant_id > 0: "A verified tenant is required" }
}

fn queue_billing_email(tenant_id: Id) -> Result<Bool, String> uses Email(accounts: ["billing"]), Database(write) {
    transaction {
        mail_queue_account("billing", "customer@example.test", "ACCOUNT_SUBJECT", "Transactional account authorization acceptance")
    }
    return Ok(true)
}

api POST "/api/billing/email" {
    handler queue_billing_email
    validates mail_requests
    requires auth
    permits "billing.email.send"
    output Result<Bool, String>
    errors {
        422 ValidationError: String
    }
}

fn queue_secondary_email(tenant_id: Id) -> Result<Bool, String> uses Email(accounts: ["secondary"]), Database(write) {
    transaction {
        mail_queue_account("secondary", "customer@example.test", "SECONDARY_SUBJECT", "Secondary account selection acceptance")
    }
    return Ok(true)
}

api POST "/api/billing/email-secondary" {
    handler queue_secondary_email
    validates mail_requests
    requires auth
    permits "billing.email.send"
    output Result<Bool, String>
    errors {
        422 ValidationError: String
    }
}

fn queue_other_tenant_email(tenant_id: Id) -> Result<Bool, String> uses Email(accounts: ["other"]), Database(write) {
    transaction {
        mail_queue_account("other", "customer@example.test", "OTHER_SUBJECT", "Second tenant account selection acceptance")
    }
    return Ok(true)
}

api POST "/api/billing/email-other" {
    handler queue_other_tenant_email
    validates mail_requests
    requires auth
    permits "billing.email.send"
    output Result<Bool, String>
    errors {
        422 ValidationError: String
    }
}

fn main() {}
ZYL
sed -i "1i database main { engine: ${db_engine} database: \"${db_name}\" }" "${temp_dir}/project/main.zyl"
sed -i "s/ACCOUNT_SUBJECT/${subject}/" "${temp_dir}/project/main.zyl"
sed -i "s/SECONDARY_SUBJECT/${subject}-secondary/" "${temp_dir}/project/main.zyl"
sed -i "s/OTHER_SUBJECT/${subject}-other/" "${temp_dir}/project/main.zyl"
cat >"${temp_dir}/project/zelyra.toml" <<'TOML'
[project]
name = "mail-tenant-account-authorization-e2e"
version = "0.1.0"
zelyra = "0.1"

[capabilities]
database = true
email = true
TOML
cat >"${temp_dir}/project/secrets/mail-accounts.toml" <<'TOML'
[[accounts]]
tenant_id = 1
account_id = "billing"
provider = "mandrill"
api_key = "mandrill-api-placeholder-only"
mandrill_webhook_url = "MANDRILL_WEBHOOK_URL"
mandrill_webhook_key = "MANDRILL_WEBHOOK_KEY"
from = "billing@example.test"

[[accounts]]
tenant_id = 1
account_id = "secondary"
host = "smtp-a-secondary.example.test"
security = "starttls"
username = "tenant-a-secondary-user"
password = "test-placeholder-only"
from = "billing@example.test"

[[accounts]]
tenant_id = 2
account_id = "other"
host = "smtp-b.example.test"
security = "starttls"
username = "tenant-b-user"
password = "test-placeholder-only"
from = "billing@example.test"
TOML
chmod 600 "${temp_dir}/project/secrets/mail-accounts.toml"

"${zelyra_bin}" check "${temp_dir}/project/main.zyl"

export DATABASE_URL="${database_url}"
export ZELYRA_MAIL_ACCOUNTS_FILE="${temp_dir}/project/secrets/mail-accounts.toml"
echo "[1/9] create tenant, role, session and outbox schema"
"${zelyra_bin}" db setup "${temp_dir}/project/main.zyl"
"${zelyra_bin}" outbox setup "${temp_dir}/project/main.zyl"
token_hash="$(python3 - "${session_token}" <<'PY'
import hashlib, sys
print(hashlib.blake2s(sys.argv[1].encode()).hexdigest())
PY
)"
sql "INSERT INTO users (email, password_hash) VALUES ('${email}', 'unused-test-hash');
INSERT INTO tenants (name) VALUES ('${tenant_a_name}'), ('${tenant_b_name}');
INSERT INTO tenant_user (user_id, tenant_id, role, active)
SELECT u.id, t.id, 'employee', true FROM users u CROSS JOIN tenants t
WHERE u.email = '${email}' AND t.name IN ('${tenant_a_name}', '${tenant_b_name}');
INSERT INTO user_roles (user_id, tenant_id, role)
SELECT u.id, t.id, 'mail_account_operator' FROM users u CROSS JOIN tenants t
WHERE u.email = '${email}' AND t.name = '${tenant_a_name}';
INSERT INTO role_permissions (tenant_id, role, permission)
SELECT id, 'mail_account_operator', 'billing.email.send' FROM tenants WHERE name = '${tenant_a_name}';
INSERT INTO auth_sessions (user_id, token_hash, expires_at)
SELECT id, '${token_hash}', '2099-01-01 00:00:00' FROM users WHERE email = '${email}';" >/dev/null
tenant_a="$(sql "SELECT id FROM tenants WHERE name = '${tenant_a_name}'" | tr -d '[:space:]')"
tenant_b="$(sql "SELECT id FROM tenants WHERE name = '${tenant_b_name}'" | tr -d '[:space:]')"
[[ -n "${tenant_a}" && -n "${tenant_b}" && "${tenant_a}" != "${tenant_b}" ]]
python3 - "${temp_dir}/project/secrets/mail-accounts.toml" "${tenant_a}" "${tenant_b}" \
    "${mandrill_webhook_url}" "${mandrill_webhook_key}" <<'PY'
from pathlib import Path
import sys
path = Path(sys.argv[1])
text = path.read_text(encoding="utf-8").replace("tenant_id = 1", f"tenant_id = {sys.argv[2]}", 1)
text = text.replace("tenant_id = 2", f"tenant_id = {sys.argv[3]}", 1)
text = text.replace("tenant_id = 1", f"tenant_id = {sys.argv[2]}", 1)
text = text.replace("MANDRILL_WEBHOOK_URL", sys.argv[4])
text = text.replace("MANDRILL_WEBHOOK_KEY", sys.argv[5])
path.write_text(text, encoding="utf-8")
PY

echo "[2/9] start the server with tenant-bound accounts"
"${zelyra_bin}" serve "${temp_dir}/project/main.zyl" "${address}" >"${temp_dir}/server.log" 2>&1 &
server_pid=$!
for _ in $(seq 1 40); do
    if [[ "$(curl --silent --output /dev/null --write-out '%{http_code}' "${base_url}/login" || true)" == "200" ]]; then break; fi
    kill -0 "${server_pid}" 2>/dev/null || { cat "${temp_dir}/server.log" >&2; exit 1; }
    sleep 0.25
done

request_status() {
    local tenant_id="$1"
    local path="${2:-/api/billing/email}"
    curl --silent --show-error --output "${temp_dir}/response.json" \
        --write-out '%{http_code}' --request POST \
        --header "Origin: ${base_url}" \
        --cookie "zelyra_session=${session_token}" \
        "${base_url}${path}?tenant_id=${tenant_id}"
}

overview_status() {
    local tenant_id="$1"
    curl --silent --show-error --output "${temp_dir}/overview.json" \
        --dump-header "${temp_dir}/overview.headers" \
        --write-out '%{http_code}' --request GET \
        --header "Origin: ${base_url}" \
        --cookie "zelyra_session=${session_token}" \
        "${base_url}/__zelyra/mail/delivery?tenant_id=${tenant_id}&limit=10"
}

retry_status() {
    local tenant_id="$1"
    local event_id="$2"
    curl --silent --show-error --output "${temp_dir}/retry.json" \
        --dump-header "${temp_dir}/retry.headers" \
        --write-out '%{http_code}' --request POST \
        --header "Origin: ${base_url}" \
        --cookie "zelyra_session=${session_token}" \
        "${base_url}/__zelyra/mail/delivery/${event_id}/retry?tenant_id=${tenant_id}"
}

prepare_mandrill_callback() {
    local event_id="$1"
    python3 - "${temp_dir}" "${event_id}" "${mandrill_webhook_url}" \
        "${mandrill_webhook_key}" <<'PY'
import base64, hashlib, hmac, json, sys, time
from pathlib import Path
from urllib.parse import urlencode
directory, event_id, callback_url, key = sys.argv[1:]
events = json.dumps([{
    "event": "delivered",
    "ts": int(time.time()),
    "msg": {
        "email": "customer@example.test",
        "metadata": {"zelyra_outbox_event_id": event_id},
    },
}], separators=(",", ":"))
form = urlencode({"mandrill_events": events})
canonical = callback_url + "mandrill_events" + events
signature = base64.b64encode(
    hmac.new(key.encode(), canonical.encode(), hashlib.sha1).digest()
).decode()
Path(directory, "webhook.form").write_text(form, encoding="ascii")
Path(directory, "webhook.signature").write_text(signature, encoding="ascii")
PY
}

mandrill_webhook_status() {
    local signature="$1"
    curl --silent --show-error --output "${temp_dir}/webhook.json" \
        --dump-header "${temp_dir}/webhook.headers" \
        --write-out '%{http_code}' --request POST \
        --header 'Content-Type: application/x-www-form-urlencoded' \
        --header "X-Mandrill-Signature: ${signature}" \
        --data-binary "@${temp_dir}/webhook.form" \
        "${base_url}/__zelyra/mail/webhooks/mandrill"
}

echo "[3/9] reject a tenant with no role permission"
status="$(request_status "${tenant_b}")"
[[ "${status}" == "403" ]]
[[ "$(sql "SELECT COUNT(*) FROM _zelyra_outbox WHERE payload LIKE '%${subject}%'" | tr -d '[:space:]')" == "0" ]]

echo "[4/9] allow the authorized tenant and bind the selected provider account"
sql "INSERT INTO user_roles (user_id, tenant_id, role) SELECT id, ${tenant_b}, 'mail_account_operator' FROM users WHERE email = '${email}'; INSERT INTO role_permissions (tenant_id, role, permission) VALUES (${tenant_b}, 'mail_account_operator', 'billing.email.send')" >/dev/null
status="$(request_status "${tenant_a}")"
if [[ "${status}" != "200" ]]; then
    echo "error: authorized tenant request returned HTTP ${status}" >&2
    cat "${temp_dir}/response.json" >&2
    cat "${temp_dir}/server.log" >&2
    exit 1
fi
queued="$(sql "SELECT payload FROM _zelyra_outbox WHERE payload LIKE '%${subject}%'" | tr -d '\n\r')"
[[ "${queued}" == *"\"tenant_id\":${tenant_a}"* ]]
[[ "${queued}" == *"\"account_id\":\"billing\""* ]]
status="$(request_status "${tenant_a}" "/api/billing/email-secondary")"
[[ "${status}" == "200" ]]
secondary_queued="$(sql "SELECT payload FROM _zelyra_outbox WHERE payload LIKE '%${subject}-secondary%'" | tr -d '\n\r')"
[[ "${secondary_queued}" == *"\"tenant_id\":${tenant_a}"* ]]
[[ "${secondary_queued}" == *"\"account_id\":\"secondary\""* ]]
status="$(request_status "${tenant_b}" "/api/billing/email-other")"
[[ "${status}" == "200" ]]
other_queued="$(sql "SELECT payload FROM _zelyra_outbox WHERE payload LIKE '%${subject}-other%'" | tr -d '\n\r')"
[[ "${other_queued}" == *"\"tenant_id\":${tenant_b}"* ]]
[[ "${other_queued}" == *"\"account_id\":\"other\""* ]]

echo "[5/9] deny the mail delivery overview without its tenant permission"
status="$(overview_status "${tenant_a}")"
[[ "${status}" == "403" ]]

echo "[6/9] list payload-free delivery status only for the selected tenant and audit access"
sql "INSERT INTO role_permissions (tenant_id, role, permission) VALUES (${tenant_a}, 'mail_account_operator', 'mail.delivery.view'), (${tenant_b}, 'mail_account_operator', 'mail.delivery.view')" >/dev/null
status="$(overview_status "${tenant_a}")"
if [[ "${status}" != "200" ]]; then
    echo "error: authorized tenant overview returned HTTP ${status}" >&2
    cat "${temp_dir}/overview.json" >&2
    cat "${temp_dir}/server.log" >&2
    exit 1
fi
python3 - "${temp_dir}/overview.json" "${subject}" <<'PY'
import json, sys
from pathlib import Path
data = json.loads(Path(sys.argv[1]).read_text(encoding="utf-8"))
assert data["total"] == 2, data
assert len(data["events"]) == 2, data
assert all({"id", "status", "attempts", "createdAt", "availableAt", "deliveredAt", "providerStatus", "providerStatusAt", "exhaustedAt"} == set(event) for event in data["events"]), data
serialized = json.dumps(data)
assert set(data) == {"total", "offset", "events"}
for private in ("customer@example.test", sys.argv[2], "Transactional account authorization acceptance"):
    assert private not in serialized
PY
grep -qi '^Cache-Control: no-store' "${temp_dir}/overview.headers"
status="$(overview_status "${tenant_b}")"
if [[ "${status}" != "200" ]]; then
    echo "error: second tenant overview returned HTTP ${status}" >&2
    cat "${temp_dir}/overview.json" >&2
    cat "${temp_dir}/server.log" >&2
    exit 1
fi
python3 - "${temp_dir}/overview.json" "${subject}" <<'PY'
import json, sys
from pathlib import Path
data = json.loads(Path(sys.argv[1]).read_text(encoding="utf-8"))
assert data["total"] == 1, data
assert len(data["events"]) == 1, data
assert set(data) == {"total", "offset", "events"}
serialized = json.dumps(data)
for private in ("customer@example.test", sys.argv[2], "Second tenant account selection acceptance"):
    assert private not in serialized
PY
[[ "$(sql "SELECT COUNT(*) FROM auth_audit_log WHERE event = 'mail.delivery.view'" | tr -d '[:space:]')" == "2" ]]
[[ "$(sql "SELECT COUNT(*) FROM auth_audit_log WHERE event = 'mail.delivery.view' AND details LIKE '%tenant_id=${tenant_a}%'" | tr -d '[:space:]')" == "1" ]]
[[ "$(sql "SELECT COUNT(*) FROM auth_audit_log WHERE event = 'mail.delivery.view' AND details LIKE '%tenant_id=${tenant_b}%'" | tr -d '[:space:]')" == "1" ]]

echo "[7/9] accept signed Mandrill callbacks once and bind them to their account and recipient"
if [[ "${db_scheme}" == postgres* ]]; then
    tenant_json="payload::jsonb ->> 'tenant_id'"
    account_json="payload::jsonb ->> 'account_id'"
else
    tenant_json="JSON_UNQUOTE(JSON_EXTRACT(payload, '$.tenant_id'))"
    account_json="JSON_UNQUOTE(JSON_EXTRACT(payload, '$.account_id'))"
fi
event_a="$(sql "SELECT event_id FROM _zelyra_outbox WHERE event_type = 'zelyra.mail.send' AND ${tenant_json} = '${tenant_a}' ORDER BY created_at LIMIT 1" | tr -d '[:space:]')"
event_b="$(sql "SELECT event_id FROM _zelyra_outbox WHERE event_type = 'zelyra.mail.send' AND ${tenant_json} = '${tenant_b}' ORDER BY created_at LIMIT 1" | tr -d '[:space:]')"
[[ -n "${event_a}" && -n "${event_b}" ]]
mandrill_event="$(sql "SELECT event_id FROM _zelyra_outbox WHERE event_type = 'zelyra.mail.send' AND ${tenant_json} = '${tenant_a}' AND ${account_json} = 'billing' ORDER BY created_at LIMIT 1" | tr -d '[:space:]')"
[[ -n "${mandrill_event}" ]]
prepare_mandrill_callback "${mandrill_event}"
status="$(mandrill_webhook_status invalid-signature)"
[[ "${status}" == "401" ]]
signature="$(cat "${temp_dir}/webhook.signature")"
status="$(mandrill_webhook_status "${signature}")"
[[ "${status}" == "200" ]]
status="$(mandrill_webhook_status "${signature}")"
[[ "${status}" == "200" ]]
[[ "$(sql "SELECT COUNT(*) FROM _zelyra_mail_delivery_events WHERE outbox_event_id = '${mandrill_event}'" | tr -d '[:space:]')" == "1" ]]
prepare_mandrill_callback "${event_b}"
signature="$(cat "${temp_dir}/webhook.signature")"
status="$(mandrill_webhook_status "${signature}")"
[[ "${status}" == "200" ]]
grep -q '"accepted":0' "${temp_dir}/webhook.json"
status="$(overview_status "${tenant_a}")"
[[ "${status}" == "200" ]]
python3 - "${temp_dir}/overview.json" "${mandrill_event}" <<'PY'
import json, sys
from pathlib import Path
data = json.loads(Path(sys.argv[1]).read_text(encoding="utf-8"))
event = next(event for event in data["events"] if event["id"] == sys.argv[2])
assert event["providerStatus"] == "delivered", event
assert event["providerStatusAt"], event
PY
status="$(overview_status "${tenant_b}")"
[[ "${status}" == "200" ]]
! grep -q '"providerStatus":"delivered"' "${temp_dir}/overview.json"
if [[ "${db_scheme}" == postgres* ]]; then
    sql "CREATE FUNCTION reject_provider_prune_audit() RETURNS trigger LANGUAGE plpgsql AS \$\$ BEGIN IF NEW.event = 'mail.delivery.provider_events.pruned' THEN RAISE EXCEPTION 'forced audit failure'; END IF; RETURN NEW; END; \$\$; CREATE TRIGGER reject_provider_prune_audit BEFORE INSERT ON auth_audit_log FOR EACH ROW EXECUTE FUNCTION reject_provider_prune_audit()" >/dev/null
else
    sql "CREATE TRIGGER reject_provider_prune_audit BEFORE INSERT ON auth_audit_log FOR EACH ROW SIGNAL SQLSTATE '45000' SET MESSAGE_TEXT = 'forced audit failure'" >/dev/null
fi
if "${zelyra_bin}" outbox prune-provider-events "${temp_dir}/project/main.zyl" --before 2099-01-01T00:00:00Z --confirm >"${temp_dir}/retention-failure.log" 2>&1; then
    echo "error: provider retention succeeded despite a rejected audit insert" >&2
    exit 1
fi
[[ "$(sql "SELECT COUNT(*) FROM _zelyra_mail_delivery_events WHERE outbox_event_id = '${mandrill_event}'" | tr -d '[:space:]')" == "1" ]]
if [[ "${db_scheme}" == postgres* ]]; then
    sql "DROP TRIGGER reject_provider_prune_audit ON auth_audit_log; DROP FUNCTION reject_provider_prune_audit()" >/dev/null
else
    sql "DROP TRIGGER reject_provider_prune_audit" >/dev/null
fi
retention_preview="$("${zelyra_bin}" outbox prune-provider-events "${temp_dir}/project/main.zyl" --before 2099-01-01T00:00:00Z)"
[[ "${retention_preview}" == *"1 rows received before 2099-01-01T00:00:00Z would be deleted"* ]]
[[ "$(sql "SELECT COUNT(*) FROM _zelyra_mail_delivery_events WHERE outbox_event_id = '${mandrill_event}'" | tr -d '[:space:]')" == "1" ]]
retention_result="$("${zelyra_bin}" outbox prune-provider-events "${temp_dir}/project/main.zyl" --before 2099-01-01T00:00:00Z --confirm)"
[[ "${retention_result}" == *"1 rows received before 2099-01-01T00:00:00Z deleted"* ]]
[[ "$(sql "SELECT COUNT(*) FROM _zelyra_mail_delivery_events WHERE outbox_event_id = '${mandrill_event}'" | tr -d '[:space:]')" == "0" ]]
[[ "$(sql "SELECT COUNT(*) FROM auth_audit_log WHERE event = 'mail.delivery.provider_events.pruned' AND details LIKE '%deleted_count=1%'" | tr -d '[:space:]')" == "1" ]]
status="$(overview_status "${tenant_a}")"
[[ "${status}" == "200" ]]
grep -q '"providerStatus":null' "${temp_dir}/overview.json"

echo "[8/9] requeue an exhausted mail event only for its verified tenant and audit the request"
if [[ "${db_scheme}" == postgres* ]]; then
    sql "UPDATE _zelyra_outbox SET exhausted_at = CURRENT_TIMESTAMP, attempts = 8, last_error = 'attempt_limit' WHERE event_id IN ('${event_a}', '${event_b}')" >/dev/null
else
    sql "UPDATE _zelyra_outbox SET exhausted_at = UTC_TIMESTAMP(6), attempts = 8, last_error = 'attempt_limit' WHERE event_id IN ('${event_a}', '${event_b}')" >/dev/null
fi
status="$(retry_status "${tenant_a}" "${event_a}")"
[[ "${status}" == "403" ]]
sql "INSERT INTO role_permissions (tenant_id, role, permission) VALUES (${tenant_a}, 'mail_account_operator', 'mail.delivery.retry'), (${tenant_b}, 'mail_account_operator', 'mail.delivery.retry')" >/dev/null
status="$(retry_status "${tenant_a}" "${event_a}")"
if [[ "${status}" != "202" ]]; then
    echo "error: authorized retry returned HTTP ${status}" >&2
    cat "${temp_dir}/retry.json" >&2
    cat "${temp_dir}/server.log" >&2
    exit 1
fi
retry_state="$(sql "SELECT CONCAT(attempts, '|', CASE WHEN exhausted_at IS NULL THEN 1 ELSE 0 END, '|', CASE WHEN last_error IS NULL THEN 1 ELSE 0 END) FROM _zelyra_outbox WHERE event_id = '${event_a}'" | tr -d '[:space:]')"
[[ "${retry_state}" == "0|1|1" ]]
status="$(retry_status "${tenant_a}" "${event_b}")"
[[ "${status}" == "404" ]]
[[ "$(sql "SELECT CASE WHEN exhausted_at IS NOT NULL THEN 1 ELSE 0 END FROM _zelyra_outbox WHERE event_id = '${event_b}'" | tr -d '[:space:]')" == "1" ]]
retry_audit_count="$(sql "SELECT COUNT(*) FROM auth_audit_log WHERE event = 'mail.delivery.retry.requested'" | tr -d '[:space:]')"
retry_audit_event_count="$(sql "SELECT COUNT(*) FROM auth_audit_log WHERE event = 'mail.delivery.retry.requested' AND details LIKE '%event_id=${event_a}%'" | tr -d '[:space:]')"
[[ "${retry_audit_count}" == "2" ]]
[[ "${retry_audit_event_count}" == "1" ]]
[[ "$(sql "SELECT COUNT(*) FROM auth_audit_log WHERE event = 'mail.delivery.retry.requested' AND details LIKE '%event_id=${event_b}%'" | tr -d '[:space:]')" == "1" ]]
sql "DELETE FROM role_permissions WHERE tenant_id = ${tenant_a} AND role = 'mail_account_operator' AND permission = 'mail.delivery.retry'" >/dev/null
status="$(retry_status "${tenant_a}" "${event_a}")"
[[ "${status}" == "403" ]]

echo "[9/9] reject a forged cross-tenant account and immediately honor role revocation"
status="$(request_status "${tenant_b}")"
if [[ "${status}" != "500" ]]; then
    echo "error: tenant without the selected SMTP account returned HTTP ${status}" >&2
    cat "${temp_dir}/response.json" >&2
    exit 1
fi
grep -Fq "selected SMTP account is not configured for the verified tenant" "${temp_dir}/response.json"
! grep -Fq "test-placeholder-only" "${temp_dir}/response.json"
[[ "$(sql "SELECT COUNT(*) FROM _zelyra_outbox WHERE payload LIKE '%${subject}%'" | tr -d '[:space:]')" == "3" ]]
sql "DELETE FROM role_permissions WHERE tenant_id = ${tenant_a} AND role = 'mail_account_operator' AND permission = 'billing.email.send'" >/dev/null
status="$(request_status "${tenant_a}")"
[[ "${status}" == "403" ]]
[[ "$(sql "SELECT COUNT(*) FROM _zelyra_outbox WHERE payload LIKE '%${subject}%'" | tr -d '[:space:]')" == "3" ]]
sql "DELETE FROM role_permissions WHERE tenant_id = ${tenant_a} AND role = 'mail_account_operator' AND permission = 'mail.delivery.view'" >/dev/null
status="$(overview_status "${tenant_a}")"
[[ "${status}" == "403" ]]
