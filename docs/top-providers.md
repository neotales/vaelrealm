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

## Cloud & Virtualization

| Provider     | Transport                               | Auth                                                                     | Local Emulator / Test Strategy                                            | Priority Tier | Current Status                                            |
|--------------|-----------------------------------------|--------------------------------------------------------------------------|---------------------------------------------------------------------------|---------------|-----------------------------------------------------------|
| `aws`        | `vael:realm/http`                       | Synthetic SigV4 routing only; loopback Floci, no real AWS authentication | Floci AWS; standalone provider needs lifecycle qualification              | P0            | Experimental In-Repo                                      |
| `azure`      | `vael:realm/http`                       | OAuth2 bearer; optional for loopback                                     | Blob container loopback contract; Floci-AZ/live service unqualified       | P1            | Experimental In-Repo                                      |
| `gcp`        | `vael:realm/http`                       | OAuth2 bearer; optional for loopback                                     | Storage bucket loopback contract; Floci-GCP/live service unqualified      | P1            | Experimental In-Repo                                      |
| `cloudflare` | `vael:realm/http`                       | Bearer                                                                   | DNS/KV/R2 milestone mocks; Worker script/D1 loopback contracts            | P0            | Verified M1 for DNS/KV/R2; Worker/D1 experimental         |
| `proxmox`    | `vael:realm/http`                       | PVEAPIToken                                                              | Loopback protocol/lifecycle mocks                                         | P0            | Verified M1                                               |
| `floci`      | `vael:realm/docker` + `vael:realm/http` | Docker daemon access; local emulator                                     | Real Docker-backed AWS emulator lifecycle; Azure/GCP variants unqualified | P0            | Verified M1 for AWS emulator; other variants experimental |

## Containers & K8s

| Provider | Transport           | Auth                 | Local Emulator / Test Strategy                                           | Priority Tier | Current Status       |
|----------|---------------------|----------------------|--------------------------------------------------------------------------|---------------|----------------------|
| `docker` | `vael:realm/docker` | Docker daemon access | Real Docker daemon lifecycle                                             | P0            | Verified M1          |
| `k8s`    | `vael:realm/http`   | Bearer               | Namespace/Secret loopback contracts; local cluster qualification pending | P1            | Experimental In-Repo |

## Databases & Messaging

| Provider             | Transport         | Auth             | Local Emulator / Test Strategy                                                       | Priority Tier | Current Status       |
|----------------------|-------------------|------------------|--------------------------------------------------------------------------------------|---------------|----------------------|
| `postgres`           | `vael:realm/sql`  | SQL              | Real Docker-backed PostgreSQL lifecycle                                              | P0            | Verified M1          |
| `clickhouse`         | `vael:realm/http` | User/key headers | Database loopback contract; GET SELECT reads, POST DDL; Docker qualification pending | P1            | Experimental In-Repo |
| `sql server` (MSSQL) | `vael:realm/sql`  | SQL              | Docker container; host SQL support also required                                     | P1            | Planned              |
| `rabbitmq`           | `vael:realm/http` | Basic            | Docker container; stable read projection required                                    | P1            | Experimental In-Repo |
| `planetscale`        | `vael:realm/http` | OAuth2           | Loopback mock; external live service                                                 | P2            | Planned              |
| `neon`               | `vael:realm/http` | Bearer           | Loopback mock; external live service                                                 | P1            | Planned              |
| `turso`              | `vael:realm/http` | Bearer           | Loopback mock; external live service                                                 | P2            | Planned              |
| `supabase`           | `vael:realm/http` | Bearer           | Management project loopback contract; local stack when available                     | P1            | Experimental In-Repo |

## Source Control & CI/CD

| Provider               | Transport                    | Auth      | Local Emulator / Test Strategy                                                | Priority Tier | Current Status       |
|------------------------|------------------------------|-----------|-------------------------------------------------------------------------------|---------------|----------------------|
| `github`               | `vael:realm/http`            | Bearer    | Organization repository loopback contract; disposable live repository pending | P0            | Experimental In-Repo |
| `gitlab`               | `vael:realm/http`            | OAuth2    | Loopback mock; optional local GitLab                                          | P1            | Planned              |
| `azuredevops`          | `vael:realm/http`            | Basic/PAT | Repository loopback contract; disposable live organization pending            | P2            | Experimental In-Repo |
| `runner` (local + SSH) | Proposed `vael:realm/runner` | SSH       | Local process runner and loopback SSH server                                  | P0            | Planned              |

## Identity & Access

| Provider                        | Transport         | Auth       | Local Emulator / Test Strategy                        | Priority Tier | Current Status       |
|---------------------------------|-------------------|------------|-------------------------------------------------------|---------------|----------------------|
| `azure ad` (Microsoft Entra ID) | `vael:realm/http` | OAuth2     | Loopback mock; integration test tenant                | P1            | Planned              |
| `authentik`                     | `vael:realm/http` | Bearer     | Group loopback contract; Docker integration pending   | P1            | Experimental In-Repo |
| `zitadel`                       | `vael:realm/http` | Bearer/PAT | Project loopback contract; Docker integration pending | P2            | Experimental In-Repo |

