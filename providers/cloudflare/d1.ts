import { realm } from "vael:realm";
import { request, result } from "./client.ts";
import type { CloudflareAuth } from "./client.ts";

export interface D1DatabaseProps extends CloudflareAuth { accountId: string; name: string }
interface State { uuid: string; name: string }
const path = (p: D1DatabaseProps) => `/accounts/${encodeURIComponent(p.accountId)}/d1/database`;
function outputs(json: unknown): State {
  const db = result<State>(json);
  if (!db?.uuid || !db.name)
    throw new Error("D1 response missing database identity");
  return { uuid: db.uuid, name: db.name };
}

/** Manage database existence, not schema or queries. Name changes replace; deletion destroys all database data. */
export function d1Database(fqn: string, props: D1DatabaseProps) {
  return realm.resource<D1DatabaseProps, State>(fqn, {
    type: "cloudflare.d1Database", inputs: props, replaceOnChange: ["baseUrl", "accountId", "name"],
    async create({ inputs }) {
      const r = await request(inputs, path(inputs), { method: "POST", json: { name: inputs.name } }); return { outputs: outputs(r.json) };
    },
    async read({ inputs, state }) {
      if (!state)
        return { exists: false };
      const r = await request(inputs, `${path(inputs)}/${encodeURIComponent(state.uuid)}`);
      if (r.status === 404)
        return { exists: false };
      const db = outputs(r.json); return { exists: true, outputs: db, observedInputs: { name: db.name } };
    },
    async delete({ inputs, state }) {
      if (state)
        await request(inputs, `${path(inputs)}/${encodeURIComponent(state.uuid)}`, { method: "DELETE" });
    },
  });
}
