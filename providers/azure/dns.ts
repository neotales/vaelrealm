import { armDocument, groupResourcePath } from "./arm_document.ts";
import type { ArmDocumentProps } from "./arm_document.ts";

export interface DnsZoneProps extends ArmDocumentProps {
  resourceGroup: string;
  /** Azure public DNS zones use global; defaults to global. */
  location?: string;
}
export interface DnsRecordSetProps extends ArmDocumentProps {
  resourceGroup: string;
  zoneName: string;
  recordType: "A" | "AAAA" | "CAA" | "CNAME" | "MX" | "NS" | "PTR" | "SRV" | "TXT";
  /** ARM record-set properties: TTL in seconds and matching ARecords/AAAARecords/etc. */
  properties: {
    TTL: number;
    metadata?: Record<string, string>;
    ARecords?: { ipv4Address: string }[];
    AAAARecords?: { ipv6Address: string }[];
    CNAMERecord?: { cname: string };
    MXRecords?: { preference: number; exchange: string }[];
    NSRecords?: { nsdname: string }[];
    PTRRecords?: { ptrdname: string }[];
    SRVRecords?: { priority: number; weight: number; port: number; target: string }[];
    TXTRecords?: { value: string[] }[];
    caaRecords?: { flags: number; tag: string; value: string }[];
  };
}

/** Own a public DNS zone; destroy removes all record sets, including unmanaged ones. */
export function dnsZone(fqn: string, props: DnsZoneProps) {
  return armDocument(fqn, { ...props, location: props.location ?? "global" }, "azure.dnsZone",
    (p) => groupResourcePath(p, "Microsoft.Network/dnsZones", "2018-05-01"),
    (p) => ({ location: p.location, tags: p.tags ?? {}, properties: { zoneType: "Public" } }));
}

/** Own one DNS record set; name is relative to zone (use @ for apex), not an FQDN. */
export function dnsRecordSet(fqn: string, props: DnsRecordSetProps) {
  return armDocument(fqn, props, "azure.dnsRecordSet",
    (p) => groupResourcePath(p, `Microsoft.Network/dnsZones/${encodeURIComponent(p.zoneName)}/${encodeURIComponent(p.recordType)}`, "2018-05-01"),
    (p) => ({ properties: p.properties }), ["zoneName", "recordType"]);
}
