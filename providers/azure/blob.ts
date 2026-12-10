import { realm } from "vael:realm";
import { request } from "./client.ts";
import type { AzureConfig } from "./client.ts";

export interface BlobContainerProps extends AzureConfig { name: string }
interface State { name: string }
const path = (p: BlobContainerProps) => `/${encodeURIComponent(p.name)}?restype=container`;

/** Manage private container existence, not blobs. Deletion removes all contained blobs. */
export function blobContainer(fqn: string, props: BlobContainerProps) {
  return realm.resource<BlobContainerProps, State>(fqn, {
    type: "azure.blobContainer", inputs: props, replaceOnChange: ["endpointUrl", "accountName", "name"],
    async create({ inputs }) {
      const r = await request(inputs, "blob", path(inputs), { method: "PUT" });
      return { outputs: { name: inputs.name }, etag: r.etag };
    },
    async read({ inputs }) {
      const r = await request(inputs, "blob", `${path(inputs)}&comp=metadata`);
      if (r.status === 404)
        return { exists: false };
      return { exists: true, outputs: { name: inputs.name }, etag: r.etag };
    },
    async delete({ inputs }) { await request(inputs, "blob", path(inputs), { method: "DELETE" }); },
  });
}
