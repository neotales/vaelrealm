import { bucket } from "./bucket.ts";
import { org } from "./org.ts";
export { bucket, org };
export type { InfluxdbAuth } from "./client.ts";
export type { BucketProps } from "./bucket.ts";
export type { OrgProps } from "./org.ts";
/** InfluxDB OSS v2 metadata resources. */
export const influxdb = { bucket, org };
