import { realm } from "vael:realm";
import type { SecretRef } from "vael:realm";
import { request } from "./client.ts";
import type { AzureConfig } from "./client.ts";

export interface KeyVaultSecretProps extends AzureConfig { name: string; value: SecretRef; contentType?: string }
interface State { name: string; id: string; contentType?: string }
const path = (p: KeyVaultSecretProps) => `/secrets/${encodeURIComponent(p.name)}?api-version=7.4`;
function outputs(p: KeyVaultSecretProps, json: unknown): State {
  const secret = json as { id?: string; contentType?: string };
  if (!secret?.id)
    throw new Error("Key Vault response missing secret id");
  return { name: p.name, id: secret.id, contentType: secret.contentType };
}
async function put(p: KeyVaultSecretProps) {
  const r = await request(p, "keyvault", path(p), { method: "PUT", json: { value: p.value, contentType: p.contentType } });
  return { outputs: outputs(p, r.json) };
}

/** SecretRef values only; reads never persist the returned secret value. Updates create versions; delete soft-deletes. */
export function keyVaultSecret(fqn: string, props: KeyVaultSecretProps) {
  if (!props.value || typeof props.value.$vaelSecret !== "string")
    throw new Error("Key Vault value requires a SecretRef");
  return realm.resource<KeyVaultSecretProps, State>(fqn, {
    type: "azure.keyVaultSecret", inputs: props, dependsOn: props.dependsOn,
    replaceOnChange: ["endpointUrl", "accountName", "name"],
    create: ({ inputs }) => put(inputs),
    async read({ inputs }) {
      const r = await request(inputs, "keyvault", `/secrets/${encodeURIComponent(inputs.name)}/?api-version=7.4`);
      if (r.status === 404)
        return { exists: false };
      const state = outputs(inputs, r.json);
      return { exists: true, outputs: state, observedInputs: { contentType: state.contentType } };
    },
    update: ({ inputs }) => put(inputs),
    async delete({ inputs }) { await request(inputs, "keyvault", path(inputs), { method: "DELETE" }); },
  });
}
