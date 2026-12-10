import { realm } from "vael:realm";
import { request } from "./client.ts";
import type { AzureConfig } from "./client.ts";

export interface AppConfigKeyValueProps extends AzureConfig {
  key: string;
  /** Non-secret configuration only: values are persisted in state. */
  value: string;
  contentType?: string;
  label?: string;
}
interface State { key: string; value: string; contentType: string; label: string }
const path = (p: AppConfigKeyValueProps) =>
  `/kv/${encodeURIComponent(p.key)}?api-version=2023-11-01&label=${encodeURIComponent(p.label ?? "")}`;
function state(json: unknown): State {
  const j = json as { key: string; value: string; content_type?: string; label?: string };
  if (typeof j?.key !== "string" || typeof j.value !== "string")
    throw new Error("App Configuration response missing key or value");
  return { key: j.key, value: j.value, contentType: j.content_type ?? "", label: j.label ?? "" };
}
async function put(p: AppConfigKeyValueProps) {
  const r = await request(p, "appconfig", path(p), {
    method: "PUT", json: { value: p.value, content_type: p.contentType ?? "" },
  });
  return { outputs: state(r.json) };
}

/** Manage one key/label pair. Label edits replace the pair, removing the old label. */
export function appConfigKeyValue(fqn: string, props: AppConfigKeyValueProps) {
  return realm.resource<AppConfigKeyValueProps, State>(fqn, {
    type: "azure.appConfigKeyValue", inputs: props, dependsOn: props.dependsOn,
    replaceOnChange: ["endpointUrl", "accountName", "key", "label"],
    create: ({ inputs }) => put(inputs),
    update: ({ inputs }) => put(inputs),
    async read({ inputs }) {
      const r = await request(inputs, "appconfig", path(inputs));
      if (r.status === 404)
        return { exists: false };
      const outputs = state(r.json);
      return { exists: true, outputs, observedInputs: {
        value: outputs.value, contentType: outputs.contentType || undefined,
      } };
    },
    async delete({ inputs }) { await request(inputs, "appconfig", path(inputs), { method: "DELETE" }); },
  });
}
