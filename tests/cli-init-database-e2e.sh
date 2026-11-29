#!/usr/bin/env bash
set -euo pipefail

repo_dir="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
zelyra_bin="${ZELYRA_BIN:-${repo_dir}/target/debug/zelyra}"
if [[ "${zelyra_bin}" != /* ]]; then
  zelyra_bin="${PWD}/${zelyra_bin}"
fi
engine="${1:-}"
db_user="${ZELYRA_DB_USER:-}"
db_password="${ZELYRA_DB_PASSWORD:-}"
if [[ "${engine}" != "mariadb" && "${engine}" != "postgres" ]]; then
  echo "error: pass mariadb or postgres as the first argument" >&2
  exit 2
fi
if [[ -z "${db_user}" ]]; then
  echo "error: ZELYRA_DB_USER is required" >&2
  exit 2
fi

project="$(mktemp -d "${TMPDIR:-/tmp}/zelyra-init-database.XXXXXX")"
database="zelyra_init_${$}_${RANDOM}"
cleanup() {
  if [[ "${engine}" == "postgres" ]]; then
    PGPASSWORD="${db_password}" dropdb --if-exists --host="${ZELYRA_DB_HOST:-127.0.0.1}" --port="${ZELYRA_DB_PORT:-5432}" --username="${db_user}" "${database}" >/dev/null 2>&1 || true
  else
    MYSQL_PWD="${db_password}" mariadb --host="${ZELYRA_DB_HOST:-127.0.0.1}" --port="${ZELYRA_DB_PORT:-3306}" --user="${db_user}" --execute="DROP DATABASE IF EXISTS \`${database}\`" >/dev/null 2>&1 || true
  fi
  python3 -c 'import shutil,sys; shutil.rmtree(sys.argv[1], ignore_errors=True)' "${project}"
}
trap cleanup EXIT

if [[ "${engine}" == "postgres" ]]; then
  default_port=5432
  PGPASSWORD="${db_password}" createdb --host="${ZELYRA_DB_HOST:-127.0.0.1}" --port="${ZELYRA_DB_PORT:-${default_port}}" --username="${db_user}" "${database}"
else
  default_port=3306
fi
ZELYRA_DB_HOST="${ZELYRA_DB_HOST:-127.0.0.1}" \
ZELYRA_DB_PORT="${ZELYRA_DB_PORT:-${default_port}}" \
ZELYRA_DB_NAME="${database}" \
  "${zelyra_bin}" init "${project}" --db "${engine}" --non-interactive

cat >>"${project}/main.zyl" <<'EOF'

table cli_init_database_probe {
    id: Id primary auto
    label: String(80) required
}
EOF

check_before="$("${zelyra_bin}" db check "${project}/main.zyl" 2>&1 || true)"
if [[ "${engine}" == "postgres" ]]; then
  [[ "${check_before}" == *"initialization: incomplete"* ]]
else
  [[ "${check_before}" == *"database missing"* ]]
fi
(
  cd "${project}"
  "${zelyra_bin}" db setup
  "${zelyra_bin}" db query main.zyl \
    "INSERT INTO cli_init_database_probe (label) VALUES ('preserve this row')" --allow-mutation
  "${zelyra_bin}" db setup
  check_after="$("${zelyra_bin}" db check main.zyl)"
  [[ "${check_after}" == *"initialization: pass"* ]]
  row="$("${zelyra_bin}" db query main.zyl "SELECT label FROM cli_init_database_probe")"
  [[ "${row}" == *"preserve this row"* ]]
  "${zelyra_bin}" run main.zyl
)

echo "${engine} project initialization, idempotent setup, and read-only check passed"
