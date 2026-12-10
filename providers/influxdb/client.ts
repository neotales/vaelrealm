import { realm } from "vael:realm";
import type { SecretRef } from "vael:realm";
import { http } from "vael:realm/http";
import type { HttpRequestOptions } from "vael:realm/http";

/** baseUrl is the deployment URL including /api/v2. token seals the complete "Token <tok>" header. */
export interface InfluxdbAuth { baseUrl: string; token: SecretRef }
export interface State { id: string; name: string }
/** Send a v2 request. Error bodies and credentials are never included in errors. */
export async function request(p: InfluxdbAuth, path: string, opts: HttpRequestOptions = {}) {
  const response = await http.request({ ...opts, url: `${p.baseUrl.replace(/\/$/, "")}${path}`, headers: { Authorization: p.token }, maxRetries: 0 });
  if (!response.ok && !(response.status === 404 && ["GET", "DELETE"].includes(opts.method ?? "GET")))
    throw new Error(`INFLUXDB_HTTP: request failed (${response.status})`);
  return response;
}
/** Validate API objects. */
export function object(value: unknown): Record<string, unknown> {
  if (!value || typeof value !== "object" || Array.isArray(value))
    throw new Error("INFLUXDB_RESPONSE: expected object");
  return value as Record<string, unknown>;
}
/** Validate an identifier without echoing its input. */
export function text(value: unknown): string {
  if (typeof value !== "string" || !value)
    throw new Error("INFLUXDB_RESPONSE: missing identifier");
  return value;
}
const stateOf = (data: Record<string, unknown>): State => ({ id: text(data.id), name: text(data.name) });
/** Internal bucket/org lifecycle; only ID and name enter outputs. */
export function declare<I extends InfluxdbAuth>(fqn: string, inputs: I, spec: {
  kind: string; collection: string; replace: string[]; body(p: I, create: boolean): unknown;
  observe(data: Record<string, unknown>): Partial<I>;
}) {
  const path = (state: State) => `${spec.collection}/${encodeURIComponent(state.id)}`;
  return realm.resource<I, State>(fqn, {
    type: `influxdb.${spec.kind}`, inputs, replaceOnChange: ["baseUrl", ...spec.replace],
    async create({ inputs: p }) {
      return { outputs: stateOf(object((await request(p, spec.collection, { method: "POST", json: spec.body(p, true) })).json)) };
    },
    async read({ inputs: p, state }) {
      if (!state)
        return { exists: false };
      const response = await request(p, path(state), { method: "GET" });
      if (response.status === 404)
        return { exists: false };
      const data = object(response.json);
      return { exists: true, outputs: stateOf(data), observedInputs: spec.observe(data) };
    },
    async update({ inputs: p, state }) {
      if (!state)
        throw new Error("INFLUXDB_STATE: update requires state");
      return { outputs: stateOf(object((await request(p, path(state), { method: "PATCH", json: spec.body(p, false) })).json)) };
    },
    async delete({ inputs: p, state }) {
      if (state)
        await request(p, path(state), { method: "DELETE" });
    },
  });
}
