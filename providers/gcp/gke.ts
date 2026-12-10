import { request } from "./client.ts";
import { completed } from "./operation.ts";
import { locationPath, restResource } from "./resource.ts";
import type { RestProps, State } from "./resource.ts";

export interface GkeClusterProps extends RestProps {
  location: string;
  initialNodeCount: number;
  network?: string;
  description?: string;
  resourceLabels?: Record<string, string>;
}
// Floci mounts GKE below /container to disambiguate its shared HTTP origin.
const prefix = (p: GkeClusterProps) => p.endpointUrl && /^http:/.test(p.endpointUrl) ? "/container" : "";
const collection = (p: GkeClusterProps) => `${prefix(p)}${locationPath(p)}/clusters`;
const path = (p: GkeClusterProps) => `${collection(p)}/${encodeURIComponent(p.name)}`;
async function wait(p: GkeClusterProps, operation: State) {
  if (typeof operation.name !== "string" || !/^[a-zA-Z0-9._-]+$/.test(operation.name))
    throw new Error("GCP cluster operation missing valid identity");
  await completed(p, "container", `${prefix(p).slice(1)}${prefix(p) ? "/" : ""}v1`, {
    ...operation,
    name: `${locationPath(p).slice(4)}/operations/${operation.name}`,
  });
}
/** Own GKE metadata/labels; node count, network and description changes replace the cluster. */
export function gkeCluster(fqn: string, props: GkeClusterProps) {
  return restResource(fqn, "gkeCluster", props, {
    service: "container", path, fields: ["initialNodeCount", "network", "description", "resourceLabels"], replace: ["location", "initialNodeCount", "network", "description"],
    create: (p) => ({ path: collection(p), json: { cluster: { name: p.name, initialNodeCount: p.initialNodeCount, network: p.network, description: p.description, resourceLabels: p.resourceLabels } } }),
    update: async (p) => {
      const current = (await request(p, "container", path(p))).json as State;
      return { method: "POST", path: `${path(p)}:setResourceLabels`, json: { resourceLabels: p.resourceLabels, labelFingerprint: current.labelFingerprint } };
    },
    normalize: async (s, p) => {
      if (s.name !== p.name) {
        // GKE uses Operation.status, not google.longrunning.Operation.done.
        await wait(p, s);
        s = (await request(p, "container", path(p))).json as State;
      }
      return s;
    },
    remove: async (p) => {
      const r = await request(p, "container", path(p), { method: "DELETE" });
      if (r.status !== 404)
        await wait(p, r.json as State);
    },
  });
}
