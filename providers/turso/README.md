# Turso

Experimental Platform API v1 `database` and `group` resources, exported
individually and on `turso` from `mod.ts`. Not live-vendor qualified.

```ts
import type { SecretRef } from "vael:realm";
import { turso } from "./mod.ts";

export function declareGroup(token: SecretRef, organization: string, location: string) {
  return turso.group("group", { token, organization, name: "service", location });
}
```

`token` is a sealed Bearer Platform token, not a database JWT. Optional `baseUrl`
defaults to `https://api.turso.tech/v1`. Use organization administration rights;
additional groups can require a paid plan. Discover location keys from the vendor.

Both resources support POST create, GET read, DELETE destroy. **Every
configuration change is replacement-only**; there is no generic update endpoint.
Create the group before its databases. Database output projects `DbId`/`Name`
into `id`/`name`; group output projects `uuid`/`name`. Hosts and credentials are
not persisted. Database group and group primary location are observed for drift.

Names must be non-secret. No JWTs are generated. Read 404 means absent; DELETE
404 is accepted; other failures raise `TURSO_HTTP` with status only. No automatic
retries or rollback; a failed create may already exist. Destroy can permanently
delete databases and their data, including databases contained in a group.

Reference: [databases](https://docs.turso.tech/api-reference/databases/create)
and [groups](https://docs.turso.tech/api-reference/groups/create).
