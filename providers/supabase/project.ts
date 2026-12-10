import { realm } from "vael:realm";
import type { SecretRef } from "vael:realm";
import { request, object, text } from "./client.ts";
import type { SupabaseAuth } from "./client.ts";

/** Region and initial DB password are creation settings; changing either replaces the project. */
export interface ProjectProps extends SupabaseAuth { name: string; organization_slug: string; region: string; db_pass: SecretRef }
interface State { id: string; name: string }
const path = (state: State) => `/projects/${encodeURIComponent(state.id)}`;
const stateOf = (value: unknown): State => {
  const data = object(value);
  return { id: text(data.ref ?? data.id), name: text(data.name) };
};
/** Manage a project; creation can return before it is healthy. Destroy deletes all project data. */
export function project(fqn: string, props: ProjectProps) {
  return realm.resource<ProjectProps, State>(fqn, {
    type: "supabase.project", inputs: props, replaceOnChange: ["baseUrl", "organization_slug", "region", "db_pass"],
    async create({ inputs: p }) {
      const response = await request(p, "/projects", { method: "POST", json: { name: p.name, organization_slug: p.organization_slug, region: p.region, db_pass: p.db_pass } });
      return { outputs: stateOf(response.json) };
    },
    async read({ inputs: p, state }) {
      if (!state)
        return { exists: false };
      const response = await request(p, path(state), { method: "GET" });
      if (response.status === 404)
        return { exists: false };
      const data = object(response.json);
      return { exists: true, outputs: stateOf(data), observedInputs: {
        name: text(data.name), organization_slug: data.organization_slug as string, region: data.region as string,
      } };
    },
    async update({ inputs: p, state }) {
      if (!state)
        throw new Error("SUPABASE_STATE: update requires state");
      return { outputs: stateOf((await request(p, path(state), { method: "PATCH", json: { name: p.name } })).json) };
    },
    async delete({ inputs: p, state }) {
      if (state)
        await request(p, path(state), { method: "DELETE" });
    },
  });
}
