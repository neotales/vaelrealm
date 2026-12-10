import { declare } from "./client.ts";
import type { K8sProps } from "./client.ts";

/** Declare a NetworkPolicy; enforcement requires a network-policy-capable CNI. */
export function networkPolicy(fqn: string, props: K8sProps) {
  return declare(fqn, props, "networkPolicy", "/apis/networking.k8s.io/v1", "networkpolicies");
}
