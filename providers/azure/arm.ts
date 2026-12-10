import { realm } from "vael:realm";
import { request } from "./client.ts";
import type { AzureConfig } from "./client.ts";

/** accountName is unused for ARM routing; retained for the shared connection contract. */
export interface ResourceGroupProps extends AzureConfig {
  subscriptionId: string;
  name: string;
  location: string;
  tags?: Record<string, string>;
}
export interface VirtualNetworkProps extends ResourceGroupProps {
  resourceGroup: string;
  addressPrefixes: string[];
}
/** Build the encoded resource-group ARM route. */
export const resourceGroupPath = (p: ResourceGroupProps) =>
  `/subscriptions/${encodeURIComponent(p.subscriptionId)}/resourcegroups/${encodeURIComponent(p.name)}?api-version=2021-04-01`;
/** Build the encoded virtual-network ARM route. */
export const networkPath = (p: VirtualNetworkProps) =>
  `/subscriptions/${encodeURIComponent(p.subscriptionId)}/resourceGroups/${encodeURIComponent(p.resourceGroup)}/providers/Microsoft.Network/virtualNetworks/${encodeURIComponent(p.name)}?api-version=2023-05-01`;

interface State { name: string; location: string; tags: Record<string, string>; addressPrefixes?: string[] }
interface ArmResponse { name: string; location: string; tags?: Record<string, string>; properties?: { provisioningState?: string; addressSpace?: { addressPrefixes: string[] } } }

/** ARM lifecycle with bounded GET confirmation; never records a pending write as complete. */
export function armResource<P extends ResourceGroupProps>(
  fqn: string, props: P, type: string, path: (p: P) => string,
  body: (p: P) => object, network = false,
) {
  function outputs(json: unknown): State {
    const j = json as ArmResponse;
    if (!j?.name || !j.location)
      throw new Error("ARM response missing name or location");
    if (j.properties?.provisioningState && j.properties.provisioningState !== "Succeeded")
      throw new Error("ARM asynchronous provisioning is not supported");
    return { name: j.name, location: j.location, tags: j.tags ?? {},
      ...(network ? { addressPrefixes: j.properties?.addressSpace?.addressPrefixes ?? [] } : {}) };
  }
  async function put(inputs: P) {
    const r = await request(inputs, "arm", path(inputs), { method: "PUT", json: body(inputs) });
    if (r.status === 202) {
      for (let attempt = 0; attempt < 30; attempt++) {
        const current = await request(inputs, "arm", path(inputs));
        const json = current.json as ArmResponse;
        if (current.status !== 404 && json.properties?.provisioningState === "Succeeded")
          return { outputs: outputs(json) };
        if (["Failed", "Canceled"].includes(json?.properties?.provisioningState ?? ""))
          throw new Error("ARM provisioning failed");
      }
      throw new Error("ARM provisioning confirmation limit exceeded");
    }
    return { outputs: outputs(r.json) };
  }
  return realm.resource<P, State>(fqn, {
    type, inputs: props, dependsOn: props.dependsOn,
    replaceOnChange: ["endpointUrl", "accountName", "subscriptionId", "resourceGroup", "name", "location"],
    create: ({ inputs }) => put(inputs),
    update: ({ inputs }) => put(inputs),
    async read({ inputs }) {
      const r = await request(inputs, "arm", path(inputs));
      if (r.status === 404)
        return { exists: false };
      const state = outputs(r.json);
      return { exists: true, outputs: state, observedInputs: {
        location: state.location, tags: Object.keys(state.tags).length ? state.tags : undefined,
        ...(network ? { addressPrefixes: state.addressPrefixes } : {}),
      } as Partial<P> };
    },
    async delete({ inputs }) {
      const r = await request(inputs, "arm", path(inputs), { method: "DELETE" });
      if (r.status === 202) {
        for (let attempt = 0; attempt < 30; attempt++) {
          const current = await request(inputs, "arm", path(inputs));
          if (current.status === 404)
            return;
        }
        throw new Error("ARM deletion confirmation limit exceeded");
      }
    },
  });
}

/** Deleting a resource group can remove resources not managed by this topology. */
export function resourceGroup(fqn: string, props: ResourceGroupProps) {
  return armResource(fqn, props, "azure.resourceGroup", resourceGroupPath,
    (p) => ({ location: p.location, tags: p.tags ?? {} }));
}

/** Address-space and tag updates; location and parent edits replace the network. */
export function virtualNetwork(fqn: string, props: VirtualNetworkProps) {
  return armResource(fqn, props, "azure.virtualNetwork", networkPath,
    (p) => ({ location: p.location, tags: p.tags ?? {}, properties: { addressSpace: { addressPrefixes: p.addressPrefixes } } }), true);
}
