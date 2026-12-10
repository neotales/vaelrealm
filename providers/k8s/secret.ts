import { declare } from "./client.ts";
import type { K8sProps } from "./client.ts";
import { realm } from "vael:realm";

/** Declare a Secret. Literal data/stringData values are sealed before inputs enter state; outputs contain metadata/keys only. */
export function secret(fqn: string, props: K8sProps) {
  const manifest = { ...props.manifest };
  for (const field of ["data", "stringData"]) {
    const values = manifest[field];
    if (values === undefined)
      continue;
    if (!values || typeof values !== "object" || Array.isArray(values))
      throw new Error("Kubernetes Secret values must be a map");
    manifest[field] = Object.fromEntries(Object.entries(values).map(([key, value]) => {
      if (typeof value === "string")
        return [key, realm.secret(value)];
      if (value && typeof value === "object" && typeof value.$vaelSecret === "string")
        return [key, value];
      throw new Error("Kubernetes Secret values must be strings or SecretRefs");
    }));
  }
  // kubectl's last-applied annotation duplicates the entire secret, including data.
  const metadata = { ...(manifest.metadata as Record<string, unknown> | undefined) };
  const annotations = { ...(metadata.annotations as Record<string, unknown> | undefined) };
  delete annotations["kubectl.kubernetes.io/last-applied-configuration"];
  metadata.annotations = annotations;
  manifest.metadata = metadata;
  return declare(fqn, { ...props, manifest }, "secret", "/api/v1", "secrets");
}
