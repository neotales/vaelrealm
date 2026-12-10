# ClickHouse provider

**Experimental (Wave 2): not independently lifecycle-qualified.** SELECT reads
use GET `/?query=<encoded-sql>&default_format=JSON`, compatible with
plan/drift's read-only guards. DDL mutations remain POST-only during
apply/destroy.

Import `clickhouse` from `./providers/clickhouse/mod.ts`. Set `baseUrl`,
`username`, and a `SecretRef` password. Table `definition` is a trusted SQL
CREATE TABLE suffix (including columns and engine), not an identifier or an
untrusted value. Changing it requires table replacement. Dropping a database or
table destroys its contents.

Database and table definitions have no in-place update operation; table
definition changes require replacement. Reads check existence only and do not
detect definition drift. Passwords are sent via the host-resolved
`X-ClickHouse-Key` header and are not managed or rotated by this provider.

`clickhouse.user(fqn, { baseUrl, username, password, name })` creates a
passwordless **HOST LOCAL** user using SQL access management. This deliberately
limited resource does not configure remote authentication, passwords, grants, or
roles. Use only for trusted local workloads; require an administrator with
CREATE USER rights and SQL user management enabled. Reads GET `system.users` and
check existence only (not authentication/host drift). Renaming replaces;
deletion drops the user. No generated credentials are returned.
