# Vaelspire

Experimental `vaelspire.oidcClient` (`/api/v1/clients`) and `vaelspire.role`
(`/api/v1/roles`), exported from `mod.ts`.

Pass `{ baseUrl, token: SecretRef, properties: { ... } }`; `baseUrl` is the API
origin without `/api/v1`. Authentication is Bearer with host-resolved handles.
Use only nonsecret configuration or secret handles in API-native `properties`.
Never pass plaintext client secrets. Generated client secrets are discarded;
this provider does not deliver or rotate credentials.

The adapter contract is POST collection returning `{ id: string }`, then
GET/PATCH/DELETE collection plus URL-encoded ID. Outputs contain only `{ id }`,
never client secrets, tokens, or full responses. Reads use only GET and check
existence, not configuration drift. GET 404 means absent; DELETE 404 succeeds.
Other errors report status only. Changing `baseUrl` replaces resources.

The supplied endpoint contract is experimental: native payload schema and
POST/PATCH lifecycle support have not been verified against a running Vaelspire
service. Validate compatibility before use. Immutable fields require explicit
replacement. Automatic retries are disabled; write failures can leave remote
changes that require reconciliation before retrying.
