# Examples

Run `milestone-demo.ts` from a **fresh, private, disposable** scope. It uses
local provider imports, Docker and an already running loopback PostgreSQL
fixture. No vendor accounts or exports from another scope are required.
Cloudflare and Proxmox examples are exercised against loopback protocol mocks
in the [provider integration suite](../crates/vrealm-js/tests/milestone_providers_e2e.rs).

## Setup and run

From the checkout root, install the pinned Rust toolchain, Docker and Deno.
The commands reserve `vrealm-demo-*`, database `vrealm_demo`, and port 15432;
use a private daemon with none of those names in use.

```bash
cargo build -p vrealm
deno check examples/milestone-demo.ts

# Supply a disposable fixture password through the environment; never commit it.
read -rsp 'Disposable PostgreSQL password: ' PG_PASSWORD; echo
export PG_PASSWORD
docker run -d --name vrealm-demo-postgres \
  -e POSTGRES_PASSWORD="$PG_PASSWORD" -p 127.0.0.1:15432:5432 postgres:17-alpine
until docker exec vrealm-demo-postgres pg_isready -h 127.0.0.1 -U postgres; do sleep 1; done

target/debug/vrealm init --project demo --stage local
target/debug/vrealm plan examples/milestone-demo.ts --project demo --stage local
target/debug/vrealm apply examples/milestone-demo.ts --project demo --stage local
target/debug/vrealm apply examples/milestone-demo.ts --project demo --stage local --mode strict
target/debug/vrealm drift examples/milestone-demo.ts --project demo --stage local --exit-code --json
target/debug/vrealm state exports --project demo --stage local
```

Expect three creates, then no mutations on the strict second apply. Drift exits
0 with `"drifted": false`. Exports contain real IDs and the database name, not
`$vaelRef` placeholders. SQL requires numeric loopback and the explicit
`allowLoopbackPlaintext` opt-in for this disposable server.

## Cleanup and limits

```bash
target/debug/vrealm destroy examples/milestone-demo.ts --project demo --stage local
docker rm -f vrealm-demo-postgres
unset PG_PASSWORD
```

Destroy deletes the demo database, application container and network, in
dependency order. Retain the declarations until destroy succeeds. Removing a
declaration is refused; `vrealm state forget <fqn>` explicitly abandons tracking
**without** deleting a remote object and invalidates exports.

`init` installs a `.vrealm/` ignore rule before creating the private identity.
Keep that rule and never commit the identity. State inputs use encrypted secret
handles, but arbitrary outputs are not automatically sealed. Do not return
sensitive values from hooks or export them. M1 is for trusted, single-writer,
disposable fixtures, not shared state or a certified sandbox.

`realm.fromState("project@stage")` reads that scope's exports (null when absent);
malformed scopes fail. `realm.ephemeral` opens for each operation, closes on
success and failure, and is never indexed or persisted. Its references are
available in memory to hooks, not for exporting a transient session.
