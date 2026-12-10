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
| `userAssignedIdentity` | group inputs plus `resourceGroup` | PUT/GET/PATCH tags/DELETE; principalId/clientId/tenantId outputs; API `2023-01-31` |
| `roleDefinition` | `subscriptionId`, GUID `name`, `properties` | Subscription custom role CRUD; API `2022-04-01`; **emulator writes unsupported** |
| `roleAssignment` | `subscriptionId`, GUID `name`, `properties` | Subscription role grant CRUD; API `2022-04-01` |
| `virtualMachine` | group inputs plus `resourceGroup`, `properties`, optional `identity` or `userAssignedIdentityIds` | VM ARM profiles; API `2023-09-01`; **emulator identity attachment unsupported** |
| `containerAppEnvironment` | group inputs plus `resourceGroup`, optional `properties` | Managed environment CRUD; API `2025-07-01` |
| `containerApp` | environment inputs, `properties.environmentId`, `properties.template` | App configuration/template CRUD; API `2025-07-01` |
| `aksCluster` | group inputs plus `resourceGroup`, `properties` | Cluster/agent-pool settings CRUD; API `2024-04-01`; no kubeconfig |
| `dnsZone` | `subscriptionId`, `resourceGroup`, `name`, optional `tags` | Public zone CRUD, location defaults to `global`; API `2018-05-01` |
| `dnsRecordSet` | `subscriptionId`, `resourceGroup`, `zoneName`, `name`, `recordType`, `properties` | Record-set CRUD, TTL and records; API `2018-05-01` |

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

## Wave-two ARM resources

`arm_document.ts` shares confirmed PUT/GET/DELETE lifecycle handling. Identity
tag edits use PATCH, keeping the server-issued principal/client IDs stable.
All new resources expose `id`, `name`, optional `location`/`tags`, and a
`managed` snapshot of explicitly configured readable fields. The snapshot is
what the engine compares for drift: watching tags alone misses changed VM sizes
or DNS TTLs. Server defaults and read-only provisioning metadata are not owned.
Tags are owned as a complete map; declared property object fields are owned
recursively, and array length/order is significant. Unknown property keys are
forwarded using their ARM wire spelling; this is a low-level configuration
surface, not SDK validation.

Properties must be **readable and non-secret**. VM passwords/customData,
Container App inline secrets/registry credentials, AKS service-principal
credentials, protected settings and secret handles are rejected rather than
copied into managed snapshots. Use VM SSH public keys. Authentication still uses
the separate SecretRef `token`. Profiles are not exposed wholesale from server
responses. Do not place sensitive values in tags, descriptions or environment
variables. Azure credentials/token acquisition, guest execution, real app
ingress, Kubernetes workloads and DNS propagation are not qualified here.

Writes are confirmed through GET, including comparison of explicitly owned
fields with the requested configuration. A server that discards a requested
field fails closed, even on HTTP 200/201. At most 30 immediate polls run;
pending/failed provisioning, missing IDs or unconfirmed deletion fail.
This fast-emulator bound is **not production Azure LRO support**. An error may
leave remote changes without a saved record; reconcile them before retrying.

Name/subscription/group/location/connection edits replace resources. Assignment
principal/role/principalType edits replace the grant; description edits update
in place. App environment edits and DNS zone/type edits replace the child.
Custom role definitions take `properties.roleName`, `description`, `permissions`
and `assignableScopes`. Assignments take `properties.principalId`,
`roleDefinitionId`, optional `principalType` and `description`.

