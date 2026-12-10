import { realm } from "vael:realm";
import { identifier, request } from "./client.ts";
import type { ZitadelAuth } from "./client.ts";
/** Native OIDC application fields, including name and redirectUris. Use public clients; generated secrets are discarded. */
export interface ApplicationProps extends ZitadelAuth {
  projectId: string;
  properties: Record<string, unknown>;
}
interface State {
  id: string;
}
/** Declare an OIDC application; configuration changes replace it. GET reads check existence only. */
export function application(fqn: string, props: ApplicationProps) {
  const collection = (p: ApplicationProps) =>
    `/management/v1/projects/${encodeURIComponent(p.projectId)}/apps`;
  return realm.resource<ApplicationProps, State>(fqn, {
    type: "zitadel.application",
    inputs: props,
    replaceOnChange: ["baseUrl", "organizationId", "projectId", "properties"],
    async create({ inputs }) {
      const r = await request(
        inputs,
        `${collection(inputs)}/oidc`,
        "POST",
        inputs.properties,
      );
      return { outputs: { id: identifier(r.json, "appId") } };
    },
    async read({ inputs, state }) {
      if (!state)
        return { exists: false };
      const r = await request(
        inputs,
        `${collection(inputs)}/${encodeURIComponent(state.id)}`,
      );
      return r.status === 404
        ? { exists: false }
        : { exists: true, outputs: state };
    },
    async delete({ inputs, state }) {
      if (state) {
        await request(
          inputs,
          `${collection(inputs)}/${encodeURIComponent(state.id)}`,
          "DELETE",
        );
      }
    },
  });
}
