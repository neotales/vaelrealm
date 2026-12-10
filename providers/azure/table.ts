import { realm } from "vael:realm";
import { request } from "./client.ts";
import type { AzureConfig } from "./client.ts";

export interface TableProps extends AzureConfig { name: string }
const path = (p: TableProps) => `/Tables('${encodeURIComponent(p.name)}')`;

/** Manage table existence. Deletion removes every entity. Names must be 3–63 alphanumerics. */
export function table(fqn: string, props: TableProps) {
  if (!/^[A-Za-z][A-Za-z0-9]{2,62}$/.test(props.name))
    throw new Error("Invalid Azure table name");
  return realm.resource<TableProps, { name: string }>(fqn, {
    type: "azure.table", inputs: props, dependsOn: props.dependsOn,
    replaceOnChange: ["endpointUrl", "accountName", "name"],
    async create({ inputs }) {
      await request(inputs, "table", "/Tables", { method: "POST", json: { TableName: inputs.name } });
      return { outputs: { name: inputs.name } };
    },
    async read({ inputs }) {
      const r = await request(inputs, "table", path(inputs), { headers: { Accept: "application/json" } });
      if (r.status === 404)
        return { exists: false };
      // 0.17.0 returns the table collection here, even for a missing table.
      const json = r.json as { TableName?: string; value?: { TableName: string }[] };
      const names = json.value ?? (json.TableName ? [json as { TableName: string }] : undefined);
      if (!names)
        throw new Error("Azure Table response missing table records");
      const exists = names.some((t) => t.TableName.toLowerCase() === inputs.name.toLowerCase());
      return exists ? { exists: true, outputs: { name: inputs.name } } : { exists: false };
    },
    async delete({ inputs }) { await request(inputs, "table", path(inputs), { method: "DELETE" }); },
  });
}
