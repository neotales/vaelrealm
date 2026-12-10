import { realm } from "vael:realm";
import { request } from "./client.ts";
import type { AzureConfig } from "./client.ts";

export interface CosmosDatabaseProps extends AzureConfig { name: string }
const path = (p: CosmosDatabaseProps) => `/dbs/${encodeURIComponent(p.name)}`;

/** SQL/NoSQL database existence. Deletion cascades to all containers and documents. */
export function cosmosDatabase(fqn: string, props: CosmosDatabaseProps) {
  return realm.resource<CosmosDatabaseProps, { name: string }>(fqn, {
    type: "azure.cosmosDatabase", inputs: props, dependsOn: props.dependsOn,
    replaceOnChange: ["endpointUrl", "accountName", "name"],
    async create({ inputs }) {
      await request(inputs, "cosmos", "/dbs", { method: "POST", json: { id: inputs.name } });
      return { outputs: { name: inputs.name } };
    },
    async read({ inputs }) {
      const r = await request(inputs, "cosmos", path(inputs));
      return r.status === 404 ? { exists: false } : { exists: true, outputs: { name: inputs.name } };
    },
    async delete({ inputs }) { await request(inputs, "cosmos", path(inputs), { method: "DELETE" }); },
  });
}
