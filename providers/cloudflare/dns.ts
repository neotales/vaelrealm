import { realm } from "vael:realm";
import type { ReadResult } from "vael:realm";
import { request, result } from "./client.ts";
import type { CloudflareAuth } from "./client.ts";

export interface DnsProps extends CloudflareAuth { zoneId: string; name: string; type: string; content: string; ttl?: number; proxied?: boolean }
interface DnsState { id: string; name: string; type: string; content: string; ttl?: number; proxied?: boolean }
const collection = (p: DnsProps) => `/zones/${encodeURIComponent(p.zoneId)}/dns_records`;
const payload = (p: Pick<DnsProps, "name" | "type" | "content" | "ttl" | "proxied">) => ({ name: p.name, type: p.type, content: p.content, ttl: p.ttl, proxied: p.proxied });

/** Declare a Cloudflare DNS record with conditional reads. */
export function dnsRecord(fqn: string, props: DnsProps) {
  return realm.resource<DnsProps, DnsState>(fqn, {
    type: "cloudflare.dnsRecord", inputs: props, replaceOnChange: ["zoneId"],
    async create({ inputs }) {
      const res = await request(inputs, collection(inputs), { method: "POST", json: payload(inputs) });
      return { outputs: result<DnsState>(res.json), etag: res.etag };
    },
    async read({ inputs, state, etag }) {
      if (!state) return { exists: false };
      const res = await request(inputs, `${collection(inputs)}/${encodeURIComponent(state.id)}`, { ifNoneMatch: etag });
      if (res.notModified || res.status === 304) return { exists: true, unchanged: true, etag: res.etag ?? etag };
      if (res.status === 404) return { exists: false };
      const outputs = result<DnsState>(res.json);
      return { exists: true, outputs, observedInputs: payload(outputs), etag: res.etag };
    },
    async update({ inputs, state }) {
      if (!state) throw new Error("Cannot update DNS record without state");
      const res = await request(inputs, `${collection(inputs)}/${encodeURIComponent(state.id)}`, { method: "PUT", json: payload(inputs) });
      return { outputs: result<DnsState>(res.json), etag: res.etag };
    },
    async delete({ inputs, state }) {
      if (state) await request(inputs, `${collection(inputs)}/${encodeURIComponent(state.id)}`, { method: "DELETE" });
    },
    async batchRead(items) {
      const output: Record<string, ReadResult<DnsProps, DnsState>> = {};
      // Keep credentials and endpoint boundaries separate even when zone IDs coincide.
      const groups = new Map<string, typeof items>();
      for (const item of items) {
        const token = typeof item.inputs.token === "string" ? item.inputs.token : item.inputs.token.$vaelSecret;
        const key = JSON.stringify([item.inputs.baseUrl ?? "", item.inputs.zoneId, token]);
        const group = groups.get(key) ?? [];
        group.push(item); groups.set(key, group);
      }
      for (const group of groups.values()) {
        const inputs = group[0].inputs;
        const all: DnsState[] = [];
        let page = 1;
        while (true) {
          const res = await request(inputs, `${collection(inputs)}?per_page=100${page === 1 ? "" : `&page=${page}`}`);
          if (res.status === 404) break;
          all.push(...result<DnsState[]>(res.json));
          const pages = (res.json as { result_info?: { total_pages?: number } }).result_info?.total_pages ?? 1;
          if (page >= pages) break;
          page++;
        }
        for (const item of group) {
          const found = all.find((record) => record.id === item.state?.id);
          output[item.fqn] = found ? { exists: true, outputs: found, observedInputs: payload(found) } : { exists: false };
        }
      }
      return output;
    },
  });
}
