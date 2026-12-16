# GCP / Floci-GCP

Import `gcp` and `flociConfig` from `./providers/gcp/mod.ts`. Supply `project`,
`name`, and either an explicit loopback `endpointUrl` or a SecretRef access `token`.
Without an override the service uses its real HTTPS Google API endpoint and
requires authentication. Tokens are not discovered or refreshed.

```ts
import { gcp, flociConfig } from "./providers/gcp/mod.ts";
const local = flociConfig("demo"); // http://127.0.0.1:4588
gcp.storageBucket("dev.assets", { ...local, name: "demo-assets" });
gcp.pubsubTopic("dev.jobs", { ...local, name: "jobs" });
gcp.pubsubSubscription("dev.consumer", { ...local, name: "consumer", topic: "jobs" });
gcp.secret("dev.metadata", { ...local, name: "api-key" });
```

## Resources

Every resource takes `GcpConfig`, a short `name`, and optional `dependsOn` FQNs.
Declare dependencies explicitly for subscriptions, tables and crypto keys: passing
a literal parent name does not establish a graph edge.

| Resource | Additional inputs | REST collection | Mutable fields |
| --- | --- | --- | --- |
| `storageBucket` | `location?`, `labels?` | `/storage/v1/b` | labels |
| `pubsubTopic` | `labels?` | `/v1/projects/{project}/topics` | labels |
| `pubsubSubscription` | `topic`, `ackDeadlineSeconds?`, `labels?` | `/v1/projects/{project}/subscriptions` | ack deadline, labels |
| `secret` | `labels?` | `/v1/projects/{project}/secrets` | labels |
| `kmsKeyRing` | `location`, `retainOnDelete: true` | `/v1/projects/{project}/locations/{location}/keyRings` | none |
| `kmsCryptoKey` | `location`, `keyRing`, `retainOnDelete: true`, `purpose?`, `labels?` | key ring `/cryptoKeys` | labels |
| `serviceAccount` | `displayName?`, `description?` | `/v1/projects/{project}/serviceAccounts` | display name, description |
| `iamRole` | `title`, `includedPermissions`, `description?`, `stage?` | `/v1/projects/{project}/roles` | title, permissions, description, stage |
| `serviceAccountKey` | `serviceAccount` (email) | account `/keys` | none; changing local `name` rotates |
| `cloudRunService` | `location`, `template`, `description?`, `labels?` | `/v2/projects/{project}/locations/{location}/services` | template, description, labels |
| `cloudFunction` | `location`, `buildConfig`, `description?`, `labels?` | `/v2/projects/{project}/locations/{location}/functions` | description, labels |
| `gkeCluster` | `location`, `initialNodeCount`, `network?`, `description?`, `resourceLabels?` | `/v1/projects/{project}/locations/{location}/clusters` | resource labels |
| `bigQueryDataset` | `location?`, `description?`, `labels?` | `/bigquery/v2/projects/{project}/datasets` | description, labels |
| `bigQueryTable` | `dataset`, `schema`, `description?` | dataset `/tables` | description |
| `schedulerJob` | `location`, `schedule`, `pubsubTarget`, `timeZone?`, `description?` | `/v1/projects/{project}/locations/{location}/jobs` | schedule, target, time zone, description |
| `tasksQueue` | `location`, `maxDispatchesPerSecond?`, `maxConcurrentDispatches?` | `/v2/projects/{project}/locations/{location}/queues` | supplied dispatch limits |
| `dnsZone` | `dnsName` (trailing dot), `description` | `/dns/v1/projects/{project}/managedZones` | description |
| `dnsRecordSet` | `managedZone`, `type`, `ttl`, `rrdatas` | zone `/rrsets/{name}/{type}` | TTL, record data |
| `project` | `displayName`, `labels?`, `apiVersion?` | `/v3/projects` (default) or `/v1/projects` | display name, labels |

Identity, location, subscription topic, DNS name and table schema changes replace
resources. Table replacement loses rows; subscription replacement loses backlog.
Bucket deletion fails when nonempty; dataset deletion refuses tables; zone deletion
refuses custom record sets. Queue deletion removes pending tasks. `secret` manages
only metadata and automatic replication, never versions or payloads, but deletion
also deletes versions. Service accounts do not manage keys or IAM policies.
Use `serviceAccountKey` explicitly for keys; include the account in `dependsOn`.
It persists **only the server-generated key name**, never private/public key
material, algorithm responses, or credential files. The returned private material
is irretrievably discarded; this is an identity/rotation adapter, **not credential
provisioning**. Changing its local `name` replaces the remote key. Out-of-band
deletion recreates a key with a new identity. Destroy revokes the key.

Custom roles do not create IAM bindings. Role deletion is soft deletion; IDs are
temporarily reserved by Google and Floci. Mutable drift can be autofixed, but
out-of-band role deletion requires explicit undelete/recovery before reapply;
the provider reports the API failure, not success.

Cloud Run manages a container template (`containers` with `image`, optional
`args`/`command`, optional template `serviceAccount`). Functions manages
`buildConfig` (`runtime`, `entryPoint`, `source.storageSource` with bucket/object
and optional generation); source changes replace the function. It does not
upload source or grant build/runtime permissions. GKE owns cluster metadata and
labels, never kubeconfig, master authentication, or certificates. Node count,
network and description changes replace the cluster, deleting its node pools.
All regional resource location changes replace. Serverless/GKE operations are
checked for failure and polled at most 60 times; exhaustion fails without
pretending rollback. Production operation timing/workload execution is unqualified.
For loopback Floci, GKE explicitly uses its `/container/v1` route prefix;
production and HTTPS custom endpoints use canonical `/v1` paths.

