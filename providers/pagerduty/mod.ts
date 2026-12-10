import { service } from "./service.ts";
import { escalationPolicy } from "./escalation_policy.ts";
export { service, escalationPolicy };
export type { PagerdutyAuth } from "./client.ts";
export type { ServiceProps } from "./service.ts";
export type { EscalationPolicyProps, EscalationRule } from "./escalation_policy.ts";
/** PagerDuty v2 resource declarations. */
export const pagerduty = { service, escalationPolicy };
