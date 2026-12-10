# Azure / Floci-AZ

Import `azure` from `./providers/azure/mod.ts`. Connections take `accountName`,
optional `endpointUrl` (default `http://127.0.0.1:4577`), optional SecretRef
`token`, and optional `dependsOn` resource FQNs. There is no credential discovery
or token refresh. `token` is an Entra bearer token, not an account key.

A bare exact loopback origin gets Floci's account route appended: `/{account}`
for Blob, `/{account}-queue`, `-keyvault`, `-table`, `-appconfig`, or `-cosmos`.
Already-routed loopback overrides must match the account and service. ARM uses
the bare origin without an account prefix.
Non-loopback endpoints require HTTPS and a token; neither URL nor TLS is relaxed.
Use the service-specific production origin and appropriate token audience.
Cosmos production authorization/RBAC and long-running ARM operations are not
production-qualified.

| Resource | Inputs beyond connection | Managed surface |
| --- | --- | --- |
| `blobContainer` | `name` | Private container existence; PUT, GET metadata (HEAD fallback), DELETE |
| `storageQueue` | `name` | Queue existence; PUT, GET metadata, DELETE |
| `keyVaultSecret` | `name`, SecretRef `value`, optional `contentType` | PUT versions, GET latest, DELETE (soft-delete) |
| `table` | `name` | POST `/Tables`, GET/DELETE `/Tables('name')`; no entities |
| `appConfigKeyValue` | `key`, `value`, optional `contentType`, `label` | PUT/GET/DELETE `/kv/{key}`; API `2023-11-01` |
| `resourceGroup` | `subscriptionId`, `name`, `location`, optional `tags` | ARM resource group; API `2021-04-01` |
| `virtualNetwork` | group inputs plus `resourceGroup`, `addressPrefixes` | ARM virtual network; API `2023-05-01` |
| `cosmosDatabase` | `name` | POST `/dbs`, GET/DELETE `/dbs/{name}`; SQL/NoSQL |
| `containerRegistry` | group inputs plus `resourceGroup` | ARM registry, fixed Basic SKU/admin disabled; API `2023-07-01` |

ARM retains `accountName` for the shared connection contract but does not route
on it. Tags and network address prefixes update in place; location/name/parent
changes replace. Supply `dependsOn: ["group.fqn"]` for ARM children so the parent
is created first and destroyed last. Deleting groups, containers, queues, tables,
databases, or registries can remove data/resources outside this topology.

App Configuration values are **non-secret** configuration persisted in state.
Value/content type edits update in place. Label is part of identity: changing
it replaces the pair and deletes the old label, rather than leaving an orphan.
Key Vault accepts only a SecretRef value; outputs contain name/id/contentType,
never the returned value. Secret value drift is intentionally not compared;
content type drift is detected. There is no purge/recovery support.

```ts
import { azure } from "./providers/azure/mod.ts";

const conn = { accountName: "devstoreaccount1" };
azure.blobContainer("dev.assets", { ...conn, name: "assets" });
azure.storageQueue("dev.jobs", { ...conn, name: "jobs" });
azure.table("dev.people", { ...conn, name: "People" });
azure.appConfigKeyValue("dev.setting", {
  ...conn, key: "timeout", value: "30", label: "dev",
});
// Run plan/apply, then destroy the topology to remove these resources.
```

## Live qualification and emulator quirks

`cargo test -p vrealm-js --test floci_azure_live_e2e -- --nocapture` runs all nine
resources against Docker image `floci/floci-az:0.17.0`. Docker is required: failure
to pull/start fails the test, never silently skips. Docker assigns an ephemeral
loopback port; a Rust Drop guard removes the container and temporary state even
after assertion failure. No host Docker socket is mounted.

Covered: plan (nine creates), apply, no-op reapply, five in-place updates,
out-of-band drift/autofix for every resource, label replacement, destroy, and
independent remote teardown checks.

Observed against 0.17.0:

- Blob GET container metadata returns **501**. Only that explicit status selects
  a HEAD container-properties fallback; other errors still fail closed.
- Key Vault challenges requests without a bearer header (**401**); an arbitrary,
  runtime-generated emulator-only bearer value works. Callers must supply `token`
  for Key Vault even on loopback.
- Table GET `/Tables('name')` returns **200 with a collection**, including
  `{"value":[]}` when missing, rather than the documented 404. The provider
  checks returned names case-insensitively, supporting both this collection and
  Azure's single-table response. Large paginated legacy collections are not
  qualified.
- App Configuration uses wire field `content_type` and a `label` query parameter.
- ACR is tested with `FLOCI_AZ_SERVICES_ACR_MOCKED=true`: **live emulator ARM
  metadata only**, not image push/pull or a backing registry container. The
  default non-mocked mode needs access to Docker and failed provisioning without
  it. ACR DELETE returns **202**; the provider confirms disappearance via GET.
- ARM 202 writes are confirmed with at most 30 GETs (no background work). A
  still-pending operation fails rather than falsely recording success. This
  bounded fast-emulator poll is not a general Azure LRO implementation.

Read hooks only use GET/HEAD, so plan and drift remain read-only. Network errors
or confirmation timeouts can leave remote changes that require reconciliation.

References: [routing](https://floci.io/floci-az/configuration/ports/),
[Table](https://floci.io/floci-az/services/table/),
[App Configuration](https://floci.io/floci-az/services/app-config/),
[Cosmos](https://floci.io/floci-az/services/cosmos/),
[ARM](https://floci.io/floci-az/services/arm/),
[network](https://floci.io/floci-az/services/network/),
[ACR](https://floci.io/floci-az/services/acr/).
