import { realm } from "vael:realm";
import type { SecretRef } from "vael:realm";
import { http } from "vael:realm/http";
import type { HttpRequestOptions } from "vael:realm/http";

/** Controller root URL; site defaults to "default". TLS verification is enabled by default. */
export interface UnifiAuth { baseUrl: string; apiKey: SecretRef; site?: string; insecureSkipVerify?: boolean }
interface State { id: string; name: string }
/** Send a legacy controller request and check both HTTP and UniFi envelope status. */
export async function request(p: UnifiAuth, path: string, opts: HttpRequestOptions = {}) {
  const response = await http.request({
    ...opts, url: `${p.baseUrl.replace(/\/$/, "")}/proxy/network/api/s/${encodeURIComponent(p.site ?? "default")}/rest/${path}`,
    headers: { "X-API-KEY": p.apiKey }, insecureSkipVerify: p.insecureSkipVerify ?? false, maxRetries: 0,
  });
  if (response.status === 404 && ["GET", "DELETE"].includes(opts.method ?? "GET"))
    return response;
  if (!response.ok)
    throw new Error(`UNIFI_HTTP: request failed (${response.status})`);
  if (object(object(response.json).meta).rc !== "ok")
    throw new Error("UNIFI_API: controller refused request");
  return response;
}
/** Validate the legacy API's object payload. */
export function object(value: unknown): Record<string, unknown> {
  if (!value || typeof value !== "object" || Array.isArray(value))
    throw new Error("UNIFI_RESPONSE: expected object");
  return value as Record<string, unknown>;
}
function first(value: unknown): Record<string, unknown> | null {
  const data = object(value).data;
  if (!Array.isArray(data))
    throw new Error("UNIFI_RESPONSE: expected data array");
  return data.length ? object(data[0]) : null;
}
function identity(data: Record<string, unknown>): State {
  if (typeof data._id !== "string" || !data._id || typeof data.name !== "string")
    throw new Error("UNIFI_RESPONSE: missing identity");
  return { id: data._id, name: data.name };
}
/** Internal legacy REST lifecycle. Only ID/name outputs, never WLAN credentials. */
export function declare<I extends UnifiAuth>(fqn: string, props: I, kind: string, collection: string, body: (p: I) => unknown, observe: (data: Record<string, unknown>, p: I) => Partial<I>) {
  const path = (state: State) => `${collection}/${encodeURIComponent(state.id)}`;
  return realm.resource<I, State>(fqn, {
    type: `unifi.${kind}`, inputs: props, replaceOnChange: ["baseUrl", "site"],
    async create({ inputs }) {
      const data = first((await request(inputs, collection, { method: "POST", json: body(inputs) })).json);
      if (!data)
        throw new Error("UNIFI_RESPONSE: create returned no resource");
      return { outputs: identity(data) };
    },
    async read({ inputs, state }) {
      if (!state)
        return { exists: false };
      const response = await request(inputs, path(state), { method: "GET" });
      if (response.status === 404)
        return { exists: false };
      const data = first(response.json);
      if (!data)
        return { exists: false };
      return { exists: true, outputs: identity(data), observedInputs: observe(data, inputs) };
    },
    async update({ inputs, state }) {
      if (!state)
        throw new Error("UNIFI_STATE: update requires state");
      const data = first((await request(inputs, path(state), { method: "PUT", json: body(inputs) })).json);
      if (!data)
        throw new Error("UNIFI_RESPONSE: update returned no resource");
      return { outputs: identity(data) };
    },
    async delete({ inputs, state }) {
      if (state)
        await request(inputs, path(state), { method: "DELETE" });
    },
  });
}
