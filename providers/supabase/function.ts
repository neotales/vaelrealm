import { realm } from "vael:realm";
import { request, object, text } from "./client.ts";
import type { SupabaseAuth } from "./client.ts";

/** Legacy JSON function body is non-secret source code. Use project secrets for credentials. */
export interface FunctionProps extends SupabaseAuth { projectRef: string; slug: string; name: string; body: string; verify_jwt?: boolean }
interface State { id: string; slug: string; name: string }
const collection = (p: FunctionProps) => `/projects/${encodeURIComponent(p.projectRef)}/functions`;
const path = (p: FunctionProps) => `${collection(p)}/${encodeURIComponent(p.slug)}`;
const stateOf = (value: unknown): State => {
  const data = object(value);
  return { id: text(data.id), slug: text(data.slug), name: text(data.name) };
};
/** Manage a function using the legacy JSON create/update API; source is never output. */
export function edgeFunction(fqn: string, props: FunctionProps) {
  return realm.resource<FunctionProps, State>(fqn, {
    type: "supabase.function", inputs: props, replaceOnChange: ["baseUrl", "projectRef", "slug"],
    async create({ inputs: p }) {
      return { outputs: stateOf((await request(p, collection(p), { method: "POST", json: { slug: p.slug, name: p.name, body: p.body, verify_jwt: p.verify_jwt } })).json) };
    },
    async read({ inputs: p, state }) {
      if (!state)
        return { exists: false };
      const response = await request(p, path(p), { method: "GET" });
      if (response.status === 404)
        return { exists: false };
      const data = object(response.json);
      return { exists: true, outputs: stateOf(data), observedInputs: { slug: text(data.slug), name: text(data.name), verify_jwt: data.verify_jwt as boolean } };
    },
    async update({ inputs: p, state }) {
      if (!state)
        throw new Error("SUPABASE_STATE: update requires state");
      return { outputs: stateOf((await request(p, path(p), { method: "PATCH", json: { name: p.name, body: p.body, verify_jwt: p.verify_jwt } })).json) };
    },
    async delete({ inputs: p, state }) {
      if (state)
        await request(p, path(p), { method: "DELETE" });
    },
  });
}
