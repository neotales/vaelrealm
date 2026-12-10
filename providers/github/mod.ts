import { repository } from "./repository.ts";
import { branchProtection } from "./branch_protection.ts";
import { actionsVariable } from "./actions_variable.ts";
import { team } from "./team.ts";
export { repository, branchProtection, actionsVariable, team };
export type { GithubAuth } from "./client.ts";
export type { RepositoryProps } from "./repository.ts";
export type { BranchProtectionProps } from "./branch_protection.ts";
export type { ActionsVariableProps } from "./actions_variable.ts";
export type { TeamProps } from "./team.ts";
/** GitHub REST resource declarations. */
export const github = { repository, branchProtection, actionsVariable, team };
