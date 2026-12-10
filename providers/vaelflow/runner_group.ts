import { declare } from "./client.ts";
import type { VaelflowProps } from "./client.ts";
/** Native runner-group configuration; no registration credentials are exported. */
export interface RunnerGroupProps extends VaelflowProps {}
/** Declare /api/v1/runner-groups; GET reads persist the group ID only. */
export function runnerGroup(fqn: string, props: RunnerGroupProps) {
  return declare(fqn, props, "runnerGroup", "runner-groups");
}
