# vrealm-js

The Vaelrealm runtime layer. It embeds `vaeljs-lite-core` (QuickJS) and exposes five
`vael:*` host modules that JavaScript resources use, plus the two-phase engine that
plans and applies them.

## Host modules

| Module | Exports | Backed by |
| --- | --- | --- |
| `vael:realm` | `realm.resource`, `realm.ephemeral`, `realm.secret`, `realm.ephemeralSecret`, `realm.ref`, `realm.export`, `realm.fromState`, `realm.telemetry` | in-process plan state, `SecretVaultArena`, `TelemetrySink` |
| `vael:realm/http` | `http.request`, `http.get`, `http.post`, `http.put`, `http.patch`, `http.del` | `reqwest` + `neotales-resilience(-http)` |
| `vael:realm/docker` | `docker.listContainers`, `inspectContainer`, `createContainer`, `startContainer`, `stopContainer`, `removeContainer`, `listNetworks`, `createNetwork`, `removeNetwork`, `listVolumes`, `inspectVolume`, `createVolume`, `removeVolume`, `pullImage` | `neotales-docker` |
| `vael:realm/sql` | `sql.pgExec`, `sql.pgQuery`, `sql.pgSetRolePassword` | `neotales-dbapi-postgres` |
| `vael:realm/vault` | `vault.getUri`, `vault.fromEnv`, `vault.awsFromEnv`, `vault.azureFromEnv` | `neotales-vaults` |

Every module keeps secret plaintext in Rust. JavaScript only ever sees opaque
handles (`{"$vaelSecret": "…"}` / `{"$vaelEphemeralSecret": "…"}`), and host
operations materialize them immediately before a wire send.

Rust enforces the execution phase: load denies HTTP/Docker/SQL transport;
plan/drift (including apply's preliminary reads) deny mutations. SQL queries run
in PostgreSQL read-only transactions. Apply and destroy explicitly enable mutations.
Secret handles are unpredictable arena-scoped capabilities whose persistence class
cannot be changed by relabeling their JSON markers.

HTTP never follows redirects automatically, including with `insecureSkipVerify`.
Connect timeout is 10 seconds, the default total deadline is 30 seconds (including
retries and body reads), and responses are limited to 16 MiB. `timeoutMs` must be
a positive integer when supplied.

## Engine

`VrealmEngine` runs two phases:

1. `load` evaluates the entry module in `vaeljs-lite-core`, captures resource
   registrations and their `JsFunctionHandle` hooks, and builds a validated
   `ResourceGraph`. Nothing remote is mutated.
2. `plan`, `apply`, `drift`, and `destroy` read stored state from
   `LocalFsBackend`, coalesce `batchRead` calls per resource type, diff with
   `vrealm_core::diff_resource`, and mutate only what the plan permits. State is
   sealed with `FieldCipher`; unchanged ciphertext is preserved.

`apply` is fail-closed: a single `PlanAction::DriftError` aborts the run with
`EngineError::DriftBlocked` before any mutation is sent.

## Test

```bash
cargo test -p vrealm-js
```
