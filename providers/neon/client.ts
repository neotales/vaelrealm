import { realm } from "vael:realm";
import type { SecretRef } from "vael:realm";
import { http } from "vael:realm/http";
import type { HttpRequestOptions } from "vael:realm/http";

/** Neon API token; baseUrl includes /api/v2. */
export interface NeonAuth { token: SecretRef; baseUrl?: string }
export interface State { id: string; name: string }
/** Request without exposing credentials, connection strings, or response bodies. */
export async function request(p: NeonAuth, path: string, opts: HttpRequestOptions = {}) {
  const response = await http.request({ ...opts, url: `${(p.baseUrl ?? "https://console.neon.tech/api/v2").replace(/\/$/, "")}${path}`, auth: { type: "bearer", token: p.token }, maxRetries: 0 });
  if (!response.ok && !(response.status === 404 && ["GET", "DELETE"].includes(opts.method ?? "GET")))
    throw new Error(`NEON_HTTP: request failed (${response.status})`);
  return response;
}
/** Validate API objects before selecting safe metadata. */
export function object(value: unknown): Record<string, unknown> {
  if (!value || typeof value !== "object" || Array.isArray(value))
    throw new Error("NEON_RESPONSE: expected object");
  return value as Record<string, unknown>;
}
/** Require an identifier without reflecting invalid data. */
export function text(value: unknown): string {
  if (typeof value !== "string" || !value)
    throw new Error("NEON_RESPONSE: missing identifier");
  return value;
}
/** Internal lifecycle; creation completes on API acceptance, not compute readiness. */
export function declare<I extends NeonAuth>(fqn: string, inputs: I, spec: {
  kind: string; replace: string[]; createPath(p: I): string; path(p: I, state: State): string;
  body(p: I, create: boolean): unknown; observe(data: Record<string, unknown>): Partial<I>;
}) {
  const dataOf = (value: unknown) => object(object(value)[spec.kind]);
  const stateOf = (data: Record<string, unknown>): State => ({ id: text(data.id), name: text(data.name) });
  return realm.resource<I, State>(fqn, {
    type: `neon.${spec.kind}`, inputs, replaceOnChange: ["baseUrl", ...spec.replace],
    async create({ inputs: p }) {
      return { outputs: stateOf(dataOf((await request(p, spec.createPath(p), { method: "POST", json: spec.body(p, true) })).json)) };
    },
    async read({ inputs: p, state }) {
      if (!state)
        return { exists: false };
      const response = await request(p, spec.path(p, state), { method: "GET" });
      if (response.status === 404)
        return { exists: false };
      const data = dataOf(response.json);
      return { exists: true, outputs: stateOf(data), observedInputs: spec.observe(data) };
    },
    async update({ inputs: p, state }) {
      if (!state)
        throw new Error("NEON_STATE: update requires state");
      return { outputs: stateOf(dataOf((await request(p, spec.path(p, state), { method: "PATCH", json: spec.body(p, false) })).json)) };
    },
    async delete({ inputs: p, state }) {
      if (state)
        await request(p, spec.path(p, state), { method: "DELETE" });
    },
  });
}
