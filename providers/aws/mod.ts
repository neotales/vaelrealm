import { s3Bucket } from "./s3.ts";
import { sqsQueue } from "./sqs.ts";
import { secret } from "./secretsmanager.ts";
export { s3Bucket, sqsQueue, secret };
export type { AwsConfig } from "./client.ts";
export type { S3BucketProps } from "./s3.ts";
export type { SqsQueueProps } from "./sqs.ts";
export type { SecretProps } from "./secretsmanager.ts";
export const aws = { s3Bucket, sqsQueue, secret };
