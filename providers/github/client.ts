import { realm } from "vael:realm";
import type { SecretRef } from "vael:realm";
import { http } from "vael:realm/http";
import type { HttpRequestOptions } from "vael:realm/http";

/** GitHub authentication; baseUrl defaults to the public REST API. */
export interface GithubAuth { token: SecretRef; baseUrl?: string }
export type State = { id: string; name?: string; slug?: string };

/** Send a request without including response bodies or credentials in errors. */
export async function request(auth: GithubAuth, path: string, opts: HttpRequestOptions = {}) {
  const response = await http.request({
    ...opts, url: `${(auth.baseUrl ?? "https://api.github.com").replace(/\/$/, "")}${path}`,
    auth: { type: "bearer", token: auth.token },
    headers: { Accept: "application/vnd.github+json", "X-GitHub-Api-Version": "2022-11-28" },
    maxRetries: 0,
  });
  if (!response.ok && !(response.status === 404 && ["GET", "DELETE"].includes(opts.method ?? "GET")))
    throw new Error(`GITHUB_HTTP: request failed (${response.status})`);
  return response;
}

/** Validate the JSON object at the API boundary. */
export function object(value: unknown): Record<string, unknown> {
  if (!value || typeof value !== "object" || Array.isArray(value))
    throw new Error("GITHUB_RESPONSE: expected an object");
  return value as Record<string, unknown>;
}

/** Register an internal REST lifecycle; only explicit identity metadata is persisted. */
export function declare<I extends GithubAuth>(fqn: string, inputs: I, spec: {
  kind: string; replace: string[]; createPath(p: I): string; path(p: I, state: State): string;
  body(p: I): unknown; createMethod?: string; updateMethod?: string;
  identity(value: Record<string, unknown>, p: I): State;
  observe(value: Record<string, unknown>, p: I): Partial<I>;
}) {
  return realm.resource<I, State>(fqn, {
    type: `github.${spec.kind}`, inputs, replaceOnChange: ["baseUrl", ...spec.replace],
    async create({ inputs }) {
      const response = await request(inputs, spec.createPath(inputs), { method: spec.createMethod ?? "POST", json: spec.body(inputs) });
      return { outputs: spec.identity(response.json === null || response.json === undefined ? {} : object(response.json), inputs) };
    },
    async read({ inputs, state }) {
      if (!state)
        return { exists: false };
      const response = await request(inputs, spec.path(inputs, state), { method: "GET" });
      if (response.status === 404)
        return { exists: false };
      const data = object(response.json);
      return { exists: true, outputs: spec.identity(data, inputs), observedInputs: spec.observe(data, inputs) };
    },
    async update({ inputs, state }) {
      if (!state)
        throw new Error("GITHUB_STATE: update requires state");
      await request(inputs, spec.path(inputs, state), { method: spec.updateMethod ?? "PATCH", json: spec.body(inputs) });
      return { outputs: state };
    },
    async delete({ inputs, state }) {
      if (state)
        await request(inputs, spec.path(inputs, state), { method: "DELETE" });
    },
  });
}

/** Require a nonempty server-generated identifier. */
export function id(value: unknown): string {
  if ((typeof value !== "string" && typeof value !== "number") || String(value).length === 0)
    throw new Error("GITHUB_RESPONSE: missing identifier");
  return String(value);
}
