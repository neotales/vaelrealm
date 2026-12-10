import { declare, text } from "./client.ts";
import type { SentryAuth } from "./client.ts";

/** Organization/team/slug changes replace the project. */
export interface ProjectProps extends SentryAuth { organization: string; team: string; name: string; slug: string; platform?: string }
/** Manage a project; destroy permanently removes its events and configuration. */
export function project(fqn: string, props: ProjectProps) {
  return declare(fqn, props, {
    kind: "project", replace: ["organization", "team", "slug"],
    createPath: (p) => `/teams/${encodeURIComponent(p.organization)}/${encodeURIComponent(p.team)}/projects/`,
    path: (p, state) => `/projects/${encodeURIComponent(p.organization)}/${encodeURIComponent(state.slug)}/`,
    body: (p) => ({ name: p.name, slug: p.slug, platform: p.platform }),
    observe: (data) => ({ name: text(data.name), slug: text(data.slug), platform: data.platform as string }),
  });
}
