---
title: Floci provider coverage
description: Live-tested AWS resource lifecycles and the remaining AWS, Azure and GCP provider gaps.
visibility: public
updated: 2026-12-10
tags: [vaelrealm, floci, aws, azure, gcp, testing]
---

# Floci provider coverage

Vaelrealm live-tests **12 AWS services / 13 resource types** against
`floci/floci:latest`. EventBridge contributes both a bus and a rule.
This qualifies the narrow resource surfaces below, not every API in each service,
production AWS authentication, or complete upstream feature parity.

## Evidence and reproduction

[`floci_aws_live_e2e.rs`](../crates/vrealm-js/tests/floci_aws_live_e2e.rs) runs the real
`VrealmEngine`: plan → apply → no-op reapply → real update/replacement → out-of-band
drift → autofix → convergence → destroy. Independent HTTP probes verify the
remote changes and teardown, not just local state removal. The test is mandatory,
not ignored; unavailable Docker/images fail the suite.

```sh
cargo test -p vrealm-js --test floci_aws_live_e2e -- --nocapture
cargo test --workspace
```

One scoped Floci container publishes an ephemeral loopback port. A private
`registry:2` container supplies the actual OCI backend ECR requires for deletion
checks; neither container receives the Docker socket or cloud credentials.
Both containers and their private network have cleanup guards, including on panic.
The successful test also checks cleanup explicitly.

Executed with Floci image ID
`sha256:8e4febf54c41f18b68d7970e81143fea68ed5f50c54688fae0f23a122587a7b5`.
The floating tag can change; each run prints its resolved image ID.

## Inventory summary

| Cloud | Advertised service inventory | Implemented services (resource types) | Live-tested services |
|-------|-----------------------------:|--------------------------------------:|---------------------:|
| AWS   |            approximately 160 |                               12 (13) |                   12 |
| Azure |          39 overview entries |                                 3 (3) |                    0 |
| GCP   |          30 overview entries |                                 3 (4) |                    0 |

These are overview snapshots, not contractual operation counts. Compound services,
API variants and navigation-only entries make totals ambiguous. Every implemented
service remains **Partial** relative to the vendor's complete API. Live testing and
implementation completeness are separate classifications.

## AWS — `floci/floci`

| Service / resource                    | Read protocol                             | Provider status | Live Floci test status                                | Scope and exercised change/drift                                                                                                  |
|---------------------------------------|-------------------------------------------|-----------------|-------------------------------------------------------|-----------------------------------------------------------------------------------------------------------------------------------|
| S3 / `s3Bucket`                       | REST HEAD                                 | Partial         | **Live Floci Tested (CRUD + Update/Drift + Destroy)** | Empty bucket; rename replaces; out-of-band deletion repaired. Nonempty delete fails.                                              |
| SQS / `sqsQueue`                      | Query GET                                 | Partial         | **Live Floci Tested (CRUD + Update/Drift + Destroy)** | Configured attributes only; visibility timeout updated and drift repaired. FIFO changes replace.                                  |
| SNS / `snsTopic`                      | Query GET                                 | Partial         | **Live Floci Tested (CRUD + Update/Drift + Destroy)** | Existence only; rename replaces; deleted topic recreated. No subscriptions or attributes.                                         |
| IAM / `iamRole`                       | Query GET                                 | Partial         | **Live Floci Tested (CRUD + Update/Drift + Destroy)** | Trust policy updated and out-of-band trust-policy drift repaired. Attached policies unmanaged.                                    |
| DynamoDB / `dynamoTable`              | JSON POST DescribeTable                   | Partial         | **Live Floci Tested (CRUD + Update/Drift + Destroy)** | PAY_PER_REQUEST/schema subset; rename replaces; out-of-band replacement with wrong key type repaired.                             |
| SSM / `ssmParameter`                  | JSON POST GetParameter                    | Partial         | **Live Floci Tested (CRUD + Update/Drift + Destroy)** | Value updated; version drift repaired. Values never enter outputs; value comparison intentionally omitted.                        |
| KMS / `kmsKey`                        | JSON POST DescribeKey                     | Partial         | **Live Floci Tested (CRUD + Update/Drift + Destroy)** | Symmetric key description update/drift; destroy schedules deletion and verifies PendingDeletion. Not immediate physical deletion. |
| Secrets Manager / `secret`            | JSON POST DescribeSecret                  | Partial         | **Live Floci Tested (CRUD + Update/Drift + Destroy)** | Description metadata update/drift; no secret values; permanent delete without recovery.                                           |
| CloudWatch Logs / `logGroup`          | JSON POST DescribeLogGroups               | Partial         | **Live Floci Tested (CRUD + Update/Drift + Destroy)** | Retention update/drift; group delete removes logs. Exact-name lookup across pages.                                                |
| EventBridge / `eventBus`, `eventRule` | JSON POST DescribeEventBus / DescribeRule | Partial         | **Live Floci Tested (CRUD + Update/Drift + Destroy)** | Bus rename/recreation; rule pattern, description and state update/drift. Targets and permissions unmanaged.                       |
| ECR / `ecrRepository`                 | JSON POST DescribeRepositories            | Partial         | **Live Floci Tested (CRUD + Update/Drift + Destroy)** | Empty repository; tag-mutability change replaces; deletion drift repaired. Nonempty deletion refused.                             |
| Kinesis / `kinesisStream`             | JSON POST DescribeStreamSummary           | Partial         | **Live Floci Tested (CRUD + Update/Drift + Destroy)** | Provisioned stream; shard-count change replaces; deleted stream recreated. Consumers unmanaged.                                   |

