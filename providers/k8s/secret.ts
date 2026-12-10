import { declare } from "./client.ts";
import type { K8sProps } from "./client.ts";

/** Seals literal data/stringData inputs; outputs contain metadata and key names only. */
export function secret(fqn: string, props: K8sProps) {
  return declare(fqn, props, "secret", "/api/v1", "secrets");
}
