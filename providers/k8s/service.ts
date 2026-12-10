import { declare } from "./client.ts";
import type { K8sProps } from "./client.ts";
/** Declare a Service. Updates preserve omitted API-assigned address/family fields. */
export function service(fqn: string, props: K8sProps) {
  return declare(fqn, props, "service", "/api/v1", "services");
}
