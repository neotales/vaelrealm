---
title: Floci provider coverage
description: Live-verified AWS, Azure and GCP resource surfaces and remaining Floci emulator gaps.
visibility: public
updated: 2026-12-15
tags: [vaelrealm, floci, aws, azure, gcp, testing]
---

# Floci provider coverage

Vaelrealm live-tests **28 AWS resources** against `floci/floci`,
**17 Azure resources** against `floci/floci-az:0.18.0`, and
**18 of 19 implemented GCP resources** against `floci/floci-gcp`.
Counts combine the original lifecycle suites with Wave 2; shared fixtures count once.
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
cargo test -p vrealm-js --test floci_azure_live_e2e -- --nocapture
cargo test -p vrealm-js --test floci_gcp_live_e2e -- --nocapture
cargo test -p vrealm-js --test floci_aws_w2_live_e2e -- --nocapture
cargo test -p vrealm-js --test floci_azure_w2_live_e2e -- --nocapture
cargo test -p vrealm-js --test floci_gcp_w2_live_e2e -- --nocapture
mkdir -p target/tmp
TMPDIR="$PWD/target/tmp" cargo test --workspace
```

One scoped Floci container publishes an ephemeral loopback port. A private
`registry:2` container supplies the actual OCI backend ECR requires for deletion
checks; neither container receives the Docker socket or cloud credentials.
Both containers and their private network have cleanup guards, including on panic.
The successful test also checks cleanup explicitly.

The original AWS suite was executed with Floci image ID
`sha256:8e4febf54c41f18b68d7970e81143fea68ed5f50c54688fae0f23a122587a7b5`.
The floating tag can change; each run prints its resolved image ID.

## Inventory summary

| Cloud | Advertised service inventory | Implemented resource types | Live-verified coverage                          |
|-------|-----------------------------:|---------------------------:|-------------------------------------------------|
| AWS   |            approximately 160 |                         28 | 28 resources                                    |
| Azure |          39 overview entries |                         18 | 17 resources; custom roleDefinition unsupported |
| GCP   |          30 overview entries |                         19 | 18 resources; 1 emulator REST gap               |

These are overview snapshots, not contractual operation counts. Compound services,
API variants and navigation-only entries make totals ambiguous. Every implemented
service remains **Partial** relative to the vendor's complete API. Live testing and
implementation completeness are separate classifications.

## AWS — `floci/floci`

| Service / resource                                      | Read protocol                             | Provider status | Live Floci test status                                | Scope and exercised change/drift                                                                                                                                   |
|---------------------------------------------------------|-------------------------------------------|-----------------|-------------------------------------------------------|--------------------------------------------------------------------------------------------------------------------------------------------------------------------|
| S3 / `s3Bucket`                                         | REST HEAD                                 | Partial         | **Live Floci Tested (CRUD + Update/Drift + Destroy)** | Empty bucket; rename replaces; out-of-band deletion repaired. Nonempty delete fails.                                                                               |
| SQS / `sqsQueue`                                        | Query GET                                 | Partial         | **Live Floci Tested (CRUD + Update/Drift + Destroy)** | Configured attributes only; visibility timeout updated and drift repaired. FIFO changes replace.                                                                   |
| SNS / `snsTopic`                                        | Query GET                                 | Partial         | **Live Floci Tested (CRUD + Update/Drift + Destroy)** | Existence only; rename replaces; deleted topic recreated. No subscriptions or attributes.                                                                          |
| IAM / `iamRole`                                         | Query GET                                 | Partial         | **Live Floci Tested (CRUD + Update/Drift + Destroy)** | Trust policy updated and out-of-band trust-policy drift repaired. Attached policies unmanaged.                                                                     |
| DynamoDB / `dynamoTable`                                | JSON POST DescribeTable                   | Partial         | **Live Floci Tested (CRUD + Update/Drift + Destroy)** | PAY_PER_REQUEST/schema subset; rename replaces; out-of-band replacement with wrong key type repaired.                                                              |
| SSM / `ssmParameter`                                    | JSON POST GetParameter                    | Partial         | **Live Floci Tested (CRUD + Update/Drift + Destroy)** | Value updated; version drift repaired. Values never enter outputs; value comparison intentionally omitted.                                                         |
| KMS / `kmsKey`                                          | JSON POST DescribeKey                     | Partial         | **Live Floci Tested (CRUD + Update/Drift + Destroy)** | Symmetric key description update/drift; destroy schedules deletion and verifies PendingDeletion. Not immediate physical deletion.                                  |
| Secrets Manager / `secret`                              | JSON POST DescribeSecret                  | Partial         | **Live Floci Tested (CRUD + Update/Drift + Destroy)** | Description metadata update/drift; no secret values; permanent delete without recovery.                                                                            |
| CloudWatch Logs / `logGroup`                            | JSON POST DescribeLogGroups               | Partial         | **Live Floci Tested (CRUD + Update/Drift + Destroy)** | Retention update/drift; group delete removes logs. Exact-name lookup across pages.                                                                                 |
| EventBridge / `eventBus`, `eventRule`                   | JSON POST DescribeEventBus / DescribeRule | Partial         | **Live Floci Tested (CRUD + Update/Drift + Destroy)** | Bus rename/recreation; rule pattern, description and state update/drift. Targets and permissions unmanaged.                                                        |
| ECR / `ecrRepository`                                   | JSON POST DescribeRepositories            | Partial         | **Live Floci Tested (CRUD + Update/Drift + Destroy)** | Empty repository; tag-mutability change replaces; deletion drift repaired. Nonempty deletion refused.                                                              |
| Kinesis / `kinesisStream`                               | JSON POST DescribeStreamSummary           | Partial         | **Live Floci Tested (CRUD + Update/Drift + Destroy)** | Provisioned stream; shard-count change replaces; deleted stream recreated. Consumers unmanaged.                                                                    |
| Route 53 / `hostedZone`, `recordSet`                    | REST GET                                  | Partial         | **Live Floci Tested (2 resources)**                   | Zone comment and record TTL/value updates; drift repair and remote deletion verified.                                                                              |
| EC2 / `vpc`, `subnet`, `securityGroup`, `ec2Instance`   | Query GET Describe                        | Partial         | **Live Floci Tested (4 resources)**                   | Name-tag update/drift; instance destroy verifies termination, not physical erasure.                                                                                |
| ECS / `ecsCluster`, `ecsTaskDefinition`, `ecsService`   | JSON POST Describe                        | Partial         | **Live Floci Tested (3 resources)**                   | Cluster replacement, task revision replacement and service task-definition update; zero desired tasks, no workload execution. Destroy accepts INACTIVE tombstones. |
| Lambda / `lambdaFunction`                               | REST GET                                  | Partial         | **Live Floci Tested**                                 | Configuration/code metadata lifecycle; description update/drift, not invocation qualification.                                                                     |
| IAM / `iamUser`, `iamPolicy`, `iamRolePolicyAttachment` | Query GET                                 | Partial         | **Live Floci Tested (3 resources)**                   | User replacement, policy document revision and attachment replacement; scoped fixture dependencies.                                                                |
| Cognito / `cognitoUserPool`, `cognitoUserPoolClient`    | JSON POST Describe                        | Partial         | **Live Floci Tested (2 resources)**                   | Pool MFA and client-name updates; drift repair and remote deletion verified.                                                                                       |

Wave 2 evidence: [`floci_aws_w2_live_e2e.rs`](../crates/vrealm-js/tests/floci_aws_w2_live_e2e.rs).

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
| App and identity           | Lambda MicroVMs, Lambda Web Functions, STS, Payment Cryptography control/data planes, API Gateway REST/v2, AppSync, Cognito Identity                                                                                                                                                                                                                                                                 |
| Eventing and observability | EventBridge V2, Pipes, Scheduler, Step Functions, SWF, CloudWatch Metrics, OAM, Observability Admin, RUM, X-Ray, Managed Prometheus                                                                                                                                                                                                                                                                  |
| Networking and compute     | ACM, Route 53 Resolver, Cloud Map, Global Accelerator, EC2 Instance Connect, Lightsail, EKS, MWAA, EFS                                                                                                                                                                                                                                                                                               |
| Build and orchestration    | CodeBuild, CodeDeploy, CodePipeline, CodeGuru Reviewer, CodeArtifact, Batch, Auto Scaling, Application Auto Scaling, Elastic Beanstalk, ELB v2/Classic                                                                                                                                                                                                                                               |
| Analytics                  | Athena, Glue, Lake Formation, EMR, EMR on EKS, EMR Serverless, Redshift, Redshift Data API, Redshift Serverless, Firehose, Managed Service for Apache Flink, OpenSearch, S3 Tables, S3 Vectors                                                                                                                                                                                                       |
| AI and BI                  | Textract, Transcribe, Comprehend, Rekognition, Translate, Bedrock, Bedrock Runtime, Bedrock AgentCore, Bedrock AgentCore Control, SageMaker, QuickSight                                                                                                                                                                                                                                              |
| Databases                  | Aurora DSQL, RDS, RDS Data API, Neptune, DocumentDB, DMS, MemoryDB, ElastiCache, Timestream for InfluxDB                                                                                                                                                                                                                                                                                             |
| Messaging and transfer     | SES, Kinesis Video Streams, MSK, Amazon MQ, Transfer Family, DataSync, IoT Core, Amazon Connect, AppIntegrations                                                                                                                                                                                                                                                                                     |
| Security and governance    | Signer, Network Firewall, RAM, Service Quotas, WAF v2, GuardDuty, Inspector, CloudTrail, CloudFront, Resource Groups, Resource Groups Tagging API, Resource Explorer 2, CloudHSM v2, Organizations, Account Management, IAM Access Analyzer, IAM Identity Center, Identity Store, Macie, Detective, Security Hub, Verified Permissions, Control Catalog, Control Tower, Service Catalog, Marketplace |
| Billing and configuration  | Budgets, Pricing, Cost Explorer, Cost and Usage Reports, BCM Pricing Calculator, BCM Data Exports, FIS, Backup, Data Lifecycle Manager, Config, AppConfig, AppConfigData, CloudFormation, Cloud Control API                                                                                                                                                                                          |

## Azure — `floci/floci-az:0.18.0`

[`floci_azure_live_e2e.rs`](../crates/vrealm-js/tests/floci_azure_live_e2e.rs)
and [`floci_azure_w2_live_e2e.rs`](../crates/vrealm-js/tests/floci_azure_w2_live_e2e.rs)
live-verify **17 resources** through the engine lifecycle. Wave 2 pins the inspected
0.18.0 image digest and uses emulator-mocked VM, Container Apps and AKS backends;
it does not qualify running workloads. Qualification covers
these narrow resource surfaces, not complete Azure APIs.

| Service / resource                                                                                                                                                                                                                                                                                   | Provider status | Live status                           | Limits                                                                                                                                                                            |
|------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------|-----------------|---------------------------------------|-----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------|
| Blob Storage / `blobContainer`                                                                                                                                                                                                                                                                       | Partial         | **Live Floci Tested**                 | Container lifecycle; delete removes contents.                                                                                                                                     |
| Queue Storage / `storageQueue`                                                                                                                                                                                                                                                                       | Partial         | **Live Floci Tested**                 | Queue existence and delete; messages unmanaged.                                                                                                                                   |
| Key Vault / `keyVaultSecret`                                                                                                                                                                                                                                                                         | Partial         | **Live Floci Tested**                 | Secret lifecycle; sensitive values must use secret handles.                                                                                                                       |
| Table Storage / `table`                                                                                                                                                                                                                                                                              | Partial         | **Live Floci Tested**                 | Table lifecycle, not entity management.                                                                                                                                           |
| App Configuration / `appConfigKeyValue`                                                                                                                                                                                                                                                              | Partial         | **Live Floci Tested**                 | Individual key/value lifecycle.                                                                                                                                                   |
| ARM / `resourceGroup`                                                                                                                                                                                                                                                                                | Partial         | **Live Floci Tested**                 | Resource-group lifecycle.                                                                                                                                                         |
| Virtual Network / `virtualNetwork`                                                                                                                                                                                                                                                                   | Partial         | **Live Floci Tested**                 | Network configuration, not every networking API.                                                                                                                                  |
| Cosmos DB / `cosmosDatabase`                                                                                                                                                                                                                                                                         | Partial         | **Live Floci Tested**                 | Database lifecycle, not documents or all data planes.                                                                                                                             |
| Container Registry / `containerRegistry`                                                                                                                                                                                                                                                             | Partial         | **Live Floci Tested**                 | Registry control-plane lifecycle, not image push/pull.                                                                                                                            |
| Managed Identity / `userAssignedIdentity`                                                                                                                                                                                                                                                            | Partial         | **Live Floci Tested**                 | Tag update/drift preserves principalId/clientId; deferred RBAC principal verified.                                                                                                |
| RBAC / `roleAssignment`                                                                                                                                                                                                                                                                              | Partial         | **Live Floci Tested**                 | Built-in Reader assignment; description update/drift.                                                                                                                             |
| Virtual Machines / `virtualMachine`                                                                                                                                                                                                                                                                  | Partial         | **Live Floci Tested**                 | Tags and property-only VM-size drift; requested identity attachment is dropped by the emulator and fails closed.                                                                  |
| Container Apps / `containerAppEnvironment`, `containerApp`                                                                                                                                                                                                                                           | Partial         | **Live Floci Tested (2 resources)**   | ARM configuration lifecycle; no workload execution qualification.                                                                                                                 |
| AKS / `aksCluster`                                                                                                                                                                                                                                                                                   | Partial         | **Live Floci Tested**                 | ARM configuration lifecycle, not Kubernetes data-plane qualification.                                                                                                             |
| DNS / `dnsZone`, `dnsRecordSet`                                                                                                                                                                                                                                                                      | Partial         | **Live Floci Tested (2 resources)**   | Zone tags and record metadata update/drift; property-only TTL drift repaired.                                                                                                     |
| RBAC / `roleDefinition`                                                                                                                                                                                                                                                                              | Partial         | **Not live-qualified — emulator gap** | Custom-role PUT/DELETE return 501 NotImplemented; provider create fails closed, custom GET remains 404. Built-in Reader GET succeeds. Not included in 17 live-verified resources. |
| Functions, Event Hubs, API Management, Redis                                                                                                                                                                                                                                                         | Missing         | Untested                              | Advertised families; some have Docker-backed data planes.                                                                                                                         |
| App Service, SignalR, Entra ID, Microsoft Graph, Service Bus, Azure SQL, PostgreSQL, MySQL, MariaDB, Event Grid, Monitor/Log Analytics, Communication Services Email, AI Search, IoT Hub, Cognitive Services/Azure OpenAI, Azure Policy, Resource Graph, Management Groups, ARM Template Deployments | Missing         | Untested                              | Navigation-listed services; individual support needs service-page verification.                                                                                                   |

## GCP — `floci/floci-gcp`

[`floci_gcp_live_e2e.rs`](../crates/vrealm-js/tests/floci_gcp_live_e2e.rs)
and [`floci_gcp_w2_live_e2e.rs`](../crates/vrealm-js/tests/floci_gcp_w2_live_e2e.rs)
cover **19 implemented resources**, of which **18 are live-verified**. The original
suite requires 0.13.0 without a fallback; Wave 2 resolves latest and reports its
version and digest. Cloud DNS is live-verified on latest (0.16.0), while the
baseline retains explicit assertions for the older image's REST gaps.

| Service / resource                                                                                                                                                                                    | Provider status | Live status                                           | Limits                                                                                                                                                    |
|-------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------|-----------------|-------------------------------------------------------|-----------------------------------------------------------------------------------------------------------------------------------------------------------|
| Cloud Storage / `storageBucket`                                                                                                                                                                       | Partial         | **Live Floci Tested**                                 | Bucket metadata; nonempty delete fails.                                                                                                                   |
| Pub/Sub / `pubsubTopic`, `pubsubSubscription`                                                                                                                                                         | Partial         | **Live Floci Tested (2 resources)**                   | Topic or ack-deadline changes replace subscriptions, losing backlog.                                                                                      |
| Secret Manager / `secret`                                                                                                                                                                             | Partial         | **Live Floci Tested**                                 | Metadata only; versions/payloads excluded. Emulator discards labels; omit them.                                                                           |
| Cloud KMS / `kmsKeyRing`, `kmsCryptoKey`                                                                                                                                                              | Partial         | **Live Floci Tested (2 resources)**                   | Ring qualified as key parent; `retainOnDelete: true` required. Destroy retains remote keys/rings.                                                         |
| IAM / `serviceAccount`                                                                                                                                                                                | Partial         | **Live Floci Tested**                                 | Account lifecycle, not IAM policies.                                                                                                                      |
| IAM / `iamRole`, `serviceAccountKey`                                                                                                                                                                  | Partial         | **Live Floci Tested (2 resources)**                   | Custom-role lifecycle (soft deletion); key rotation, missing-key drift repair and destroy. Key outputs contain identity only, never private-key payloads. |
| Cloud Run / `cloudRunService`                                                                                                                                                                         | Partial         | **Live Floci Tested**                                 | Configuration lifecycle/update/drift, not workload execution.                                                                                             |
| Cloud Functions / `cloudFunction`                                                                                                                                                                     | Partial         | **Live Floci Tested**                                 | Configuration lifecycle/update/drift, not function invocation.                                                                                            |
| GKE / `gkeCluster`                                                                                                                                                                                    | Partial         | **Live Floci Tested**                                 | Cluster configuration lifecycle and label drift repair, not Kubernetes data-plane qualification.                                                          |
| BigQuery / `bigQueryDataset`, `bigQueryTable`                                                                                                                                                         | Partial         | **Live Floci Tested (2 resources)**                   | Dataset/table metadata; schema changes replace tables and lose rows.                                                                                      |
| Cloud Scheduler / `schedulerJob`                                                                                                                                                                      | Partial         | **Live Floci Tested**                                 | Pub/Sub targets only.                                                                                                                                     |
| Resource Manager / `project`                                                                                                                                                                          | Partial         | **Live Floci Tested**                                 | Explicit `apiVersion: "v1"` for Floci; destroy requests soft deletion.                                                                                    |
| Cloud Tasks / `tasksQueue`                                                                                                                                                                            | Partial         | **Not live-qualified — emulator quirk**               | Published 0.13.0 and tested latest/0.14.0 expose gRPC only; REST queue POST returns 404.                                                                  |
| Cloud DNS / `dnsZone`, `dnsRecordSet` | Partial | **Live Floci Tested (2 resources)** | Latest (0.16.0): zone description and record TTL/data update/drift, missing-object recovery, and dependent record-before-zone destroy. Zone PATCH operations are unwrapped; pending operations fail closed. Pinned 0.13.0 still returns the GCS XML catch-all 400. |
| Firestore, Datastore, Cloud Logging, STS, Managed Kafka, Cloud SQL, Cloud Monitoring, Service Usage, Firebase Auth/Identity Platform, Eventarc, IAM Credentials, Cloud Billing, Cloud Billing Budgets | Missing         | Untested                                              | Advertised families; data-plane and stub behavior varies by service.                                                                                      |

The remaining Cloud Tasks REST gap and pinned 0.13.0 DNS limitation are asserted
explicitly, not silently skipped or counted as successful lifecycles.
KMS retention and project soft deletion are checked as such,
not misreported as physical erasure. See the [GCP provider limits](../providers/gcp/README.md).

## Sources

- [AWS repository](https://github.com/floci-io/floci) and [service overview](https://floci.io/floci/services/)
- [Azure repository](https://github.com/floci-io/floci-az) and [service overview](https://floci.io/floci-az/services/)
- [GCP repository](https://github.com/floci-io/floci-gcp) and [service overview](https://floci.io/floci-gcp/services/)
- [AWS provider contracts and limits](../providers/aws/README.md), [Azure providers](../providers/azure/README.md), [GCP providers](../providers/gcp/README.md)
- Live lifecycle tests: [AWS](../crates/vrealm-js/tests/floci_aws_live_e2e.rs), [Azure](../crates/vrealm-js/tests/floci_azure_live_e2e.rs), [GCP](../crates/vrealm-js/tests/floci_gcp_live_e2e.rs)
- Wave 2 lifecycle tests: [AWS](../crates/vrealm-js/tests/floci_aws_w2_live_e2e.rs), [Azure](../crates/vrealm-js/tests/floci_azure_w2_live_e2e.rs), [GCP](../crates/vrealm-js/tests/floci_gcp_w2_live_e2e.rs)
- [Host security regressions](../crates/vrealm-js/tests/engine_http_e2e.rs)
