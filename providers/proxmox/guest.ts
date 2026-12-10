import { realm } from "vael:realm";
import type { ReadResult } from "vael:realm";
import { data, request, wait } from "./client.ts";
import type { ProxmoxAuth } from "./client.ts";

export interface GuestProps extends ProxmoxAuth { node: string; vmid: number; config: Record<string, string | number | boolean>; started?: boolean }
interface GuestState { vmid: number; node: string; running: boolean; config?: Record<string, unknown> }
const enc = encodeURIComponent;
const path = (p: GuestProps, kind: string) => `/nodes/${enc(p.node)}/${kind}/${p.vmid}`;

/** Declare a QEMU or LXC guest. */
export function guest(fqn: string, props: GuestProps, kind: "qemu" | "lxc") {
  return realm.resource<GuestProps, GuestState>(fqn, {
    type: `proxmox.${kind}`, inputs: props, replaceOnChange: ["node", "vmid"],
    async create({ inputs }) {
      const r = await request(inputs, `/nodes/${enc(inputs.node)}/${kind}`, { method: "POST", json: { ...inputs.config, vmid: inputs.vmid } });
      await wait(inputs, inputs.node, r.json);
      if (inputs.started) { const s = await request(inputs, `${path(inputs, kind)}/status/start`, { method: "POST" }); await wait(inputs, inputs.node, s.json); }
      return { outputs: { vmid: inputs.vmid, node: inputs.node, running: !!inputs.started, config: inputs.config } };
    },
    async read({ inputs }) {
      const r = await request(inputs, `${path(inputs, kind)}/config`);
      if (r.status === 404)
        return { exists: false };
      const status = await request(inputs, `${path(inputs, kind)}/status/current`);
      if (status.status === 404)
        return { exists: false };
      const running = data<{ status: string }>(status.json).status === "running";
      return { exists: true, outputs: { vmid: inputs.vmid, node: inputs.node, running, config: data<Record<string, unknown>>(r.json) }, observedInputs: { started: running } };
    },
    async update({ inputs }) {
      const r = await request(inputs, `${path(inputs, kind)}/config`, { method: "PUT", json: inputs.config });
      await wait(inputs, inputs.node, r.json);
      if (inputs.started !== undefined) {
        const current = await request(inputs, `${path(inputs, kind)}/status/current`);
        if (current.status === 404)
          throw new Error("Proxmox guest not found");
        const running = data<{ status: string }>(current.json).status === "running";
        if (running !== inputs.started) { const s = await request(inputs, `${path(inputs, kind)}/status/${inputs.started ? "start" : "stop"}`, { method: "POST" }); await wait(inputs, inputs.node, s.json); }
      }
      return { outputs: { vmid: inputs.vmid, node: inputs.node, running: !!inputs.started, config: inputs.config } };
    },
    async delete({ inputs }) {
      const current = await request(inputs, `${path(inputs, kind)}/status/current`);
      if (current.status === 404)
        return;
      if (data<{ status: string }>(current.json).status === "running") {
        const s = await request(inputs, `${path(inputs, kind)}/status/stop`, { method: "POST" }); await wait(inputs, inputs.node, s.json);
      }
      const r = await request(inputs, path(inputs, kind), { method: "DELETE" });
      if (r.status !== 404)
        await wait(inputs, inputs.node, r.json);
    },
    async batchRead(items) {
      const results: Record<string, ReadResult<GuestProps, GuestState>> = {};
      const groups = new Map<string, typeof items>();
      for (const item of items) {
        const p = item.inputs;
        const token = typeof p.secret === "string" ? p.secret : p.secret.$vaelSecret;
        const key = JSON.stringify([p.baseUrl, p.tokenId, token, p.insecureSkipVerify]);
        const group = groups.get(key) ?? []; group.push(item); groups.set(key, group);
      }
      for (const group of groups.values()) {
        const r = await request(group[0].inputs, "/cluster/resources?type=vm");
        if (r.status === 404)
          throw new Error("Proxmox cluster resources unavailable");
        const resources = data<Array<{ vmid: number; node: string; type: string; status: string }>>(r.json);
        for (const item of group) {
          const p = item.inputs;
          const found = resources.find((v) => v.vmid === p.vmid && v.node === p.node && v.type === kind);
          if (!found) { results[item.fqn] = { exists: false }; continue; }
          const running = found.status === "running";
          // A batch observation has to carry the guest config, otherwise a
          // changed memory or core count is invisible to drift.
          const configResponse = await request(p, `${path(p, kind)}/config`);
          const config = configResponse.status === 404 ? undefined : data<Record<string, unknown>>(configResponse.json);
          results[item.fqn] = { exists: true, outputs: { ...item.state, vmid: p.vmid, node: p.node, running, ...(config === undefined ? {} : { config }) }, observedInputs: { started: running } };
        }
      }
      return results;
    },
  });
}
