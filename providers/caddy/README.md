# Caddy

Experimental; not live-service qualified. The Admin API defaults to
`http://127.0.0.1:2019`. `baseUrl` overrides it; optional bearer
`token: SecretRef` is useful behind an authenticating proxy (Caddy itself does
not provide bearer authentication). Never expose an unprotected admin endpoint.

```ts
import { caddy } from "./mod.ts";
caddy.server("proxy/server", {
  name: "portal",
  id: "portal-server",
  config: { listen: [":8080"], routes: [] },
});
```

`server` PUTs `/config/apps/http/servers/{name}`. `route` POST-appends to an
existing server routes array; `tlsPolicy` POST-appends to the existing
`/config/apps/tls/automation/policies` array (certificate automation, not
per-connection TLS policies). Initialize parent containers first. Resource `id`
is injected as `@id`. GET, PATCH, and DELETE use `/id/{id}` so array reordering
does not redirect writes. The client also supports POST/PUT at `/config/...`;
PATCH strictly replaces existing objects.

Each resource owns its whole object. Do not manage a server config's routes and
separate child routes simultaneously: the parent will observe drift/overwrite
children. IDs must be globally unique. Renaming IDs/parents replaces resources.
Outputs/observed inputs include config, so do not put plaintext credentials in
it. GET-only reads detect config drift; deletes tolerate 404. Requests are not
retried because array appends are not idempotent. Lost responses may require
reconciliation; concurrent external config edits are not coordinated with
If-Match. Each Admin mutation is atomic, not the entire apply operation.

Reference: https://caddyserver.com/docs/api
