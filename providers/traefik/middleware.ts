import { declare } from "./client.ts";
import type { TraefikProps } from "./client.ts";
/** Own one HTTP middleware's native dynamic config. Do not persist plaintext credentials. */
export function middleware(fqn: string, props: TraefikProps) {
  return declare(fqn, props, "middleware", "middlewares");
}
