# Azure / Floci-AZ

Import `azure` from `./providers/azure/mod.ts`. All resources take `accountName`,
`name`, optional `endpointUrl`, and an optional SecretRef `token` (Entra access
token, not an account key). No credential discovery or token refresh is performed.

The default endpoint is `http://127.0.0.1:4577`. A bare exact loopback origin gets
Floci's account route appended: `/{account}` for Blob, `/{account}-queue` for Queue,
`/{account}-keyvault` for Key Vault. Already-routed overrides are accepted only
when the path matches the account and service. Non-loopback origins must use HTTPS
and a token; their URL and TLS are never rewritten or relaxed. Production endpoints
are service-specific, e.g. `https://ACCOUNT.blob.core.windows.net`,
`https://ACCOUNT.queue.core.windows.net`, or `https://VAULT.vault.azure.net`.
The token must have the appropriate service audience and permissions.

- `blobContainer`: private container existence via PUT/GET/DELETE
  `/{name}?restype=container`; deletion removes contents.
- `storageQueue`: queue existence via PUT, GET metadata, DELETE; deletion removes messages.
- `keyVaultSecret`: PUT versions, GET latest, DELETE (soft-delete, no purge/recovery).
  Requires a SecretRef `value`; outputs allow only name/id/contentType. Remote
  value drift is intentionally not compared; values are never persisted in outputs.

```ts
import { azure } from "./providers/azure/mod.ts";
azure.blobContainer("dev.assets", { accountName: "devstoreaccount1", name: "assets" });
azure.storageQueue("dev.jobs", { accountName: "devstoreaccount1", name: "jobs" });
```

All reads use GET and work during plan/drift. Timeouts may leave changes remotely.
Experimental: no live Floci-AZ or production lifecycle qualification.
Routing reference: https://floci.io/floci-az/configuration/ports/
