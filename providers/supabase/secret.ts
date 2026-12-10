import { realm } from "vael:realm";
import type { SecretRef } from "vael:realm";
import { request, object } from "./client.ts";
import type { SupabaseAuth } from "./client.ts";

/** Secret values are write-only handles; only their names enter state. */
export interface SecretProps extends SupabaseAuth { projectRef: string; name: string; value: SecretRef }
interface State { id: string; name: string }
const path = (p: SecretProps) => `/projects/${encodeURIComponent(p.projectRef)}/secrets`;
async function write(p: SecretProps) {
  await request(p, path(p), { method: "POST", json: [{ name: p.name, value: p.value }] });
  return { outputs: { id: p.name, name: p.name } };
}
/** Upsert one Edge Function secret. Reads detect existence, not remote value drift. */
export function secret(fqn: string, props: SecretProps) {
  if (!props.name)
    throw new Error("SUPABASE_INPUT: secret name is required");
  return realm.resource<SecretProps, State>(fqn, {
    type: "supabase.secret", inputs: props, replaceOnChange: ["baseUrl", "projectRef", "name"],
    create: ({ inputs }) => write(inputs),
    async read({ inputs: p, state }) {
      if (!state)
        return { exists: false };
      const response = await request(p, path(p), { method: "GET" });
      if (response.status === 404)
        return { exists: false };
      if (!Array.isArray(response.json))
        throw new Error("SUPABASE_RESPONSE: expected secret list");
      const found = response.json.some((entry) => object(entry).name === p.name);
      // The API's value field is deliberately ignored, even if it is a digest.
      return found ? { exists: true, outputs: { id: p.name, name: p.name } } : { exists: false };
    },
    update: ({ inputs }) => write(inputs),
    async delete({ inputs: p, state }) {
      if (state)
        await request(p, path(p), { method: "DELETE", json: [p.name] });
    },
  });
}
