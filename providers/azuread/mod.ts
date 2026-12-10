import { application } from "./application.ts";
import { group } from "./group.ts";
import { servicePrincipal } from "./service_principal.ts";
export { application, group, servicePrincipal };
export type { AzureAdAuth, AzureAdProps } from "./client.ts";
export type { ApplicationProps } from "./application.ts";
export type { GroupProps } from "./group.ts";
export type { ServicePrincipalProps } from "./service_principal.ts";
/** Microsoft Graph v1.0 application, group and service principal resources. */
export const azuread = { application, group, servicePrincipal };
