import { declare } from "./client.ts";
import type { VaelhoardProps } from "./client.ts";
/** Native registry configuration; upstream credentials must not be plaintext. */
export interface RegistryProps extends VaelhoardProps {}
/** Declare /api/v1/registries with ID-only outputs and existence-only GET reads. */
export function registry(fqn: string, props: RegistryProps) {
  return declare(fqn, props, "registry", "registries");
}
