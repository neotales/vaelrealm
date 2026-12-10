# Kubernetes provider

Import `k8s` (or individual functions) from `providers/k8s/mod.ts`. Every resource
takes `baseUrl`, a bearer `token: SecretRef`, `name`, and a Kubernetes `manifest`
including `apiVersion` and `kind`. Namespaced resources default to `default`.
`dependsOn` orders creation and reverses that order during destruction.

```ts
import { vault } from "vael:realm/vault";
import { k8s } from "./providers/k8s/mod.ts";

const connection = {
  baseUrl: "https://127.0.0.1:6443",
  token: vault.fromEnv("K8S_TOKEN"),
  // Disposable self-signed clusters only. Omit for verified production TLS.
  insecureSkipVerify: true,
};

k8s.namespace("app/namespace", {
  ...connection,
  name: "demo",
  manifest: { apiVersion: "v1", kind: "Namespace" },
});
k8s.configMap("app/config", {
  ...connection,
  dependsOn: ["app/namespace"],
  namespace: "demo",
  name: "settings",
  manifest: {
    apiVersion: "v1",
    kind: "ConfigMap",
    data: { mode: "demo" },
  },
});
```

## Resources

`{ns}` is the encoded namespace; paths below are collection paths.

| Function / resource type (`k8s.` prefix) | API collection |
| --- | --- |
| `namespace` | `/api/v1/namespaces` (cluster-scoped) |
| `configMap` | `/api/v1/namespaces/{ns}/configmaps` |
| `secret` | `/api/v1/namespaces/{ns}/secrets` |
| `deployment` | `/apis/apps/v1/namespaces/{ns}/deployments` |
| `service` | `/api/v1/namespaces/{ns}/services` |
| `statefulSet` | `/apis/apps/v1/namespaces/{ns}/statefulsets` |
| `daemonSet` | `/apis/apps/v1/namespaces/{ns}/daemonsets` |
| `job` | `/apis/batch/v1/namespaces/{ns}/jobs` |
| `cronJob` | `/apis/batch/v1/namespaces/{ns}/cronjobs` |
| `ingress` | `/apis/networking.k8s.io/v1/namespaces/{ns}/ingresses` |
| `persistentVolumeClaim` | `/api/v1/namespaces/{ns}/persistentvolumeclaims` |
| `serviceAccount` | `/api/v1/namespaces/{ns}/serviceaccounts` |
| `role` | `/apis/rbac.authorization.k8s.io/v1/namespaces/{ns}/roles` |
| `roleBinding` | `/apis/rbac.authorization.k8s.io/v1/namespaces/{ns}/rolebindings` |
| `clusterRole` | `/apis/rbac.authorization.k8s.io/v1/clusterroles` (cluster-scoped) |
| `clusterRoleBinding` | `/apis/rbac.authorization.k8s.io/v1/clusterrolebindings` (cluster-scoped) |
| `networkPolicy` | `/apis/networking.k8s.io/v1/namespaces/{ns}/networkpolicies` |
| `horizontalPodAutoscaler` | `/apis/autoscaling/v2/namespaces/{ns}/horizontalpodautoscalers` |
| `manifest` | Explicit `apiPath`, e.g. `/apis/example.org/v1/namespaces/demo/widgets` |

These are **19** resource types (not 17). Cluster-scoped wrappers ignore
`namespace`. `manifest` infers scope from its collection path; if `namespace` is
also supplied, it must agree. It accepts arbitrary installed APIs/CRD instances;
it does not discover plural names or install their CRDs automatically. A CRD
definition itself can be declared using the apiextensions collection path.
`apiPath` must be an absolute collection path without queries or traversal.
Changing the path, API version/kind, name, scope, or server replaces the resource.

## Lifecycle and concurrency

- Create uses POST; update uses full-object PUT, not server-side apply. Omitted
  desired fields are removed. API-assigned Service address/family fields are
  preserved when omitted. Kubernetes validation/immutability errors propagate;
  immutable workload templates, PVC identities and RBAC roleRefs may require
  explicit resource replacement rather than an in-place edit.
- Updates GET the current object and pass its fresh `resourceVersion` as an
  optimistic precondition. Deletes use the last observed version (refresh before
  retrying a conflict). Intervening writes fail with 409; there is no blind
  overwrite/retry. Deletes accept 404.
- Batch reads group by server, collection path, bearer handle and TLS mode. They
  follow encoded continuation tokens with the server's default page size, rejecting
  repeated tokens, more than 100 pages or more than 50,000 returned objects.
  A 404 collection or an absent item reports absence. API errors contain only HTTP status, never
  response bodies that could echo secrets.
- Non-Secret outputs retain the API object plus top-level `resourceVersion`.
  List items' omitted `apiVersion`/`kind` are normalized consistently with
  single-object responses. Drift ignores `status`, versions, managed fields,
  generation and creation timestamp, not desired spec/labels/annotations.
- Create/update/delete finish at API acceptance. They do not wait for rollout,
  PVC binding, finalizers, Job completion, or cascading garbage collection.
  Deleting a Namespace also destroys everything in it. Ingress, NetworkPolicy
  and HPA require their controllers/CNI/metrics infrastructure separately.

`insecureSkipVerify` defaults to false and disables certificate verification
only when explicitly enabled. Prefer trusted certificates in production; the
bearer credential is still sensitive even when its disk representation is sealed.
Redirects are never followed by the host HTTP client.

## Secret safety

Secret outputs are **strictly allowlisted** to `name`, `namespace`, `uid`,
`resourceVersion`, and sorted `keys` on create/read/update/batchRead. Neither raw
`data`/`stringData` nor annotations or unknown server fields enter outputs.
Secret drift uses key names and resourceVersion, detecting value changes without
persisting those values. Even generic `k8s.manifest` objects with `kind: "Secret"`
use this policy.

The engine persists inputs too: literal Secret `manifest.data` and
`manifest.stringData` strings are sealed with `realm.secret` before registration.
Existing SecretRefs are preserved and resolved only at the HTTP wire boundary.
The kubectl last-applied annotation is removed from inputs because it duplicates
the entire secret. Never put sensitive values in other metadata, ConfigMaps, or
arbitrary CRD fields: they are not automatically classified as secret. Old state
and backups containing raw values require separate remediation.

## Qualification

```sh
cargo test -p vrealm-js --test k8s_full_live_e2e -- --nocapture
```

Part A always runs: stateful authenticated loopback API, all 19 types, real
resourceVersion/404/409 semantics, paginated batch reads, no-op reapply, update,
drift refusal/autofix, destruction, and recursive plaintext state scans. Additional
tests validate the mock's refusal semantics and mixed-path generic Secret batches.

Part B creates a disposable privileged Docker `rancher/k3s:v1.32.3-k3s1` cluster
with a synthetic static bearer fixture and self-signed HTTPS. It exercises
Namespace, ConfigMap, Secret, ServiceAccount, Role, RoleBinding, Service and
Deployment through the same lifecycle against the real API. A Drop guard removes
the container and anonymous volumes on all exit paths. Docker/nested-kernel
startup limitations are explicitly printed as **Part B UNAVAILABLE**; after
readiness, provider failures fail the test rather than skip. Set
`VREALM_K8S_REQUIRE_LIVE=1` in a required live lane to make unavailability fail.
