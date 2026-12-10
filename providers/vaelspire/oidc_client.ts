import { declare } from "./client.ts";
import type { VaelspireProps } from "./client.ts";
/** API-native client configuration; generated secrets are discarded, not exported. */
export interface OidcClientProps extends VaelspireProps {}
/** Declare /api/v1/clients with GET-only existence checks and identifier-only outputs. */
export function oidcClient(fqn: string, props: OidcClientProps) {
  return declare(fqn, props, "oidcClient", "clients");
}
