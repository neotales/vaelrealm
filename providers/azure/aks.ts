import { armDocument, groupResourcePath } from "./arm_document.ts";
import type { ArmDocumentProps } from "./arm_document.ts";

export interface AksClusterProps extends ArmDocumentProps {
  resourceGroup: string;
  location: string;
  /** Readable, non-secret managed-cluster settings; no servicePrincipalProfile credentials. */
  properties: {
    dnsPrefix: string;
    kubernetesVersion?: string;
    enableRBAC?: boolean;
    agentPoolProfiles: { name: string; count: number; vmSize: string; osType?: string; mode?: string }[];
    networkProfile?: Record<string, unknown>;
  };
}

/** Own AKS ARM configuration, not workloads/kubeconfig; Floci qualification uses mocked control plane. */
export function aksCluster(fqn: string, props: AksClusterProps) {
  return armDocument(fqn, props, "azure.aksCluster",
    (p) => groupResourcePath(p, "Microsoft.ContainerService/managedClusters", "2024-04-01"),
    (p) => ({ location: p.location, tags: p.tags ?? {}, properties: p.properties }));
}
