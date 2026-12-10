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
export const k8s = {
  configMap, secret, deployment, service, namespace, statefulSet, daemonSet,
  job, cronJob, ingress, persistentVolumeClaim, serviceAccount, role, roleBinding,
  clusterRole, clusterRoleBinding, networkPolicy, horizontalPodAutoscaler, manifest,
};
