import { declare, text } from "./client.ts";
import type { NeonAuth } from "./client.ts";

/** Parent defaults to the project's default branch. No compute endpoint is created. */
export interface BranchProps extends NeonAuth { project: string; name: string; parent_id?: string }
/** Manage a data branch. Parent/project changes replace it; destroy deletes its data. */
export function branch(fqn: string, props: BranchProps) {
  return declare(fqn, props, {
    kind: "branch", replace: ["project", "parent_id"],
    createPath: (p) => `/projects/${encodeURIComponent(p.project)}/branches`,
    path: (p, state) => `/projects/${encodeURIComponent(p.project)}/branches/${encodeURIComponent(state.id)}`,
    body: (p, create) => ({ branch: { name: p.name, ...(create ? { parent_id: p.parent_id } : {}) } }),
    observe: (data) => ({ name: text(data.name) }),
  });
}
