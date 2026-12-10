import { declare } from "./client.ts";
import type { K8sProps } from "./client.ts";

/** Declare an autoscaling/v2 HPA; metrics infrastructure must already exist. */
export function horizontalPodAutoscaler(fqn: string, props: K8sProps) {
  return declare(fqn, props, "horizontalPodAutoscaler", "/apis/autoscaling/v2", "horizontalpodautoscalers");
}
