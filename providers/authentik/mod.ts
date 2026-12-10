import { application } from "./application.ts";
import { oauth2Provider } from "./oauth2_provider.ts";
import { group } from "./group.ts";
export { application, group, oauth2Provider };
export type { AuthentikAuth, AuthentikProps } from "./client.ts";
/** Authentik REST resources. */
export const authentik = { application, oauth2Provider, group };
