import { declare } from "./client.ts";
import type { AzureAdProps } from "./client.ts";
/** Native Graph group fields, including displayName, mailEnabled, mailNickname and securityEnabled. */
export interface GroupProps extends AzureAdProps {}
/** Manage /groups; GET reads check existence, not membership or configuration drift. */
export function group(fqn: string, props: GroupProps) {
  return declare(fqn, props, "group", "groups");
}
