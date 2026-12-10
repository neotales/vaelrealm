# Vaelguard

Experimental `vaelguard.vault` (`/api/v1/vaults`) and `vaelguard.policy`
(`/api/v1/policies`), exported from `mod.ts`. These manage vault configuration
and access policies, not secret entries.

Pass `{ baseUrl, token: SecretRef, properties: { ... } }`; `baseUrl` is the API
origin without `/api/v1`. Authentication is Bearer with host-resolved handles.
Properties use native API fields. Never put plaintext credentials or vault
contents in properties; use secret handles where supported by the host.

The adapter contract is POST collection returning `{ id: string }`, then
GET/PATCH/DELETE collection plus URL-encoded ID. Outputs contain only `{ id }`,
never vault contents or full responses. Reads use GET only and check existence,
not configuration drift. GET 404 means absent; DELETE 404 succeeds. Other errors
report status only. Changing `baseUrl` replaces resources.

Native payload schemas and POST/PATCH lifecycle support have not been verified
against a running Vaelguard service. Validate compatibility before use.
Immutable fields require explicit replacement. Automatic retries are disabled;
write failures can leave remote changes requiring reconciliation before
retrying.
