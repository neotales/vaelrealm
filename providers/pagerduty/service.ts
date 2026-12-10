import { declare, object } from "./client.ts";
import type { PagerdutyAuth } from "./client.ts";

/** A service routes incidents through an existing escalation policy. */
export interface ServiceProps extends PagerdutyAuth {
  name: string; description?: string; escalationPolicyId: string;
  auto_resolve_timeout?: number | null; acknowledgement_timeout?: number | null;
}
/** Manage an active service; integrations and their keys are not managed or persisted. */
export function service(fqn: string, props: ServiceProps) {
  return declare(fqn, props, "service", "/services", "service",
    (p) => ({
      type: "service", name: p.name, description: p.description,
      escalation_policy: { id: p.escalationPolicyId, type: "escalation_policy_reference" },
      auto_resolve_timeout: p.auto_resolve_timeout, acknowledgement_timeout: p.acknowledgement_timeout,
    }),
    (data) => ({
      name: data.name as string, description: data.description as string ?? "",
      escalationPolicyId: object(data.escalation_policy).id as string,
      auto_resolve_timeout: data.auto_resolve_timeout as number | null,
      acknowledgement_timeout: data.acknowledgement_timeout as number | null,
    }));
}
