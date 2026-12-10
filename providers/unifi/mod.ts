import { network } from "./network.ts";
import { wlan } from "./wlan.ts";
import { firewallRule } from "./firewall_rule.ts";
export { network, wlan, firewallRule };
export type { UnifiAuth } from "./client.ts";
export type { NetworkProps } from "./network.ts";
export type { WlanProps } from "./wlan.ts";
export type { FirewallRuleProps } from "./firewall_rule.ts";
/** Legacy UniFi Network Controller resource declarations. */
export const unifi = { network, wlan, firewallRule };
