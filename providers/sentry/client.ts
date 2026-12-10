import { realm } from "vael:realm";
import type { SecretRef } from "vael:realm";
import { http } from "vael:realm/http";
import type { HttpRequestOptions } from "vael:realm/http";

/** Bearer token; baseUrl includes /api/0. */
export interface SentryAuth { token: SecretRef; baseUrl?: string }
export interface State { id: string; slug: string; name: string }
/** Request without error-body leakage or automatic mutation retries. */
export async function request(p: SentryAuth, path: string, opts: HttpRequestOptions = {}) {
  const response = await http.request({ ...opts, url: `${(p.baseUrl ?? "https://sentry.io/api/0").replace(/\/$/, "")}${path}`, auth: { type: "bearer", token: p.token }, maxRetries: 0 });
  if (!response.ok && !(response.status === 404 && ["GET", "DELETE"].includes(opts.method ?? "GET")))
    throw new Error(`SENTRY_HTTP: request failed (${response.status})`);
  return response;
}
/** Validate strings without including invalid data in an error. */
export function text(value: unknown): string {
  if (typeof value !== "string" || !value)
    throw new Error("SENTRY_RESPONSE: missing identifier");
  return value;
}
/** Validate JSON object responses. */
export function object(value: unknown): Record<string, unknown> {
  if (!value || typeof value !== "object" || Array.isArray(value))
    throw new Error("SENTRY_RESPONSE: expected object");
  return value as Record<string, unknown>;
}
const stateOf = (data: Record<string, unknown>): State => ({ id: text(data.id), slug: text(data.slug), name: text(data.name) });
/** Register a project/team lifecycle with allowlisted identity outputs. */
export function declare<I extends SentryAuth>(fqn: string, inputs: I, spec: {
  kind: string; replace: string[]; createPath(p: I): string; path(p: I, state: State): string;
  body(p: I): unknown; observe(data: Record<string, unknown>): Partial<I>;
}) {
  return realm.resource<I, State>(fqn, {
    type: `sentry.${spec.kind}`, inputs, replaceOnChange: ["baseUrl", ...spec.replace],
    async create({ inputs: p }) {
      return { outputs: stateOf(object((await request(p, spec.createPath(p), { method: "POST", json: spec.body(p) })).json)) };
    },
    async read({ inputs: p, state }) {
      if (!state)
        return { exists: false };
      const response = await request(p, spec.path(p, state), { method: "GET" });
      if (response.status === 404)
        return { exists: false };
      const data = object(response.json);
      return { exists: true, outputs: stateOf(data), observedInputs: spec.observe(data) };
    },
    async update({ inputs: p, state }) {
      if (!state)
        throw new Error("SENTRY_STATE: update requires state");
      return { outputs: stateOf(object((await request(p, spec.path(p, state), { method: "PUT", json: spec.body(p) })).json)) };
    },
    async delete({ inputs: p, state }) {
      if (state)
        await request(p, spec.path(p, state), { method: "DELETE" });
    },
  });
}
