# SQL Server

```ts
import { realm } from "vael:realm";
import { mssql } from "./mod.ts";
import type { MssqlConnOpts } from "vael:realm/sql";

const conn: MssqlConnOpts = {
  host: "localhost", user: "admin", database: "master",
  password: realm.secret("example-only"),
};
mssql.database("sql/database", { conn, name: "app" });
mssql.login("sql/login", { conn, name: "app", password: realm.secret("example-only") });
mssql.schema("sql/schema", { conn, name: "app" });
```

TLS verifies identity by default. `allowLoopbackPlaintext: true` is restricted
to loopback; `insecureSkipVerify: true` explicitly downgrades certificate trust.
These options are mutually exclusive. The default port is 1433.

Identifiers use `quoteBracketIdent`, doubling `]` and rejecting control chars.
Connection/password parameters materialize in Rust. Login password DDL uses
the guarded `sql.mssqlLogin` helper, never secret interpolation in TypeScript.
Login password changes update; passwords cannot be observed for remote drift.
Database/schema identity or connection changes replace. Schema owner changes
replace and require an empty schema; owner drift is not observed.

`mssqlExec` is forbidden during load and plan. `mssqlQuery` is forbidden during
load and accepts only simple SELECT projections, optional FROM and comparison
predicates joined with AND/OR. No comments, functions, joins, subqueries, CTEs,
hints, batches or SELECT INTO. This conservative grammar is necessary because
the driver/SQL Server cannot provide read-only transactions. Use `@P1`, `@P2`
parameters. Results are limited to 10,000 rows / 64 MiB and operations to 30s.
Administrative database/login DDL returns `rowsAffected: 0` and cannot bind
parameters (use the password helper for login credentials). Non-admin writes
use the driver's restricted single-statement execute API. Destroy does not
force-disconnect database users or drop schema objects; SQL errors propagate.
Telemetry never includes SQL text or connection details.
