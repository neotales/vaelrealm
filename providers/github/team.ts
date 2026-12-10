import { declare, id } from "./client.ts";
import type { GithubAuth } from "./client.ts";

/** Team membership is not managed by this resource. */
export interface TeamProps extends GithubAuth { organization: string; name: string; description?: string; privacy?: "secret" | "closed" }
/** Manage an organization team; read/delete use its server-generated slug. */
export function team(fqn: string, props: TeamProps) {
  return declare(fqn, props, {
    kind: "team", replace: ["organization", "name"],
    createPath: (p) => `/orgs/${encodeURIComponent(p.organization)}/teams`,
    path: (p, state) => `/orgs/${encodeURIComponent(p.organization)}/teams/${encodeURIComponent(state.slug ?? state.id)}`,
    body: (p) => ({ name: p.name, description: p.description, privacy: p.privacy }),
    identity: (data) => ({ id: id(data.id), slug: id(data.slug), name: id(data.name) }),
    observe: (data) => ({ name: data.name as string, description: data.description as string ?? "", privacy: data.privacy as "secret" | "closed" }),
  });
}
