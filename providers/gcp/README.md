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
gcp.secret("dev.metadata", { ...local, name: "api-key", labels: { env: "dev" } });
```

`storageBucket` uses GCS JSON REST `/storage/v1/b`, managing location (replacement)
and labels. Delete fails on nonempty buckets. `pubsubTopic` and
`pubsubSubscription` use `/v1/projects/{project}/topics|subscriptions`; subscription
topic and ack deadline changes replace the subscription and lose its backlog.
`secret` manages metadata, labels, automatic replication only at
`/v1/projects/{project}/secrets`. It never accesses secret versions; deletion also
deletes existing versions. Labels supplied explicitly are fully managed.

All reads use GET and work in plan/drift. HTTPS custom origins require a token;
unauthenticated HTTP is limited to exact loopback hosts. Timeouts may leave remote
changes. Experimental: no live Floci-GCP or production lifecycle qualification.
