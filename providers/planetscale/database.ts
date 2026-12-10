import { declare, object, text } from "./client.ts";
import type { PlanetscaleAuth } from "./client.ts";

/** All configuration changes replace the database. Discover valid region/cluster SKUs before applying. */
export interface DatabaseProps extends PlanetscaleAuth { organization: string; name: string; region: string; cluster_size: string; kind?: "mysql" | "postgresql"; replicas?: number }
/** Manage a database. Destroy deletes all branches/data; credentials are never generated. */
export function database(fqn: string, props: DatabaseProps) {
  return declare(fqn, props, {
    kind: "database", replace: ["organization", "name", "region", "cluster_size", "kind", "replicas"],
    collection: (p) => `/organizations/${encodeURIComponent(p.organization)}/databases`,
    body: (p) => ({ name: p.name, region: p.region, cluster_size: p.cluster_size, kind: p.kind, replicas: p.replicas }),
    observe: (data) => ({ name: text(data.name), region: text(object(data.region).slug), kind: data.kind as DatabaseProps["kind"] }),
  });
}
