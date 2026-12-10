import { realm } from "vael:realm";
import type { SecretRef } from "vael:realm";
import { request, object, uid } from "./client.ts";
import type { GrafanaAuth } from "./client.ts";

/** Put credentials only in secureJsonData, never url or jsonData. */
export interface DatasourceProps extends GrafanaAuth {
  uid: string; name: string; type: string; url: string; access?: "proxy" | "direct";
  isDefault?: boolean; jsonData?: Record<string, unknown>; secureJsonData?: Record<string, SecretRef>;
  basicAuth?: boolean; basicAuthUser?: string;
}
interface State { uid: string; name: string }
const path = (p: DatasourceProps) => `/api/datasources/uid/${encodeURIComponent(p.uid)}`;
const body = (p: DatasourceProps) => ({
  uid: p.uid, name: p.name, type: p.type, url: p.url, access: p.access ?? "proxy",
  isDefault: p.isDefault, jsonData: p.jsonData, secureJsonData: p.secureJsonData,
  basicAuth: p.basicAuth, basicAuthUser: p.basicAuthUser,
});
const stateOf = (value: unknown): State => {
  const data = object(value);
  return { uid: uid(data.uid), name: uid(data.name) };
};
/** Manage a data source. Secret values are write-only and not drift-readable. */
export function datasource(fqn: string, props: DatasourceProps) {
  const url = new URL(props.url);
  if (url.username || url.password)
    throw new Error("GRAFANA_INPUT: credentials belong in secureJsonData");
  return realm.resource<DatasourceProps, State>(fqn, {
    type: "grafana.datasource", inputs: props, replaceOnChange: ["baseUrl", "uid", "type"],
    async create({ inputs: p }) {
      const data = object((await request(p, "/api/datasources", { method: "POST", json: body(p) })).json);
      return { outputs: stateOf(data.datasource) };
    },
    async read({ inputs: p, state }) {
      if (!state)
        return { exists: false };
      const response = await request(p, path(p), { method: "GET" });
      if (response.status === 404)
        return { exists: false };
      const data = object(response.json);
      return { exists: true, outputs: stateOf(data), observedInputs: {
        uid: uid(data.uid), name: uid(data.name), type: uid(data.type),
        url: data.url as string, access: data.access as "proxy" | "direct", isDefault: data.isDefault as boolean,
        basicAuth: data.basicAuth as boolean, basicAuthUser: data.basicAuthUser as string,
        jsonData: p.jsonData ? Object.fromEntries(Object.keys(p.jsonData).map((key) => [key, object(data.jsonData)[key]])) : undefined,
      } };
    },
    async update({ inputs: p, state }) {
      if (!state)
        throw new Error("GRAFANA_STATE: update requires state");
      const data = object((await request(p, path(p), { method: "PUT", json: body(p) })).json);
      return { outputs: stateOf(data.datasource) };
    },
    async delete({ inputs: p, state }) {
      if (state)
        await request(p, path(p), { method: "DELETE" });
    },
  });
}
