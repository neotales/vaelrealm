import { realm } from "vael:realm";
import type { SecretRef } from "vael:realm";
import { http } from "vael:realm/http";
import type { HttpRequestOptions } from "vael:realm/http";

export interface RabbitProps { baseUrl: string; auth: { type: "basic"; username: string; password: SecretRef }; name: string; vhost?: string; properties?: Record<string, unknown> }
type State = Record<string, unknown>;
async function request(p: RabbitProps, path: string, opts: HttpRequestOptions = {}) {
  const r = await http.request({ ...opts, url: `${p.baseUrl.replace(/\/$/, "")}${path}`, auth: p.auth });
  if (!r.ok && !(r.status === 404 && (!opts.method || opts.method === "GET" || opts.method === "DELETE")))
    throw new Error(`RabbitMQ API request failed (${r.status})`);
  return r;
}
/** Declare a RabbitMQ management resource. */
export function declare(fqn: string, props: RabbitProps, kind: string, collection: string, namespaced: boolean) {
  const path = (p: RabbitProps) => `/api/${collection}/${namespaced ? `${encodeURIComponent(p.vhost ?? "/")}/` : ""}${encodeURIComponent(p.name)}`;
  return realm.resource<RabbitProps, State>(fqn, {
    type: `rabbitmq.${kind}`, inputs: props, replaceOnChange: ["baseUrl", "name", ...(namespaced ? ["vhost"] : [])],
    async create({ inputs }) { await request(inputs, path(inputs), { method: "PUT", json: inputs.properties ?? {} }); return { outputs: { name: inputs.name } }; },
    async read({ inputs }) { const r = await request(inputs, path(inputs)); if (r.status === 404)
      return { exists: false }; return { exists: true, outputs: r.json as State }; },
    async update({ inputs }) { await request(inputs, path(inputs), { method: "PUT", json: inputs.properties ?? {} }); return { outputs: { name: inputs.name } }; },
    async delete({ inputs }) { await request(inputs, path(inputs), { method: "DELETE" }); },
  });
}
