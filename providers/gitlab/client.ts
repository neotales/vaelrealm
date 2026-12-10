import { realm } from "vael:realm";
import type { SecretRef } from "vael:realm";
import { http } from "vael:realm/http";
import type { HttpRequestOptions } from "vael:realm/http";

/** Token with API scope; baseUrl includes /api/v4. */
export interface GitlabAuth { token: SecretRef; baseUrl?: string }
export interface State { id: string; name?: string }
/** Request without exposing vendor response bodies in errors. Mutations are not retried. */
export async function request(p: GitlabAuth, path: string, opts: HttpRequestOptions = {}) {
  const response = await http.request({ ...opts, url: `${(p.baseUrl ?? "https://gitlab.com/api/v4").replace(/\/$/, "")}${path}`, headers: { "PRIVATE-TOKEN": p.token }, maxRetries: 0 });
  if (!response.ok && !(response.status === 404 && ["GET", "DELETE"].includes(opts.method ?? "GET")))
    throw new Error(`GITLAB_HTTP: request failed (${response.status})`);
  return response;
}
/** Validate object responses before projecting metadata. */
export function object(value: unknown): Record<string, unknown> {
  if (!value || typeof value !== "object" || Array.isArray(value))
    throw new Error("GITLAB_RESPONSE: expected object");
  return value as Record<string, unknown>;
}
/** Validate identifiers without echoing response data. */
export function id(value: unknown): string {
  if ((typeof value !== "string" && typeof value !== "number") || String(value).length === 0)
    throw new Error("GITLAB_RESPONSE: missing identifier");
  return String(value);
}
/** Internal lifecycle; persist only the resource's explicit projection. */
export function declare<I extends GitlabAuth>(fqn: string, inputs: I, spec: {
  kind: string; replace: string[]; createPath(p: I): string; path(p: I, state: State): string;
  body(p: I, create: boolean): unknown; identity(data: Record<string, unknown>, p: I): State;
  observe(data: Record<string, unknown>, p: I): Partial<I>;
}) {
  return realm.resource<I, State>(fqn, {
    type: `gitlab.${spec.kind}`, inputs, replaceOnChange: ["baseUrl", ...spec.replace],
    async create({ inputs: p }) {
      return { outputs: spec.identity(object((await request(p, spec.createPath(p), { method: "POST", json: spec.body(p, true) })).json), p) };
    },
    async read({ inputs: p, state }) {
      if (!state)
        return { exists: false };
      const response = await request(p, spec.path(p, state), { method: "GET" });
      if (response.status === 404)
        return { exists: false };
      const data = object(response.json);
      return { exists: true, outputs: spec.identity(data, p), observedInputs: spec.observe(data, p) };
    },
    async update({ inputs: p, state }) {
      if (!state)
        throw new Error("GITLAB_STATE: update requires state");
      return { outputs: spec.identity(object((await request(p, spec.path(p, state), { method: "PUT", json: spec.body(p, false) })).json), p) };
    },
    async delete({ inputs: p, state }) {
      if (state)
        await request(p, spec.path(p, state), { method: "DELETE" });
    },
  });
}