## Networking & Edge/Reverse Proxy

| Provider                 | Transport         | Auth                                   | Local Emulator / Test Strategy                                                       | Priority Tier | Current Status       |
|--------------------------|-------------------|----------------------------------------|--------------------------------------------------------------------------------------|---------------|----------------------|
| `tailscale`              | `vael:realm/http` | Bearer                                 | Loopback mock; disposable tailnet                                                    | P1            | Planned              |
| `unifi` (Ubiquiti UniFi) | `vael:realm/http` | API-key header                         | Legacy controller network loopback contract; isolated controller pending             | P2            | Experimental In-Repo |
| `traefik`                | `vael:realm/http` | Optional bearer to config backend      | Writable HTTP config-store loopback contract; etcd bridge/Docker integration pending | P1            | Experimental In-Repo |
| `caddy`                  | `vael:realm/http` | Optional bearer to protected Admin API | Admin server loopback contract; Docker integration pending                           | P2            | Experimental In-Repo |
| `coredns`                | `vael:realm/http` | Optional bearer to etcd bridge         | SkyDNS record loopback contract; etcd v2-to-v3 bridge/DNS integration pending        | P2            | Experimental In-Repo |

## Observability & Incident Response

| Provider    | Transport         | Auth                       | Local Emulator / Test Strategy                              | Priority Tier | Current Status       |
|-------------|-------------------|----------------------------|-------------------------------------------------------------|---------------|----------------------|
| `sentry`    | `vael:realm/http` | Bearer                     | Loopback mock; disposable project                           | P1            | Planned              |
| `datadog`   | `vael:realm/http` | API/application keys       | Loopback mock; disposable account                           | P2            | Planned              |
| `grafana`   | `vael:realm/http` | Bearer                     | Folder loopback contract; Docker integration pending        | P1            | Experimental In-Repo |
| `pagerduty` | `vael:realm/http` | Token authorization header | Service loopback contract; integration test service pending | P2            | Experimental In-Repo |

## SaaS Productivity

| Provider                         | Transport         | Auth   | Local Emulator / Test Strategy         | Priority Tier | Current Status |
|----------------------------------|-------------------|--------|----------------------------------------|---------------|----------------|
| `office 365` (Microsoft 365)     | `vael:realm/http` | OAuth2 | Loopback mock; integration test tenant | P2            | Planned        |
| `google apps` (Google Workspace) | `vael:realm/http` | OAuth2 | Loopback mock; integration test domain | P2            | Planned        |

## Neotales Suite

| Provider                                               | Transport         | Auth   | Local Emulator / Test Strategy                       | Priority Tier | Current Status |
|--------------------------------------------------------|-------------------|--------|------------------------------------------------------|---------------|----------------|
| `vaelspire` (OIDC/IdP, RBAC, clients, scopes)          | `vael:realm/http` | OAuth2 | Loopback mock; local suite deployment when available | P0            | Planned        |
| `vaelguard` (vaults, policies, dynamic secrets)        | `vael:realm/http` | Bearer | Loopback mock; local suite deployment when available | P0            | Planned        |
| `vaelflow` (pipelines, runners, schedules, secrets)    | `vael:realm/http` | OAuth2 | Loopback mock; local suite deployment when available | P1            | Planned        |
| `vaelhoard` (registries, packages, retention policies) | `vael:realm/http` | Bearer | Loopback mock; local suite deployment when available | P1            | Planned        |

## Cross-cutting test and status notes

- Keep mocks loopback-bound and assert exact methods, paths, authentication,
  request bodies, remote state, and persisted state. Mock success does not qualify
  a vendor's live API.
- The fast `wave2_providers_contract` suite runs representative resources through
  plan, apply, strict no-op plan/apply, clean and missing-resource drift, and
  destroy. It checks wire requests and absence of fixture secrets in state/cache.
  It covers neither every resource nor every update/failure path.
- Kubernetes Secret values in `data`/`stringData` are sealed automatically;
  outputs allow only identity/version/key names. Last-applied annotations are
  dropped. Other metadata must not contain secrets; historic leaked state/backups
  require separate handling.
- ClickHouse SELECT reads use GET and obey plan's read-only guard; existence
  reads do not detect definition drift. AWS POST-only JSON-RPC reads still fail
  under that guard. RabbitMQ read projections may produce perpetual drift.
- Existing milestone evidence is real Docker-backed Docker/Postgres/Floci AWS
  tests and Cloudflare/Proxmox loopback mocks. Standalone `aws` is not the
  Docker-backed `floci.aws` emulator resource.
- This public roadmap is not a support matrix or a credential-handling
  specification. Confirm vendor details, permissions, destructive behavior, and
  the individual provider README before using a resource.
