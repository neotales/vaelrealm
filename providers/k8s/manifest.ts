import { declare } from "./client.ts";
import type { K8sProps } from "./client.ts";

export interface ManifestProps extends K8sProps {
  /** Exact collection path, e.g. /apis/example.org/v1/namespaces/default/widgets. */
  apiPath: string;
}

/** Arbitrary Kubernetes object/CRD instance. The API/CRD must already be installed. */
export function manifest(fqn: string, props: ManifestProps) {
  if (typeof props.manifest.apiVersion !== "string" || !props.manifest.apiVersion ||
      typeof props.manifest.kind !== "string" || !props.manifest.kind)
    throw new Error("Kubernetes manifest requires apiVersion and kind");
  const path = props.apiPath;
  if (!/^\/(?:api\/v1|apis\/[A-Za-z0-9_.-]+\/[A-Za-z0-9_.-]+)\/[A-Za-z0-9_./-]+$/.test(path) ||
      path.endsWith("/") || path.includes("//") ||
      path.split("/").some((part) => part === "." || part === ".."))
    throw new Error("Kubernetes apiPath must be an absolute API collection path without query or traversal");
  const parts = path.split("/");
  const namespaceIndex = parts.indexOf("namespaces");
  // /api/v1/namespaces is itself a cluster-scoped collection.
  const namespaced = namespaceIndex >= 0 && namespaceIndex + 2 < parts.length;
  const namespace = namespaced ? parts[namespaceIndex + 1] : undefined;
  if (namespaced && props.namespace !== undefined && props.namespace !== namespace)
    throw new Error("Kubernetes namespace must agree with apiPath");
  return declare(fqn, { ...props, namespace }, "manifest", "", "", !namespaced, path);
}