DNS records require trailing-dot names and explicit zone dependencies. Destroy
records before zones. Both DNS resources are live-verified on `floci/floci-gcp:latest`
(0.16.0). Zone PATCH returns an operation: completed operations are unwrapped to
their new zone value; pending or malformed operations fail closed rather than
persisting an operation identity as zone state.
Scheduler supports Pub/Sub targets only; target `data` is base64, not a secret.
Use a fully qualified topic name for scheduler targets.

Omitted optional fields are not drift-managed; explicitly supplied label maps are
fully managed. To clear labels pass `{}` rather than omitting the field.
**Floci-GCP 0.13.0 and the tested latest image silently discard Secret Manager
labels**, including on create. Omit `labels` for local secrets. The adapter rejects
a response that did not persist requested labels rather than claiming success;
the remote secret may already have been created when that error occurs.

### KMS retention

Neither Google nor Floci-GCP exposes a DELETE for key rings or crypto keys.
`retainOnDelete: true` is mandatory. Destroy removes local records but retains
remote rings, keys and versions; container cleanup removes the emulator's data.
There is no automatic destructive version scheduling. Recreating a retained
identity fails with a conflict; use a new name or recover its existing state.

### Resource Manager version

Google defaults to v3. **Floci-GCP 0.13.0 implements v1 only**: explicitly pass
`apiVersion: "v1"` for the emulator. No silent fallback is performed.
V1 reads use an exact-ID filtered project list: Floci's direct project GET
auto-registers unknown IDs by default, or returns 403 in strict mode. The provider
never turns authorization failures into absence. The live fixture enables
`FLOCI_GCP_PROJECTS_STRICT=true` and explicitly creates its service project.
The adapter unwraps completed operations and polls pending operations for at most
30 GETs; on exhaustion it fails without pretending creation was rolled back.
Project delete requests soft deletion (`DELETE_REQUESTED` in v1), not immediate
absence or reusable IDs. Production v3 is not live-qualified by this emulator.

```ts
gcp.kmsKeyRing("dev.ring", {
  ...local, name: "ring", location: "global", retainOnDelete: true,
});
gcp.kmsCryptoKey("dev.key", {
  ...local, name: "key", location: "global", keyRing: "ring",
  dependsOn: ["dev.ring"], retainOnDelete: true, labels: { env: "dev" },
});
gcp.project("dev.project", {
  ...local, name: "managed-demo", displayName: "Managed Demo", apiVersion: "v1",
});
```

## Live qualification

Published `0.13.0` and the previously tested `0.14.0` do **not** implement
Cloud Tasks REST (`POST /v2/.../queues` returns 404; Tasks is gRPC-only).
Cloud DNS REST is absent in pinned `0.13.0`: zone POST reaches the GCS XML upload
catch-all and returns 400, `uploadId is required`. The baseline asserts that old
limitation; Wave 2 now qualifies `dnsZone` and `dnsRecordSet` against `latest`
(0.16.0) through full lifecycles. In total, **18 of 19 implemented resources**
are live-verified; `tasksQueue` remains unqualified.

Run the non-skipping integration test (requires Docker and registry access):

```sh
cargo test -p vrealm-js --test floci_gcp_live_e2e -- --nocapture
TMPDIR="$PWD/target/tmp" cargo test -p vrealm-js --test floci_gcp_w2_live_e2e -- --nocapture
```

The baseline requires `floci/floci-gcp:0.13.0` (no mutable-tag fallback),
reports the digest, publishes an ephemeral loopback port and owns a Drop cleanup
guard. Each supported mutable resource is checked independently through load, plan, create,
no-op, local update, out-of-band drift, autofix and teardown, including direct REST
verification. Secret Manager uses a rename/replacement and out-of-band deletion
because emulator label updates are unsupported. KMS teardown checks retention;
project teardown checks soft deletion.
The ring has no update operation and is qualified as the crypto key's parent.
The fixture also deletes each deletable non-project resource out of band and
verifies recreation through autofix. Bucket drift includes an unexpected label,
so full label-map ownership (including removal of remotely added keys) is tested.

Outputs contain stable resource identities and explicitly managed fields, not
complete API responses. Volatile timestamps, operation type tags and unmanaged
defaults are deliberately excluded from drift comparison.

The wave 2 target includes the complete baseline test above, plus a second
scoped container pulled from `latest` (verified **0.16.0**, digest
`sha256:0c739d6decbd18119713e3945c313a1b5bb409ff8aa872a5c11162912e63a921`).
It qualifies DNS zones and record sets, custom roles, service-account keys,
Cloud Run, Functions and GKE
through plan/create/no-op/change/drift/autofix/destroy, and missing-object recovery
for deletable new resources except soft-deleted roles. Keys use rotation and
out-of-band deletion rather than a nonexistent update API; persisted outputs
are asserted to contain only `name`.

The fixture explicitly enables `FLOCI_GCP_SERVICES_GKE_MOCK=true` and
`FLOCI_GCP_SERVICES_CLOUDRUN_MOCK=true`: these are native emulator metadata
backends, not a test HTTP stub. Without them Floci attempts nested Docker/k3s
and a socket-less fixture fails operations. No Docker socket is mounted, no
workload image is pulled, and no Kubernetes control plane or function code is
executed. Functions accepts storage-source metadata without validating a source
archive; this is not build/deployment qualification. DNS checks independently
verify zone description and record TTL/data changes, drift repair and missing-object
recovery. A declared dependency verifies record deletion before parent-zone
deletion; both remote resources are confirmed absent after destroy.

All reads use GET and work in plan/drift. HTTPS custom origins require a token;
unauthenticated HTTP is limited to exact loopback hosts. Timeouts may leave remote
changes. Emulator qualification is not production lifecycle qualification.
