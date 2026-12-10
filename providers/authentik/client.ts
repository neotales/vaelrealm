import { realm } from "vael:realm";
import type { SecretRef } from "vael:realm";
import { http } from "vael:realm/http";

/** Origin of Authentik and a host-resolved API token. */
export interface AuthentikAuth {
  baseUrl: string;
  token: SecretRef;
}
/** API-native fields; never put plaintext secrets in properties. */
export interface AuthentikProps extends AuthentikAuth {
  properties: Record<string, unknown>;
}
interface State {
  id: string;
}

/** Internal REST lifecycle; only identifiers are persisted as outputs. */
export function declare(
  fqn: string,
  props: AuthentikProps,
  kind: string,
  collection: string,
  idField: string,
) {
  const request = async (
    p: AuthentikProps,
    path: string,
    method = "GET",
    json?: unknown,
  ) => {
    const r = await http.request({
      url: `${p.baseUrl.replace(/\/$/, "")}/api/v3/${collection}/${path}`,
      method,
      json,
      auth: { type: "bearer", token: p.token },
      maxRetries: method === "POST" ? 0 : undefined,
    });
    if (
      !r.ok && !(r.status === 404 && (method === "GET" || method === "DELETE"))
    ) throw new Error(`AUTHENTIK_HTTP: request failed (${r.status})`);
    return r;
  };
  const path = (s: State) => `${encodeURIComponent(s.id)}/`;
  return realm.resource<AuthentikProps, State>(fqn, {
    type: `authentik.${kind}`,
    inputs: props,
    replaceOnChange: ["baseUrl"],
    async create({ inputs }) {
      const r = await request(inputs, "", "POST", inputs.properties);
      const id = (r.json as Record<string, unknown> | null)?.[idField];
      if (
        (typeof id !== "string" && typeof id !== "number") || String(id) === ""
      ) throw new Error("AUTHENTIK_RESPONSE: missing resource identifier");
      return { outputs: { id: String(id) } };
    },
    async read({ inputs, state }) {
      if (!state)
        return { exists: false };
      const r = await request(inputs, path(state));
      if (r.status === 404)
        return { exists: false };
      // Do not persist API responses: OAuth provider responses can contain secrets.
      return { exists: true, outputs: state };
    },
    async update({ inputs, state }) {
      if (!state)
        throw new Error("AUTHENTIK_STATE: missing identifier");
      const r = await request(inputs, path(state), "PATCH", inputs.properties);
      const id = (r.json as Record<string, unknown> | null)?.[idField] ??
        state.id;
      return { outputs: { id: String(id) } };
    },
    async delete({ inputs, state }) {
      if (state)
        await request(inputs, path(state), "DELETE");
    },
  });
}
