import { blobContainer } from "./blob.ts";
import { storageQueue } from "./queue.ts";
import { keyVaultSecret } from "./keyvault.ts";
import { table } from "./table.ts";
import { appConfigKeyValue } from "./appconfig.ts";
import { resourceGroup, virtualNetwork } from "./arm.ts";
import { cosmosDatabase } from "./cosmos.ts";
import { containerRegistry } from "./acr.ts";
import { userAssignedIdentity } from "./managed_identity.ts";
import { roleDefinition, roleAssignment } from "./rbac.ts";
import { virtualMachine } from "./vm.ts";
import { containerAppEnvironment, containerApp } from "./container_apps.ts";
import { aksCluster } from "./aks.ts";
import { dnsZone, dnsRecordSet } from "./dns.ts";
export { userAssignedIdentity, roleDefinition, roleAssignment, virtualMachine, containerAppEnvironment, containerApp, aksCluster, dnsZone, dnsRecordSet };
export type { UserAssignedIdentityProps } from "./managed_identity.ts";
export type { RoleDefinitionProps, RoleAssignmentProps } from "./rbac.ts";
export type { VirtualMachineProps } from "./vm.ts";
export type { ContainerAppEnvironmentProps, ContainerAppProps } from "./container_apps.ts";
export type { AksClusterProps } from "./aks.ts";
export type { DnsZoneProps, DnsRecordSetProps } from "./dns.ts";
export { blobContainer, storageQueue, keyVaultSecret, table, appConfigKeyValue, resourceGroup, virtualNetwork, cosmosDatabase, containerRegistry };
export type { AzureConfig } from "./client.ts";
export type { BlobContainerProps } from "./blob.ts";
export type { StorageQueueProps } from "./queue.ts";
export type { KeyVaultSecretProps } from "./keyvault.ts";
export type { TableProps } from "./table.ts";
export type { AppConfigKeyValueProps } from "./appconfig.ts";
export type { ResourceGroupProps, VirtualNetworkProps } from "./arm.ts";
export type { CosmosDatabaseProps } from "./cosmos.ts";
export type { ContainerRegistryProps } from "./acr.ts";
/**
 * Azure resource declarations; loopback defaults to Floci :4577.
 * Non-loopback service origins require HTTPS and a secret-backed token.
 * Use dependsOn for ARM parents; resource registration performs no remote IO.
 * @example
 * import { azure } from "./providers/azure/mod.ts";
 * const container = azure.blobContainer("demo.blobs", { accountName: "demo", name: "data" });
 */
export const azure = {
  userAssignedIdentity,
  roleDefinition,
  roleAssignment,
  virtualMachine,
  containerAppEnvironment,
  containerApp,
  aksCluster,
  dnsZone,
  dnsRecordSet,
  /**
   * Owns a private blob container, not its blobs; destroy removes contents.
   * @param fqn Unique realm resource identity.
   * @param props Account/service endpoint and container name.
   * @returns A handle with the container name.
   */
  blobContainer,
  /**
   * Owns storage queue existence, not messages.
   * @param fqn Unique realm resource identity.
   * @param props Account/service endpoint and queue name.
   * @returns A queue handle; destroy deletes pending messages.
   */
  storageQueue,
  /**
   * Owns a Key Vault secret; pass sensitive values as secret handles.
   * @param fqn Unique realm resource identity.
   * @param props Vault connection, secret name and value.
   * @returns A secret resource handle without plaintext output.
   */
  keyVaultSecret,
  /**
   * Owns a storage table, not individual entities.
   * @param fqn Unique realm resource identity.
   * @param props Account and table name.
   * @returns A table handle; destroy removes its entities.
   */
  table,
  /**
   * Owns an App Configuration key/value entry.
   * @param fqn Unique realm resource identity.
   * @param props Store connection, key, value and optional label/metadata.
   * @returns A key/value resource handle.
   */
  appConfigKeyValue,
  /**
   * Owns an ARM resource group.
   * @param fqn Unique realm resource identity.
   * @param props Subscription, group name, location and optional tags.
   * @returns A group handle; deleting a group can delete its children.
   */
  resourceGroup,
  /**
   * Owns a virtual network, not every networking subresource.
   * @param fqn Unique realm resource identity.
   * @param props ARM parent, location and network configuration.
   * @returns A network handle.
   */
  virtualNetwork,
  /**
   * Owns a Cosmos NoSQL database, not its documents.
   * @param fqn Unique realm resource identity.
   * @param props Account connection and database identity.
   * @returns A database handle; deletion is destructive.
   */
  cosmosDatabase,
  /**
   * Owns registry control-plane configuration, not image push/pull.
   * @param fqn Unique realm resource identity.
   * @param props ARM parent, registry name, location and tags; SKU is fixed to Basic.
   * @returns A registry handle.
   */
  containerRegistry,
};
