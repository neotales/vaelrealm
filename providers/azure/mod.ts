import { blobContainer } from "./blob.ts";
import { storageQueue } from "./queue.ts";
import { keyVaultSecret } from "./keyvault.ts";
export { blobContainer, storageQueue, keyVaultSecret };
export type { AzureConfig } from "./client.ts";
export type { BlobContainerProps } from "./blob.ts";
export type { StorageQueueProps } from "./queue.ts";
export type { KeyVaultSecretProps } from "./keyvault.ts";
export const azure = { blobContainer, storageQueue, keyVaultSecret };
