import { declare, text } from "./client.ts";
import type { TursoAuth } from "./client.ts";

/** All configuration changes replace the group. location is a vendor location key. */
export interface GroupProps extends TursoAuth { organization: string; name: string; location: string }
/** Manage a group. Destroy can remove all contained databases; order dependencies accordingly. */
export function group(fqn: string, props: GroupProps) {
  return declare(fqn, props, {
    kind: "group", replace: ["organization", "name", "location"],
    collection: (p) => `/organizations/${encodeURIComponent(p.organization)}/groups`,
    body: (p) => ({ name: p.name, location: p.location }),
    identity: (data) => ({ id: text(data.uuid), name: text(data.name) }),
    observe: (data) => ({ name: text(data.name), location: text(data.primary) }),
  });
}
