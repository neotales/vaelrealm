# Top Providers Catalog

This is a prioritization catalog, not a claim of vendor qualification. **Verified M1**
means the milestone suite has a working local lifecycle path, not live-vendor
verification. **Experimental In-Repo** means a provider exists but remains
unqualified or has known gaps. **Planned** means a roadmap target, not an
implemented provider.

Transport names identify the Vaelrealm host capability. Authentication describes
the provider-side mechanism, not a credential-storage recommendation. Priority is
roadmap order: P0 foundational/current milestone, P1 next useful integrations, P2
broader or specialized coverage. See the [provider index](../providers/README.md)
for imports, resources, and qualification limits.

All 39 in-repo providers are listed below. Roadmap-only targets are explicitly
marked Planned; loopback contracts do not promote experimental providers to M1.

## Cloud & Virtualization

| Provider     | Transport                               | Auth                                                                     | Local Emulator / Test Strategy                                                                | Priority Tier | Current Status                                            |
|--------------|-----------------------------------------|--------------------------------------------------------------------------|-----------------------------------------------------------------------------------------------|---------------|-----------------------------------------------------------|
| `aws`        | `vael:realm/http`                       | Synthetic SigV4 routing only; loopback Floci, no real AWS authentication | [28 resources live-tested](floci-coverage.md)                                                 | P0            | Narrow Floci-Qualified Surface                            |
| `azure`      | `vael:realm/http`                       | OAuth2 bearer; optional for loopback                                     | [17 resources live-tested on Floci-AZ 0.18.0](floci-coverage.md); no live Azure qualification | P1            | Narrow Floci-Qualified Surface                            |
| `gcp`        | `vael:realm/http`                       | OAuth2 bearer; optional for loopback                                     | [16 of 19 resources live-tested on Floci-GCP](floci-coverage.md); no live GCP qualification   | P1            | Narrow Floci-Qualified Surface                            |
| `cloudflare` | `vael:realm/http`                       | Bearer                                                                   | DNS/KV/R2 milestone mocks; Worker script/D1 loopback contracts                                | P0            | Verified M1 for DNS/KV/R2; Worker/D1 experimental         |
| `proxmox`    | `vael:realm/http`                       | PVEAPIToken                                                              | Loopback protocol/lifecycle mocks                                                             | P0            | Verified M1                                               |
| `floci`      | `vael:realm/docker` + `vael:realm/http` | Docker daemon access; local emulator                                     | Real Docker-backed AWS emulator lifecycle; Azure/GCP variants unqualified                     | P0            | Verified M1 for AWS emulator; other variants experimental |

## Containers & K8s

| Provider | Transport           | Auth                                       | Local Emulator / Test Strategy                                                                  | Priority Tier | Current Status       |
|----------|---------------------|--------------------------------------------|-------------------------------------------------------------------------------------------------|---------------|----------------------|
| `docker` | `vael:realm/docker` | Docker daemon access                       | Real Docker daemon lifecycle                                                                    | P0            | Verified M1          |
| `k8s`    | `vael:realm/http`   | Bearer                                     | Namespace/Secret loopback contracts; local cluster qualification pending                        | P1            | Experimental In-Repo |
| `rivet`  | `vael:realm/http`   | Bearer (`SecretRef`); admin for namespaces | Engine 2.3.31 namespace/pool/actor stateful loopback lifecycle contracts; no live qualification | P1            | Experimental In-Repo |

## Databases & Messaging