“Update” includes real replacement for immutable/existence-only resources, not a
claim that an unsupported in-place update API is implemented. SSM repair is
verified by reading the desired value independently, while provider outputs remain
value-free. KMS teardown is scheduling, never claimed as immediate erasure.

JSON reads explicitly set `awsReadOnly: true`. The Rust host independently validates
the final `X-Amz-Target` action against `Describe`, `Get`, `List`, `Head`, `Check`
prefixes. Generic POST and mutating targets remain forbidden during plan/drift
(including mutating targets carried on GET/HEAD/OPTIONS);
every HTTP operation remains forbidden during load. These unsigned providers accept
loopback Floci endpoints only, not production AWS.

### Advertised AWS services without providers

The remaining advertised families have **Missing / Untested** status:

| Families                   | Services                                                                                                                                                                                                                                                                                                                                                                                             |
|----------------------------|------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------|
| App and identity           | Lambda, Lambda MicroVMs, Lambda Web Functions, STS, Payment Cryptography control/data planes, API Gateway REST/v2, AppSync, Cognito, Cognito Identity                                                                                                                                                                                                                                                |
| Eventing and observability | EventBridge V2, Pipes, Scheduler, Step Functions, SWF, CloudWatch Metrics, OAM, Observability Admin, RUM, X-Ray, Managed Prometheus                                                                                                                                                                                                                                                                  |
| Networking and compute     | ACM, Route 53, Route 53 Resolver, Cloud Map, Global Accelerator, ECS, EC2, EC2 Instance Connect, Lightsail, EKS, MWAA, EFS                                                                                                                                                                                                                                                                           |
| Build and orchestration    | CodeBuild, CodeDeploy, CodePipeline, CodeGuru Reviewer, CodeArtifact, Batch, Auto Scaling, Application Auto Scaling, Elastic Beanstalk, ELB v2/Classic                                                                                                                                                                                                                                               |
| Analytics                  | Athena, Glue, Lake Formation, EMR, EMR on EKS, EMR Serverless, Redshift, Redshift Data API, Redshift Serverless, Firehose, Managed Service for Apache Flink, OpenSearch, S3 Tables, S3 Vectors                                                                                                                                                                                                       |
| AI and BI                  | Textract, Transcribe, Comprehend, Rekognition, Translate, Bedrock, Bedrock Runtime, Bedrock AgentCore, Bedrock AgentCore Control, SageMaker, QuickSight                                                                                                                                                                                                                                              |
| Databases                  | Aurora DSQL, RDS, RDS Data API, Neptune, DocumentDB, DMS, MemoryDB, ElastiCache, Timestream for InfluxDB                                                                                                                                                                                                                                                                                             |
| Messaging and transfer     | SES, Kinesis Video Streams, MSK, Amazon MQ, Transfer Family, DataSync, IoT Core, Amazon Connect, AppIntegrations                                                                                                                                                                                                                                                                                     |
| Security and governance    | Signer, Network Firewall, RAM, Service Quotas, WAF v2, GuardDuty, Inspector, CloudTrail, CloudFront, Resource Groups, Resource Groups Tagging API, Resource Explorer 2, CloudHSM v2, Organizations, Account Management, IAM Access Analyzer, IAM Identity Center, Identity Store, Macie, Detective, Security Hub, Verified Permissions, Control Catalog, Control Tower, Service Catalog, Marketplace |
| Billing and configuration  | Budgets, Pricing, Cost Explorer, Cost and Usage Reports, BCM Pricing Calculator, BCM Data Exports, FIS, Backup, Data Lifecycle Manager, Config, AppConfig, AppConfigData, CloudFormation, Cloud Control API                                                                                                                                                                                          |

