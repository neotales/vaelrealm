import { storageBucket } from "./storage.ts";
import { pubsubTopic, pubsubSubscription } from "./pubsub.ts";
import { secret } from "./secretmanager.ts";
import { kmsKeyRing, kmsCryptoKey } from "./kms.ts";
import { serviceAccount, iamRole, serviceAccountKey } from "./iam.ts";
import { cloudRunService } from "./cloudrun.ts";
import { cloudFunction } from "./functions.ts";
import { gkeCluster } from "./gke.ts";
import { bigQueryDataset, bigQueryTable } from "./bigquery.ts";
import { schedulerJob } from "./scheduler.ts";
import { tasksQueue } from "./tasks.ts";
import { dnsZone, dnsRecordSet } from "./dns.ts";
import { project } from "./resourcemanager.ts";
export { kmsKeyRing, kmsCryptoKey, serviceAccount, bigQueryDataset, bigQueryTable, schedulerJob, tasksQueue, dnsZone, project };
export type { KmsKeyRingProps, KmsCryptoKeyProps } from "./kms.ts";
export { iamRole, serviceAccountKey, cloudRunService, cloudFunction, gkeCluster, dnsRecordSet };
export type { ServiceAccountProps, IamRoleProps, ServiceAccountKeyProps } from "./iam.ts";
export type { CloudRunServiceProps } from "./cloudrun.ts";
export type { CloudFunctionProps } from "./functions.ts";
export type { GkeClusterProps } from "./gke.ts";
export type { BigQueryDatasetProps, BigQueryTableProps, BigQueryField } from "./bigquery.ts";
export type { SchedulerJobProps } from "./scheduler.ts";
export type { TasksQueueProps } from "./tasks.ts";
export type { DnsZoneProps, DnsRecordSetProps } from "./dns.ts";
export type { ProjectProps } from "./resourcemanager.ts";
export { storageBucket, pubsubTopic, pubsubSubscription, secret };
/**
 * Builds explicit loopback emulator configuration; never selects production credentials.
 * @param project Emulator project ID.
 * @param endpointUrl Bare loopback HTTP origin; defaults to http://127.0.0.1:4588.
 * @returns Configuration for the GCP resource factories.
 * @example
 * import { flociConfig } from "./providers/gcp/mod.ts";
 * const local = flociConfig("demo-project");
 */
export { flociConfig } from "./client.ts";
export type { GcpConfig } from "./client.ts";
export type { StorageBucketProps } from "./storage.ts";
export type { PubsubTopicProps, PubsubSubscriptionProps } from "./pubsub.ts";
export type { SecretProps } from "./secretmanager.ts";
/**
 * GCP desired-state factories; production uses HTTPS and a SecretRef access token.
 * Floci qualifies 16 resource metadata lifecycles; Tasks/DNS REST remain unavailable.
 * Registration is deferred; timeouts can leave remote changes.
 * @example
 * import { gcp, flociConfig } from "./providers/gcp/mod.ts";
 * const bucket = gcp.storageBucket("demo.bucket", { ...flociConfig("demo-project"), name: "demo-data" });
 */
export const gcp = {
  /** Project custom role metadata; does not grant bindings. */
  iamRole,
  /** Generated key identity only; private key data is discarded, never persisted. */
  serviceAccountKey,
  /** Cloud Run v2 service metadata and container template. */
  cloudRunService,
  /** Functions v2 metadata and storage build source. */
  cloudFunction,
  /** GKE cluster labels; node count, network and description changes replace it. */
  gkeCluster,
  /** DNS record name/type set; dependsOn should include its zone. */
  dnsRecordSet,
  /**
   * Owns bucket metadata; location changes replace and nonempty deletion fails.
   * @param fqn Unique realm resource identity.
   * @param props Project, name, optional location and managed labels.
   * @returns A bucket handle; omitted labels remain unmanaged.
   */
  storageBucket,
  /**
   * Owns a Pub/Sub topic and explicitly supplied labels.
   * @param fqn Unique realm resource identity.
   * @param props Project, topic name and optional labels.
   * @returns A topic handle.
   */
  pubsubTopic,
  /**
   * Owns a subscription; topic/ack-deadline changes replace and lose backlog.
   * @param fqn Unique realm resource identity.
   * @param props Project, subscription name and topic configuration.
   * @returns A subscription handle.
   */
  pubsubSubscription,
  /**
   * Owns secret metadata, not payloads; omit labels with Floci 0.13.0.
   * @param fqn Unique realm resource identity.
   * @param props Project, name and optional labels.
   * @returns A metadata handle; deletion also removes versions.
   */
  secret,
  /**
   * Owns a key-ring state record; destroy retains the remote ring.
   * @param fqn Unique realm resource identity.
   * @param props Project, location, name and mandatory retainOnDelete:true.
   * @returns A ring handle; retained identities cannot simply be recreated.
   */
  kmsKeyRing,
  /**
   * Owns crypto-key metadata; destroy retains the remote key and versions.
   * @param fqn Unique realm resource identity.
   * @param props Project, ring, location, name and retainOnDelete:true.
   * @returns A key handle; version destruction is not scheduled.
   */
  kmsCryptoKey,
  /**
   * Owns a service account, not keys or IAM policies.
   * @param fqn Unique realm resource identity.
   * @param props Project, account name and optional descriptive metadata.
   * @returns An account handle.
   */
  serviceAccount,
  /**
   * Owns dataset metadata; deletion refuses datasets containing tables.
   * @param fqn Unique realm resource identity.
   * @param props Project, dataset name, location and optional metadata.
   * @returns A dataset handle.
   */
  bigQueryDataset,
  /**
   * Owns table metadata; schema changes replace the table and lose rows.
   * @param fqn Unique realm resource identity.
   * @param props Project, dataset, table name and schema.
   * @returns A table handle, not query results.
   */
  bigQueryTable,
  /**
   * Owns a scheduler job with a Pub/Sub target only.
   * @param fqn Unique realm resource identity.
   * @param props Project, location, schedule and fully qualified target topic.
   * @returns A job handle; target data is base64, not a secret.
   */
  schedulerJob,
  /**
   * Declares a task queue; REST is unavailable in published Floci 0.13.0.
   * @param fqn Unique realm resource identity.
   * @param props Project, location, name and queue configuration.
   * @returns A queue handle; destroy removes pending tasks.
   */
  tasksQueue,
  /**
   * Declares a DNS zone; REST is not live-qualified on Floci 0.13.0.
   * @param fqn Unique realm resource identity.
   * @param props Project, zone name and DNS name.
   * @returns A zone handle; custom record sets prevent deletion.
   */
  dnsZone,
  /**
   * Owns a project; destroy requests soft deletion, not immediate erasure.
   * @param fqn Unique realm resource identity.
   * @param props Project identity/metadata; explicitly select apiVersion:"v1" for Floci.
   * @returns A project handle; production v3 is not emulator-qualified.
   */
  project,
};
