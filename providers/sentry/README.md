# Sentry

Experimental REST `project` and `team` resources, exported individually and on
`sentry` from `mod.ts`. Not live-vendor qualified.

```ts
import type { SecretRef } from "vael:realm";
import { sentry } from "./mod.ts";

export function declareTeam(token: SecretRef, organization: string) {
  return sentry.team("team", {
    token, organization, slug: "engineering", name: "Engineering",
  });
}
```

`token` is a sealed Bearer token; optional `baseUrl` defaults to
`https://sentry.io/api/0`. Use project/team read/write/admin permissions and
organization/team creation permission appropriate to the resource.

Create POSTs to organization teams or team projects; reads GET the individual
team/project; updates PUT; destroy DELETEs. Organization/slug changes replace
resources; project team changes also replace the project. Membership is not
managed. Outputs allow only ID, slug, and name; no DSNs, keys, or arbitrary API
configuration. Names/platforms must be non-secret.

GET 404 means absent; DELETE 404 is accepted. Other HTTP failures raise
`SENTRY_HTTP` with status only. Requests are not automatically retried and there
is no rollback: failed creates may already exist. Destroying projects permanently
removes event data; deleting teams affects access.

Reference: [project creation](https://docs.sentry.io/api/projects/create-a-new-project/)
and [team creation](https://docs.sentry.io/api/teams/create-a-new-team/).