## Azure — `floci-io/floci-az`

No Azure service is claimed as live-tested by this Vaelrealm suite.

| Service / resource                                                                                                                                                                                                                                                                                                                                | Provider status | Live status | Limits                                                                          |
|---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------|-----------------|-------------|---------------------------------------------------------------------------------|
| Blob Storage / container                                                                                                                                                                                                                                                                                                                          | Partial         | Untested    | Container existence; delete removes contents.                                   |
| Queue Storage / queue                                                                                                                                                                                                                                                                                                                             | Partial         | Untested    | Existence, metadata and delete.                                                 |
| Key Vault / secret                                                                                                                                                                                                                                                                                                                                | Partial         | Untested    | Narrow secret resource; no live qualification here.                             |
| Table Storage, Functions, App Configuration, Cosmos DB, Event Hubs, ARM, API Management, Virtual Network, Virtual Machines, Redis, Container Registry                                                                                                                                                                                             | Missing         | Untested    | Advertised overview families; some have Docker-backed data planes.              |
| App Service, SignalR, Entra ID, Microsoft Graph, Service Bus, Azure SQL, PostgreSQL, MySQL, MariaDB, AKS, Container Apps, Event Grid, Monitor/Log Analytics, Communication Services Email, AI Search, IoT Hub, Cognitive Services/Azure OpenAI, Managed Identity, Azure Policy, RBAC, Resource Graph, Management Groups, ARM Template Deployments | Missing         | Untested    | Navigation-listed services; individual support needs service-page verification. |

## GCP — `floci-io/floci-gcp`

No GCP service is claimed as live-tested by this Vaelrealm suite.

| Service / resource                                                                                                                                                                                                                                                                                                          | Provider status | Live status   | Limits                                                                            |
|-----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------|-----------------|---------------|-----------------------------------------------------------------------------------|
| Cloud Storage / bucket                                                                                                                                                                                                                                                                                                      | Partial         | Contract Only | Bucket metadata; nonempty delete fails.                                           |
| Pub/Sub / topic and subscription                                                                                                                                                                                                                                                                                            | Partial         | Contract Only | Topic/subscription lifecycle; topic or ack deadline changes replace subscription. |
| Secret Manager / secret                                                                                                                                                                                                                                                                                                     | Partial         | Untested      | Metadata only; values and versions excluded.                                      |
| Firestore, Datastore, Cloud Logging, Cloud KMS, IAM, STS, Managed Kafka, Cloud Run, Cloud Functions, Cloud SQL, Cloud Tasks, Cloud Scheduler, Cloud Monitoring, GKE, BigQuery, Service Usage, Firebase Auth/Identity Platform, Eventarc, IAM Credentials, Resource Manager, Cloud Billing, Cloud Billing Budgets, Cloud DNS | Missing         | Untested      | Advertised families; data-plane and stub behavior varies by service.              |

## Sources

- [AWS repository](https://github.com/floci-io/floci) and [service overview](https://floci.io/floci/services/)
- [Azure repository](https://github.com/floci-io/floci-az) and [service overview](https://floci.io/floci-az/services/)
- [GCP repository](https://github.com/floci-io/floci-gcp) and [service overview](https://floci.io/floci-gcp/services/)
- [AWS provider contracts and limits](../providers/aws/README.md), [Azure providers](../providers/azure/README.md), [GCP providers](../providers/gcp/README.md)
- [Live lifecycle test](../crates/vrealm-js/tests/floci_aws_live_e2e.rs) and [host security regressions](../crates/vrealm-js/tests/engine_http_e2e.rs)
