import { vault } from "./vault.ts";
import { policy } from "./policy.ts";
export { policy, vault };
export type { VaelguardAuth, VaelguardProps } from "./client.ts";
export type { VaultProps } from "./vault.ts";
export type { PolicyProps } from "./policy.ts";
/** Experimental Vaelguard vault metadata and access-policy resources. */
export const vaelguard = { vault, policy };
