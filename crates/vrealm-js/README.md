# vrealm-js

The Vaelrealm runtime layer. It embeds `vaeljs-lite-core` (QuickJS) and exposes six
`vael:*` host modules that JavaScript resources use, plus the two-phase engine that
plans and applies them.

## Host modules

| Module | Exports | Backed by |
| --- | --- | --- |
| `vael:realm` | `realm.resource`, `realm.ephemeral`, `realm.secret`, `realm.ephemeralSecret`, `realm.ref`, `realm.export`, `realm.fromState`, `realm.telemetry` | in-process plan state, `SecretVaultArena`, `TelemetrySink` |
| `vael:realm/http` | `http.request`, `http.get`, `http.post`, `http.put`, `http.patch`, `http.del` | `reqwest` + `neotales-resilience(-http)` |
| `vael:realm/docker` | `docker.listContainers`, `inspectContainer`, `createContainer`, `startContainer`, `stopContainer`, `removeContainer`, `listNetworks`, `createNetwork`, `removeNetwork`, `listVolumes`, `inspectVolume`, `createVolume`, `removeVolume`, `pullImage` | `neotales-docker` |
| `vael:realm/sql` | `sql.pgExec`, `sql.pgQuery`, `sql.pgSetRolePassword`, `sql.mssqlExec`, `sql.mssqlQuery`, `sql.mssqlLogin` | `neotales-dbapi-postgres`, `neotales-dbapi-mssql` |
| `vael:realm/runner` | `runner.local`, `runner.ssh` | Tokio processes, `neotales-ssh` |
| `vael:realm/vault` | `vault.getUri`, `vault.fromEnv`, `vault.awsFromEnv`, `vault.azureFromEnv` | `neotales-vaults` |

Secret inputs registered with the vault/secret helpers stay in Rust. JavaScript sees opaque
handles (`{"$vaelSecret": "…"}` / `{"$vaelEphemeralSecret": "…"}`), and host
operations materialize them immediately before a wire send. Secret handles in resource
inputs and outputs are sealed on disk; unchanged secrets retain their ciphertext.
Prior outputs return to hooks as fresh opaque handles, not plaintext. Persistent
outputs reject ephemeral secrets, and exports reject all secret handles. Ordinary
strings are not automatically classified or sealed. Use only trusted providers
and caller-owned state directories.
Provider inputs/outputs reject storage-only `$seal`, `$secret`, `$ephemeral`,
and `$ephemeralHash` keys anywhere in the tree before materializing handles.

JSON conversion omits undefined object members (including optional HTTP
options), while preserving explicit nulls and null array slots. This matches
`JSON.stringify` semantics; older builds serialized undefined members as null.

Rust enforces the execution phase: load denies HTTP/Docker/SQL transport;
plan/drift (including apply's preliminary reads) deny mutations. PostgreSQL queries run
in read-only transactions. SQL Server queries use a conservative SELECT grammar
because its driver cannot supply read-only transactions (see
[`providers/mssql`](../../providers/mssql/README.md)).
Runners require `readOnly: true` during plan and are always denied during load.
This flag asserts intent, not OS sandboxing. Outputs are redacted and bounded
to 4 MiB per stream; deadlines default to 60s. See
[`providers/runner`](../../providers/runner/README.md) for lifecycle and cleanup limits.
Apply and destroy explicitly enable mutations.
Secret handles are unpredictable arena-scoped capabilities whose persistence class
cannot be changed by relabeling their JSON markers.

HTTP never follows redirects automatically, including with `insecureSkipVerify`.
AWS JSON-RPC POST reads require `awsReadOnly: true` and a valid `X-Amz-Target`
whose action starts with `Describe`, `Get`, `List`, `Head` or `Check`. Generic and
mutating POST requests remain forbidden in plan/drift; load forbids every request.
Connect timeout is 10 seconds, the default total deadline is 30 seconds (including
retries and body reads), and responses are limited to 16 MiB. `timeoutMs` must be
a positive integer when supplied.

## Engine

`VrealmEngine` runs two phases:

1. `load` evaluates the entry module in `vaeljs-lite-core`, captures resource
   registrations and their `JsFunctionHandle` hooks, and builds a validated
    `ResourceGraph`. Nothing remote is mutated.
    Graph errors scrub registered secrets; `secret_redactor()` shares those
    registrations with embedders for final error rendering after engine drop.
2. `plan`, `apply`, `drift`, and `destroy` read stored state from
   `LocalFsBackend`, coalesce `batchRead` calls per resource type, diff with
   `vrealm_core::diff_resource`, and mutate only what the plan permits. State is
sealed with `FieldCipher`; unchanged ciphertext is preserved.
The symbolic inputs remain the planning graph. Separately sealed
`resolvedInputs` capture each resource's last-applied read/deletion identity, so
local renames, parent replacement and fresh-process retries cannot redirect reads
or child deletion. Persistent parent references resolve to their applied values;
ephemeral references remain symbolic and bind to the current operation's outputs.
Legacy persistent references without that identity fail closed before mutation;
literal-only legacy inputs remain usable.
Apply/destroy own an OS advisory lock across hooks, persistence, and cleanup;
expiry is diagnostic only. Dropping the operation releases the lock.

Ephemeral registrations are a separate, operation-scoped registry: open before
plan/apply/destroy hooks, close in reverse order on success or failure, never
write a resource file or index entry. Plan opens remain read-only and may not
depend on persistent resources; supply connection configuration explicitly.
`close` receives the raw open outputs, not a resource context.

Docker connections negotiate `min(client, daemon)` via unversioned `/version`
before any versioned operation. Scope exports resolve output references;
exports must be named objects such as `realm.export({ thing: realm.ref("thing") })`.
Root references and the reserved root `$stateId` export name fail at registration,
before any resource hooks or writes.
`fromState("project@stage")` selects exactly that scope and returns null if absent.
`fromState("id:<stateId>")` scans immutable UUIDv7 scope IDs; duplicate IDs fail
closed, absent IDs return null, and reserved export metadata is not exposed.
The CLI resolves DEK providers before constructing the engine with
`UnlockedEngineConfig` / `VrealmEngine::with_scope_key`; no age identity is
needed for password, GCM, or KMS scopes. The existing `EngineConfig` age API
remains available to embedders. Explicitly injected DEKs survive module reloads;
construct a new engine after external key rotation. Age keys resolved or
speculated by the engine are cleared on reload and re-resolved under the
apply/destroy lock before hooks run. An initialized scope without its original
keyring fails closed, even when it has no resources.

`apply` is fail-closed: observed remote drift under `OnDrift::Error` or a resource's
error policy aborts with `EngineError::DriftBlocked` before any mutation is sent,
including when a simultaneous local edit plans an update or replacement.
Ephemeral opens, preliminary reads, validation, and refused-run cleanup all keep
read-only authority; mutation authority begins only after preflight passes.
Stored/declared provider type mismatches refuse plan/apply/destroy before hooks.
Plans track observed remote drift separately from local desired-input actions.

## Test

```bash
cargo test -p vrealm-js
```
