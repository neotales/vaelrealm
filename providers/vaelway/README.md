# Vaelway (experimental)

Local import: `./providers/vaelway/mod.ts`. Targets Vaelway's evolving
`0.0.0-alpha.0` Admin HTTP API, not a generic tunnel API. Qualification:
stateful loopback contracts only; no live-server or production claim.

| Resource             | GET / PUT / DELETE            |
| -------------------- | ----------------------------- |
| `vaelway.service`    | `/api/v1/services/{name}`     |
| `vaelway.route`      | `/api/v1/routes/{name}`       |
| `vaelway.tcpService` | `/api/v1/tcp-services/{name}` |

```ts
import { vault } from "vael:realm/vault";
import { vaelway } from "./providers/vaelway/mod.ts";

const auth = {
  baseUrl: "http://127.0.0.1:9090",
  token: vault.fromEnv("VAELWAY_ADMIN_TOKEN"),
};
vaelway.service("edge.backend", {
  ...auth,
  name: "backend",
  config: { upstreams: [{ address: "127.0.0.1:8080" }] },
});
vaelway.route("edge.route", {
  ...auth,
  name: "backend",
  config: { service: "backend", paths: ["/{*rest}"] },
}, { dependsOn: ["edge.backend"], driftPolicy: "autofix" });
```

`baseUrl` is configurable; point directly at an enabled Admin listener over
loopback, a private network or an SSH tunnel. Bearer credentials **must** be
`SecretRef` handles. `timeoutMs` defaults to 30 seconds. Redirects and automatic
retries are disabled. Load performs no IO; reads are strictly GET, with ETag/304
support. Update reads a fresh ETag then sends conditional PUT; 412 fails closed
without retries. 404 means absent on read and success on delete. Other failures
include only status, never response bodies, URLs or credentials.

## Deliberately narrow ownership

`config` uses native snake_case fields. Exported interfaces enumerate the
supported basic forwarding subset; unknown fields (including nested upstream
fields) fail locally. Omitted supported fields receive explicit native defaults.
**PUT replaces the complete named object**: unsupported advanced policies are
reset to Vaelway defaults. Never adopt an existing advanced service or
authentication-protected route with this provider. Only supported fields are
projected into outputs and compared for drift; unsupported fields and unexpected
credential-bearing response fields are not persisted or monitored. Do not put
secrets in names, upstream addresses, matchers, or other configuration strings.

Listeners must already exist in file configuration. No listener creation, file
config, Admin auth, DNS credentials, global config, certificate issuance/import,
operational deployment stage/shift/promote/rollback, slots, health policies, or
route auth is managed. Those surfaces require dedicated semantics rather than
generic CRUD. Use one owner per service name: Docker discovery and another
deployment controller must not manage these same objects.

Default drift policy is `error`; choose `autofix` only for exclusively owned
objects. Name or API-target changes replace the object; other supported changes
update in place. Destroy deletes routes before services **only if** routes
declare `dependsOn` on their services. Vaelway refuses referenced-service
deletion with 409; this is a graph error, not a retryable race. TCP services
cannot bootstrap or delete listeners.

The loopback suite exercises each exported resource through plan, apply, no-op,
update, out-of-band drift repair and destroy, including GET-only plans, native
bodies, Bearer authentication, ETags, 412 refusal, 404 absence and secret-free
persisted state.
