import { declare } from "./client.ts";
import type { TraefikProps } from "./client.ts";
/** Own one HTTP router's native dynamic config (rule, service, entryPoints, etc.). */
export function router(fqn: string, props: TraefikProps) {
  return declare(fqn, props, "router", "routers");
}
