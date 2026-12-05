# Global CLI role commands (1.9.7)

`zelyra auth role` and `zelyra auth role-permission` modify global grants.
Manage tenant-local grants through native [tenant administration](tenant-administration.en.md).
These CLI commands have no hidden active tenant and no `--tenant` option.

## Configuration and invocation

The file's first `auth` declaration selects `table`, `roles`,
`role_permissions` and optional `audit`/`audit_chain`. Validation runs once;
table mappings and database selection come from that source snapshot. Existing
configuration supports MariaDB/MySQL and now PostgreSQL: named project URLs
and `DATABASE_URL` resolve through the [environment reference](env.en.md).
The CLI creates no tables. Database credentials are operator authority, not
an application-user session.

```sh
zelyra auth role grant main.zyl 42 global_admin
zelyra auth role-permission grant main.zyl global_admin auth.manage
zelyra auth role revoke main.zyl 42 global_admin
zelyra auth role-permission revoke main.zyl global_admin auth.manage
```

42 is an example ID of an existing account. Commands create neither accounts
nor implicit memberships. Provision the first account separately with a hash
from `zelyra auth hash-password --stdin`. Granting a role to an unknown user
fails without mutation/audit writes. Revocation can clean up existing orphaned
global assignments.

## Meaning of `tenant_id`

- Tables without `tenant_id` retain their existing global meaning.
- With nullable `tenant_id`, grants explicitly insert NULL even if the schema
  declares another default. Existence checks and revocation constrain `tenant_id IS NULL`.
- Same-named local roles/permissions never suppress global grants. Global
  revocation leaves tenant-local grants and other users' roles unchanged.
- Non-nullable `tenant_id` is a tenant-only target model. Global commands fail
  before connecting with `E-AUTH-044`; use tenant administration. No schema
  changes happen automatically.
- Existing global grants are not inserted again. Each explicit invocation
  still records its established audit event when configured; a no-op does not
  deduplicate audit events.

Before writing, the physical `tenant_id` column is checked against the validated
source while the transaction holds an open table reference. Stale global models
against already tenant-aware tables are rejected. The CLI never guesses another
scope or writes mutation/audit data on that mismatch. Table and catalog reads
need appropriate operator database privileges; role grants also lock the existing
user against concurrent deletion.

## Concurrency and errors

Each global CLI mutation holds a database lock for the physical table being
changed through commit/rollback. Different project mappings share that lock
when their target table is the same. No extra table is needed, and
`ZELYRA_DB_POOL_MAX_SIZE=1` works.

MariaDB/MySQL use a connection-owned named lock. Errors, unwind and expired
request budgets roll back and release the lock or discard the connection.
PostgreSQL uses a transaction-owned advisory lock with explicit READ COMMITTED:
after waiting, the next existence check sees the previous holder's commit even
if the server defaults to REPEATABLE READ. Ordinary DecisionTransactions retain
their existing isolation choice.

`ZELYRA_DB_QUERY_TIMEOUT_SECS` (default 30 seconds, process environment) also
bounds lock acquisition; existing request budgets can be stricter. There is
no automatic retry. Mutation and audit commit or roll back together; audit
failure leaves no grant. Chained audit remains MariaDB/MySQL-only; PostgreSQL
never silently substitutes another audit mode.

`E-AUTH-018` identifies an invalid/non-positive user ID, `E-AUTH-016` an unsupported
database type, `E-AUTH-019`/`E-AUTH-020` failed writes and `E-AUTH-044` a tenant-only
target model. Commands print neither database passwords nor app session tokens.

## Evidence and limits

Real CLI processes are tested on disposable MariaDB/PostgreSQL: a mixed model
with a non-NULL tenant default, stale source against an upgraded database,
same-named local grants, grant/revoke, eight
parallel grants, shared targets across different project mappings, unknown
users, audit rollback, tenant-only models and legacy global tables. Operator
CLI revocation tests deny removal of the final global or tenant administrator
and allow revocation when a valid replacement remains on MariaDB and
PostgreSQL. A separate regression checks rollback/lock release after errors,
panic, ignored SQL errors and deadline expiry with a one-connection pool. Tests require database name
`zelyra_auth_cli197_test`.

Global role and role-permission revocations through the operator CLI use the
same locked poststate checks as web administration. The transaction rolls back
both mutation and audit if it would remove the last global administrator or
leave a previously administered tenant without an active administrator.
Arbitrary SQL writers outside this protocol are not serialized. Existing
duplicate global NULL assignments are never silently repaired. Production-data
upgrades, load measurement with large account/tenant sets, and broad
HTTP/browser acceptance remain open before release.
