import type { ValueRef } from "vael:realm";
import { armDocument, subscriptionResourcePath } from "./arm_document.ts";
import type { ArmDocumentProps } from "./arm_document.ts";

export interface RoleDefinitionProps extends ArmDocumentProps {
  /** Stable custom-role GUID, not its display name. */
  name: string;
  properties: {
    roleName: string;
    description?: string;
    type?: "CustomRole";
    permissions: { actions: string[]; notActions?: string[]; dataActions?: string[]; notDataActions?: string[] }[];
    assignableScopes: string[];
  };
}
export interface RoleAssignmentProps extends ArmDocumentProps {
  /** Stable assignment GUID. Principal or role changes replace the assignment. */
  name: string;
  properties: {
    roleDefinitionId: string | ValueRef;
    principalId: string | ValueRef;
    principalType?: "User" | "Group" | "ServicePrincipal" | "ForeignGroup" | "Device";
    description?: string;
  };
}

/** Manage a subscription-scoped custom role. Floci-AZ 0.18.0 rejects writes with 501. */
export function roleDefinition(fqn: string, props: RoleDefinitionProps) {
  return armDocument(fqn, props, "azure.roleDefinition",
    (p) => subscriptionResourcePath(p, "Microsoft.Authorization/roleDefinitions", "2022-04-01"),
    (p) => ({ properties: p.properties }));
}

/** Manage a subscription-scoped grant; destroy revokes it. Emulator grants are stored, not enforced. */
export function roleAssignment(fqn: string, props: RoleAssignmentProps) {
  return armDocument(fqn, props, "azure.roleAssignment",
    (p) => subscriptionResourcePath(p, "Microsoft.Authorization/roleAssignments", "2022-04-01"),
    (p) => ({ properties: p.properties }), ["properties.principalId", "properties.roleDefinitionId", "properties.principalType"]);
}
