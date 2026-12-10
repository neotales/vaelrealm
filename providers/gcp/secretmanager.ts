import { realm } from "vael:realm";
import { request } from "./client.ts";
import type { GcpConfig } from "./client.ts";

export interface SecretProps extends GcpConfig { name: string; labels?: Record<string, string>; dependsOn?: string[] }
interface State { name: string; labels: Record<string, string> }
const collection = (p: GcpConfig) => `/v1/projects/${encodeURIComponent(p.project)}/secrets`;
const path = (p: SecretProps) => `${collection(p)}/${encodeURIComponent(p.name)}`;
function outputs(json: unknown, inputs: SecretProps): State {
  const secret = json as State;
  if (!secret?.name)
    throw new Error("Secret Manager response missing secret name");
  return { name: secret.name, labels: inputs.labels === undefined ? {} : secret.labels ?? {} };
}
function managedOutputs(json: unknown, inputs: SecretProps): State {
  const state = outputs(json, inputs);
  if (inputs.labels !== undefined) {
    const keys = Object.keys(inputs.labels);
    if (keys.length !== Object.keys(state.labels).length || keys.some((key) => state.labels[key] !== inputs.labels![key]))
      throw new Error("Secret Manager did not persist requested labels; Floci-GCP 0.13.0 does not support them");
  }
  return state;
}
async function create(inputs: SecretProps) {
  const r = await request(inputs, "secretmanager", `${collection(inputs)}?secretId=${encodeURIComponent(inputs.name)}`, { method: "POST", json: { replication: { automatic: {} }, labels: inputs.labels } });
  return { outputs: managedOutputs(r.json, inputs) };
}
/** Metadata and automatic replication only; never creates, accesses or stores secret versions. Delete removes versions too. */
export function secret(fqn: string, props: SecretProps) {
  return realm.resource<SecretProps, State>(fqn, {
    type: "gcp.secret", inputs: props, dependsOn: props.dependsOn, replaceOnChange: ["endpointUrl", "project", "name"],
    create: ({ inputs }) => create(inputs),
    async read({ inputs }) {
      const r = await request(inputs, "secretmanager", path(inputs));
      if (r.status === 404)
        return { exists: false };
      const state = outputs(r.json, inputs);
      return { exists: true, outputs: state, observedInputs: inputs.labels === undefined ? {} : { labels: state.labels } };
    },
    async update({ inputs }) {
      const existing = await request(inputs, "secretmanager", path(inputs));
      if (existing.status === 404)
        return create(inputs);
      if (inputs.labels === undefined)
        return { outputs: outputs(existing.json, inputs) };
      const r = await request(inputs, "secretmanager", `${path(inputs)}?updateMask=labels`, { method: "PATCH", json: { labels: inputs.labels } });
      return { outputs: managedOutputs(r.json, inputs) };
    },
    async delete({ inputs }) { await request(inputs, "secretmanager", path(inputs), { method: "DELETE" }); },
  });
}
