import { declare } from "./client.ts";
import type { K8sProps } from "./client.ts";

/** Declare a PVC. Binding/provisioning is asynchronous and storage deletion may be destructive. */
export function persistentVolumeClaim(fqn: string, props: K8sProps) {
  return declare(fqn, props, "persistentVolumeClaim", "/api/v1", "persistentvolumeclaims");
}
