import { declare } from "./client.ts";
import type { AuthentikProps } from "./client.ts";
/** Declare an OAuth2 provider; supply required flows and redirect_uris in API format. No secrets are exported. */
export function oauth2Provider(fqn: string, props: AuthentikProps) {
  return declare(fqn, props, "oauth2_provider", "providers/oauth2", "pk");
}
