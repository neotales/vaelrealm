import { router } from "./router.ts";
import { service } from "./service.ts";
import { middleware } from "./middleware.ts";
import { inspect } from "./client.ts";
export { inspect, middleware, router, service };
export type { HttpBackend, KvBackend, TraefikProps } from "./client.ts";
/** Traefik dynamic configuration resources plus read-only runtime inspection. */
export const traefik = { router, service, middleware, inspect };
