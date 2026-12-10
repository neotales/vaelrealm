import { declare } from "./client.ts";
import type { K8sProps } from "./client.ts";

/** Declare a networking.k8s.io/v1 Ingress; does not install an ingress controller. */
export function ingress(fqn: string, props: K8sProps) {
  return declare(fqn, props, "ingress", "/apis/networking.k8s.io/v1", "ingresses");
}
