import { declare } from "./client.ts";
import type { VaelspireProps } from "./client.ts";
/** Native RBAC role configuration. */
export interface RoleProps extends VaelspireProps {}
/** Declare /api/v1/roles; reads check existence only, not permission drift. */
export function role(fqn: string, props: RoleProps) {
  return declare(fqn, props, "role", "roles");
}
