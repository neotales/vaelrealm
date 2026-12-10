import { realm } from "vael:realm";
import { request, result } from "./client.ts";
import type { CloudflareAuth } from "./client.ts";

export interface R2Props extends CloudflareAuth { accountId: string; name: string; location?: string }
interface R2State { name: string; location?: string }
const path = (p: R2Props) => `/accounts/${encodeURIComponent(p.accountId)}/r2/buckets`;

/** Declare a Cloudflare R2 bucket. Bucket identity changes require replacement. */
export function r2Bucket(fqn: string, props: R2Props) {
  return realm.resource<R2Props, R2State>(fqn, {
    type: "cloudflare.r2Bucket", inputs: props, replaceOnChange: ["accountId", "name", "location"],
    async create({ inputs }) { const r = await request(inputs, path(inputs), { method: "POST", json: { name: inputs.name, location: inputs.location } }); return { outputs: result<R2State>(r.json) }; },
    async read({ inputs, state }) {
      if (!state)
        return { exists: false };
      const r = await request(inputs, `${path(inputs)}/${encodeURIComponent(state.name)}`);
      if (r.status === 404)
        return { exists: false };
      const outputs = result<R2State>(r.json); return { exists: true, outputs, observedInputs: { name: outputs.name } };
    },
    async delete({ inputs, state }) { if (state)
      await request(inputs, `${path(inputs)}/${encodeURIComponent(state.name)}`, { method: "DELETE" }); },
  });
}
