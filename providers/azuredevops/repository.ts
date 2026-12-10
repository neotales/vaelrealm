import { realm } from "vael:realm";
import { request, object, id } from "./client.ts";
import type { AzureDevopsAuth } from "./client.ts";

/** projectId is the owning project's GUID. */
export interface RepositoryProps extends AzureDevopsAuth { projectId: string; name: string; defaultBranch?: string }
interface State { id: string; name: string }
const collection = (p: RepositoryProps) => `/${encodeURIComponent(p.projectId)}/_apis/git/repositories`;
/** Manage a Git repository; defaultBranch must reference an existing full Git ref. */
export function repository(fqn: string, props: RepositoryProps) {
  return realm.resource<RepositoryProps, State>(fqn, {
    type: "azuredevops.repository", inputs: props, replaceOnChange: ["organization", "baseUrl", "projectId"],
    async create({ inputs: p }) {
      const data = object((await request(p, collection(p), { method: "POST", json: { name: p.name, project: { id: p.projectId } } })).json);
      const outputs = { id: id(data.id), name: id(data.name) };
      if (p.defaultBranch)
        await request(p, `${collection(p)}/${encodeURIComponent(outputs.id)}`, { method: "PATCH", json: { defaultBranch: p.defaultBranch } });
      return { outputs };
    },
    async read({ inputs: p, state }) {
      if (!state)
        return { exists: false };
      const response = await request(p, `${collection(p)}/${encodeURIComponent(state.id)}`, { method: "GET" });
      if (response.status === 404)
        return { exists: false };
      const data = object(response.json);
      return { exists: true, outputs: { id: id(data.id), name: id(data.name) }, observedInputs: { name: id(data.name), defaultBranch: data.defaultBranch as string } };
    },
    async update({ inputs: p, state }) {
      if (!state)
        throw new Error("AZUREDEVOPS_STATE: update requires state");
      const data = object((await request(p, `${collection(p)}/${encodeURIComponent(state.id)}`, { method: "PATCH", json: { name: p.name, defaultBranch: p.defaultBranch } })).json);
      return { outputs: { id: id(data.id), name: id(data.name) } };
    },
    async delete({ inputs: p, state }) {
      if (state)
        await request(p, `${collection(p)}/${encodeURIComponent(state.id)}`, { method: "DELETE" });
    },
  });
}
