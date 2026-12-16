# Cloudflare provider

Import `cloudflare` from `./providers/cloudflare/mod.ts` locally or
`gh:vaelworks/vaelrealm@dev/providers/cloudflare/mod.ts` remotely. Each resource
takes a token and optionally a `baseUrl`; use a secret reference for the token.

## DNS pagination

DNS `batchRead` has a shared ceiling of 100 pages, 10,000 returned records, and
30 seconds across all credential/zone groups. Excessive or invalid advertised
page/record totals fail explicitly; there is no cap override. Split larger
topologies into separate operations rather than trusting unbounded remote totals.

## Workers and D1

`workerScript` takes `accountId`, `scriptName`, `script`. It uploads **legacy
service-worker syntax** (`addEventListener`) using PUT application/javascript to
`/accounts/{accountId}/workers/scripts/{scriptName}`. ES-module Workers, bindings
and multipart uploads are not supported; reads of module uploads fail explicitly.
Reads GET source for drift without storing it in outputs (inputs are still stored;
never embed secrets in code). Update overwrites code; delete removes the script.
Token needs Workers Scripts Read/Write permissions.

`d1Database` takes `accountId`, `name` and manages database existence at
`/accounts/{accountId}/d1/database`. It persists the returned uuid, reads and
deletes by uuid. Name changes replace. Schema migrations/queries are not managed.
Deletion destroys database contents. Token needs D1 Read/Write permissions.

## Local workerd

`workerdEmulator` uses `vael:realm/docker`, not the Cloudflare API. Required:
`name`, a caller-selected **pinned** `image` with `workerd` as its entrypoint,
and `configPath` readable by the Docker daemon. No image version is guessed.
It runs `serve /config/config.capnp` with the config file mounted read-only.
Defaults: host port 8787 → container port 8080. Your capnp config must listen on
`*:8080` (or your explicit `containerPort`) and serve a 2xx readiness path.
Mounting only the capnp file means scripts must be embedded or included in the
image; paths referenced relative to it must already exist inside the image.

Optional `port`, `containerPort`, Docker `host`, `readinessUrl`,
`readinessAttempts` (30), `readinessIntervalMs` (1000). Probes use GET, at most
2 seconds each. Default readiness URL is `http://127.0.0.1:{port}/`; override for
remote Docker hosts. Create pulls, creates, starts, then probes; failure removes
the new container. Read inspects running state and probes once, without mutation.
Delete stops and removes only the recorded container ID.

Docker's current port API cannot restrict bind addresses: published ports may
be reachable beyond loopback. Use host firewall rules or an isolated Docker host.
workerd is a runtime, **not** a Cloudflare control-plane emulator; it does not
serve the Workers/D1 management endpoints above. D1/KV bindings must be configured
in capnp; use the real Cloudflare API separately for deployed resources.
In-place edits to mounted config contents are not tracked; use a new configPath
or image to trigger replacement. Experimental: no live lifecycle qualification.
