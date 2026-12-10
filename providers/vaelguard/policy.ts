import { declare } from "./client.ts";
import type { VaelguardProps } from "./client.ts";
/** Native vault access-policy configuration. */
export interface PolicyProps extends VaelguardProps {}
/** Declare /api/v1/policies with existence-only reads, not policy drift detection. */
export function policy(fqn: string, props: PolicyProps) {
  return declare(fqn, props, "policy", "policies");
}
