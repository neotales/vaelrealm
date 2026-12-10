import { declare } from "./client.ts";
import type { K8sProps } from "./client.ts";

/** Declare a batch/v1 Job. The API rejects immutable template edits. */
export function job(fqn: string, props: K8sProps) {
  return declare(fqn, props, "job", "/apis/batch/v1", "jobs");
}

/** Declare a batch/v1 CronJob. */
export function cronJob(fqn: string, props: K8sProps) {
  return declare(fqn, props, "cronJob", "/apis/batch/v1", "cronjobs");
}
