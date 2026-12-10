import { declare, object, text } from "./client.ts";
import type { InfluxdbAuth } from "./client.ts";

/** Retention is in seconds; zero means infinite. Organization changes replace the bucket. */
export interface BucketProps extends InfluxdbAuth { orgID: string; name: string; description?: string; retentionSeconds: number }
/** Manage a bucket; decreasing retention or destroying it permanently deletes data. */
export function bucket(fqn: string, props: BucketProps) {
  if (!Number.isSafeInteger(props.retentionSeconds) || props.retentionSeconds < 0)
    throw new Error("INFLUXDB_INPUT: retentionSeconds must be a nonnegative safe integer");
  return declare(fqn, props, {
    kind: "bucket", collection: "/buckets", replace: ["orgID"],
    body: (p, create) => ({ ...(create ? { orgID: p.orgID } : {}), name: p.name, description: p.description, retentionRules: [{ type: "expire", everySeconds: p.retentionSeconds }] }),
    observe: (data) => {
      if (!Array.isArray(data.retentionRules))
        throw new Error("INFLUXDB_RESPONSE: expected retention rules");
      const rule = data.retentionRules.find((value) => object(value).type === "expire");
      const seconds = rule === undefined ? 0 : object(rule).everySeconds;
      if (typeof seconds !== "number")
        throw new Error("INFLUXDB_RESPONSE: missing retention duration");
      return { orgID: text(data.orgID), name: text(data.name), description: data.description as string ?? "", retentionSeconds: seconds };
    },
  });
}
