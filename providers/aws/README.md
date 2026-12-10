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

All **12 services / 13 resource types** above are live-tested through `VrealmEngine`:
plan, create, no-op reapply, real update or replacement, out-of-band drift,
autofix, convergence and destroy. Independent wire reads verify changes and
remote teardown (KMS is verified as `PendingDeletion`, not physically erased).
See [coverage and limits](../../docs/floci-coverage.md).

The mandatory test starts one shared `floci/floci:latest` on an ephemeral loopback
port and a private real `registry:2` dependency for ECR's empty-repository checks.
It mounts no Docker socket, reads no AWS credentials, and owns both containers and
their network with cleanup guards. Missing Docker/images fail, not skip.
`latest` deliberately follows the requested image; the test prints its actual image ID.

```sh
cargo test -p vrealm-js --test floci_aws_live_e2e -- --nocapture
```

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
