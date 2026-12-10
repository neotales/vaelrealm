# Providers

Each provider imports host capabilities from `vael:realm` modules. Use local
`.ts` imports, for example `import { cloudflare } from "./providers/cloudflare/mod.ts"`.
Remote distribution, transitive integrity and offline consumption are unverified;
the CLI does not configure remote fetching. A moving `dev` branch is not a pin.

Cloudflare and Proxmox have loopback protocol-mock lifecycle tests; Docker,
Postgres and Floci AWS have real Docker-backed tests. Wave 2 **k8s, rabbitmq,
clickhouse and aws are experimental**, not independently lifecycle-qualified.
In particular, POST-based reads in ClickHouse and AWS SQS/Secrets Manager are
blocked by plan's read-only HTTP policy; Kubernetes Secret outputs are not
Git-safe; RabbitMQ read projections may drift perpetually. Do not use these
modules with sensitive data or production services.

See each provider's README and the [runnable local example](../examples/README.md). The declarations
in `types/vael-realm.d.ts` describe host-provided interfaces for type checking.
Vault environment helpers are synchronous. `vault.getUri` requires a configured
driver, which the stock CLI cannot register. `telemetry.span` preserves a
synchronous callback's return value and awaits only asynchronous callbacks.
