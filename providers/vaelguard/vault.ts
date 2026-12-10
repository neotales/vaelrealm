import { declare } from "./client.ts";
import type { VaelguardProps } from "./client.ts";
/** Native vault configuration, not secret entry contents. */
export interface VaultProps extends VaelguardProps {}
/** Declare /api/v1/vaults; GET reads only check existence and retain the ID. */
export function vault(fqn: string, props: VaultProps) {
  return declare(fqn, props, "vault", "vaults");
}
