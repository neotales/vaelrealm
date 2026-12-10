import { s3Bucket } from "./s3.ts";
import { sqsQueue } from "./sqs.ts";
import { secret } from "./secretsmanager.ts";
import { snsTopic } from "./sns.ts";
import { dynamoTable } from "./dynamodb.ts";
import { ssmParameter } from "./ssm.ts";
import { kmsKey } from "./kms.ts";
import { iamRole, iamUser, iamPolicy, iamRolePolicyAttachment } from "./iam.ts";
import { hostedZone, recordSet } from "./route53.ts";
import { vpc, subnet, securityGroup, ec2Instance } from "./ec2.ts";
import { ecsCluster, ecsTaskDefinition, ecsService } from "./ecs.ts";
import { lambdaFunction } from "./lambda.ts";
import { cognitoUserPool, cognitoUserPoolClient } from "./cognito.ts";
import { logGroup } from "./cloudwatch_logs.ts";
import { eventBus, eventRule } from "./eventbridge.ts";
import { ecrRepository } from "./ecr.ts";
import { kinesisStream } from "./kinesis.ts";
export { s3Bucket, sqsQueue, secret, snsTopic, dynamoTable, ssmParameter, kmsKey, iamRole, logGroup, eventBus, eventRule, ecrRepository, kinesisStream };
export { hostedZone, recordSet, vpc, subnet, securityGroup, ec2Instance, ecsCluster, ecsTaskDefinition, ecsService, lambdaFunction, iamUser, iamPolicy, iamRolePolicyAttachment, cognitoUserPool, cognitoUserPoolClient };
export type { AwsConfig } from "./client.ts";
export type { S3BucketProps } from "./s3.ts";
export type { SqsQueueProps } from "./sqs.ts";
export type { SecretProps } from "./secretsmanager.ts";
export type { SnsTopicProps } from "./sns.ts";
export type { DynamoTableProps } from "./dynamodb.ts";
export type { SsmParameterProps } from "./ssm.ts";
export type { KmsKeyProps } from "./kms.ts";
export type { IamRoleProps, IamUserProps, IamPolicyProps, IamRolePolicyAttachmentProps } from "./iam.ts";
export type { HostedZoneProps, RecordSetProps } from "./route53.ts";
export type { VpcProps, SubnetProps, SecurityGroupProps, Ec2InstanceProps } from "./ec2.ts";
export type { EcsClusterProps, EcsTaskDefinitionProps, EcsServiceProps } from "./ecs.ts";
export type { LambdaFunctionProps } from "./lambda.ts";
export type { CognitoUserPoolProps, CognitoUserPoolClientProps } from "./cognito.ts";
export type { LogGroupProps } from "./cloudwatch_logs.ts";
export type { EventBusProps, EventRuleProps } from "./eventbridge.ts";
export type { EcrRepositoryProps } from "./ecr.ts";
export type { KinesisStreamProps } from "./kinesis.ts";
/**
 * Narrow AWS resource factories for trusted loopback Floci only; no production signing.
 * Calls register desired state, not immediate IO. EventBridge targets are unmanaged.
 * KMS destroy schedules deletion; Secrets Manager destroy permanently removes secrets.
 * @example
 * import { aws } from "./providers/aws/mod.ts";
 * const bucket = aws.s3Bucket("demo.bucket", { region: "us-east-1", name: "demo-data" });
 */
export const aws = {
  hostedZone, recordSet, vpc, subnet, securityGroup, ec2Instance,
  ecsCluster, ecsTaskDefinition, ecsService, lambdaFunction,
  iamUser, iamPolicy, iamRolePolicyAttachment, cognitoUserPool, cognitoUserPoolClient,
  /**
   * Owns an empty bucket; deletion refuses nonempty buckets.
   * @param fqn Unique realm resource identity.
   * @param props Region, loopback endpoint and bucket name.
   * @returns A resource handle with a name output.
   */
  s3Bucket,
  /**
   * Owns configured queue attributes; FIFO changes replace the queue.
   * @param fqn Unique realm resource identity.
   * @param props Region, queue name and explicitly managed attributes.
   * @returns A resource handle with queue identity outputs.
   */
  sqsQueue,
  /**
   * Owns secret metadata, never secret payloads or versions.
   * @param fqn Unique realm resource identity.
   * @param props Region, name and optional description.
   * @returns A handle for metadata outputs; destroy is permanent.
   */
  secret,
  /**
   * Owns topic existence, not subscriptions or topic attributes.
   * @param fqn Unique realm resource identity.
   * @param props Region and topic name.
   * @returns A resource handle with topic identity outputs.
   */
  snsTopic,
  /**
   * Owns a PAY_PER_REQUEST table; schema changes replace it.
   * @param fqn Unique realm resource identity.
   * @param props Region, name, attribute definitions and key schema.
   * @returns A table handle; creation does not wait for ACTIVE.
   */
  dynamoTable,
  /**
   * Owns a parameter; sensitive values require secret handles and are not outputs.
   * @param fqn Unique realm resource identity.
   * @param props Region, name, value and parameter type.
   * @returns A metadata handle; value comparison is excluded from drift.
   */
  ssmParameter,
  /**
   * Owns symmetric-key metadata; destroy schedules deletion rather than erasing immediately.
   * @param fqn Unique realm resource identity.
   * @param props Region, description and deletion window (7–30 days, default 30).
   * @returns A handle with key identity/status metadata.
   */
  kmsKey,
  /**
   * Owns a role's trust policy, not attached policies.
   * @param fqn Unique realm resource identity.
   * @param props Region, role name and assume-role policy document.
   * @returns A role handle; remove attached policies before destroy.
   */
  iamRole,
  /**
   * Owns a log group; omitted retention keeps logs indefinitely.
   * @param fqn Unique realm resource identity.
   * @param props Region, name and optional retentionInDays.
   * @returns A log-group handle; destroy removes its logs.
   */
  logGroup,
  /**
   * Owns a custom event bus; renaming replaces it.
   * @param fqn Unique realm resource identity.
   * @param props Region and bus name.
   * @returns A bus handle for wiring rule inputs.
   */
  eventBus,
  /**
   * Owns rule pattern/schedule, description and enabled state, not targets.
   * @param fqn Unique realm resource identity.
   * @param props Region, bus identity and rule configuration.
   * @returns A rule handle.
   */
  eventRule,
  /**
   * Owns an empty repository; tag-mutability changes replace it.
   * @param fqn Unique realm resource identity.
   * @param props Region, name and optional tag mutability.
   * @returns A repository handle; nonempty deletion is refused.
   */
  ecrRepository,
  /**
   * Owns a provisioned stream; shard-count changes replace it.
   * @param fqn Unique realm resource identity.
   * @param props Region, stream name and shard count.
   * @returns A stream handle; registered consumers prevent deletion.
   */
  kinesisStream,
};