| Provider             | Transport         | Auth                                                     | Local Emulator / Test Strategy                                                       | Priority Tier | Current Status       |
|----------------------|-------------------|----------------------------------------------------------|--------------------------------------------------------------------------------------|---------------|----------------------|
| `postgres`           | `vael:realm/sql`  | SQL                                                      | Real Docker-backed PostgreSQL lifecycle                                              | P0            | Verified M1          |
| `clickhouse`         | `vael:realm/http` | User/key headers                                         | Database loopback contract; GET SELECT reads, POST DDL; Docker qualification pending | P1            | Experimental In-Repo |
| `mssql` (SQL Server) | `vael:realm/sql`  | SQL credentials                                          | Host SQL transport implemented; live SQL Server qualification pending                | P1            | Experimental In-Repo |
| `rabbitmq`           | `vael:realm/http` | Basic                                                    | Docker container; stable read projection required                                    | P1            | Experimental In-Repo |
| `planetscale`        | `vael:realm/http` | Complete Authorization value (Bearer or legacy id:token) | Database loopback contract; live service unqualified                                 | P2            | Experimental In-Repo |
| `neon`               | `vael:realm/http` | Bearer                                                   | Project loopback contract; live service unqualified                                  | P1            | Experimental In-Repo |
| `turso`              | `vael:realm/http` | Bearer                                                   | Database loopback contract; live service unqualified                                 | P2            | Experimental In-Repo |
| `influxdb`           | `vael:realm/http` | Token authorization header                               | Bucket loopback contract; InfluxDB OSS v2 integration pending                        | P1            | Experimental In-Repo |
| `supabase`           | `vael:realm/http` | Bearer                                                   | Management project loopback contract; local stack when available                     | P1            | Experimental In-Repo |

## Source Control & CI/CD

| Provider               | Transport           | Auth                                  | Local Emulator / Test Strategy                                                | Priority Tier | Current Status       |
|------------------------|---------------------|---------------------------------------|-------------------------------------------------------------------------------|---------------|----------------------|
| `github`               | `vael:realm/http`   | Bearer                                | Organization repository loopback contract; disposable live repository pending | P0            | Experimental In-Repo |
| `gitlab`               | `vael:realm/http`   | PRIVATE-TOKEN header                  | Project loopback contract; local/live GitLab unqualified                      | P1            | Experimental In-Repo |
| `azuredevops`          | `vael:realm/http`   | Basic/PAT                             | Repository loopback contract; disposable live organization pending            | P2            | Experimental In-Repo |
| `runner` (local + SSH) | `vael:realm/runner` | Local process access; SSH credentials | Local process and SSH host tests; remote lifecycle qualification pending      | P0            | Experimental In-Repo |

## Identity & Access

| Provider                       | Transport         | Auth          | Local Emulator / Test Strategy                        | Priority Tier | Current Status       |
|--------------------------------|-------------------|---------------|-------------------------------------------------------|---------------|----------------------|
| `azuread` (Microsoft Entra ID) | `vael:realm/http` | OAuth2 bearer | Group loopback contract; live tenant unqualified      | P1            | Experimental In-Repo |
| `authentik`                    | `vael:realm/http` | Bearer        | Group loopback contract; Docker integration pending   | P1            | Experimental In-Repo |
| `zitadel`                      | `vael:realm/http` | Bearer/PAT    | Project loopback contract; Docker integration pending | P2            | Experimental In-Repo |

## Networking & Edge/Reverse Proxy

| Provider                 | Transport         | Auth                                   | Local Emulator / Test Strategy                                                       | Priority Tier | Current Status       |
|--------------------------|-------------------|----------------------------------------|--------------------------------------------------------------------------------------|---------------|----------------------|
| `tailscale`              | `vael:realm/http` | Bearer                                 | DNS nameservers loopback contract; live tailnet unqualified                          | P1            | Experimental In-Repo |
| `unifi` (Ubiquiti UniFi) | `vael:realm/http` | API-key header                         | Legacy controller network loopback contract; isolated controller pending             | P2            | Experimental In-Repo |
| `traefik`                | `vael:realm/http` | Optional bearer to config backend      | Writable HTTP config-store loopback contract; etcd bridge/Docker integration pending | P1            | Experimental In-Repo |
| `caddy`                  | `vael:realm/http` | Optional bearer to protected Admin API | Admin server loopback contract; Docker integration pending                           | P2            | Experimental In-Repo |
| `coredns`                | `vael:realm/http` | Optional bearer to etcd bridge         | SkyDNS record loopback contract; etcd v2-to-v3 bridge/DNS integration pending        | P2            | Experimental In-Repo |

## Observability & Incident Response

