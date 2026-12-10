# Azure AD / Microsoft Entra ID

Experimental Microsoft Graph v1.0 resources: `azuread.application`,
`azuread.group`, and `azuread.servicePrincipal`, exported from `mod.ts`.

Pass `{ token: SecretRef, properties: { ... } }`. `baseUrl` defaults to
`https://graph.microsoft.com/v1.0`; overrides must include the API version.
Supply a host-resolved Bearer token with appropriate Graph permissions.

```ts
import { realm } from "vael:realm";
import { azuread } from "./mod.ts";

azuread.application("identity.portal", {
  token: realm.secret("env:GRAPH_TOKEN"),
  properties: { displayName: "Portal" },
});
```

Applications require `displayName`; groups require `displayName`, `mailEnabled`,
`mailNickname`, and `securityEnabled`; service principals require `appId`.
Properties are native Graph JSON. Use secret handles for sensitive inputs, never
plaintext. Secret-bearing write bodies depend on host support for those handles.
Credential creation/rotation actions and membership management are not exposed.

CRUD uses POST collection, GET/PATCH/DELETE object ID. Only `{ id }` is
persisted as outputs, including after reads and updates: credential responses
are discarded. Reads only check existence, not configuration drift. GET 404
means absent; DELETE 404 is successful. Other failures expose only status, not
response bodies. Changing `baseUrl` replaces resources. PATCH cannot necessarily
change all native fields; immutable properties require explicit replacement.
Retries are disabled; failed writes can leave remote changes and must be
reconciled before retrying.

The wire methods follow the official Microsoft Graph v1.0 application, group and
servicePrincipal create/get/update/delete API references at Microsoft Learn.
Live Graph permissions and lifecycle behavior have not been qualified.
