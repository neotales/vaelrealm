import { declare, text } from "./client.ts";
import type { NeonAuth } from "./client.ts";

/** Region, organization and Postgres version are creation-only and force replacement. */
export interface ProjectProps extends NeonAuth { name: string; region_id: string; org_id?: string; pg_version?: number }
/** Manage a project, discarding passwords/connection URIs. Destroy deletes all branches. */
export function project(fqn: string, props: ProjectProps) {
  return declare(fqn, props, {
    kind: "project", replace: ["region_id", "org_id", "pg_version"],
    createPath: () => "/projects",
    path: (_p, state) => `/projects/${encodeURIComponent(state.id)}`,
    body: (p, create) => ({ project: { name: p.name, ...(create ? { region_id: p.region_id, org_id: p.org_id, pg_version: p.pg_version } : {}) } }),
    observe: (data) => ({ name: text(data.name), region_id: text(data.region_id), pg_version: data.pg_version as number }),
  });
}