```ts
import { azure } from "./providers/azure/mod.ts";

const conn = { accountName: "devstoreaccount1", subscriptionId: "demo" };
azure.resourceGroup("demo.group", {
  ...conn, name: "demo", location: "eastus",
});
const arm = {
  ...conn, resourceGroup: "demo", location: "eastus", dependsOn: ["demo.group"],
};
const identity = azure.userAssignedIdentity("demo.identity", {
  ...arm, name: "workload", tags: { owner: "demo" },
});
azure.virtualMachine("demo.vm", {
  ...arm, name: "worker",
  // Deferred IDs become keys in identity.userAssignedIdentities after resolution.
  // Supported by Azure; the pinned emulator drops this field and fails closed.
  userAssignedIdentityIds: [identity.output("id")],
  properties: {
    hardwareProfile: { vmSize: "Standard_B1s" },
    storageProfile: {
      imageReference: {
        publisher: "Canonical", offer: "0001-com-ubuntu-server-jammy",
        sku: "22_04-lts", version: "latest",
      },
      osDisk: { createOption: "FromImage" },
    },
    osProfile: { adminUsername: "azureuser", computerName: "worker" },
    // Supply real NIC IDs and SSH public-key configuration for Azure.
    networkProfile: { networkInterfaces: [] },
  },
});
// Run plan/apply and destroy with the caller's engine/CLI. This is ARM metadata,
// not a production-ready VM; NICs and disks have their own ownership.
```

For literal ARM IDs, `identity` accepts the native `{ type,
userAssignedIdentities: { [armId]: {} } }` shape, including system-assigned mode.
Use either that or `userAssignedIdentityIds`, not both. Deferred output references
infer dependency ordering; literal IDs require explicit `dependsOn`.

### Wave-two live qualification

```bash
TMPDIR="$PWD/target/tmp" cargo test -p vrealm-js --test floci_azure_w2_live_e2e -- --nocapture
```

The test inspected `floci/floci-az:latest` as **0.18.0** and pins its digest
`sha256:2fd1b14fb921e5039c81cb4faa1ae6d8c2cb4610c32ac1defc5f3cee8a394cfe`.
This is newer than the original 0.17.0 qualification. VM, Container Apps and AKS
use the emulator's native **mocked control-plane** modes, not test HTTP stubs.
No Docker socket, privileged sidecars or actual VMs/k3s/app containers are used.
An additional 0.17.0 probe confirmed identity PUT 201 and custom-role PUT 501;
these capabilities are not claimed as exclusive to 0.18.0.
The scoped container binds an ephemeral loopback port and a Drop guard cleans
it and temporary state on both success and panic. Docker failure fails the test.

All eight supported new resources plus the group run plan → nine creates →
no-op → nine updates → out-of-band drift on all nine → autofix → no drift/no-op
→ destroy → nine independent GET 404s. Property-only VM size/DNS TTL drift
checks prevent tag-only observation from passing. Identity principal/client IDs
must remain stable across updates/autofix, and the assignment's deferred
principal ID must match the live identity.

Explicitly asserted emulator limitations (never successful skips):

- Custom role definition PUT and DELETE return **501 NotImplemented**;
  the provider's create fails and the custom role remains **404**. Built-in
  Reader GET returns **200**, and role assignments have full live lifecycle
  coverage. RBAC grants are stored but not enforced by Floci.
- VM PUT accepts top-level `identity` but GET omits it in this pinned image.
  Adding `userAssignedIdentityIds: [identity.output("id")]` to the live VM
  exercises reference resolution, then the provider **fails confirmation**
  rather than recording an unattached identity as success. VM lifecycle without
  attachment is covered fully. This is an emulator limitation, not an alternate
  Azure wire shape.
- DNS zone and record-set routes **are supported natively** in 0.18.0;
  neither is skipped.

References: [Managed Identity](https://floci.io/floci-az/services/managed-identity/),
[RBAC](https://floci.io/floci-az/services/authorization/),
[VM](https://floci.io/floci-az/services/vm/),
[Container Apps](https://floci.io/floci-az/services/container-apps/),
[AKS](https://floci.io/floci-az/services/aks/),
[DNS record-set REST](https://learn.microsoft.com/en-us/rest/api/dns/record-sets/create-or-update?view=rest-dns-2018-05-01).

References: [routing](https://floci.io/floci-az/configuration/ports/),
[Table](https://floci.io/floci-az/services/table/),
[App Configuration](https://floci.io/floci-az/services/app-config/),
[Cosmos](https://floci.io/floci-az/services/cosmos/),
[ARM](https://floci.io/floci-az/services/arm/),
[network](https://floci.io/floci-az/services/network/),
[ACR](https://floci.io/floci-az/services/acr/).
