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

export interface DnsRecordSetProps extends RestProps {
  managedZone: string;
  type: string;
  ttl: number;
  rrdatas: string[];
}
const records = (p: DnsRecordSetProps) => `/dns/v1/projects/${encodeURIComponent(p.project)}/managedZones/${encodeURIComponent(p.managedZone)}/rrsets`;
const recordPath = (p: DnsRecordSetProps) => `${records(p)}/${encodeURIComponent(p.name)}/${encodeURIComponent(p.type)}`;
const recordBody = (p: DnsRecordSetProps) => ({ name: p.name, type: p.type, ttl: p.ttl, rrdatas: p.rrdatas });
/** Own one DNS name/type record set; names must end in a dot. */
export function dnsRecordSet(fqn: string, props: DnsRecordSetProps) {
  if (!props.name.endsWith("."))
    throw new Error("GCP DNS record name must end in a dot");
  return restResource(fqn, "dnsRecordSet", props, {
    service: "dns", path: recordPath, fields: ["ttl", "rrdatas"], replace: ["managedZone", "type"],
    create: (p) => ({ path: records(p), json: recordBody(p) }),
    update: (p) => ({ path: `${recordPath(p)}?updateMask=ttl,rrdatas`, json: recordBody(p) }),
  });
}
