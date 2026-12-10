# ZITADEL

Experimental; not live-service qualified. Import `zitadel` from `./mod.ts`. All
resources take an instance `baseUrl` and bearer `token: SecretRef` (PAT).
Management calls optionally take `organizationId`, sent as `x-zitadel-orgid`.

```ts
import { realm } from "vael:realm";
import { zitadel } from "./mod.ts";
zitadel.project("identity/project", {
  baseUrl: "https://identity.example.test",
  token: realm.secret("zitadel/pat"),
  organizationId: "organization-id",
  name: "Portal",
});
```

Organizations create/update/delete through `/v2/organizations`; inspection uses
GET `/management/v1/orgs/me` scoped to the stored ID (v2 searches are POST, and
are deliberately not used during plan). The PAT must have access to the new
organization. `admins` accepts existing user IDs, not human-user passwords.
Projects use `/management/v1/projects`. OIDC applications use
`/management/v1/projects/{projectId}/apps/oidc` for creation and
`.../apps/{appId}` for GET/delete. `properties` contains API-native fields.
Application changes replace; reads check only existence. Organization/project
names support updates and drift detection. Only IDs and names are exported;
generated client secrets are discarded, so prefer public OIDC clients.

GET-only reads are plan-safe. Create POSTs are not retried; lost responses may
need manual reconciliation. Deletes tolerate 404. Organization/project deletion
cascades; no rollback spans multiple resources.

References: https://zitadel.com/docs/apis/resources/mgmt and
https://github.com/zitadel/zitadel/tree/main/proto/zitadel
