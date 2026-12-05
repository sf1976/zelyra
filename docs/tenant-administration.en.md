# Tenant administration: configuration and transactional protection in 1.9.7

This guide describes the implemented write path for built-in tenant
administration. The full 1.9.7 release remains in development. Other global
Remaining edge cases and production-data upgrade acceptance are tracked in the
[release plan](release-plans/1.9.7-tenant-authorization.en.md).

## Complete example

[examples/tenant_administration/main.zyl](../examples/tenant_administration/main.zyl)
is a standalone, compiler-checked schema with native administration. It creates
no accounts and grants no permissions automatically. Database tests use this
same schema with synthetic accounts.

```sh
zelyra check examples/tenant_administration/main.zyl
zelyra db create examples/tenant_administration/main.zyl
```

`db create` emits SQL. Before changing an existing database, inspect its schema
and migration plan. Configure `DATABASE_URL` through the established process
environment or project-local `.env`; process values take precedence. Never put
credentials into source files or Git.

```sh
zelyra db plan examples/tenant_administration/main.zyl
```

Generate a first account's hash using `zelyra auth hash-password --stdin`,
then provision the account and its explicitly chosen global or tenant-local scope
through a reviewed operator procedure. There is no default password or
automatically privileged first user. [CLI role commands](auth-role-cli.en.md) now constrain operations to global
NULL assignments and are verified with real MariaDB/PostgreSQL processes;
manage local grants through tenant administration.

## Declarations and safe starting values

| Setting | Meaning and prerequisite |
| --- | --- |
| `auth.table` | User table with `id`, `email` and `password_hash`. |
| `auth.sessions` | Persistent sessions with `user_id`, unique `token_hash` and `expires_at`; required by the protected tenant-administration write path. Reauthorization uses only the hash. |
| `auth.login_enabled` | Optional required Boolean column name. The example uses `enabled`; administration transactions require true. Omission adds no extra approval-column check. |
| User column `active` | If present, administration authorization requires true. The example explicitly declares true as its schema default; existing tables are not rewritten. |
| `auth.memberships` | User/tenant membership table. An optional `active` column must be true. The example declares foreign keys and a unique user/tenant pair. |
| `auth.permissions` | Optional direct-grant table. `tenant: Tenant?` stores `tenant_id`; NULL denotes an explicit global grant. |
| `auth.roles` and `auth.role_permissions` | Configure together. User roles and role grants share tenant scope; global roles use NULL on both sides. A global role name never inherits same-named local role grants. |
| `auth.admin_path` | Built-in administration path, `/admin/access` in the example. |
| `auth.admin_permission` | Explicitly global permission needed for global administration, `auth.manage` in the example. A tenant-local grant of the same name does not become global. |
| `auth.admin_role` | Configured global administrator role name, `admin` in the example; this declaration assigns nobody that role. |
| `auth.audit` | Optional audit table. Mutation and audit commit or roll back together. Omitting audit never bypasses reauthorization. |
| `auth.audit_chain` | Chained audit is separately configured and supported only on MariaDB/MySQL. PostgreSQL uses unchained audit; unsupported chaining never silently falls back. |

The `auth` mappings are non-secret source declarations. Request parameters and
`.env` cannot replace them. Names and storage must match at compile time
(`E-AUTH-043` identifies incompatible permission storage). The settings above
already exist; no switch disables transactional checking. Merely declaring the
example's `mfa_verified` session column does not enable MFA. When MFA is
explicitly enabled, reauthorization also requires a verified MFA session.

## Local and global administration

After signing in, `/admin/access?tenant_id=11` opens tenant 11 administration
when authorized. The ID selects context; it grants no access. Form and URL
contexts must agree. `auth.tenant.manage` is the fixed tenant-administration
permission. Local grants and active membership, or configured valid tenant
access, are rechecked. An explicit global `auth.admin_permission` can administer
tenants, but grants neither membership nor general access to their business data.

