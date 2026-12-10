import { realm } from "vael:realm";
import type { SecretRef } from "vael:realm";
import { http } from "vael:realm/http";

/** API origin and host-resolved Bearer access token. */
export interface VaelhoardAuth {
  baseUrl: string;
  token: SecretRef;
}
/** Native configuration fields; use secret handles for upstream credentials. */
export interface VaelhoardProps extends VaelhoardAuth {
  properties: Record<string, unknown>;
}
interface State {
  id: string;
}

/** Internal REST adapter; persists only IDs, never registry credentials. */
export function declare(
  fqn: string,
  props: VaelhoardProps,
  kind: string,
  collection: string,
) {
  const request = async (
    inputs: VaelhoardProps,
    path: string,
    method: string,
    json?: unknown,
  ) => {
    const response = await http.request({
      url: `${inputs.baseUrl.replace(/\/+$/, "")}/api/v1/${collection}${path}`,
      method,
      json,
      auth: { type: "bearer", token: inputs.token },
      maxRetries: 0,
    });
    if (
      !response.ok &&
      !(response.status === 404 && (method === "GET" || method === "DELETE"))
    ) {
      throw new Error(`VAELHOARD_HTTP: request failed (${response.status})`);
    }
    return response;
  };
  const path = (state: State) => `/${encodeURIComponent(state.id)}`;
  return realm.resource<VaelhoardProps, State>(fqn, {
    type: `vaelhoard.${kind}`,
    inputs: props,
    replaceOnChange: ["baseUrl"],
    async create({ inputs }) {
      const response = await request(inputs, "", "POST", inputs.properties);
      const id = (response.json as Record<string, unknown> | null)?.id;
      if (typeof id !== "string" || !id) {
        throw new Error("VAELHOARD_RESPONSE: missing resource identifier");
      }
      return { outputs: { id } };
    },
    async read({ inputs, state }) {
      if (!state)
        return { exists: false };
      const response = await request(inputs, path(state), "GET");
      return response.status === 404
        ? { exists: false }
        : { exists: true, outputs: { id: state.id } };
    },
    async update({ inputs, state }) {
      if (!state) {
        throw new Error("VAELHOARD_STATE: missing resource identifier");
      }
      await request(inputs, path(state), "PATCH", inputs.properties);
      return { outputs: { id: state.id } };
    },
    async delete({ inputs, state }) {
      if (state)
        await request(inputs, path(state), "DELETE");
    },
  });
}
