# Vaelflow

Experimental `vaelflow.pipeline` (`/api/v1/pipelines`) and
`vaelflow.runnerGroup` (`/api/v1/runner-groups`), exported from `mod.ts`. These
configure resources; they do not start runs or enroll runners.

Pass `{ baseUrl, token: SecretRef, properties: { ... } }`; `baseUrl` is the API
origin without `/api/v1`. Authentication is Bearer with host-resolved handles.
Properties use native API fields. Never embed plaintext credentials in pipeline
definitions or properties; use host-supported secret handles instead.

The adapter contract is POST collection returning `{ id: string }`, then
GET/PATCH/DELETE collection plus URL-encoded ID. Outputs contain only `{ id }`,
never registration tokens or full responses. Reads use GET only and check
existence, not configuration drift. GET 404 means absent; DELETE 404 succeeds.
Other errors report status only. Changing `baseUrl` replaces resources.

Native payload schemas and POST/PATCH lifecycle support have not been verified
against a running Vaelflow service. Validate compatibility before use. Immutable
fields require explicit replacement. Automatic retries are disabled; write
failures can leave remote changes requiring reconciliation before retrying.