Direct and role grants are resolved together. Tables without tenant columns
keep their documented global meaning. An upgrade never automatically turns
existing global grants into local ones or vice versa. Uniqueness of nullable
global assignments needs separate upgrade/constraint review; the example alone
does not establish acceptance of every legacy model.

Tenant role, role-permission and membership revocation now check the effective
administrator state **after** the mutation in the same transaction. Active
accounts and memberships, direct grants and role grants all count. An extra
grant or second role for the same person no longer blocks a valid change; a
revocation that removes the actual last tenant administrator rolls back.
Candidate accounts and memberships are locked before checking. Global account
deactivation and other administration paths still need this protection.

In 1.9.7, global role and role-permission writes through `/admin/access` use
`tenant_id IS NULL` when that column is nullable. Grants explicitly insert NULL.
Tenant-only, non-nullable role storage is rejected. Before writing, the path
compares the physical column with the validated source model and rechecks the
session, account state and global `auth.admin_permission` under locks. Mutation
and audit share one transaction; concurrent web/CLI writers targeting the same
role table share an advisory lock. No second pool connection is needed.
MariaDB/MySQL and PostgreSQL are tested; chained audit remains MariaDB/MySQL-only.
Role grants require an existing target user.

Global role and role-permission revocation also check effective poststate under
locks. At least one active, approved account with global
`auth.admin_permission` must remain when one existed before the change.
Removing the last global administrator returns HTTP 409 and rolls back audit.
Direct grants and other roles count as replacements; inactive accounts do not.
Operator CLI role and role-permission revocations use the same poststate check;
MariaDB/PostgreSQL cases cover final-admin denial and a valid replacement.
Global revocation currently locks all active accounts for the poststate check;
its cost on large user sets needs measurement before release acceptance.

Global account creation, password reset, activation/deactivation and session
revocation now recheck the actor session and global admin right in their write
transaction too; mutation and audit commit together. Password reset and
deactivation remove the target's sessions in the same transaction. Deactivating
the last active global administrator returns HTTP 409 and rolls back. An
unknown target account is rejected before mutation/audit. Global membership
grants use the locked tenant transaction, which verifies the tenant and target
account. These paths are tested on MariaDB/PostgreSQL. Account creation grants
no membership or role automatically.

Global role revocation and account deactivation check tenant-admin
poststate too: they lock tenant rows in stable order, check active accounts,
memberships and grants before and after the change, and roll back if a tenant
that previously had an administrator would have none. Operator CLI role and
role-permission revocations use the same check, with MariaDB/PostgreSQL cases
for final-admin denial and a valid replacement. SQL writers outside the lock
protocol are not serialized.

## Check timing and failures

The mutation locks its target tenant, then checks on the same connection:
session hash and user binding, expiry, account status, optional approval/MFA,
and global rights or valid tenant access plus local rights. Role assignments
also reread the target membership and local role under locks. Mutation and
audit then execute in that transaction. This needs no external HTTP calls,
cloud service or new dependency.

An already authorized transaction may finish. Concurrent session/permission
revocation waits for its row locks; another mutation after revocation is denied.
This does not promise retroactive cancellation of authorized transactions.

- Missing session proof: HTTP 401; invalid CSRF: HTTP 403.
- Revoked access: HTTP 403 without mutation/audit writes.
- Removed target membership/role, last administrator or inapplicable changes:
  HTTP 409; database failures roll back the mutation.
- Unknown tenants are never created by mutation attempts.
- Failed session or permission lookups never grant fallback access.

## Evidence and limits

The isolated MariaDB/PostgreSQL test covers permission/session revocation,
expiry, MFA/account status, tenant substitution, global/local grants,
target roles/memberships, HTTP POST dispatch, missing audit and rollback.
A parallel case observes the backend lock wait directly and checks denial after
session revocation. MariaDB also covers chained audit. Tests accept only the
disposable `zelyra_admin197_test` database through `ZELYRA_TEST_DATABASE_URL`.
They send no email and use no production accounts.

Production-data upgrades, load measurement for large account/tenant sets and
broad HTTP/browser acceptance remain open before release. These bounded results
do not constitute full 1.9.7 release acceptance.
