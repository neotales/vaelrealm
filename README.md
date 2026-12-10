# Vaelrealm

Vaelrealm (`vrealm`) is a stateful infrastructure engine. It plans a resource graph, then stores each resource as canonical JSON with per-field encryption so unchanged secrets do not churn a git diff.

## Workspace

- `crates/vrealm-core` — resource IR, deterministic DAG planner, secret handles, telemetry hooks
- `crates/vrealm-state` — multi-provider DEK keyrings (age, password, AES-GCM, AWS/Azure/GCP KMS), immutable UUIDv7 state IDs, field AEAD, local filesystem backend, rebuildable SQLite index
- `crates/vrealm-js` — embedded QuickJS host modules (`vael:realm*`) and the two-phase engine
- [CLI](apps/vrealm/README.md) — commands, identity and exit codes
- [Providers](providers/README.md) — local TypeScript imports and qualification limits
- [Examples](examples/README.md) — fresh-scope local demo, setup and cleanup

## Providers

[Provider index](providers/README.md) · [Top providers catalog and roadmap](docs/top-providers.md)
· [Live Floci coverage](docs/floci-coverage.md)

- Cloud and virtualization: [AWS](providers/aws/README.md), [Azure](providers/azure/README.md), [GCP](providers/gcp/README.md), [Cloudflare](providers/cloudflare/README.md), [Proxmox](providers/proxmox/README.md), [Floci](providers/floci/README.md)
- Containers: [Docker](providers/docker/README.md), [Kubernetes](providers/k8s/README.md)
- Data and messaging: [Postgres](providers/postgres/README.md), [ClickHouse](providers/clickhouse/README.md), [RabbitMQ](providers/rabbitmq/README.md), [Supabase](providers/supabase/README.md)
- Source control: [GitHub](providers/github/README.md), [Azure DevOps](providers/azuredevops/README.md)
- Identity: [Authentik](providers/authentik/README.md), [ZITADEL](providers/zitadel/README.md)
- Networking: [Traefik](providers/traefik/README.md), [Caddy](providers/caddy/README.md), [CoreDNS](providers/coredns/README.md), [UniFi](providers/unifi/README.md)
- Observability: [Grafana](providers/grafana/README.md), [PagerDuty](providers/pagerduty/README.md)

Most providers remain experimental. Loopback contracts are not live-vendor
qualification; see the catalog and individual READMEs for coverage and limits.

## Build and test

```bash
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all -- --check
deno check $(find providers examples -name '*.ts' -type f | sort)
```

The default branch is `dev`. `unsafe_code` is forbidden workspace-wide.
