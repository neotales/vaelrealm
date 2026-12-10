import { declare, text } from "./client.ts";
import type { TursoAuth } from "./client.ts";

/** Group must exist first. All configuration changes replace the database. */
export interface DatabaseProps extends TursoAuth { organization: string; name: string; group: string }
/** Manage a libSQL database. Destroy permanently deletes its data; no auth tokens are generated. */
export function database(fqn: string, props: DatabaseProps) {
  return declare(fqn, props, {
    kind: "database", replace: ["organization", "name", "group"],
    collection: (p) => `/organizations/${encodeURIComponent(p.organization)}/databases`,
    body: (p) => ({ name: p.name, group: p.group }),
    identity: (data) => ({ id: text(data.DbId), name: text(data.Name) }),
    observe: (data) => ({ name: text(data.Name), group: text(data.group) }),
  });
}
