import { declare, object } from "./client.ts";
import type { GithubAuth } from "./client.ts";

/** Null disables the associated branch-protection requirement. Branch must exist. */
export interface BranchProtectionProps extends GithubAuth {
  owner: string; repository: string; branch: string; enforce_admins: boolean;
  required_status_checks: { strict: boolean; contexts: string[] } | null;
  required_pull_request_reviews: { dismiss_stale_reviews?: boolean; require_code_owner_reviews?: boolean; required_approving_review_count?: number } | null;
  restrictions: { users: string[]; teams: string[]; apps?: string[] } | null;
}
const path = (p: BranchProtectionProps) => `/repos/${encodeURIComponent(p.owner)}/${encodeURIComponent(p.repository)}/branches/${encodeURIComponent(p.branch)}/protection`;
/** Replace branch protection via PUT; deleting removes protection, not the branch. */
export function branchProtection(fqn: string, props: BranchProtectionProps) {
  return declare(fqn, props, {
    kind: "branchProtection", replace: ["owner", "repository", "branch"], createPath: path, path,
    createMethod: "PUT", updateMethod: "PUT",
    body: (p) => ({ enforce_admins: p.enforce_admins, required_status_checks: p.required_status_checks, required_pull_request_reviews: p.required_pull_request_reviews, restrictions: p.restrictions }),
    identity: (_, p) => ({ id: p.branch }),
    observe: (data, p) => {
      const checks = data.required_status_checks ? object(data.required_status_checks) : null;
      const reviews = data.required_pull_request_reviews ? object(data.required_pull_request_reviews) : null;
      const restrictions = data.restrictions ? object(data.restrictions) : null;
      const names = (value: unknown, key: string) => {
        if (!Array.isArray(value))
          throw new Error("GITHUB_RESPONSE: expected restriction list");
        return value.map((entry) => String(object(entry)[key]));
      };
      return {
        enforce_admins: Boolean(object(data.enforce_admins).enabled),
        required_status_checks: checks ? { strict: Boolean(checks.strict), contexts: checks.contexts as string[] } : null,
        required_pull_request_reviews: reviews ? Object.fromEntries(Object.keys(p.required_pull_request_reviews ?? {}).map((key) => [key, reviews[key]])) : null,
        restrictions: restrictions ? { users: names(restrictions.users, "login"), teams: names(restrictions.teams, "slug"), ...(p.restrictions?.apps ? { apps: names(restrictions.apps, "slug") } : {}) } : null,
      };
    },
  });
}
