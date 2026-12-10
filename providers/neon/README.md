# Neon

Experimental API v2 `project` and `branch` resources, exported individually and
on `neon` from `mod.ts`. Not live-vendor qualified.

```ts
import type { SecretRef } from "vael:realm";
import { neon } from "./mod.ts";

export function declareProject(token: SecretRef, region_id: string) {
  return neon.project("database", { token, name: "service", region_id });
}
```

`token` is a sealed Bearer token; optional `baseUrl` defaults to
`https://console.neon.tech/api/v2`. Use project administration rights. Personal
API keys may require an explicit `org_id`.

Resources use POST create, GET read, PATCH update, DELETE destroy. Project
region/organization/Postgres version changes replace it. Branch project/parent
changes replace it; name changes update in place. Omitted parent uses the
project's default branch; no compute endpoint is created for child branches.

Only ID/name are persisted in outputs. Creation responses' role passwords,
connection URIs, and endpoint details are discarded. Names must be non-secret.
Create/update returns after API acceptance, not operation/compute readiness;
callers must handle asynchronous readiness before connecting.

Read 404 means absent; DELETE 404 is accepted. Other failures raise `NEON_HTTP`
with status only. No automatic retries or rollback; a failed mutation may
already have taken effect. Destroy permanently deletes branch/project data.

Reference: [projects](https://api-docs.neon.tech/reference/createproject) and
[branches](https://api-docs.neon.tech/reference/createprojectbranch).
