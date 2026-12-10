# AWS / Floci provider

**Experimental (Wave 2): not independently lifecycle-qualified.** POST-based
SQS lookups and Secrets Manager describes are blocked during plan. No real AWS
authentication or lifecycle claim is made.

Import `aws` from `./providers/aws/mod.ts`. Supply `endpointUrl`, `region`, and optionally a 12-digit `accountId`. Requests use AWS S3 REST and SQS/Secrets Manager JSON protocols. The Authorization header contains **synthetic, invalid signing metadata** for Floci account and region routing; it is not authentication. Use only with a trusted Floci emulator with signature validation and S3 auth enforcement disabled. This provider does not sign requests, cannot authenticate to AWS, and accepts no AWS credentials. Production AWS support requires a future `vael:realm/http` SigV4 signing facility; none exists today.

`s3Bucket` manages bucket existence only and cannot delete a non-empty bucket. `sqsQueue` manages attributes; removing an attribute from inputs does not reset it. FIFO type changes require replacement. `secret` manages name and description only. The HTTP host substitutes secret handles in JSON bodies at the wire boundary, but that does not seal ordinary inputs or returned secrets in state; secure secret-value management is not provided. Deletion permanently deletes the secret without a recovery window. These operations can leave remote changes on timeout. No emulator integration test is included.
