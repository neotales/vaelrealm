import { dnsNameservers } from "./dns_nameservers.ts";
import { aclPolicy } from "./acl_policy.ts";
export { dnsNameservers, aclPolicy };
export type { TailscaleAuth } from "./client.ts";
export type { DnsNameserversProps } from "./dns_nameservers.ts";
export type { AclPolicyProps } from "./acl_policy.ts";
/** Tailscale v2 tailnet configuration resources. */
export const tailscale = { dnsNameservers, aclPolicy };
