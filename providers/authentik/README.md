# Authentik

Experimental; not live-service qualified. Import `authentik` from `./mod.ts`.
Pass `baseUrl` (origin), `token: SecretRef`, and `properties` containing native
Authentik API fields. For example:

```ts
import { realm } from "vael:realm";
import { authentik } from "./mod.ts";
authentik.group("identity/team", {
  baseUrl: "https://identity.example.test",
  token: realm.secret("authentik/token"),
  properties: { name: "team", is_superuser: false },
});
```

`application` requires `name` and `slug`; `oauth2Provider` requires the
installation's authorization/invalidation flows and API-format redirect URIs.
Endpoints are `/api/v3/core/applications/`, `/api/v3/providers/oauth2/`, and
`/api/v3/core/groups/`. Create POSTs are not retried; updates PATCH the stored
identifier; reads are GET-only and check existence, not field drift. Outputs
contain only `id` (slug for applications, pk for providers/groups). Generated
client secrets are deliberately discarded. Do not place plaintext credentials in
properties. Changing the origin replaces the resource. Deletes tolerate 404;
other failures throw without echoing response bodies. Creation followed by a
lost response may need manual reconciliation.

Reference: https://docs.goauthentik.io/docs/developer-docs/api/
