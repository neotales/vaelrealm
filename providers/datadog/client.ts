import { realm } from "vael:realm";
import type { SecretRef } from "vael:realm";
import { http } from "vael:realm/http";
import type { HttpRequestOptions } from "vael:realm/http";

/** Site-specific baseUrl includes /api/v1; both keys must be sealed handles. */
export interface DatadogAuth { apiKey: SecretRef; applicationKey: SecretRef; baseUrl?: string }
export interface State { id: string }
/** Send a v1 request without persisting credentials or exposing response bodies. */
export async function request(p: DatadogAuth, path: string, opts: HttpRequestOptions = {}) {
  const response = await http.request({ ...opts, url: `${(p.baseUrl ?? "https://api.datadoghq.com/api/v1").replace(/\/$/, "")}${path}`, headers: { "DD-API-KEY": p.apiKey, "DD-APPLICATION-KEY": p.applicationKey }, maxRetries: 0 });
  if (!response.ok && !(response.status === 404 && ["GET", "DELETE"].includes(opts.method ?? "GET")))
    throw new Error(`DATADOG_HTTP: request failed (${response.status})`);
  return response;
}
/** Validate object responses. */
export function object(value: unknown): Record<string, unknown> {
  if (!value || typeof value !== "object" || Array.isArray(value))
    throw new Error("DATADOG_RESPONSE: expected object");
  return value as Record<string, unknown>;
}
/** Accept numeric monitor IDs and string dashboard IDs. */
export function id(value: unknown): string {
  if ((typeof value !== "string" && typeof value !== "number") || !String(value))
    throw new Error("DATADOG_RESPONSE: missing identifier");
  return String(value);
}
/** Internal lifecycle; arbitrary vendor response fields never enter outputs. */
export function declare<I extends DatadogAuth>(fqn: string, inputs: I, spec: {
  kind: string; collection: string; replace: string[]; body(p: I): unknown; observe(data: Record<string, unknown>): Partial<I>;
}) {
  const path = (state: State) => `${spec.collection}/${encodeURIComponent(state.id)}`;
  return realm.resource<I, State>(fqn, {
    type: `datadog.${spec.kind}`, inputs, replaceOnChange: ["baseUrl", ...spec.replace],
    async create({ inputs: p }) {
      return { outputs: { id: id(object((await request(p, spec.collection, { method: "POST", json: spec.body(p) })).json).id) } };
    },
    async read({ inputs: p, state }) {
      if (!state)
        return { exists: false };
      const response = await request(p, path(state), { method: "GET" });
      if (response.status === 404)
        return { exists: false };
      const data = object(response.json);
      return { exists: true, outputs: { id: id(data.id) }, observedInputs: spec.observe(data) };
    },
    async update({ inputs: p, state }) {
      if (!state)
        throw new Error("DATADOG_STATE: update requires state");
      await request(p, path(state), { method: "PUT", json: spec.body(p) });
      return { outputs: { id: state.id } };
    },
    async delete({ inputs: p, state }) {
      if (state)
        await request(p, path(state), { method: "DELETE" });
    },
  });
}
