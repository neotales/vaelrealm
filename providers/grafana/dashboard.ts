import { realm } from "vael:realm";
import { request, object, uid } from "./client.ts";
import type { GrafanaAuth } from "./client.ts";

/** model is non-secret dashboard JSON; id, uid, and version are provider-controlled. */
export interface DashboardProps extends GrafanaAuth { uid: string; model: Record<string, unknown>; folderUid?: string }
interface State { uid: string; id: number; version: number }
const path = (p: DashboardProps) => `/api/dashboards/uid/${encodeURIComponent(p.uid)}`;
const stateOf = (value: unknown): State => {
  const data = object(value);
  if (typeof data.id !== "number" || typeof data.version !== "number")
    throw new Error("GRAFANA_RESPONSE: missing dashboard version or ID");
  return { uid: uid(data.uid), id: data.id, version: data.version };
};
const body = (p: DashboardProps, state: State | null) => ({
  dashboard: { ...p.model, uid: p.uid, id: state?.id ?? null, version: state?.version ?? 0 },
  folderUid: p.folderUid ?? "", overwrite: false,
});
/** Manage a legacy dashboard with optimistic version checks; outputs omit its model. */
export function dashboard(fqn: string, props: DashboardProps) {
  if (["id", "uid", "version"].some((key) => key in props.model))
    throw new Error("GRAFANA_INPUT: dashboard identity and version cannot be set in model");
  return realm.resource<DashboardProps, State>(fqn, {
    type: "grafana.dashboard", inputs: props, replaceOnChange: ["baseUrl", "uid"],
    async create({ inputs: p }) {
      return { outputs: stateOf((await request(p, "/api/dashboards/db", { method: "POST", json: body(p, null) })).json) };
    },
    async read({ inputs: p, state }) {
      if (!state)
        return { exists: false };
      const response = await request(p, path(p), { method: "GET" });
      if (response.status === 404)
        return { exists: false };
      const data = object(response.json);
      const model = object(data.dashboard);
      return { exists: true, outputs: stateOf(model), observedInputs: {
        uid: uid(model.uid), folderUid: object(data.meta).folderUid as string ?? "",
        model: Object.fromEntries(Object.keys(p.model).map((key) => [key, model[key]])),
      } };
    },
    async update({ inputs: p, state }) {
      if (!state)
        throw new Error("GRAFANA_STATE: update requires state");
      return { outputs: stateOf((await request(p, "/api/dashboards/db", { method: "POST", json: body(p, state) })).json) };
    },
    async delete({ inputs: p, state }) {
      if (state)
        await request(p, path(p), { method: "DELETE" });
    },
  });
}
