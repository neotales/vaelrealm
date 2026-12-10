import { realm } from "vael:realm";
import type { SecretRef } from "vael:realm";
import { request, object, id } from "./client.ts";
import type { AzureDevopsAuth } from "./client.ts";

/** Variable values are write-only secret handles, never copied into state. */
export interface VariableGroupProps extends AzureDevopsAuth { projectId: string; name: string; description?: string; variables: Record<string, SecretRef> }
interface State { id: string; name: string }
const body = (p: VariableGroupProps) => ({
  name: p.name, description: p.description, type: "Vsts",
  variables: Object.fromEntries(Object.entries(p.variables).map(([key, value]) => [key, { value, isSecret: true }])),
  variableGroupProjectReferences: [{ name: p.name, projectReference: { id: p.projectId } }],
});
/** Manage a project's secret variable group. Remote value drift cannot be detected. */
export function variableGroup(fqn: string, props: VariableGroupProps) {
  return realm.resource<VariableGroupProps, State>(fqn, {
    type: "azuredevops.variableGroup", inputs: props, replaceOnChange: ["organization", "baseUrl", "projectId"],
    async create({ inputs: p }) {
      const data = object((await request(p, "/_apis/distributedtask/variablegroups", { method: "POST", json: body(p) })).json);
      return { outputs: { id: id(data.id), name: id(data.name) } };
    },
    async read({ inputs: p, state }) {
      if (!state)
        return { exists: false };
      const response = await request(p, `/${encodeURIComponent(p.projectId)}/_apis/distributedtask/variablegroups/${encodeURIComponent(state.id)}`, { method: "GET" });
      if (response.status === 404)
        return { exists: false };
      const data = object(response.json);
      return { exists: true, outputs: { id: id(data.id), name: id(data.name) }, observedInputs: { name: id(data.name), description: data.description as string ?? "" } };
    },
    async update({ inputs: p, state }) {
      if (!state)
        throw new Error("AZUREDEVOPS_STATE: update requires state");
      const data = object((await request(p, `/_apis/distributedtask/variablegroups/${encodeURIComponent(state.id)}`, { method: "PUT", json: body(p) })).json);
      return { outputs: { id: id(data.id), name: id(data.name) } };
    },
    async delete({ inputs: p, state }) {
      if (state)
        await request(p, `/_apis/distributedtask/variablegroups/${encodeURIComponent(state.id)}?projectIds=${encodeURIComponent(p.projectId)}`, { method: "DELETE" });
    },
  });
}
