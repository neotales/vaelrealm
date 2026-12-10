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
| `bigQueryDataset` | `location?`, `description?`, `labels?` | `/bigquery/v2/projects/{project}/datasets` | description, labels |
| `bigQueryTable` | `dataset`, `schema`, `description?` | dataset `/tables` | description |
| `schedulerJob` | `location`, `schedule`, `pubsubTarget`, `timeZone?`, `description?` | `/v1/projects/{project}/locations/{location}/jobs` | schedule, target, time zone, description |
| `tasksQueue` | `location`, `maxDispatchesPerSecond?`, `maxConcurrentDispatches?` | `/v2/projects/{project}/locations/{location}/queues` | supplied dispatch limits |
| `dnsZone` | `dnsName` (trailing dot), `description` | `/dns/v1/projects/{project}/managedZones` | description |
| `project` | `displayName`, `labels?`, `apiVersion?` | `/v3/projects` (default) or `/v1/projects` | display name, labels |

Identity, location, subscription topic, DNS name and table schema changes replace
resources. Table replacement loses rows; subscription replacement loses backlog.
Bucket deletion fails when nonempty; dataset deletion refuses tables; zone deletion
refuses custom record sets. Queue deletion removes pending tasks. `secret` manages
only metadata and automatic replication, never versions or payloads, but deletion
also deletes versions. Service accounts do not manage keys or IAM policies.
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

Published `0.13.0` and the tested `latest` (`0.14.0`) do **not** implement
Cloud Tasks REST (`POST /v2/.../queues` returns 404; Tasks is gRPC-only).
Cloud DNS REST is also absent: zone POST incorrectly reaches the GCS XML upload
catch-all and returns 400, `uploadId is required`. `tasksQueue` and `dnsZone`
match current upstream REST controllers but are **not live-qualified**; do not use
them with these published images. The test explicitly asserts and reports these
limitations, rather than silently counting skipped lifecycle coverage as success.

Run the non-skipping integration test (requires Docker and registry access):

```sh
cargo test -p vrealm-js --test floci_gcp_live_e2e -- --nocapture
```

It pulls `floci/floci-gcp:0.13.0` (falls back to `latest` only if pulling fails),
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

All reads use GET and work in plan/drift. HTTPS custom origins require a token;
unauthenticated HTTP is limited to exact loopback hosts. Timeouts may leave remote
changes. Emulator qualification is not production lifecycle qualification.
