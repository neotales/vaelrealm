import { realm } from "vael:realm";
import { recordKey, request } from "./client.ts";
import type { CoreDnsAuth } from "./client.ts";
/** SkyDNS service message, not a generic DNS RR. host supports A/AAAA/CNAME/SRV targets. */
export interface SkyDnsRecord {
  host?: string;
  port?: number;
  priority?: number;
  weight?: number;
  text?: string;
  ttl?: number;
  mail?: boolean;
}
/** member distinguishes multiple records at the same DNS owner name. TTL is DNS TTL, not an etcd lease. */
export interface RecordProps extends CoreDnsAuth {
  name: string;
  member?: string;
  value: SkyDnsRecord;
}
interface State {
  key: string;
  value: SkyDnsRecord;
}
/** Own one SkyDNS JSON key through a v2-compatible bridge; reads are strictly GET. */
export function record(fqn: string, props: RecordProps) {
  recordKey(props.name, props.member);
  const key = (p: RecordProps) => recordKey(p.name, p.member);
  const write = async (p: RecordProps) => {
    await request(p, key(p), "PUT", p.value);
    return { outputs: { key: key(p), value: p.value } };
  };
  return realm.resource<RecordProps, State>(fqn, {
    type: "coredns.record",
    inputs: props,
    replaceOnChange: ["baseUrl", "name", "member"],
    async create({ inputs }) {
      return await write(inputs);
    },
    async read({ inputs }) {
      const r = await request(inputs, key(inputs));
      if (r.status === 404)
        return { exists: false };
      const raw = (r.json as { node?: { value?: string } })?.node?.value;
      if (typeof raw !== "string") {
        throw new Error("COREDNS_RESPONSE: missing key value");
      }
      let value: SkyDnsRecord;
      try {
        value = JSON.parse(raw);
      } catch {
        throw new Error("COREDNS_RESPONSE: invalid SkyDNS JSON");
      }
      if (!value || typeof value !== "object" || Array.isArray(value)) {
        throw new Error("COREDNS_RESPONSE: expected SkyDNS object");
      }
      return {
        exists: true,
        outputs: { key: key(inputs), value },
        observedInputs: { value },
      };
    },
    async update({ inputs }) {
      return await write(inputs);
    },
    async delete({ inputs }) {
      await request(inputs, key(inputs), "DELETE");
    },
  });
}
