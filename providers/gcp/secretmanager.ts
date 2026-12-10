import { realm } from "vael:realm";
import { request } from "./client.ts";
import type { GcpConfig } from "./client.ts";

export interface SecretProps extends GcpConfig { name: string; labels?: Record<string, string> }
interface State { name: string; labels: Record<string, string> }
const collection = (p: GcpConfig) => `/v1/projects/${encodeURIComponent(p.project)}/secrets`;
const path = (p: SecretProps) => `${collection(p)}/${encodeURIComponent(p.name)}`;
function outputs(json: unknown): State {
  const secret = json as State;
  if (!secret?.name)
    throw new Error("Secret Manager response missing secret name");
  return { name: secret.name, labels: secret.labels ?? {} };
}
/** Metadata and automatic replication only; never creates, accesses or stores secret versions. Delete removes versions too. */
export function secret(fqn: string, props: SecretProps) {
  return realm.resource<SecretProps, State>(fqn, {
    type: "gcp.secret", inputs: props, replaceOnChange: ["endpointUrl", "project", "name"],
    async create({ inputs }) {
      const r = await request(inputs, "secretmanager", `${collection(inputs)}?secretId=${encodeURIComponent(inputs.name)}`, { method: "POST", json: { replication: { automatic: {} }, labels: inputs.labels } });
      return { outputs: outputs(r.json) };
    },
    async read({ inputs }) {
      const r = await request(inputs, "secretmanager", path(inputs)); if (r.status === 404)
        return { exists: false };
      const state = outputs(r.json); return { exists: true, outputs: state, observedInputs: inputs.labels === undefined ? {} : { labels: state.labels } };
    },
    async update({ inputs, state }) {
      if (inputs.labels === undefined) {
        if (!state)
          throw new Error("Secret Manager update requires state");
        return { outputs: state };
      }
      const r = await request(inputs, "secretmanager", `${path(inputs)}?updateMask=labels`, { method: "PATCH", json: { labels: inputs.labels ?? {} } }); return { outputs: outputs(r.json) };
    },
    async delete({ inputs }) { await request(inputs, "secretmanager", path(inputs), { method: "DELETE" }); },
  });
}
