import { declare } from "./client.ts";
import type { AuthentikProps } from "./client.ts";
/** Declare a group using Authentik's native group fields. Reads check existence only. */
export function group(fqn: string, props: AuthentikProps) {
  return declare(fqn, props, "group", "core/groups", "pk");
}
