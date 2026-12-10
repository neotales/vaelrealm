import { realm } from "vael:realm";
import { identifier, request } from "./client.ts";
import type { ZitadelAuth } from "./client.ts";
/** A project in the scoped organization. */
export interface ProjectProps extends ZitadelAuth {
  name: string;
}
interface State {
  id: string;
  name: string;
}
/** Declare a Management API project. Deletion removes its applications and grants. */
export function project(fqn: string, props: ProjectProps) {
  const path = (s: State) =>
    `/management/v1/projects/${encodeURIComponent(s.id)}`;
  return realm.resource<ProjectProps, State>(fqn, {
    type: "zitadel.project",
    inputs: props,
    replaceOnChange: ["baseUrl", "organizationId"],
    async create({ inputs }) {
      const r = await request(inputs, "/management/v1/projects", "POST", {
        name: inputs.name,
      });
      return { outputs: { id: identifier(r.json, "id"), name: inputs.name } };
    },
    async read({ inputs, state }) {
      if (!state)
        return { exists: false };
      const r = await request(inputs, path(state));
      if (r.status === 404)
        return { exists: false };
      const name = (r.json as { project?: { name?: string } })?.project?.name;
      if (typeof name !== "string") {
        throw new Error("ZITADEL_RESPONSE: missing project name");
      }
      return {
        exists: true,
        outputs: { id: state.id, name },
        observedInputs: { name },
      };
    },
    async update({ inputs, state }) {
      if (!state)
        throw new Error("ZITADEL_STATE: missing identifier");
      await request(inputs, path(state), "PUT", { name: inputs.name });
      return { outputs: { id: state.id, name: inputs.name } };
    },
    async delete({ inputs, state }) {
      if (state)
        await request(inputs, path(state), "DELETE");
    },
  });
}