| Provider    | Transport         | Auth                                    | Local Emulator / Test Strategy                              | Priority Tier | Current Status       |
|-------------|-------------------|-----------------------------------------|-------------------------------------------------------------|---------------|----------------------|
| `sentry`    | `vael:realm/http` | Bearer                                  | Project loopback contract; live project unqualified         | P1            | Experimental In-Repo |
| `datadog`   | `vael:realm/http` | DD-API-KEY / DD-APPLICATION-KEY headers | Monitor loopback contract; live account unqualified         | P2            | Experimental In-Repo |
| `grafana`   | `vael:realm/http` | Bearer                                  | Folder loopback contract; Docker integration pending        | P1            | Experimental In-Repo |
| `pagerduty` | `vael:realm/http` | Token authorization header              | Service loopback contract; integration test service pending | P2            | Experimental In-Repo |

## SaaS Productivity

| Provider                         | Transport         | Auth   | Local Emulator / Test Strategy         | Priority Tier | Current Status |
|----------------------------------|-------------------|--------|----------------------------------------|---------------|----------------|
| `office 365` (Microsoft 365)     | `vael:realm/http` | OAuth2 | Loopback mock; integration test tenant | P2            | Planned        |
| `google apps` (Google Workspace) | `vael:realm/http` | OAuth2 | Loopback mock; integration test domain | P2            | Planned        |

## Neotales Suite

| Provider                                | Transport         | Auth                 | Local Emulator / Test Strategy                                                                    | Priority Tier | Current Status       |
|-----------------------------------------|-------------------|----------------------|---------------------------------------------------------------------------------------------------|---------------|----------------------|
| `vaelspire` (oidcClient, role)          | `vael:realm/http` | Bearer               | OIDC client loopback contract; suite API unverified                                               | P0            | Experimental In-Repo |
| `vaelguard` (vault, policy)             | `vael:realm/http` | Bearer               | Vault metadata loopback contract; suite API unverified                                            | P0            | Experimental In-Repo |
| `vaelflow` (pipeline, runnerGroup)      | `vael:realm/http` | Bearer               | Pipeline loopback contract; suite API unverified                                                  | P1            | Experimental In-Repo |
| `vaelhoard` (registry, retentionPolicy) | `vael:realm/http` | Bearer               | Registry loopback contract; suite API unverified                                                  | P1            | Experimental In-Repo |
| `vaelway` (service, route, tcpService)  | `vael:realm/http` | Bearer (`SecretRef`) | Stateful loopback lifecycle/ETag contracts; 0.0.0-alpha.0 Admin API, no live-server qualification | P1            | Experimental In-Repo |

## Cross-cutting test and status notes

- Keep mocks loopback-bound and assert exact methods, paths, authentication,
  request bodies, remote state, and persisted state. Mock success does not qualify
  a vendor's live API.
- The fast `wave2_providers_contract` and `wave3_providers_contract` suites run representative resources through
  plan, apply, strict no-op plan/apply, clean and missing-resource drift, and
  destroy. It checks wire requests and absence of fixture secrets in state/cache.
  It covers neither every resource nor every update/failure path.
- Wave 3 verifies all 13 newly added HTTP providers, including Tailscale's
  POST-to-clear destroy behavior. Azure AD and suite providers check existence
  only; no configuration-drift detection or live suite API compatibility is
  implied. Provider responses are projected to metadata, not stored wholesale.
- Kubernetes Secret values in `data`/`stringData` are sealed automatically;
  outputs allow only identity/version/key names. Last-applied annotations are
  dropped. Other metadata must not contain secrets; historic leaked state/backups
  require separate handling.
- ClickHouse SELECT reads use GET and obey plan's read-only guard; existence
  reads do not detect definition drift. AWS JSON-RPC reads require explicit
  `awsReadOnly` plus a host-validated read-only `X-Amz-Target`. Generic POST and
  mutating targets remain denied. RabbitMQ read projections may produce perpetual drift.
- Existing milestone evidence is real Docker-backed Docker/Postgres/Floci AWS
  tests and Cloudflare/Proxmox loopback mocks. Standalone `aws` is not the
  Docker-backed `floci.aws` emulator resource.
- Rivet targets current Engine 2.3.31 pools, not historical runner configs.
  Namespace archive is irreversible and fails closed on out-of-band archival;
  pool tuning drift and missing actors support autofix. Actor input is write-only.
- This public roadmap is not a support matrix or a credential-handling
  specification. Confirm vendor details, permissions, destructive behavior, and
  the individual provider README before using a resource.
