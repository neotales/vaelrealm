import { realm } from "vael:realm";
import { request, object, uid } from "./client.ts";
import type { GrafanaAuth } from "./client.ts";

/** Stable UID is caller-owned; changes replace the folder. */
export interface FolderProps extends GrafanaAuth { uid: string; title: string }
interface State { uid: string; title: string; version?: number }
const path = (p: FolderProps) => `/api/folders/${encodeURIComponent(p.uid)}`;
const stateOf = (value: unknown): State => {
  const data = object(value);
  return { uid: uid(data.uid), title: uid(data.title), version: typeof data.version === "number" ? data.version : undefined };
};
/** Manage a folder; destroy also deletes dashboards in the folder. */
export function folder(fqn: string, props: FolderProps) {
  return realm.resource<FolderProps, State>(fqn, {
    type: "grafana.folder", inputs: props, replaceOnChange: ["baseUrl", "uid"],
    async create({ inputs: p }) {
      return { outputs: stateOf((await request(p, "/api/folders", { method: "POST", json: { uid: p.uid, title: p.title } })).json) };
    },
    async read({ inputs: p, state }) {
      if (!state)
        return { exists: false };
      const response = await request(p, path(p), { method: "GET" });
      if (response.status === 404)
        return { exists: false };
      const outputs = stateOf(response.json);
      return { exists: true, outputs, observedInputs: { uid: outputs.uid, title: outputs.title } };
    },
    async update({ inputs: p, state }) {
      if (!state)
        throw new Error("GRAFANA_STATE: update requires state");
      return { outputs: stateOf((await request(p, path(p), { method: "PUT", json: { title: p.title, version: state.version, overwrite: false } })).json) };
    },
    async delete({ inputs: p, state }) {
      if (state)
        await request(p, path(p), { method: "DELETE" });
    },
  });
}
