import { declare } from "./client.ts";
import type { K8sProps } from "./client.ts";

/** Declare a cluster-scoped Namespace. Deleting it also deletes its namespaced resources. */
export function namespace(fqn: string, props: K8sProps) {
  return declare(fqn, props, "namespace", "/api/v1", "namespaces", true);
}
