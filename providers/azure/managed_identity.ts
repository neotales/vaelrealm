import { armDocument, groupResourcePath } from "./arm_document.ts";
import type { ArmDocumentProps } from "./arm_document.ts";

export interface UserAssignedIdentityProps extends ArmDocumentProps {
  resourceGroup: string;
  location: string;
}

/** Own a user-assigned identity; PATCH updates tags without rotating principal/client IDs.
 * Outputs: id, name, location, tags, principalId, clientId, tenantId.
 */
export function userAssignedIdentity(fqn: string, props: UserAssignedIdentityProps) {
  return armDocument(fqn, props, "azure.userAssignedIdentity",
    (p) => groupResourcePath(p, "Microsoft.ManagedIdentity/userAssignedIdentities", "2023-01-31"),
    (p) => ({ location: p.location, tags: p.tags ?? {} }), [], true);
}
