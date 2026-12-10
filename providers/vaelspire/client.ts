import { realm } from "vael:realm";
import type { SecretRef } from "vael:realm";
import { http } from "vael:realm/http";

/** API origin and host-resolved Bearer access token. */
export interface VaelspireAuth {
  baseUrl: string;
  token: SecretRef;
}
/** Native API fields; credentials must be secret handles, never plaintext. */
export interface VaelspireProps extends VaelspireAuth {
  properties: Record<string, unknown>;
}
interface State {
  id: string;
}

/** Internal REST adapter. Responses are discarded except for the resource ID. */
export function declare(
  fqn: string,
  props: VaelspireProps,
  kind: string,
  collection: string,
) {
  const request = async (
    inputs: VaelspireProps,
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
      throw new Error(`VAELSPIRE_HTTP: request failed (${response.status})`);
    }
    return response;
  };
  const path = (state: State) => `/${encodeURIComponent(state.id)}`;
  return realm.resource<VaelspireProps, State>(fqn, {
    type: `vaelspire.${kind}`,
    inputs: props,
    replaceOnChange: ["baseUrl"],
    async create({ inputs }) {
      const response = await request(inputs, "", "POST", inputs.properties);
      const id = (response.json as Record<string, unknown> | null)?.id;
      if (typeof id !== "string" || !id) {
        throw new Error("VAELSPIRE_RESPONSE: missing resource identifier");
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
        throw new Error("VAELSPIRE_STATE: missing resource identifier");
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
