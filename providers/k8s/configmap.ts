import { declare } from "./client.ts";
import type { K8sProps } from "./client.ts";
/** Declare a ConfigMap in the selected namespace. Values are not secret or sealed. */
export function configMap(fqn: string, props: K8sProps) {
  return declare(fqn, props, "configMap", "/api/v1", "configmaps");
}
