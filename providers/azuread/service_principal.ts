import { declare } from "./client.ts";
import type { AzureAdProps } from "./client.ts";
/** Native Graph service principal fields; appId is required on creation. */
export interface ServicePrincipalProps extends AzureAdProps {}
/** Manage /servicePrincipals by object ID; generated credential responses are never retained. */
export function servicePrincipal(fqn: string, props: ServicePrincipalProps) {
  return declare(fqn, props, "servicePrincipal", "servicePrincipals");
}
