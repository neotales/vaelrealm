import { record } from "./record.ts";
export { record };
export { recordKey } from "./client.ts";
export type { CoreDnsAuth } from "./client.ts";
export type { RecordProps, SkyDnsRecord } from "./record.ts";
/** SkyDNS records via an etcd v2-compatible HTTP bridge. */
export const coredns = { record };
