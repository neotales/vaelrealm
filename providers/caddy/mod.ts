import { server } from "./server.ts";
import { route } from "./route.ts";
import { tlsPolicy } from "./tls_policy.ts";
export { route, server, tlsPolicy };
export type { CaddyAuth, CaddyProps } from "./client.ts";
export type { ServerProps } from "./server.ts";
export type { RouteProps } from "./route.ts";
/** Caddy Admin API resources addressed by @id. */
export const caddy = { server, route, tlsPolicy };
