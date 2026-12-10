# ClickHouse provider

**Experimental (Wave 2): not independently lifecycle-qualified.** POST-based
SELECT reads are currently rejected by the plan host's read-only HTTP policy.

Import `clickhouse` from `./providers/clickhouse/mod.ts`. Set `baseUrl`, `username`, and a `SecretRef` password. Table `definition` is a trusted SQL CREATE TABLE suffix (including columns and engine), not an identifier or an untrusted value. Changing it requires table replacement. Dropping a database or table destroys its contents.

Database and table definitions have no in-place update operation; table definition changes require replacement. Reads check existence only and do not detect definition drift. Passwords are sent via the host-resolved `X-ClickHouse-Key` header and are not managed or rotated by this provider.
