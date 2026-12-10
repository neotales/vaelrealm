import { realm } from "vael:realm";
import { query, queryRead, quoteIdent } from "./client.ts";
import type { ClickHouseAuth } from "./client.ts";
export interface DatabaseProps extends ClickHouseAuth {
  name: string;
}
interface State {
  name: string;
}
/** Declare a ClickHouse database. Deletion drops all objects it contains. */
export function database(fqn: string, props: DatabaseProps) {
  return realm.resource<DatabaseProps, State>(fqn, {
    type: "clickhouse.database",
    inputs: props,
    replaceOnChange: ["baseUrl", "name"],
    async create({ inputs }) {
      await query(inputs, `CREATE DATABASE ${quoteIdent(inputs.name)}`);
      return { outputs: { name: inputs.name } };
    },
    async read({ inputs }) {
      const rows = await queryRead(
        inputs,
        `SELECT name FROM system.databases WHERE name = ${
          literal(inputs.name)
        }`,
      );
      return rows.length
        ? { exists: true, outputs: { name: inputs.name } }
        : { exists: false };
    },
    async delete({ inputs }) {
      await query(inputs, `DROP DATABASE IF EXISTS ${quoteIdent(inputs.name)}`);
    },
  });
}
/** Encode a string literal for ClickHouse SQL. */
export function literal(value: string) {
  return `'${value.replace(/\\/g, "\\\\").replace(/'/g, "\\'")}'`;
}
