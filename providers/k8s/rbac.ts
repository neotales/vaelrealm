import { declare } from "./client.ts";
import type { K8sProps } from "./client.ts";

const api = "/apis/rbac.authorization.k8s.io/v1";

/** Declare a ServiceAccount; no credential token is generated or exported. */
export function serviceAccount(fqn: string, props: K8sProps) {
  return declare(fqn, props, "serviceAccount", "/api/v1", "serviceaccounts");
}

/** Declare a namespace-scoped Role. */
export function role(fqn: string, props: K8sProps) {
  return declare(fqn, props, "role", api, "roles");
}

/** Declare a RoleBinding. Kubernetes roleRef is immutable. */
export function roleBinding(fqn: string, props: K8sProps) {
  return declare(fqn, props, "roleBinding", api, "rolebindings");
}

/** Declare a cluster-scoped ClusterRole. */
export function clusterRole(fqn: string, props: K8sProps) {
  return declare(fqn, props, "clusterRole", api, "clusterroles", true);
}

/** Declare a cluster-scoped ClusterRoleBinding. Kubernetes roleRef is immutable. */
export function clusterRoleBinding(fqn: string, props: K8sProps) {
  return declare(fqn, props, "clusterRoleBinding", api, "clusterrolebindings", true);
}
