# AWS / Floci provider

Import `aws` from `./providers/aws/mod.ts`. Supply `region`, optional `endpointUrl`
(default `http://127.0.0.1:4566`), optional 12-digit synthetic `accountId`.
**Loopback Floci only:** requests have synthetic, invalid SigV4 metadata for
account/region routing. They are not authenticated. Non-loopback endpoints are
rejected rather than pretending to support production AWS; the host has no
SigV4 signing facility. Use a trusted Floci with signature enforcement disabled.
No AWS credentials are read or accepted.

| Symbol          | Scope                                                                             | Read protocol                            |
|-----------------|-----------------------------------------------------------------------------------|------------------------------------------|
| `s3Bucket`      | Empty bucket existence; nonempty delete fails                                     | HEAD                                     |
| `sqsQueue`      | Queue attributes; FIFO changes replace                                            | Query GET GetQueueUrl/GetQueueAttributes |
| `snsTopic`      | Topic existence only                                                              | Query GET GetTopicAttributes             |
| `iamRole`       | Role name and assumeRolePolicy (trust document)                                   | Query GET GetRole                        |
| `dynamoTable`   | PAY_PER_REQUEST table, attributeDefinitions and keySchema; schema changes replace | JSON POST DescribeTable                  |
| `ssmParameter`  | name/value/type; value omitted from outputs                                       | JSON POST GetParameter                   |
| `kmsKey`        | Symmetric key and description; outputs keyId/arn/status metadata                  | JSON POST DescribeKey                    |
| `secret`        | Secrets Manager name/description metadata, not secret value                       | JSON POST DescribeSecret                 |
| `logGroup`      | Log group and optional retention policy; delete removes logs                      | JSON POST DescribeLogGroups              |
| `eventBus`      | Custom event bus existence; rename replaces                                       | JSON POST DescribeEventBus               |
| `eventRule`     | Pattern/schedule, description and enabled state; no targets                       | JSON POST DescribeRule                   |
| `ecrRepository` | Empty repository and tag mutability; mutability changes replace                   | JSON POST DescribeRepositories           |
| `kinesisStream` | Provisioned stream; shard-count changes replace                                   | JSON POST DescribeStreamSummary          |
| `hostedZone` | Public zone name/callerReference/comment; immutable changes replace | REST GET hostedzone/{id} |
| `recordSet` | Simple name/type/TTL/records, no aliases or routing policies | REST GET hostedzone/{id}/rrset |
| `vpc` | IPv4 CIDR and Name tag; CIDR changes replace | Query GET DescribeVpcs |
| `subnet` | VPC/CIDR/availabilityZone and Name tag; immutable changes replace | Query GET DescribeSubnets |
| `securityGroup` | VPC/groupName/description and Name tag, not rules | Query GET DescribeSecurityGroups |
| `ec2Instance` | One image/type/subnet instance and Name tag; launch changes replace | Query GET DescribeInstances |
| `ecsCluster` | Cluster existence, not capacity/settings/tasks | JSON POST DescribeClusters |
| `ecsTaskDefinition` | One revision, container name/image/essential; changes replace | JSON POST DescribeTaskDefinition |
| `ecsService` | Cluster/name/taskDefinition/desiredCount, no readiness wait | JSON POST DescribeServices |
| `lambdaFunction` | ZIP source and role/runtime/handler/description; only description updates in place | REST GET functions/{name} |
| `iamUser` | Credential-free user name/path; changes replace | Query GET GetUser |
| `iamPolicy` | Customer policy document and all versions; updates set new default | Query GET GetPolicy/GetPolicyVersion |
| `iamRolePolicyAttachment` | One roleName/policyArn attachment edge | Query GET ListAttachedRolePolicies |
| `cognitoUserPool` | Name/MFA configuration, not users/schema; name changes replace | JSON POST DescribeUserPool |
| `cognitoUserPoolClient` | Public client (GenerateSecret=false), pool identity/name | JSON POST DescribeUserPoolClient |

`vael:realm/http` blocks generic POST during **plan/drift**. AWS JSON reads explicitly
set `awsReadOnly: true`; the host also requires a valid `X-Amz-Target` whose action
starts with `Describe`, `Get`, `List`, `Head` or `Check`. The flag alone never
authorizes a mutation, and **load denies every HTTP request**. S3 and Query GET reads
remain plan-safe; create/update/delete Query actions remain POST. Mutating
`X-Amz-Target` actions cannot borrow GET/HEAD/OPTIONS authority either.

```ts
import { aws } from "./providers/aws/mod.ts";
const local = { region: "us-east-1" };
aws.snsTopic("dev.events", { ...local, name: "events" });
aws.iamRole("dev.role", {
  ...local, name: "worker",
  assumeRolePolicy: { Version: "2012-10-17", Statement: [] },
});
aws.logGroup("dev.logs", { ...local, name: "/dev/worker", retentionInDays: 7 });
const bus = aws.eventBus("dev.bus", { ...local, name: "dev-events" });
aws.eventRule("dev.rule", {
  ...local, name: "worker-events", eventBusName: bus.output("name"),
  eventPattern: { source: ["dev.worker"] },
});
aws.ecrRepository("dev.images", { ...local, name: "dev-worker" });
aws.kinesisStream("dev.stream", { ...local, name: "dev-events", shardCount: 1 });
```

