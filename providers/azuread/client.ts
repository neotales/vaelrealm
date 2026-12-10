import { realm } from "vael:realm";
import type { SecretRef } from "vael:realm";
import { http } from "vael:realm/http";

/** Microsoft Graph v1.0 endpoint override and host-resolved access token. */
export interface AzureAdAuth {
  baseUrl?: string;
  token: SecretRef;
}
/** API-native fields. Never supply plaintext credentials in properties. */
export interface AzureAdProps extends AzureAdAuth {
  properties: Record<string, unknown>;
}
interface State {
  id: string;
}

/** Internal CRUD adapter; persists only the Graph object ID, never credential responses. */
export function declare(
  fqn: string,
  props: AzureAdProps,
  kind: string,
  collection: string,
) {
  const request = async (
    inputs: AzureAdProps,
    path: string,
    method: string,
    json?: unknown,
  ) => {
    const response = await http.request({
      url: `${
        (inputs.baseUrl ?? "https://graph.microsoft.com/v1.0").replace(
          /\/+$/,
          "",
        )
      }/${collection}${path}`,
      method,
      json,
      auth: { type: "bearer", token: inputs.token },
      maxRetries: 0,
    });
    if (
      !response.ok &&
      !(response.status === 404 && (method === "GET" || method === "DELETE"))
    ) {
      throw new Error(`AZUREAD_HTTP: request failed (${response.status})`);
    }
    return response;
  };
  const identifier = (value: unknown): string => {
    const id = (value as Record<string, unknown> | null)?.id;
    if (typeof id !== "string" || !id) {
      throw new Error("AZUREAD_RESPONSE: missing object identifier");
    }
    return id;
  };
  const path = (state: State) => `/${encodeURIComponent(state.id)}`;
  return realm.resource<AzureAdProps, State>(fqn, {
    type: `azuread.${kind}`,
    inputs: props,
    replaceOnChange: ["baseUrl"],
    async create({ inputs }) {
      const response = await request(inputs, "", "POST", inputs.properties);
      return { outputs: { id: identifier(response.json) } };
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
      if (!state)
        throw new Error("AZUREAD_STATE: missing object identifier");
      await request(inputs, path(state), "PATCH", inputs.properties);
      return { outputs: { id: state.id } };
    },
    async delete({ inputs, state }) {
      if (state)
        await request(inputs, path(state), "DELETE");
    },
  });
}
