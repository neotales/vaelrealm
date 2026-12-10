import { declare, object } from "./client.ts";
import type { PagerdutyAuth } from "./client.ts";

/** Targets must reference existing PagerDuty users or schedules. */
export interface EscalationRule { escalation_delay_in_minutes: number; targets: Array<{ id: string; type: "user_reference" | "schedule_reference" }> }
/** At least one escalation rule is required. */
export interface EscalationPolicyProps extends PagerdutyAuth { name: string; description?: string; num_loops?: number; escalation_rules: EscalationRule[] }
/** Manage an escalation policy; deleting an in-use policy can be refused by PagerDuty. */
export function escalationPolicy(fqn: string, props: EscalationPolicyProps) {
  if (!props.escalation_rules.length)
    throw new Error("PAGERDUTY_INPUT: escalation policy requires a rule");
  return declare(fqn, props, "escalationPolicy", "/escalation_policies", "escalation_policy",
    (p) => ({ type: "escalation_policy", name: p.name, description: p.description, num_loops: p.num_loops, escalation_rules: p.escalation_rules }),
    (data) => {
      if (!Array.isArray(data.escalation_rules))
        throw new Error("PAGERDUTY_RESPONSE: missing escalation rules");
      return {
        name: data.name as string, description: data.description as string ?? "", num_loops: data.num_loops as number,
        escalation_rules: data.escalation_rules.map((value) => {
          const rule = object(value);
          if (!Array.isArray(rule.targets))
            throw new Error("PAGERDUTY_RESPONSE: missing escalation targets");
          return {
            escalation_delay_in_minutes: rule.escalation_delay_in_minutes as number,
            targets: rule.targets.map((target) => {
              const data = object(target);
              return { id: data.id as string, type: data.type as "user_reference" | "schedule_reference" };
            }),
          };
        }),
      };
    });
}
