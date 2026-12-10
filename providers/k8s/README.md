# Kubernetes provider

**Experimental (Wave 2): not independently lifecycle-qualified.** Do not use
`k8s.secret` with sensitive data: full Secret objects can enter ordinary JSON state.

Import `k8s` from `./providers/k8s/mod.ts`. Supply `baseUrl`, a `SecretRef` bearer `token`, `name`, and a Kubernetes `manifest`. The namespace defaults to `default`. `insecureSkipVerify` disables TLS certificate verification and should only be used for testing. Updates and deletes use the observed resourceVersion as a precondition. Resource outputs include the full API object; Kubernetes Secret data therefore enters state and must be protected accordingly.
