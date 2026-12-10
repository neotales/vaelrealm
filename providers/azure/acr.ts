import { armResource } from "./arm.ts";
import type { ResourceGroupProps } from "./arm.ts";

export interface ContainerRegistryProps extends ResourceGroupProps {
  resourceGroup: string;
  /** Fixed Basic SKU; no admin credentials or registry data are managed. */
}
const path = (p: ContainerRegistryProps) =>
  `/subscriptions/${encodeURIComponent(p.subscriptionId)}/resourceGroups/${encodeURIComponent(p.resourceGroup)}/providers/Microsoft.ContainerRegistry/registries/${encodeURIComponent(p.name)}?api-version=2023-07-01`;

/** Registry control-plane existence and tags; deletion removes registry data. */
export function containerRegistry(fqn: string, props: ContainerRegistryProps) {
  return armResource(fqn, props, "azure.containerRegistry", path,
    (p) => ({ location: p.location, tags: p.tags ?? {}, sku: { name: "Basic" }, properties: { adminUserEnabled: false } }));
}
