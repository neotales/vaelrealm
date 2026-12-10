import { dnsRecord } from "./dns.ts";
import { kvNamespace } from "./kv.ts";
import { r2Bucket } from "./r2.ts";
export { dnsRecord, kvNamespace, r2Bucket };
export const cloudflare = { dnsRecord, kvNamespace, r2Bucket };
