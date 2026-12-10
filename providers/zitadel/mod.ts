import { organization } from "./organization.ts";
import { project } from "./project.ts";
import { application } from "./application.ts";
export { application, organization, project };
export type { ZitadelAuth } from "./client.ts";
export type { OrganizationProps } from "./organization.ts";
export type { ProjectProps } from "./project.ts";
export type { ApplicationProps } from "./application.ts";
/** ZITADEL organization, project and OIDC application resources. */
export const zitadel = { organization, project, application };
