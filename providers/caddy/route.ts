import { declare } from "./client.ts";
import type { CaddyProps } from "./client.ts";
/** Parent HTTP server's map key; its routes array must already exist. */
export interface RouteProps extends CaddyProps {
  server: string;
}
/** Append a route, then manage it by @id (never by unstable array index). */
export function route(fqn: string, props: RouteProps) {
  return declare(
    fqn,
    props,
    "route",
    (p) => `/config/apps/http/servers/${encodeURIComponent(p.server)}/routes`,
    "POST",
    ["server"],
  );
}
