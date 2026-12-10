# AWS / Floci provider

Import `aws` from `./providers/aws/mod.ts`. Supply `region`, optional `endpointUrl`
(default `http://127.0.0.1:4566`), optional 12-digit synthetic `accountId`.
**Loopback Floci only:** requests have synthetic, invalid SigV4 metadata for
account/region routing. They are not authenticated. Non-loopback endpoints are
rejected rather than pretending to support production AWS; the host has no
SigV4 signing facility. Use a trusted Floci with signature enforcement disabled.
No AWS credentials are read or accepted.

| Symbol | Scope | Read protocol |
| --- | --- | --- |
| `s3Bucket` | Empty bucket existence; nonempty delete fails | HEAD |
| `sqsQueue` | Queue attributes; FIFO changes replace | Query GET GetQueueUrl/GetQueueAttributes |
| `snsTopic` | Topic existence only | Query GET GetTopicAttributes |
| `iamRole` | Role name and assumeRolePolicy (trust document) | Query GET GetRole |
| `dynamoTable` | PAY_PER_REQUEST table, attributeDefinitions and keySchema; schema changes replace | JSON POST DescribeTable |
| `ssmParameter` | name/value/type; value omitted from outputs | JSON POST GetParameter |
| `kmsKey` | Symmetric key and description; outputs keyId/arn/status metadata | JSON POST DescribeKey |
| `secret` | Secrets Manager name/description metadata, not secret value | JSON POST DescribeSecret |

`vael:realm/http` blocks generic POST during **plan/drift**. S3 and Query GET
reads are plan-safe. **DynamoDB, SSM, KMS and Secrets Manager are POST-only JSON-RPC
APIs:** their refresh fails under the current read-only host policy; do not assume
plan/drift support. No mutation is disguised as GET and no host policy is bypassed.
Create/update/delete Query actions remain POST.

```ts
import { aws } from "./providers/aws/mod.ts";
const local = { region: "us-east-1" };
aws.snsTopic("dev.events", { ...local, name: "events" });
aws.iamRole("dev.role", {
  ...local, name: "worker",
  assumeRolePolicy: { Version: "2012-10-17", Statement: [] },
});
```

Omitted SQS attributes remain unmanaged rather than reset. Remove attached IAM
policies before deleting a role. DynamoDB create/delete is asynchronous and does
not wait for ACTIVE/removal; dependents may need their own readiness handling.
SSM sensitive values must use SecretRef handles, not plaintext inputs; value drift
is intentionally not compared. KMS deletion is scheduled for `deletionWindowDays`
(7–30, default 30), not immediate. Secrets Manager deletion is permanent with no
recovery window. Inputs are persisted; returned sensitive values are never outputs.
Timeouts can leave remote changes.

Experimental: not independently lifecycle-qualified against a live emulator.

## Contract checks

Mock-host regression tests cover these providers plus Azure, GCP, Kubernetes and
workerd without cloud credentials or daemons:

```sh
deno test --allow-read --no-check providers/aws/provider-contract.test.ts
bun test providers/aws/provider-contract.test.ts
deno check $(find providers examples -name '*.ts' -type f | sort)
```

The K8s regression was reproduced against the prior committed client: raw Secret
data and last-applied annotations were returned as outputs. The allowlist now
applies to every lifecycle and batch path, not just single-resource reads.
