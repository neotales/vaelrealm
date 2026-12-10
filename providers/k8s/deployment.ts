import { declare } from "./client.ts";
import type { K8sProps } from "./client.ts";
/** Declare a Kubernetes deployment in the selected namespace. */
export function deployment(fqn: string, props: K8sProps) { return declare(fqn, props, "deployment", "/apis/apps/v1", "deployments"); }
