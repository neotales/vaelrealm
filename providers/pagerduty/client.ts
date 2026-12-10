import { realm } from "vael:realm";
import type { SecretRef } from "vael:realm";
import { http } from "vael:realm/http";
import type { HttpRequestOptions } from "vael:realm/http";

/** authorization is a secret containing the entire `Token token=<api-key>` header. */
export interface PagerdutyAuth { authorization: SecretRef; baseUrl?: string }
interface State { id: string; name: string }
/** Send a PagerDuty v2 request without resolving secrets in JavaScript. */
export async function request(p: PagerdutyAuth, path: string, opts: HttpRequestOptions = {}) {
  const response = await http.request({
    ...opts, url: `${(p.baseUrl ?? "https://api.pagerduty.com").replace(/\/$/, "")}${path}`,
    headers: { Authorization: p.authorization, Accept: "application/vnd.pagerduty+json;version=2" }, maxRetries: 0,
  });
  if (!response.ok && !(response.status === 404 && ["GET", "DELETE"].includes(opts.method ?? "GET")))
    throw new Error(`PAGERDUTY_HTTP: request failed (${response.status})`);
  return response;
}
/** Validate an object at the response boundary. */
export function object(value: unknown): Record<string, unknown> {
  if (!value || typeof value !== "object" || Array.isArray(value))
    throw new Error("PAGERDUTY_RESPONSE: expected object");
  return value as Record<string, unknown>;
}
function identity(value: unknown): State {
  const data = object(value);
  if (typeof data.id !== "string" || !data.id || typeof data.name !== "string")
    throw new Error("PAGERDUTY_RESPONSE: missing identity");
  return { id: data.id, name: data.name };
}
/** Internal enveloped REST lifecycle; outputs exclude integration credentials. */
export function declare<I extends PagerdutyAuth>(fqn: string, props: I, kind: string, collection: string, envelope: string, body: (p: I) => unknown, observe: (data: Record<string, unknown>, p: I) => Partial<I>) {
  const path = (state: State) => `${collection}/${encodeURIComponent(state.id)}`;
  return realm.resource<I, State>(fqn, {
    type: `pagerduty.${kind}`, inputs: props, replaceOnChange: ["baseUrl"],
    async create({ inputs }) {
      const response = await request(inputs, collection, { method: "POST", json: { [envelope]: body(inputs) } });
      return { outputs: identity(object(response.json)[envelope]) };
    },
    async read({ inputs, state }) {
      if (!state)
        return { exists: false };
      const response = await request(inputs, path(state), { method: "GET" });
      if (response.status === 404)
        return { exists: false };
      const data = object(object(response.json)[envelope]);
      return { exists: true, outputs: identity(data), observedInputs: observe(data, inputs) };
    },
    async update({ inputs, state }) {
      if (!state)
        throw new Error("PAGERDUTY_STATE: update requires state");
      const response = await request(inputs, path(state), { method: "PUT", json: { [envelope]: body(inputs) } });
      return { outputs: identity(object(response.json)[envelope]) };
    },
    async delete({ inputs, state }) {
      if (state)
        await request(inputs, path(state), { method: "DELETE" });
    },
  });
}
