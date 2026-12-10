# Vaelhoard

Experimental `vaelhoard.registry` (`/api/v1/registries`) and
`vaelhoard.retentionPolicy` (`/api/v1/retention-policies`), exported from
`mod.ts`. These manage configuration, not package/OCI artifact upload. A
retention policy may cause the remote service to delete artifacts; review its
native semantics.

Pass `{ baseUrl, token: SecretRef, properties: { ... } }`; `baseUrl` is the API
origin without `/api/v1`. Authentication is Bearer with host-resolved handles.
Properties use native API fields. Never supply plaintext upstream credentials;
use secret handles where supported by the host.

The adapter contract is POST collection returning `{ id: string }`, then
GET/PATCH/DELETE collection plus URL-encoded ID. Outputs contain only `{ id }`,
never registry credentials or full responses. Reads use GET only and check
existence, not configuration drift. GET 404 means absent; DELETE 404 succeeds.
Other errors report status only. Changing `baseUrl` replaces resources.

Native payload schemas and POST/PATCH lifecycle support have not been verified
against a running Vaelhoard service. Validate compatibility before use.
Immutable fields require explicit replacement. Automatic retries are disabled;
write failures can leave remote changes requiring reconciliation before
retrying.
