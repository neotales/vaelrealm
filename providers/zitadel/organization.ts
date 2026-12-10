import { realm } from "vael:realm";
import { identifier, request } from "./client.ts";
import type { ZitadelAuth } from "./client.ts";
/** Organization creation assigns existing user IDs as admins; never supply user credentials. */
export interface OrganizationProps extends ZitadelAuth {
  name: string;
  admins?: Array<{ userId: string; roles?: string[] }>;
}
interface State {
  id: string;
  name: string;
}
/** Create via v2, inspect through scoped GET /management/v1/orgs/me. Deletion cascades to organization contents. */
export function organization(fqn: string, props: OrganizationProps) {
  return realm.resource<OrganizationProps, State>(fqn, {
    type: "zitadel.organization",
    inputs: props,
    replaceOnChange: ["baseUrl", "admins"],
    async create({ inputs }) {
      const r = await request(inputs, "/v2/organizations", "POST", {
        name: inputs.name,
        admins: inputs.admins ?? [],
      });
      return {
        outputs: {
          id: identifier(r.json, "organizationId"),
          name: inputs.name,
        },
      };
    },
    async read({ inputs, state }) {
      if (!state)
        return { exists: false };
      const r = await request(
        { ...inputs, organizationId: state.id },
        "/management/v1/orgs/me",
      );
      if (r.status === 404)
        return { exists: false };
      const org = (r.json as { org?: { id?: string; name?: string } })?.org;
      if (org?.id !== state.id || typeof org.name !== "string") {
        throw new Error("ZITADEL_RESPONSE: invalid organization");
      }
      return {
        exists: true,
        outputs: { id: state.id, name: org.name },
        observedInputs: { name: org.name },
      };
    },
    async update({ inputs, state }) {
      if (!state)
        throw new Error("ZITADEL_STATE: missing identifier");
      await request(
        inputs,
        `/v2/organizations/${encodeURIComponent(state.id)}`,
        "POST",
        { name: inputs.name },
      );
      return { outputs: { id: state.id, name: inputs.name } };
    },
    async delete({ inputs, state }) {
      if (state) {
        await request(
          inputs,
          `/v2/organizations/${encodeURIComponent(state.id)}`,
          "DELETE",
        );
      }
    },
  });
}
