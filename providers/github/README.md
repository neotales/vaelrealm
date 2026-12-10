# GitHub

Experimental GitHub REST resources: `repository` (organizations), `branchProtection`,
`actionsVariable` (repository scope), and `team`. Import from `./mod.ts`.
Provide `token: SecretRef`; `baseUrl` defaults to `https://api.github.com`.
Requests use GitHub's JSON accept header and API version `2022-11-28`.

```ts
import { realm } from "vael:realm";
import { github } from "./mod.ts";

github.repository("source", {
  token: realm.secret("github-token"),
  owner: "example-org",
  name: "service",
  private: true,
});
```

Read hooks only GET. State contains identity metadata, not API response bodies
(which can contain temporary clone tokens). Actions variables are **not secrets**.
Optional settings omitted by callers are left to API defaults. Identity changes
replace resources; repository deletion is permanent. POSTs are not automatically
retried; failed applies may leave remote resources requiring reconciliation.
No live-service lifecycle qualification has been performed.

Reference: <https://docs.github.com/en/rest>.
