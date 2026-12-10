import { declare, id } from "./client.ts";
import type { GitlabAuth } from "./client.ts";

/** Namespace/path changes replace the project. Descriptions must not contain secrets. */
export interface ProjectProps extends GitlabAuth { name: string; path: string; namespace_id?: number; description?: string; visibility?: "private" | "internal" | "public" }
/** Manage a project. Destroy schedules deletion, including repository contents. */
export function project(fqn: string, props: ProjectProps) {
  return declare(fqn, props, {
    kind: "project", replace: ["namespace_id", "path"],
    createPath: () => "/projects", path: (_p, state) => `/projects/${encodeURIComponent(state.id)}`,
    body: (p, create) => ({ name: p.name, path: p.path, ...(create ? { namespace_id: p.namespace_id } : {}), description: p.description, visibility: p.visibility }),
    identity: (data) => ({ id: id(data.id), name: id(data.name) }),
    observe: (data) => ({ name: id(data.name), path: id(data.path), description: data.description as string ?? "", visibility: data.visibility as ProjectProps["visibility"] }),
  });
}
