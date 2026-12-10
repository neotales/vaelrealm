import { realm } from "vael:realm";
import { query, queryRead, quoteIdent } from "./client.ts";
import { literal } from "./database.ts";
import type { ClickHouseAuth } from "./client.ts";
export interface TableProps extends ClickHouseAuth {
  database: string;
  name: string;
  definition: string;
}
interface State {
  name: string;
  database: string;
  definition?: string;
}
/** Declare a table using a trusted ClickHouse CREATE TABLE suffix; changes require replacement. */
export function table(fqn: string, props: TableProps) {
  const name = (p: TableProps) =>
    `${quoteIdent(p.database)}.${quoteIdent(p.name)}`;
  return realm.resource<TableProps, State>(fqn, {
    type: "clickhouse.table",
    inputs: props,
    replaceOnChange: ["baseUrl", "database", "name", "definition"],
    async create({ inputs }) {
      await query(inputs, `CREATE TABLE ${name(inputs)} ${inputs.definition}`);
      return { outputs: { name: inputs.name, database: inputs.database } };
    },
    async read({ inputs }) {
      const rows = await queryRead(
        inputs,
        `SELECT name, database FROM system.tables WHERE database = ${
          literal(inputs.database)
        } AND name = ${literal(inputs.name)}`,
      );
      return rows.length
        ? {
          exists: true,
          outputs: { name: inputs.name, database: inputs.database },
        }
        : { exists: false };
    },
    async delete({ inputs }) {
      await query(inputs, `DROP TABLE IF EXISTS ${name(inputs)}`);
    },
  });
}
