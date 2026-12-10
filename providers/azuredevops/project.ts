import { realm } from "vael:realm";
import { request, object, id, finishOperation } from "./client.ts";
import type { AzureDevopsAuth } from "./client.ts";

/** Process template ID is required at creation; identity changes replace the project. */
export interface ProjectProps extends AzureDevopsAuth { name: string; processTemplateId: string; description?: string; visibility?: "private" | "public" }
interface State { id: string; name: string }
const path = (key: string) => `/_apis/projects/${encodeURIComponent(key)}`;
/** Manage a project. Destroy permanently deletes the project and its repositories. */
export function project(fqn: string, props: ProjectProps) {
  return realm.resource<ProjectProps, State>(fqn, {
    type: "azuredevops.project", inputs: props, replaceOnChange: ["organization", "baseUrl", "name", "processTemplateId"],
    async create({ inputs: p }) {
      const response = await request(p, "/_apis/projects", { method: "POST", json: {
        name: p.name, description: p.description, visibility: p.visibility,
        capabilities: { versioncontrol: { sourceControlType: "Git" }, processTemplate: { templateTypeId: p.processTemplateId } },
      } });
      await finishOperation(p, response.json);
      const data = object((await request(p, path(p.name), { method: "GET" })).json);
      return { outputs: { id: id(data.id), name: id(data.name) } };
    },
    async read({ inputs: p, state }) {
      if (!state)
        return { exists: false };
      const response = await request(p, path(state.id), { method: "GET" });
      if (response.status === 404)
        return { exists: false };
      const data = object(response.json);
      return { exists: true, outputs: { id: id(data.id), name: id(data.name) }, observedInputs: { name: id(data.name), description: data.description as string ?? "", visibility: data.visibility as "private" | "public" } };
    },
    async update({ inputs: p, state }) {
      if (!state)
        throw new Error("AZUREDEVOPS_STATE: update requires state");
      const response = await request(p, path(state.id), { method: "PATCH", json: { description: p.description, visibility: p.visibility } });
      await finishOperation(p, response.json);
      return { outputs: state };
    },
    async delete({ inputs: p, state }) {
      if (!state)
        return;
      const response = await request(p, path(state.id), { method: "DELETE" });
      if (response.status !== 404)
        await finishOperation(p, response.json);
    },
  });
}
