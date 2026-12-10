import { configMap } from "./configmap.ts";
import { secret } from "./secret.ts";
import { deployment } from "./deployment.ts";
import { service } from "./service.ts";
import { namespace } from "./namespace.ts";
import { statefulSet } from "./statefulset.ts";
import { daemonSet } from "./daemonset.ts";
import { job, cronJob } from "./job.ts";
import { ingress } from "./ingress.ts";
import { persistentVolumeClaim } from "./pvc.ts";
import { serviceAccount, role, roleBinding, clusterRole, clusterRoleBinding } from "./rbac.ts";
import { networkPolicy } from "./networkpolicy.ts";
import { horizontalPodAutoscaler } from "./hpa.ts";
import { manifest } from "./manifest.ts";
export {
  configMap, secret, deployment, service, namespace, statefulSet, daemonSet,
  job, cronJob, ingress, persistentVolumeClaim, serviceAccount, role, roleBinding,
  clusterRole, clusterRoleBinding, networkPolicy, horizontalPodAutoscaler, manifest,
};
export type { K8sProps } from "./client.ts";
export type { ManifestProps } from "./manifest.ts";
/**
 * Kubernetes declarations using POST/create and version-guarded PUT/update.
 * All factories take a resource identity and connection/name/manifest props.
 * Callbacks complete at API acceptance, not rollout, binding or job completion.
 * Namespace defaults to "default"; cluster-scoped wrappers ignore namespace.
 * @example
 * import { vault } from "vael:realm/vault";
 * import { k8s } from "./providers/k8s/mod.ts";
 * const ns = k8s.namespace("demo.namespace", {
 *   baseUrl: "https://127.0.0.1:6443", token: vault.fromEnv("K8S_TOKEN"),
 *   name: "demo", manifest: { apiVersion: "v1", kind: "Namespace" },
 * });
 */
export const k8s = {
  /**
   * Owns a ConfigMap; do not store sensitive values here.
   * @param fqn Unique realm resource identity.
   * @param props Connection, name, namespace and ConfigMap manifest.
   * @returns A resource handle with observed object outputs.
   */
  configMap,
  /**
   * Owns a Secret; sensitive data is sealed in inputs and excluded from outputs.
   * @param fqn Unique realm resource identity.
   * @param props Connection, name, namespace and Secret manifest.
   * @returns A handle with identity, version and key names only.
   */
  secret,
  /**
   * Owns a Deployment without waiting for rollout.
   * @param fqn Unique realm resource identity.
   * @param props Connection, name, namespace and Deployment manifest.
   * @returns A resource handle with observed object outputs.
   */
  deployment,
  /**
   * Owns a Service; omitted API-assigned address fields survive updates.
   * @param fqn Unique realm resource identity.
   * @param props Connection, name, namespace and Service manifest.
   * @returns A resource handle, not an endpoint-readiness promise.
   */
  service,
  /**
   * Owns a cluster-scoped Namespace; deletion also deletes its contents.
   * @param fqn Unique realm resource identity.
   * @param props Connection, name and Namespace manifest.
   * @returns A namespace resource handle.
   */
  namespace,
  /**
   * Owns a StatefulSet; immutable template changes may require replacement.
   * @param fqn Unique realm resource identity.
   * @param props Connection, name, namespace and StatefulSet manifest.
   * @returns A resource handle; no rollout wait.
   */
  statefulSet,
  /**
   * Owns a DaemonSet without waiting for pods.
   * @param fqn Unique realm resource identity.
   * @param props Connection, name, namespace and DaemonSet manifest.
   * @returns A resource handle with observed object outputs.
   */
  daemonSet,
  /**
   * Owns a Job without waiting for completion.
   * @param fqn Unique realm resource identity.
   * @param props Connection, name, namespace and Job manifest.
   * @returns A resource handle; immutable templates may require replacement.
   */
  job,
  /**
   * Owns a CronJob, not the completion of scheduled Jobs.
   * @param fqn Unique realm resource identity.
   * @param props Connection, name, namespace and CronJob manifest.
   * @returns A resource handle with observed object outputs.
   */
  cronJob,
  /**
   * Owns an Ingress; its controller must be installed separately.
   * @param fqn Unique realm resource identity.
   * @param props Connection, name, namespace and Ingress manifest.
   * @returns A resource handle, not an external routing-readiness promise.
   */
  ingress,
  /**
   * Owns a PVC without waiting for binding; storage retention follows cluster policy.
   * @param fqn Unique realm resource identity.
   * @param props Connection, name, namespace and PVC manifest.
   * @returns A resource handle; immutable changes may require replacement.
   */
  persistentVolumeClaim,
  /**
   * Owns a ServiceAccount, not generated authentication tokens.
   * @param fqn Unique realm resource identity.
   * @param props Connection, name, namespace and ServiceAccount manifest.
   * @returns A resource handle with observed object outputs.
   */
  serviceAccount,
  /**
   * Owns a namespaced RBAC Role.
   * @param fqn Unique realm resource identity.
   * @param props Connection, name, namespace and Role manifest.
   * @returns A resource handle with observed object outputs.
   */
  role,
  /**
   * Owns a namespaced RoleBinding; roleRef is immutable in Kubernetes.
   * @param fqn Unique realm resource identity.
   * @param props Connection, name, namespace and RoleBinding manifest.
   * @returns A resource handle; roleRef changes may require replacement.
   */
  roleBinding,
  /**
   * Owns a cluster-scoped RBAC ClusterRole.
   * @param fqn Unique realm resource identity.
   * @param props Connection, name and ClusterRole manifest.
   * @returns A resource handle with observed object outputs.
   */
  clusterRole,
  /**
   * Owns a cluster-scoped ClusterRoleBinding; roleRef is immutable.
   * @param fqn Unique realm resource identity.
   * @param props Connection, name and ClusterRoleBinding manifest.
   * @returns A resource handle; roleRef changes may require replacement.
   */
  clusterRoleBinding,
  /**
   * Owns a NetworkPolicy; enforcement requires a supporting CNI.
   * @param fqn Unique realm resource identity.
   * @param props Connection, name, namespace and NetworkPolicy manifest.
   * @returns A resource handle with observed object outputs.
   */
  networkPolicy,
  /**
   * Owns an HPA; metrics infrastructure must exist separately.
   * @param fqn Unique realm resource identity.
   * @param props Connection, name, namespace and HPA manifest.
   * @returns A resource handle, not a scaling-completion promise.
   */
  horizontalPodAutoscaler,
  /**
   * Owns an object at an explicit API collection; does not discover/install CRDs.
   * @param fqn Unique realm resource identity.
   * @param props Connection, manifest and absolute collection apiPath without query/traversal.
   * @returns A resource handle; kind:Secret uses the same strict output allowlist.
   */
  manifest,
};
