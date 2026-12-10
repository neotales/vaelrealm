import { declare } from "./client.ts";
import type { CaddyProps } from "./client.ts";
/** Append a TLS automation policy. The automation policies array must already exist. */
export function tlsPolicy(fqn: string, props: CaddyProps) {
  return declare(
    fqn,
    props,
    "tls_policy",
    () => "/config/apps/tls/automation/policies",
    "POST",
  );
}
