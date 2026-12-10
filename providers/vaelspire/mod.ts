import { oidcClient } from "./oidc_client.ts";
import { role } from "./role.ts";
export { oidcClient, role };
export type { VaelspireAuth, VaelspireProps } from "./client.ts";
export type { OidcClientProps } from "./oidc_client.ts";
export type { RoleProps } from "./role.ts";
/** Experimental Vaelspire OIDC and RBAC resources. */
export const vaelspire = { oidcClient, role };
