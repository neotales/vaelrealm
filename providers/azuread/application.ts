import { declare } from "./client.ts";
import type { AzureAdProps } from "./client.ts";
/** Native Graph application fields; displayName is required on creation. */
export interface ApplicationProps extends AzureAdProps {}
/** Manage /applications by object ID. Reads check existence only; generated secrets are discarded. */
export function application(fqn: string, props: ApplicationProps) {
  return declare(fqn, props, "application", "applications");
}
