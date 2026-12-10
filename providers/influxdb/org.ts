import { declare, text } from "./client.ts";
import type { InfluxdbAuth } from "./client.ts";

/** Organization metadata only; users and authorizations are not managed. */
export interface OrgProps extends InfluxdbAuth { name: string; description?: string }
/** Manage an OSS v2 organization. Destroy deletes the organization and associated data. */
export function org(fqn: string, props: OrgProps) {
  return declare(fqn, props, {
    kind: "org", collection: "/orgs", replace: [],
    body: (p) => ({ name: p.name, description: p.description }),
    observe: (data) => ({ name: text(data.name), description: data.description as string ?? "" }),
  });
}
