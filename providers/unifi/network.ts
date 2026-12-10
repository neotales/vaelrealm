import { declare } from "./client.ts";
import type { UnifiAuth } from "./client.ts";

/** Legacy network configuration; IP ranges use controller-native strings. */
export interface NetworkProps extends UnifiAuth {
  name: string; purpose: "corporate" | "guest" | "vlan-only";
  vlan_enabled?: boolean; vlan?: number; ip_subnet?: string;
  dhcpd_enabled?: boolean; dhcpd_start?: string; dhcpd_stop?: string;
}
const body = (p: NetworkProps) => ({
  name: p.name, purpose: p.purpose, vlan_enabled: p.vlan_enabled, vlan: p.vlan,
  ip_subnet: p.ip_subnet, dhcpd_enabled: p.dhcpd_enabled, dhcpd_start: p.dhcpd_start, dhcpd_stop: p.dhcpd_stop,
});
/** Manage a networkconf resource. Changes can disconnect controller clients. */
export function network(fqn: string, props: NetworkProps) {
  if (props.vlan !== undefined && (!Number.isInteger(props.vlan) || props.vlan < 1 || props.vlan > 4094))
    throw new Error("UNIFI_INPUT: VLAN must be an integer from 1 to 4094");
  return declare(fqn, props, "network", "networkconf", body,
    (data, p) => Object.fromEntries(Object.keys(body(p)).filter((key) => body(p)[key as keyof ReturnType<typeof body>] !== undefined).map((key) => [key, data[key]])) as Partial<NetworkProps>);
}
