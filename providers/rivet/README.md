# Rivet Engine

Experimental Rivet **2.3.31** control-plane provider: `rivet.namespace`,
`rivet.pool`, and `rivet.actor`. Stateful loopback contracts exercise all three;
no live service qualification is implied. There is no historical `runnerConfig`
compatibility layer.

## Verified API

Routes, methods, bodies, query parameters, defaults and Bearer authentication
were checked against Rivet revision
[`b5cd937ba9a45b0773345ccb88cb1865d6878c19`](https://github.com/rivet-dev/rivet/tree/b5cd937ba9a45b0773345ccb88cb1865d6878c19):

- [Engine OpenAPI 2.3.31](https://github.com/rivet-dev/rivet/blob/b5cd937ba9a45b0773345ccb88cb1865d6878c19/engine/artifacts/openapi.json)
  is authoritative for all three resources.
- [Generated namespace client](https://github.com/rivet-dev/rivet/blob/b5cd937ba9a45b0773345ccb88cb1865d6878c19/engine/sdks/typescript/api-full/src/api/resources/namespaces/client/Client.ts)
  independently confirms namespace routes and `Authorization: Bearer <token>`.
  That generated SDK does not expose actors; use OpenAPI, not invented SDK methods.

| Resource | Create/update | Read | Destroy |
| --- | --- | --- | --- |
| namespace | `POST /namespaces` with `{name}`; immutable | `GET /namespaces?name={name}` | `POST /namespaces/{name}/archive`, no body |
| pool | `PUT /pools/{pool}?namespace={namespace}` | `GET /pools/{pool}?namespace={namespace}` | `DELETE /pools/{pool}?namespace={namespace}` |
| actor | `POST /actors?namespace={namespace}`; immutable | `GET /actors/{actor_id}?namespace={namespace}` | `DELETE /actors/{actor_id}?namespace={namespace}` |

Path segments and query values are percent-encoded. Namespace lookup uses the
exact-name filter (zero or one result), not an invented GET-by-ID route.
An empty namespace list or pool/actor GET 404 means missing.
Every read is GET-only; the actor PUT get-or-create route is deliberately unused
because lookup can wake actors.

Pool PUT sends `drain_on_version_upgrade` (default false),
`actor_eviction_delay` and `actor_eviction_period` (seconds, default 0, 0–86400),
and `actor_eviction_rate` (finite positive number, default 1).
Metadata is intentionally unsupported: PUT resets omitted fields to API defaults,
including metadata. Do not share a managed pool's configuration with other writers.
Actor POST sends `name`, optional canonical slash-separated `key`, `pool`
(default `default`), and optional padded standard-base64 `input`.

## Usage

```ts
import { realm } from "vael:realm";
import { vault } from "vael:realm/vault";
import { rivet } from "./providers/rivet/mod.ts";

const auth = {
  token: vault.fromEnv("RIVET_TOKEN"),
  baseUrl: "http://127.0.0.1:6420",
};
rivet.namespace("namespace", { ...auth, name: "example" });
rivet.pool("pool", {
  ...auth, namespace: "example", name: "workers",
  actor_eviction_delay: 30, dependsOn: ["namespace"],
});
rivet.actor("actor", {
  ...auth, namespace: "example", name: "counter", key: "tenant/one",
  pool: "workers", input: realm.secret("e30="), dependsOn: ["pool"],
});
```

Use `dependsOn` to order namespace, pool and actor creation and reverse destruction.
These declarations do not infer dependencies from matching strings. The example
shows resource configuration, not node provisioning: connect compatible runtime
nodes separately. Pool destroy fails while nodes remain connected; disconnect
them first. Base URL defaults to `https://api.rivet.dev`; explicitly select a
local Engine URL for local testing. Use HTTPS for non-loopback deployments.
Namespace management requires an admin token.

## Lifecycle and secrets

- Namespace name and actor creation fields are immutable and force replacement.
  Pool tuning updates in place; namespace, pool name, or base URL changes replace.
- Namespace destruction **irreversibly archives storage and retires the name**.
  Completion means archive acceptance, not that all shutdown work has finished.
  Out-of-band `archiving`, `archived`, or `failed` status fails closed with
  `RIVET_NAMESPACE_RETIRED`; choose a fresh name rather than futile autofix.
  Replace with a fresh name using `OnDrift::Autofix` when acknowledging the
  out-of-band archive; archiving the old name again is idempotent.
  Namespace creation accepts the API response; it does not poll readiness.
- Pool tuning drift is repairable. Missing actors are recreated by autofix;
  recreation loses the destroyed actor's state. Actor input cannot be read back,
  so input-only remote drift is not detectable. Actor name/key/pool are observed.
- Outputs allow only namespace names/active flags, pool names/public tuning, and actor
  IDs/names/namespace/pool/keys (needed for drift comparison). Response bodies,
  metadata, tokens, and actor input never become outputs. Tokens must be `SecretRef`;
  sensitive actor input must also be `SecretRef`. Ordinary input strings are not
  automatically sealed. Public identity fields must not contain secrets.
- Requests are not automatically retried. A timeout can leave creation accepted
  remotely but absent from local state; inspect the remote before retrying.
  No automatic adoption or transactional rollback is promised.

```sh
TMPDIR="$PWD/target/tmp" cargo test -p vrealm-js --test rivet_provider_contract -- --nocapture
deno check $(find providers examples -name '*.ts' -type f | sort)
```
