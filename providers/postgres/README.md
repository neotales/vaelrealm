# PostgreSQL provider

Import `postgres` from `./providers/postgres/mod.ts` or
`gh:neotales/vaelrealm@dev/providers/postgres/mod.ts`. Supply `conn` with
host, user, password and database. Use a vault secret reference for passwords.
Database creation and deletion require a connection to another database.
