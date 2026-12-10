import { declare } from "./client.ts";
import type { UnifiAuth } from "./client.ts";

/** Legacy firewall rule configuration, not the newer zone-based policy API. */
export interface FirewallRuleProps extends UnifiAuth {
  name: string; ruleset: "WAN_IN" | "WAN_OUT" | "WAN_LOCAL" | "LAN_IN" | "LAN_OUT" | "LAN_LOCAL" | "GUEST_IN" | "GUEST_OUT" | "GUEST_LOCAL";
  rule_index: number; action: "accept" | "drop" | "reject"; enabled?: boolean;
  protocol?: string; src_address?: string; dst_address?: string; dst_port?: string;
  src_firewallgroup_ids?: string[]; dst_firewallgroup_ids?: string[];
}
const body = (p: FirewallRuleProps) => ({
  name: p.name, ruleset: p.ruleset, rule_index: p.rule_index, action: p.action,
  enabled: p.enabled ?? true, protocol: p.protocol ?? "all",
  src_address: p.src_address, dst_address: p.dst_address, dst_port: p.dst_port,
  src_firewallgroup_ids: p.src_firewallgroup_ids, dst_firewallgroup_ids: p.dst_firewallgroup_ids,
});
/** Manage a legacy firewall rule. Apply/delete can interrupt network access. */
export function firewallRule(fqn: string, props: FirewallRuleProps) {
  if (!Number.isInteger(props.rule_index) || props.rule_index < 0)
    throw new Error("UNIFI_INPUT: rule_index must be a nonnegative integer");
  return declare(fqn, props, "firewallRule", "firewallrule", body,
    (data, p) => Object.fromEntries(Object.keys(body(p)).filter((key) => body(p)[key as keyof ReturnType<typeof body>] !== undefined).map((key) => [key, data[key]])) as Partial<FirewallRuleProps>);
}
