# Providers

Each provider imports host capabilities from `vael:realm` modules. Use local
`.ts` imports, for example `import { cloudflare } from "./providers/cloudflare/mod.ts"`.
Remote distribution, transitive integrity and offline consumption are unverified;
the CLI does not configure remote fetching. A moving `dev` branch is not a pin.

See the [top providers catalog](../docs/top-providers.md) for priorities, planned
integrations, authentication and test strategies. All 39 implemented modules
(including the SQL Server and runner providers):

| Provider                             | Resource surface                                                                                                                              |
|--------------------------------------|-----------------------------------------------------------------------------------------------------------------------------------------------|
| [authentik](authentik/README.md)     | application, oauth2Provider, group                                                                                                            |
| [aws](aws/README.md)                 | s3Bucket, sqsQueue, snsTopic, iamRole, dynamoTable, ssmParameter, kmsKey, secret, logGroup, eventBus, eventRule, ecrRepository, kinesisStream |
| [azure](azure/README.md)             | blobContainer, storageQueue, keyVaultSecret                                                                                                   |
| [azuread](azuread/README.md)         | application, group, servicePrincipal                                                                                                          |
| [azuredevops](azuredevops/README.md) | project, repository, variableGroup                                                                                                            |
| [caddy](caddy/README.md)             | server, route, tlsPolicy                                                                                                                      |
| [clickhouse](clickhouse/README.md)   | database, table, user                                                                                                                         |
| [cloudflare](cloudflare/README.md)   | dnsRecord, kvNamespace, r2Bucket, workerScript, d1Database, workerdEmulator                                                                   |
| [coredns](coredns/README.md)         | record (SkyDNS via etcd bridge)                                                                                                               |
| [datadog](datadog/README.md)         | monitor, dashboard                                                                                                                            |
| [docker](docker/README.md)           | container, network, volume (`dockerProvider`)                                                                                                 |
| [floci](floci/README.md)             | aws, azure, gcp emulator containers                                                                                                           |
| [gcp](gcp/README.md)                 | storageBucket, pubsubTopic, pubsubSubscription, secret                                                                                        |
| [github](github/README.md)           | repository, branchProtection, actionsVariable, team                                                                                           |
| [gitlab](gitlab/README.md)           | project, variable                                                                                                                             |
| [grafana](grafana/README.md)         | folder, dashboard, datasource                                                                                                                 |
| [influxdb](influxdb/README.md)       | bucket, org                                                                                                                                   |
| [k8s](k8s/README.md)                 | configMap, secret, deployment, service, namespace                                                                                             |
| [mssql](mssql/README.md)             | database, login, schema                                                                                                                       |
| [neon](neon/README.md)               | project, branch                                                                                                                               |
| [pagerduty](pagerduty/README.md)     | service, escalationPolicy                                                                                                                     |
| [planetscale](planetscale/README.md) | database, branch                                                                                                                              |
| [postgres](postgres/README.md)       | role, database, schema                                                                                                                        |
| [proxmox](proxmox/README.md)         | qemuVm, lxcContainer, pool                                                                                                                    |
| [rabbitmq](rabbitmq/README.md)       | vhost, queue, exchange, user                                                                                                                  |
| [rivet](rivet/README.md)             | namespace, pool, actor (Engine 2.3.31)                                                                                                        |
| [runner](runner/README.md)           | localExec, sshExec (`runnerProvider`)                                                                                                         |
| [sentry](sentry/README.md)           | project, team                                                                                                                                 |
| [supabase](supabase/README.md)       | project, secret, edgeFunction (`function` alias)                                                                                              |
| [tailscale](tailscale/README.md)     | dnsNameservers, aclPolicy                                                                                                                     |
| [traefik](traefik/README.md)         | router, service, middleware; read-only inspect                                                                                                |
| [turso](turso/README.md)             | database, group                                                                                                                               |
| [unifi](unifi/README.md)             | network, wlan, firewallRule                                                                                                                   |
| [vaelflow](vaelflow/README.md)       | pipeline, runnerGroup                                                                                                                         |
| [vaelguard](vaelguard/README.md)     | vault, policy                                                                                                                                 |
| [vaelhoard](vaelhoard/README.md)     | registry, retentionPolicy                                                                                                                     |
| [vaelspire](vaelspire/README.md)     | oidcClient, role                                                                                                                              |
| [vaelway](vaelway/README.md)         | service, route, tcpService                                                                                                                    |
| [zitadel](zitadel/README.md)         | organization, project, application                                                                                                            |

## Qualification and limits

Cloudflare DNS/KV/R2 and Proxmox have milestone loopback protocol-mock lifecycle
tests; Docker, Postgres and Floci AWS have real Docker-backed tests. Other
resources remain **experimental**, even where the fast Wave 2 suite covers a
representative loopback lifecycle. Wave 3 covers GitLab project, Tailscale DNS
nameservers, Sentry project, Datadog monitor, InfluxDB bucket, Neon project,
Turso/PlanetScale database, Azure AD group, and the four Neotales suite providers.
These remain experimental; suite API compatibility is unverified. Azure AD and
suite reads detect existence only, not configuration drift. SQL Server and runner
providers are also experimental. No live-vendor qualification is implied.
Rivet namespace/pool/actor have dedicated stateful loopback lifecycle contracts;
pool updates and actor recreation support autofix. Archived namespace names are
permanently retired and fail closed rather than attempting recreation.

ClickHouse SELECT reads now use GET; AWS SQS/SNS/IAM Query reads also use GET.
AWS JSON-RPC reads use explicit `awsReadOnly` opt-in plus a host-validated read-only
`X-Amz-Target`; generic or mutating POST remains blocked during plan. The AWS
provider is loopback-Floci-only, with [28 live-tested resources](../docs/floci-coverage.md).
Kubernetes Secret inputs are sealed and outputs allow only metadata/key names;
other metadata is not automatically secret-safe. RabbitMQ read projections may
drift perpetually. Read each module's limits before using it with sensitive data.

```sh
# Fast in-process engine + loopback wire contracts, no daemons or cloud accounts.
cargo test -p vrealm-js --test wave2_providers_contract
cargo test -p vrealm-js --test wave3_providers_contract
deno check $(find providers examples -name '*.ts' -type f | sort)
```

See each provider's README and the [runnable local example](../examples/README.md). The declarations
in `types/vael-realm.d.ts` describe host-provided interfaces for type checking.
Vault environment helpers are synchronous. `vault.getUri` requires a configured
driver, which the stock CLI cannot register. `telemetry.span` preserves a
synchronous callback's return value and awaits only asynchronous callbacks.
