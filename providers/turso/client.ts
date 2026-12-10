import { realm } from "vael:realm";
import type { SecretRef } from "vael:realm";
import { http } from "vael:realm/http";
import type { HttpRequestOptions } from "vael:realm/http";

/** Platform token; baseUrl includes /v1, not a libSQL connection URL. */
export interface TursoAuth { token: SecretRef; baseUrl?: string }
export interface State { id: string; name: string }
/** Send a Platform request without response-body leakage or mutation retries. */
export async function request(p: TursoAuth, path: string, opts: HttpRequestOptions = {}) {
  const response = await http.request({ ...opts, url: `${(p.baseUrl ?? "https://api.turso.tech/v1").replace(/\/$/, "")}${path}`, auth: { type: "bearer", token: p.token }, maxRetries: 0 });
  if (!response.ok && !(response.status === 404 && ["GET", "DELETE"].includes(opts.method ?? "GET")))
    throw new Error(`TURSO_HTTP: request failed (${response.status})`);
  return response;
}
/** Validate API object responses. */
export function object(value: unknown): Record<string, unknown> {
  if (!value || typeof value !== "object" || Array.isArray(value))
    throw new Error("TURSO_RESPONSE: expected object");
  return value as Record<string, unknown>;
}
/** Require a nonempty identifier. */
export function text(value: unknown): string {
  if (typeof value !== "string" || !value)
    throw new Error("TURSO_RESPONSE: missing identifier");
  return value;
}
/** Internal replacement-only lifecycle; there is no invented generic update endpoint. */
export function declare<I extends TursoAuth>(fqn: string, inputs: I, spec: {
  kind: string; replace: string[]; collection(p: I): string; body(p: I): unknown;
  identity(data: Record<string, unknown>): State; observe(data: Record<string, unknown>): Partial<I>;
}) {
  const dataOf = (value: unknown) => object(object(value)[spec.kind]);
  const path = (p: I, state: State) => `${spec.collection(p)}/${encodeURIComponent(state.name)}`;
  return realm.resource<I, State>(fqn, {
    type: `turso.${spec.kind}`, inputs, replaceOnChange: ["baseUrl", ...spec.replace],
    async create({ inputs: p }) {
      return { outputs: spec.identity(dataOf((await request(p, spec.collection(p), { method: "POST", json: spec.body(p) })).json)) };
    },
    async read({ inputs: p, state }) {
      if (!state)
        return { exists: false };
      const response = await request(p, path(p, state), { method: "GET" });
      if (response.status === 404)
        return { exists: false };
      const data = dataOf(response.json);
      return { exists: true, outputs: spec.identity(data), observedInputs: spec.observe(data) };
    },
    async delete({ inputs: p, state }) {
      if (state)
        await request(p, path(p, state), { method: "DELETE" });
    },
  });
}
