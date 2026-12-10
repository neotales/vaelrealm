import { project } from "./project.ts";
import { branch } from "./branch.ts";
export { project, branch };
export type { NeonAuth } from "./client.ts";
export type { ProjectProps } from "./project.ts";
export type { BranchProps } from "./branch.ts";
/** Neon v2 project and branch resources. */
export const neon = { project, branch };
