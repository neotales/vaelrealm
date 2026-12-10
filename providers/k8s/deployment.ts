import { declare } from "./client.ts";
import type { K8sProps } from "./client.ts";
/** Declare an apps/v1 Deployment; completion means API acceptance, not rollout readiness. */
export function deployment(fqn: string, props: K8sProps) {
  return declare(fqn, props, "deployment", "/apis/apps/v1", "deployments");
}
