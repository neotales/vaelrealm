import { configMap } from "./configmap.ts";
import { secret } from "./secret.ts";
import { deployment } from "./deployment.ts";
import { service } from "./service.ts";
import { namespace } from "./namespace.ts";
export { configMap, secret, deployment, service, namespace };
export type { K8sProps } from "./client.ts";
export const k8s = { configMap, secret, deployment, service, namespace };
