import { declare } from "./client.ts";
import type { CaddyProps } from "./client.ts";
/** HTTP server map key plus a stable global @id. */
export interface ServerProps extends CaddyProps {
  name: string;
}
/** Own an HTTP server object. Deleting it also removes all its routes. */
export function server(fqn: string, props: ServerProps) {
  return declare(
    fqn,
    props,
    "server",
    (p) => `/config/apps/http/servers/${encodeURIComponent(p.name)}`,
    "PUT",
    ["name"],
  );
}
