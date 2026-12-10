import { declare } from "./client.ts";
import type { K8sProps } from "./client.ts";

/** Declare an apps/v1 StatefulSet. Immutable spec edits require replacement. */
export function statefulSet(fqn: string, props: K8sProps) {
  return declare(fqn, props, "statefulSet", "/apis/apps/v1", "statefulsets");
}
