import { project } from "./project.ts";
import { variable } from "./variable.ts";
export { project, variable };
export type { GitlabAuth } from "./client.ts";
export type { ProjectProps } from "./project.ts";
export type { VariableProps } from "./variable.ts";
/** GitLab REST API v4 resources. */
export const gitlab = { project, variable };
