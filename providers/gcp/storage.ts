import { realm } from "vael:realm";
import { request } from "./client.ts";
import type { GcpConfig } from "./client.ts";

export interface StorageBucketProps extends GcpConfig { name: string; location?: string; labels?: Record<string, string> }
interface State { name: string; location: string; labels: Record<string, string> }
const path = (p: StorageBucketProps) => `/storage/v1/b/${encodeURIComponent(p.name)}`;
function outputs(json: unknown): State {
  const bucket = json as State;
  if (!bucket?.name)
    throw new Error("GCS response missing bucket name");
  return { name: bucket.name, location: bucket.location, labels: bucket.labels ?? {} };
}
/** Manage a GCS bucket and labels. Location changes replace; nonempty buckets cannot be deleted. */
export function storageBucket(fqn: string, props: StorageBucketProps) {
  return realm.resource<StorageBucketProps, State>(fqn, {
    type: "gcp.storageBucket", inputs: props, replaceOnChange: ["endpointUrl", "project", "name", "location"],
    async create({ inputs }) {
      const r = await request(inputs, "storage", `/storage/v1/b?project=${encodeURIComponent(inputs.project)}`, { method: "POST", json: { name: inputs.name, location: inputs.location, labels: inputs.labels } });
      return { outputs: outputs(r.json) };
    },
    async read({ inputs }) {
      const r = await request(inputs, "storage", path(inputs)); if (r.status === 404)
        return { exists: false };
      const state = outputs(r.json);
      return { exists: true, outputs: state, observedInputs: { ...(inputs.location !== undefined ? { location: state.location } : {}), ...(inputs.labels !== undefined ? { labels: state.labels } : {}) } };
    },
    async update({ inputs, state }) {
      if (inputs.labels === undefined) {
        if (!state)
          throw new Error("GCS update requires state");
        return { outputs: state };
      }
      const labels = { ...Object.fromEntries(Object.keys(state?.labels ?? {}).map((key) => [key, null])), ...inputs.labels };
      const r = await request(inputs, "storage", path(inputs), { method: "PATCH", json: { labels } }); return { outputs: outputs(r.json) };
    },
    async delete({ inputs }) { await request(inputs, "storage", path(inputs), { method: "DELETE" }); },
  });
}
