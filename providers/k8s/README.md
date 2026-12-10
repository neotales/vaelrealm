# Kubernetes provider

Import `k8s` from `./providers/k8s/mod.ts`. Supply `baseUrl`, a SecretRef bearer
`token`, `name`, and a Kubernetes `manifest`. The namespace defaults to `default`.
`namespace` is cluster-scoped and ignores the namespace property. Its deletion
also deletes resources in that namespace. `insecureSkipVerify` is for testing only.

Updates and deletes use the refreshed `resourceVersion` as a precondition.
All reads (including batch reads) return the fresh version in outputs and etag.
ConfigMaps, Deployments, Services and Namespaces return the API object plus a
top-level resourceVersion.

Secret outputs are strictly limited to `name`, `namespace`, `uid`,
`resourceVersion`, and sorted `keys`. Neither values nor annotations (including
last-applied manifests) enter outputs. This applies to create/read/update/batchRead.
**Inputs are still persisted by the engine:** literal `manifest.data` and
`manifest.stringData` values are automatically sealed with `realm.secret` before
registration. Existing SecretRef handles are preserved, with HTTP substitution
only at the wire boundary. The kubectl last-applied annotation is dropped from
inputs too. Never put sensitive values in other annotations or metadata. Existing state
containing old raw outputs must be refreshed and its backups handled separately.

Experimental: not lifecycle-qualified against a live cluster.
