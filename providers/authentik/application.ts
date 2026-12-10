import { declare } from "./client.ts";
import type { AuthentikProps } from "./client.ts";
/** Declare an application with API-native name, slug and optional provider fields. Reads check existence only. */
export function application(fqn: string, props: AuthentikProps) {
  return declare(fqn, props, "application", "core/applications", "slug");
}