Omitted SQS attributes remain unmanaged rather than reset. Remove attached IAM
policies before deleting a role. DynamoDB create/delete is asynchronous and does
not wait for ACTIVE/removal; dependents may need their own readiness handling.
SSM sensitive values must use SecretRef handles, not plaintext inputs; value drift
is intentionally not compared. KMS deletion is scheduled for `deletionWindowDays`
(7–30, default 30), not immediate. Secrets Manager deletion is permanent with no
recovery window. Inputs are persisted; returned sensitive values are never outputs.
Timeouts can leave remote changes.

Omitting `retentionInDays` removes a log group's retention policy (keeps logs
indefinitely). ECR deletion refuses nonempty repositories; Kinesis deletion refuses
registered consumers. EventBridge targets and permissions are unmanaged. Name and
immutable configuration changes replace rather than pretend to update. Replacement
can lose remote data; these providers are not full AWS service implementations.

## Live Floci qualification

The original **12 services / 13 resource types** are live-tested through `VrealmEngine`:
plan, create, no-op reapply, real update or replacement, out-of-band drift,
autofix, convergence and destroy. Independent wire reads verify changes and
remote teardown (KMS is verified as `PendingDeletion`, not physically erased).
See [coverage and limits](../../docs/floci-coverage.md).
Wave two below adds five services and 15 types: **17 services / 28 resource types**
in total across the two live suites.

The mandatory test starts one shared `floci/floci:latest` on an ephemeral loopback
port and a private real `registry:2` dependency for ECR's empty-repository checks.
It mounts no Docker socket, reads no AWS credentials, and owns both containers and
their network with cleanup guards. Missing Docker/images fail, not skip.
`latest` deliberately follows the requested image; the test prints its actual image ID.

```sh
cargo test -p vrealm-js --test floci_aws_live_e2e -- --nocapture
```

### Wave two: DNS, compute and identity

```sh
mkdir -p target/tmp
TMPDIR="$PWD/target/tmp" cargo test -p vrealm-js --test floci_aws_w2_live_e2e -- --nocapture
```

The wave-two test owns a separate `floci/floci:latest` container with an ephemeral
loopback binding and a `Drop` guard, with independent wire fixtures and teardown.
All 15 new resources exercise plan/create/no-op/change/drift/autofix/destroy.
Reads during plan/drift use GET or explicitly marked AWS JSON reads.
No cloud credentials or Docker socket are passed into the emulator.

Scope and protocol details:

- Route 53 is REST-XML under `/2013-04-01`; zone IDs may carry a
  `/hostedzone/` prefix, and DNS names are canonicalized with a trailing dot.
  Supply a stable `callerReference` for create deduplication. Record deletion
  reads the current TTL/values because AWS requires an exact DELETE match.
  Only simple records are owned; do not adopt an alias or routing-policy record.
- EC2 uses Query version `2016-11-15`. `Describe*` requests are GET;
  creation, tagging, deletion and termination are POST. The managed `name`
  is the Name tag (default empty), not the immutable security-group name.
  Security-group ingress/egress rules remain unmanaged. Destroying an instance
  terminates it; a retained `terminated` record is treated as absent.
  Instance drift also recreates (including Name-tag drift), rather than adopting
  a changed instance type; this can lose instance-local data.
  The tested Floci image accepts the fixture AMI identifier without booting it;
  no AMI availability or operating-system behavior is qualified.
- ECS uses `AmazonEC2ContainerServiceV20141113.*`. Describe results can report
  missing objects in `failures` with HTTP 200. Deleted clusters/services and
  deregistered task revisions can remain `INACTIVE`; task destroy deregisters,
  not physically erases, the revision. The test keeps service desired count zero
  and changes task revisions to exercise real updates without starting workloads.
  These are control-plane tests, not validation of actual containers or VMs.
- Lambda uses REST `/2015-03-31/functions`. `zipFile` is base64 ZIP source,
  persisted as an input: never put credentials in source. Code download URLs,
  environment variables and invocation payloads are never outputs. Destroy does
  not manage event sources or permissions. Autofix restores all observed managed
  configuration and ZIP code, not merely the description.
- IAM user destroy requires externally owned keys/policies to be removed first.
  A managed policy owns all its versions: updates prune nondefault versions,
  create a new default, then prune the old default. Detach policies before
  deletion. Attachments paginate read-only lists and never own the role/policy.
- Cognito uses `AWSCognitoIdentityProviderService.*`; Describe POSTs explicitly
  carry `awsReadOnly: true`. Pool updates re-read because AWS UpdateUserPool
  need not return a pool (Floci can return one). Public clients never request a
  generated secret and outputs are allowlisted. Pool replacement/deletion can
  remove users; MFA delivery, login and OAuth flows are not tested or managed.

All destructive replacements use delete-before-create and can lose data.
These factories are intentionally narrow, not production-AWS SDK substitutes.

## Contract checks

Mock-host regressions also cover AWS, Azure, GCP, Kubernetes and workerd without
cloud credentials or daemons:

```sh
deno test --allow-read --no-check providers/aws/provider-contract.test.ts
bun test providers/aws/provider-contract.test.ts
deno check $(find providers examples -name '*.ts' -type f | sort)
```

The K8s regression was reproduced against the prior committed client: raw Secret
data and last-applied annotations were returned as outputs. The allowlist now
applies to every lifecycle and batch path, not just single-resource reads.
