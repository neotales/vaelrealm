import { realm } from "vael:realm";
import { data, request } from "./client.ts";
import type { ProxmoxAuth } from "./client.ts";

export interface PoolProps extends ProxmoxAuth { name: string; comment?: string }
interface PoolState { name: string; comment?: string }
/** Declare a Proxmox resource pool. */
export function pool(fqn: string, props: PoolProps) {
  return realm.resource<PoolProps, PoolState>(fqn, {
    type: "proxmox.pool", inputs: props, replaceOnChange: ["name"],
    async create({ inputs }) {
      await request(inputs, "/pools", { method: "POST", json: { poolid: inputs.name, comment: inputs.comment } });
      return { outputs: { name: inputs.name, comment: inputs.comment } };
    },
    async read({ inputs }) {
      const r = await request(inputs, `/pools/${encodeURIComponent(inputs.name)}`);
      if (r.status === 404)
        return { exists: false };
      const output = data<{ comment?: string }>(r.json);
      return { exists: true, outputs: { name: inputs.name, comment: output.comment }, observedInputs: { comment: output.comment } };
    },
    async update({ inputs }) {
      await request(inputs, `/pools/${encodeURIComponent(inputs.name)}`, { method: "PUT", json: { comment: inputs.comment ?? "" } });
      return { outputs: { name: inputs.name, comment: inputs.comment } };
    },
    async delete({ inputs }) { await request(inputs, `/pools/${encodeURIComponent(inputs.name)}`, { method: "DELETE" }); },
  });
}
