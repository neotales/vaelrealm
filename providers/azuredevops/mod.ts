import { project } from "./project.ts";
import { repository } from "./repository.ts";
import { variableGroup } from "./variable_group.ts";
export { project, repository, variableGroup };
export type { AzureDevopsAuth } from "./client.ts";
export type { ProjectProps } from "./project.ts";
export type { RepositoryProps } from "./repository.ts";
export type { VariableGroupProps } from "./variable_group.ts";
/** Azure DevOps REST resource declarations. */
export const azuredevops = { project, repository, variableGroup };
