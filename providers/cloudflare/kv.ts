import { realm } from "vael:realm";
import { request, result } from "./client.ts";
import type { CloudflareAuth } from "./client.ts";

export interface KvProps extends CloudflareAuth { accountId: string; title: string }
interface KvState { id: string; title: string }
const path = (p: KvProps) => `/accounts/${encodeURIComponent(p.accountId)}/storage/kv/namespaces`;

/** Declare a Cloudflare KV namespace. */
export function kvNamespace(fqn: string, props: KvProps) {
  return realm.resource<KvProps, KvState>(fqn, {
    type: "cloudflare.kvNamespace", inputs: props, replaceOnChange: ["accountId"],
    async create({ inputs }) { const r = await request(inputs, path(inputs), { method: "POST", json: { title: inputs.title } }); return { outputs: result<KvState>(r.json) }; },
    async read({ inputs, state }) {
      if (!state)
        return { exists: false };
      const r = await request(inputs, `${path(inputs)}/${encodeURIComponent(state.id)}`);
      if (r.status === 404)
        return { exists: false };
      const outputs = result<KvState>(r.json); return { exists: true, outputs, observedInputs: { title: outputs.title } };
    },
    async update({ inputs, state }) {
      if (!state)
        throw new Error("Cannot update KV namespace without state");
      const r = await request(inputs, `${path(inputs)}/${encodeURIComponent(state.id)}`, { method: "PUT", json: { title: inputs.title } });
      return { outputs: result<KvState>(r.json) };
    },
    async delete({ inputs, state }) { if (state)
      await request(inputs, `${path(inputs)}/${encodeURIComponent(state.id)}`, { method: "DELETE" }); },
  });
}
