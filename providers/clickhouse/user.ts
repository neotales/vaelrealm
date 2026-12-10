import { realm } from "vael:realm";
import { query, queryRead, quoteIdent } from "./client.ts";
import { literal } from "./database.ts";
import type { ClickHouseAuth } from "./client.ts";
/** Local-only, passwordless SQL user. Remote authentication and grants are intentionally not managed. */
export interface UserProps extends ClickHouseAuth {
  name: string;
}
interface State {
  name: string;
}
/** Declare a HOST LOCAL user. Requires ClickHouse SQL access management; reads check existence only. */
export function user(fqn: string, props: UserProps) {
  return realm.resource<UserProps, State>(fqn, {
    type: "clickhouse.user",
    inputs: props,
    replaceOnChange: ["baseUrl", "name"],
    async create({ inputs }) {
      await query(
        inputs,
        `CREATE USER ${
          quoteIdent(inputs.name)
        } IDENTIFIED WITH no_password HOST LOCAL`,
      );
      return { outputs: { name: inputs.name } };
    },
    async read({ inputs }) {
      const rows = await queryRead(
        inputs,
        `SELECT name FROM system.users WHERE name = ${literal(inputs.name)}`,
      );
      return rows.length
        ? { exists: true, outputs: { name: inputs.name } }
        : { exists: false };
    },
    async delete({ inputs }) {
      await query(inputs, `DROP USER IF EXISTS ${quoteIdent(inputs.name)}`);
    },
  });
}
