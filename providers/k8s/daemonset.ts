import { declare } from "./client.ts";
import type { K8sProps } from "./client.ts";

/** Declare an apps/v1 DaemonSet. */
export function daemonSet(fqn: string, props: K8sProps) {
  return declare(fqn, props, "daemonSet", "/apis/apps/v1", "daemonsets");
}
