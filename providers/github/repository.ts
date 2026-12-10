import { declare, id } from "./client.ts";
import type { GithubAuth } from "./client.ts";

/** Organization repositories only; identity changes replace the repository. */
export interface RepositoryProps extends GithubAuth { owner: string; name: string; description?: string; private?: boolean; has_issues?: boolean }
const body = (p: RepositoryProps) => ({ name: p.name, description: p.description, private: p.private, has_issues: p.has_issues });
/** Manage an organization repository. Destroy permanently deletes its contents. */
export function repository(fqn: string, props: RepositoryProps) {
  return declare(fqn, props, {
    kind: "repository", replace: ["owner", "name"],
    createPath: (p) => `/orgs/${encodeURIComponent(p.owner)}/repos`,
    path: (p) => `/repos/${encodeURIComponent(p.owner)}/${encodeURIComponent(p.name)}`,
    body, identity: (data) => ({ id: id(data.id), name: id(data.name) }),
    observe: (data) => ({ name: id(data.name), description: data.description as string ?? "", private: data.private as boolean, has_issues: data.has_issues as boolean }),
  });
}
