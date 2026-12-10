import type { ValueRef } from "vael:realm";
import { armDocument, groupResourcePath } from "./arm_document.ts";
import type { ArmDocumentProps } from "./arm_document.ts";

export interface ContainerAppEnvironmentProps extends ArmDocumentProps {
  resourceGroup: string;
  location: string;
  /** Readable, non-secret environment settings; credentials are unsupported. */
  properties?: Record<string, unknown>;
}
export interface ContainerAppProps extends ContainerAppEnvironmentProps {
  properties: {
    environmentId: string | ValueRef;
    configuration?: Record<string, unknown>;
    template: Record<string, unknown>;
  };
}

/** Own Container Apps environment ARM metadata; deletion can affect apps outside this topology. */
export function containerAppEnvironment(fqn: string, props: ContainerAppEnvironmentProps) {
  return armDocument(fqn, props, "azure.containerAppEnvironment",
    (p) => groupResourcePath(p, "Microsoft.App/managedEnvironments", "2025-07-01"),
    (p) => ({ location: p.location, tags: p.tags ?? {}, properties: p.properties ?? {} }));
}

/** Own a Container App's readable configuration/template; no inline secrets or registry credentials.
 * Reference the environment's id output so create/destroy are dependency ordered.
 */
export function containerApp(fqn: string, props: ContainerAppProps) {
  return armDocument(fqn, props, "azure.containerApp",
    (p) => groupResourcePath(p, "Microsoft.App/containerApps", "2025-07-01"),
    (p) => ({ location: p.location, tags: p.tags ?? {}, properties: p.properties }),
    ["properties.environmentId"]);
}
