# Azure DevOps

Experimental `project`, `repository`, and `variableGroup` declarations from `./mod.ts`.
Supply `organization` and `pat: SecretRef` (Basic auth, empty username).
`baseUrl` overrides `https://dev.azure.com/{organization}`; every request uses
`api-version=7.1`. Read hooks only GET.

```ts
import { realm } from "vael:realm";
import { azuredevops } from "./mod.ts";

azuredevops.repository("source", {
  organization: "example-org",
  pat: realm.secret("azure-pat"),
  projectId: "project-guid",
  name: "service",
});
```

Project operations are asynchronous, polled using at most 60 GET requests.
Polling failure can leave remote changes: reconcile before retrying. Repository
default branches must already exist; this module does not initialize Git content.
Variable groups accept only secret handles and mark every variable secret.
Their values are write-only: remote value drift is not observable.
State persists identifiers and names only. Destroy is destructive.
No automatic mutation retries or live-service lifecycle qualification.

Reference: <https://learn.microsoft.com/en-us/rest/api/azure/devops/>.
