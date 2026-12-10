import { restResource } from "./resource.ts";
import type { RestProps } from "./resource.ts";

export interface DnsZoneProps extends RestProps { dnsName: string; description: string }
const collection = (p: DnsZoneProps) => `/dns/v1/projects/${encodeURIComponent(p.project)}/managedZones`;
const path = (p: DnsZoneProps) => `${collection(p)}/${encodeURIComponent(p.name)}`;
/** Public DNS zone; dnsName must end in a dot. Deletion refuses custom record sets. */
export function dnsZone(fqn: string, props: DnsZoneProps) {
  return restResource(fqn, "dnsZone", props, {
    service: "dns", path, fields: ["dnsName", "description"], replace: ["dnsName"],
    create: (p) => ({ path: collection(p), json: { name: p.name, dnsName: p.dnsName, description: p.description } }),
    update: (p) => ({ json: { description: p.description } }),
  });
}
