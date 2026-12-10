# PlanetScale

Experimental API v1 `database` and `branch` resources, exported individually and
on `planetscale` from `mod.ts`. Not live-vendor qualified.

```ts
import type { SecretRef } from "vael:realm";
import { planetscale } from "./mod.ts";

export function declareDatabase(
  token: SecretRef, organization: string, region: string, cluster_size: string,
) {
  return planetscale.database("database", {
    token, organization, name: "service", region, cluster_size,
  });
}
```

`token` seals the **complete Authorization header value**: `Bearer <token>` for
current/OAuth tokens, or `<id>:<token>` for legacy service tokens. Do not
concatenate `SecretRef` handles in TypeScript. Optional `baseUrl` defaults to
`https://api.planetscale.com/v1`. Grant database/branch create, read, and delete
permissions. Discover valid region/cluster-size values before applying.

Both resources use POST create, GET read, DELETE destroy. **All configuration
changes replace resources**; resizing, protection, promotion, backups and schema
deployment are not managed. Observe database name/region/kind and branch name
only; creation-only size/parent settings are not drift checked.

Creation completes at API acceptance, not readiness. Wait until the database is
ready before declaring dependent branches, and for branch readiness before
connecting. Postgres branches start empty without a backup; this module does not
restore backups. No database passwords are generated or exposed.

Only ID/name enter outputs. Names must be non-secret. Read 404 means absent;
DELETE 404 is accepted; other failures raise `PLANETSCALE_HTTP` with status only.
No automatic retries or rollback; failed creates may already exist. Destroy
permanently deletes data and respects vendor deletion protections.

Reference: [database creation](https://planetscale.com/docs/api/reference/create_database)
and [branch creation](https://planetscale.com/docs/api/reference/create_branch).
