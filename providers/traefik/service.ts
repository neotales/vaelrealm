import { declare } from "./client.ts";
import type { TraefikProps } from "./client.ts";
/** Own one HTTP service's native dynamic config (for example loadBalancer.servers). */
export function service(fqn: string, props: TraefikProps) {
  return declare(fqn, props, "service", "services");
}
