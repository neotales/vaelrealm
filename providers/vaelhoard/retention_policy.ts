import { declare } from "./client.ts";
import type { VaelhoardProps } from "./client.ts";
/** Native retention-policy configuration. Applying it may enable remote artifact deletion. */
export interface RetentionPolicyProps extends VaelhoardProps {}
/** Declare /api/v1/retention-policies; reads do not execute retention or detect configuration drift. */
export function retentionPolicy(fqn: string, props: RetentionPolicyProps) {
  return declare(fqn, props, "retentionPolicy", "retention-policies");
}
