import { declare, text } from "./client.ts";
import type { PlanetscaleAuth } from "./client.ts";

/** Creation settings are replacement-only. Postgres branches start empty without a backup. */
export interface BranchProps extends PlanetscaleAuth { organization: string; database: string; name: string; parent_branch?: string; region?: string; cluster_size?: string }
/** Manage a development branch. Wait for database readiness first. Destroy deletes branch data. */
export function branch(fqn: string, props: BranchProps) {
  return declare(fqn, props, {
    kind: "branch", replace: ["organization", "database", "name", "parent_branch", "region", "cluster_size"],
    collection: (p) => `/organizations/${encodeURIComponent(p.organization)}/databases/${encodeURIComponent(p.database)}/branches`,
    body: (p) => ({ name: p.name, parent_branch: p.parent_branch, region: p.region, cluster_size: p.cluster_size }),
    observe: (data) => ({ name: text(data.name) }),
  });
}
