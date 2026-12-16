# PostgreSQL provider

Import `postgres` from `./providers/postgres/mod.ts` or
`gh:vaelworks/vaelrealm@dev/providers/postgres/mod.ts`. Supply `conn` with
host, user, password and database. Use a vault secret reference for passwords.
Database creation and deletion require a connection to another database.

`postgres.role` accepts an optional `password` (plain string or secret
reference). It is applied through `sql.pgSetRolePassword`, which escapes the
literal inside the host and never returns the plaintext; reads never observe the
password, so it does not appear in drift.

