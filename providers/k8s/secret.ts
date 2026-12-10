import { declare } from "./client.ts";
import type { K8sProps } from "./client.ts";
/** Declare a Kubernetes secret in the selected namespace. */
export function secret(fqn: string, props: K8sProps) { return declare(fqn, props, "secret", "/api/v1", "secrets"); }
