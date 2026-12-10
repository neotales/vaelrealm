import { declare, text } from "./client.ts";
import type { SentryAuth } from "./client.ts";

/** Organization/slug changes replace the team; membership is not managed. */
export interface TeamProps extends SentryAuth { organization: string; slug: string; name: string }
/** Manage a Sentry team without modifying membership. */
export function team(fqn: string, props: TeamProps) {
  return declare(fqn, props, {
    kind: "team", replace: ["organization", "slug"],
    createPath: (p) => `/organizations/${encodeURIComponent(p.organization)}/teams/`,
    path: (p, state) => `/teams/${encodeURIComponent(p.organization)}/${encodeURIComponent(state.slug)}/`,
    body: (p) => ({ slug: p.slug, name: p.name }),
    observe: (data) => ({ slug: text(data.slug), name: text(data.name) }),
  });
}
