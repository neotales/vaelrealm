import { project } from "./project.ts";
import { team } from "./team.ts";
export { project, team };
export type { SentryAuth } from "./client.ts";
export type { ProjectProps } from "./project.ts";
export type { TeamProps } from "./team.ts";
/** Sentry REST resources. */
export const sentry = { project, team };
