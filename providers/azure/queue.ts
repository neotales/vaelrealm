import { realm } from "vael:realm";
import { request } from "./client.ts";
import type { AzureConfig } from "./client.ts";

export interface StorageQueueProps extends AzureConfig { name: string }
interface State { name: string }
const path = (p: StorageQueueProps) => `/${encodeURIComponent(p.name)}`;

/** Manage queue existence, not messages. Deletion removes queued messages. */
export function storageQueue(fqn: string, props: StorageQueueProps) {
  return realm.resource<StorageQueueProps, State>(fqn, {
    type: "azure.storageQueue", inputs: props, dependsOn: props.dependsOn,
    replaceOnChange: ["endpointUrl", "accountName", "name"],
    async create({ inputs }) {
      await request(inputs, "queue", path(inputs), { method: "PUT" });
      return { outputs: { name: inputs.name } };
    },
    async read({ inputs }) {
      const r = await request(inputs, "queue", `${path(inputs)}?comp=metadata`);
      return r.status === 404 ? { exists: false } : { exists: true, outputs: { name: inputs.name } };
    },
    async delete({ inputs }) { await request(inputs, "queue", path(inputs), { method: "DELETE" }); },
  });
}
