import { realm } from "vael:realm";
import type { SecretRef } from "vael:realm";
import { http } from "vael:realm/http";
import type { HttpRequestOptions } from "vael:realm/http";

/** token seals the COMPLETE Authorization value (Bearer token or legacy id:token). */
export interface PlanetscaleAuth { token: SecretRef; baseUrl?: string }
export interface State { id: string; name: string }
/** Send a v1 request; never expose vendor response bodies or automatically retry mutations. */
export async function request(p: PlanetscaleAuth, path: string, opts: HttpRequestOptions = {}) {
  const response = await http.request({ ...opts, url: `${(p.baseUrl ?? "https://api.planetscale.com/v1").replace(/\/$/, "")}${path}`, headers: { Authorization: p.token }, maxRetries: 0 });
  if (!response.ok && !(response.status === 404 && ["GET", "DELETE"].includes(opts.method ?? "GET")))
    throw new Error(`PLANETSCALE_HTTP: request failed (${response.status})`);
  return response;
}
/** Validate object responses before selecting metadata. */
export function object(value: unknown): Record<string, unknown> {
  if (!value || typeof value !== "object" || Array.isArray(value))
    throw new Error("PLANETSCALE_RESPONSE: expected object");
  return value as Record<string, unknown>;
}
/** Require a nonempty identifier without echoing input data. */
export function text(value: unknown): string {
  if (typeof value !== "string" || !value)
    throw new Error("PLANETSCALE_RESPONSE: missing identifier");
  return value;
}
const stateOf = (value: unknown): State => {
  const data = object(value);
  return { id: text(data.id), name: text(data.name) };
};
/** Internal replacement-only lifecycle. API acceptance does not imply readiness. */
export function declare<I extends PlanetscaleAuth>(fqn: string, inputs: I, spec: {
  kind: string; replace: string[]; collection(p: I): string; body(p: I): unknown;
  observe(data: Record<string, unknown>): Partial<I>;
}) {
  const path = (p: I, state: State) => `${spec.collection(p)}/${encodeURIComponent(state.name)}`;
  return realm.resource<I, State>(fqn, {
    type: `planetscale.${spec.kind}`, inputs, replaceOnChange: ["baseUrl", ...spec.replace],
    async create({ inputs: p }) {
      return { outputs: stateOf((await request(p, spec.collection(p), { method: "POST", json: spec.body(p) })).json) };
    },
    async read({ inputs: p, state }) {
      if (!state)
        return { exists: false };
      const response = await request(p, path(p, state), { method: "GET" });
      if (response.status === 404)
        return { exists: false };
      const data = object(response.json);
      return { exists: true, outputs: stateOf(data), observedInputs: spec.observe(data) };
    },
    async delete({ inputs: p, state }) {
      if (state)
        await request(p, path(p, state), { method: "DELETE" });
    },
  });
}
