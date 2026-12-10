import type { ValueRef } from "vael:realm";
import { armDocument, groupResourcePath } from "./arm_document.ts";
import type { ArmDocumentProps } from "./arm_document.ts";

export interface VirtualMachineProps extends ArmDocumentProps {
  resourceGroup: string;
  location: string;
  /** ARM user-assigned identity map; use identity.output("id") as an array item in userAssignedIdentityIds instead for deferred IDs. */
  identity?: { type: "SystemAssigned" | "UserAssigned" | "SystemAssigned, UserAssigned"; userAssignedIdentities?: Record<string, object> };
  userAssignedIdentityIds?: (string | ValueRef)[];
  /** Readable, non-secret ARM VM profiles (hardwareProfile, storageProfile, osProfile, networkProfile).
   * Use SSH public keys; password/customData/protectedSettings are intentionally unsupported.
   */
  properties: Record<string, unknown>;
}

/** Own VM ARM configuration, not disks/NICs or guest execution; use explicit dependencies for those.
 * Deferred identity IDs infer dependencies and become the ARM userAssignedIdentities map at apply.
 */
export function virtualMachine(fqn: string, props: VirtualMachineProps) {
  if (props.identity && props.userAssignedIdentityIds)
    throw new Error("Specify identity or userAssignedIdentityIds, not both");
  return armDocument(fqn, props, "azure.virtualMachine",
    (p) => groupResourcePath(p, "Microsoft.Compute/virtualMachines", "2023-09-01"),
    (p) => {
      const identities: Record<string, object> = {};
      for (const id of p.userAssignedIdentityIds ?? []) {
        if (typeof id !== "string")
          throw new Error("VM identity ID must resolve to a string");
        identities[id] = {};
      }
      return {
        location: p.location, tags: p.tags ?? {}, properties: p.properties,
        identity: p.userAssignedIdentityIds ? { type: "UserAssigned", userAssignedIdentities: identities } : p.identity,
      };
    });
}
