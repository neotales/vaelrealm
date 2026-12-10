# Traefik

Experimental; not live-service qualified. Traefik's `/api/http/...` dashboard
API is **read-only**. `inspect(baseUrl, "routers", "portal@http", token?)` uses
GET; resource mutations never target that API.

```ts
import { traefik } from "./mod.ts";
traefik.router("proxy/portal", {
  backend: { type: "http", url: "https://config.example.test/dynamic" },
  name: "portal",
  config: { rule: "Host(`portal.example.test`)", service: "portal" },
});
```

Two writable backend contracts are supported, using only host HTTP capabilities:

- `type: "http"`: a separately provisioned JSON document store. GET `url` must
  return native Traefik dynamic config; PUT `url` replaces that document. Point
  Traefik's HTTP provider at the store's GET endpoint. The provider merges only
  `http.routers[name]`, `http.services[name]`, or `http.middlewares[name]`,
  preserving other sections. Traefik does NOT itself supply this writable store.
  Missing documents (404) are initialized. Serialize writers: read-modify-write
  does not provide cross-client transactions or conditional writes.
- `type: "kv"`: `url` exposes the etcd v2-compatible `/v2/keys` protocol, with
  optional `prefix` (default `/traefik`). Native config is flattened into
  lowercase leaf keys, including array indexes, under
  `/traefik/http/{routers|services|middlewares}/{name}`. GET recursively returns
  `{"node":{"nodes":[{"key":"...","value":"..."}]}}`; PUT accepts form
  `value=...`; DELETE with `recursive=true` removes the owned subtree. **Current
  Traefik uses etcd v3. A v2-protocol-to-v3-keyspace bridge is required, not a
  legacy v2 store (these keyspaces are separate).** No bridge is shipped.
  Updating deletes stale leaves then writes replacements; failure can leave
  partial config and briefly remove routing. Do not use for zero-gap updates.

Both backends accept `token: SecretRef`. Reads are GET-only, including during
plan, and detect config drift. KV comparisons canonicalize native scalar types
and key casing. Config is persisted as outputs; do not put plaintext passwords
or tokens in it. Backend/name changes replace; deletion removes only the owned
object/subtree. The backend and runtime may disagree until Traefik refreshes.

Reference:
https://doc.traefik.io/traefik/reference/install-configuration/providers/others/http/
and https://etcd.io/docs/v2.3/api/
