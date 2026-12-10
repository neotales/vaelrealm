# GitLab

Experimental REST API v4 `project` and `variable` resources, exported individually
and on `gitlab` from `mod.ts`. Not live-vendor qualified.

```ts
import type { SecretRef } from "vael:realm";
import { gitlab } from "./mod.ts";

export function declareProject(token: SecretRef) {
  return gitlab.project("source", {
    token, name: "service", path: "service", visibility: "private",
  });
}
```

`token` is sent as a `PRIVATE-TOKEN` secret header. Optional `baseUrl` defaults to
`https://gitlab.com/api/v4`; include the API prefix for self-managed deployments.
Use a token with API access and project creation/administration permissions.

- Projects support POST/GET/PUT/DELETE; namespace/path changes replace them.
  Deletion may be asynchronous or delayed by the server's retention policy.
- Variables require a `SecretRef` value, support POST/GET/PUT/DELETE, and select
  `environment_scope` (default `*`) for reads, updates and deletes. Changing the
  project/key/scope replaces the variable. Values are deliberately never observed:
  out-of-band value changes cannot be detected. Variable outputs contain only the key.
- Project outputs contain only ID/name. Runner tokens, variable values and arbitrary
  API response fields never enter outputs. Descriptions/names must be non-secret.
- All reads use GET; 404 means absent. Other HTTP failures raise `GITLAB_HTTP`
  with status only. Requests are not automatically retried; a failed create may
  already have taken effect. Destruction can permanently delete repository/data.

Reference: [projects](https://docs.gitlab.com/api/projects/) and
[project variables](https://docs.gitlab.com/api/project_level_variables/).
