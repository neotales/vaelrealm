import { realm } from "vael:realm";
import type { SecretRef } from "vael:realm";
import { http } from "vael:realm/http";
/** Caddy Admin origin; omitted baseUrl uses the loopback default. Protect remote admin endpoints. */
export interface CaddyAuth {
  baseUrl?: string;
  token?: SecretRef;
}
/** Globally unique @id and native Caddy JSON fields. This resource owns the entire object. */
export interface CaddyProps extends CaddyAuth {
  id: string;
  config: Record<string, unknown>;
}
interface State {
  id: string;
  config: Record<string, unknown>;
}
/** Send any supported Admin method; 404 is absence only on reads/deletes. */
export async function request(
  p: CaddyAuth,
  path: string,
  method = "GET",
  json?: unknown,
) {
  const r = await http.request({
    url: `${(p.baseUrl ?? "http://127.0.0.1:2019").replace(/\/$/, "")}${path}`,
    method,
    json,
    auth: p.token ? { type: "bearer", token: p.token } : undefined,
    maxRetries: 0,
  });
  if (
    !r.ok && !(r.status === 404 && (method === "GET" || method === "DELETE"))
  ) throw new Error(`CADDY_HTTP: request failed (${r.status})`);
  return r;
}
/** Internal lifecycle using @id for stable reads, replacements and deletion. */
export function declare<P extends CaddyProps>(
  fqn: string,
  props: P,
  kind: string,
  createPath: (p: P) => string,
  method: "PUT" | "POST",
  replaceFields: string[] = [],
) {
  if (
    !props.id ||
    (props.config["@id"] !== undefined && props.config["@id"] !== props.id)
  ) throw new Error("CADDY_ID: id must be nonempty and match config @id");
  const body = (p: P) => ({ ...p.config, "@id": p.id });
  const path = (p: P) => `/id/${encodeURIComponent(p.id)}`;
  return realm.resource<P, State>(fqn, {
    type: `caddy.${kind}`,
    inputs: props,
    replaceOnChange: ["baseUrl", "id", ...replaceFields],
    async create({ inputs }) {
      await request(inputs, createPath(inputs), method, body(inputs));
      return { outputs: { id: inputs.id, config: inputs.config } };
    },
    async read({ inputs }) {
      const r = await request(inputs, path(inputs));
      if (r.status === 404)
        return { exists: false };
      if (!r.json || typeof r.json !== "object" || Array.isArray(r.json)) {
        throw new Error("CADDY_RESPONSE: expected config object");
      }
      const config = { ...r.json } as Record<string, unknown>;
      if (config["@id"] !== inputs.id) {
        throw new Error("CADDY_RESPONSE: unexpected config identifier");
      }
      if (inputs.config["@id"] === undefined)
        delete config["@id"];
      return {
        exists: true,
        outputs: { id: inputs.id, config },
        observedInputs: { config } as Partial<P>,
      };
    },
    async update({ inputs }) {
      await request(inputs, path(inputs), "PATCH", body(inputs));
      return { outputs: { id: inputs.id, config: inputs.config } };
    },
    async delete({ inputs }) {
      await request(inputs, path(inputs), "DELETE");
    },
  });
}
