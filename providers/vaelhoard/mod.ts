import { registry } from "./registry.ts";
import { retentionPolicy } from "./retention_policy.ts";
export { registry, retentionPolicy };
export type { VaelhoardAuth, VaelhoardProps } from "./client.ts";
export type { RegistryProps } from "./registry.ts";
export type { RetentionPolicyProps } from "./retention_policy.ts";
/** Experimental Vaelhoard package/OCI registry and retention-policy resources. */
export const vaelhoard = { registry, retentionPolicy };
