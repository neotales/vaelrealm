import { realm } from "vael:realm";
import { request } from "./client.ts";
import type { GcpConfig } from "./client.ts";

export interface StorageBucketProps extends GcpConfig { name: string; location?: string; labels?: Record<string, string>; dependsOn?: string[] }
interface State { name: string; location: string; labels: Record<string, string> }
const path = (p: StorageBucketProps) => `/storage/v1/b/${encodeURIComponent(p.name)}`;
function outputs(json: unknown, inputs: StorageBucketProps): State {
  const bucket = json as State;
  if (!bucket?.name)
    throw new Error("GCS response missing bucket name");
  return { name: bucket.name, location: bucket.location, labels: inputs.labels === undefined ? {} : bucket.labels ?? {} };
}
async function create(inputs: StorageBucketProps) {
  const r = await request(inputs, "storage", `/storage/v1/b?project=${encodeURIComponent(inputs.project)}`, { method: "POST", json: { name: inputs.name, location: inputs.location, labels: inputs.labels } });
  return { outputs: outputs(r.json, inputs) };
}
/** Manage a GCS bucket and labels. Location changes replace; nonempty buckets cannot be deleted. */
export function storageBucket(fqn: string, props: StorageBucketProps) {
  return realm.resource<StorageBucketProps, State>(fqn, {
    type: "gcp.storageBucket", inputs: props, dependsOn: props.dependsOn, replaceOnChange: ["endpointUrl", "project", "name", "location"],
    create: ({ inputs }) => create(inputs),
    async read({ inputs }) {
      const r = await request(inputs, "storage", path(inputs));
      if (r.status === 404)
        return { exists: false };
      const state = outputs(r.json, inputs);
      return { exists: true, outputs: state, observedInputs: { ...(inputs.location !== undefined ? { location: state.location } : {}), ...(inputs.labels !== undefined ? { labels: state.labels } : {}) } };
    },
    async update({ inputs }) {
      const existing = await request(inputs, "storage", path(inputs));
      if (existing.status === 404)
        return create(inputs);
      const current = outputs(existing.json, inputs);
      if (inputs.labels === undefined)
        return { outputs: current };
      // JSON merge PATCH needs explicit tombstones for every remotely present
      // key, including keys added out of band since the last applied state.
      const labels = { ...Object.fromEntries(Object.keys(current.labels).map((key) => [key, null])), ...inputs.labels };
      const r = await request(inputs, "storage", path(inputs), { method: "PATCH", json: { labels } });
      return { outputs: outputs(r.json, inputs) };
    },
    async delete({ inputs }) { await request(inputs, "storage", path(inputs), { method: "DELETE" }); },
  });
}
