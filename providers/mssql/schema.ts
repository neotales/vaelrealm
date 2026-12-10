import { realm } from "vael:realm";
import { sql } from "vael:realm/sql";
import type { MssqlConnOpts } from "vael:realm/sql";
import { quoteBracketIdent } from "./common.ts";

export interface SchemaProps { conn: MssqlConnOpts; name: string; owner?: string }
interface SchemaState { name: string; owner?: string }

/** Creates a schema in conn.database. Owner changes replace the schema. */
export function schema(fqn: string, props: SchemaProps) {
  return realm.resource<SchemaProps, SchemaState>(fqn, {
    type: "mssql.schema", inputs: props, replaceOnChange: ["name", "owner", "conn"],
    async create({ inputs }) {
      await sql.mssqlExec(inputs.conn, `CREATE SCHEMA ${quoteBracketIdent(inputs.name)}${inputs.owner ? ` AUTHORIZATION ${quoteBracketIdent(inputs.owner)}` : ""}`);
      return { outputs: { name: inputs.name } };
    },
    async read({ inputs }) {
      const result = await sql.mssqlQuery(inputs.conn, "SELECT name FROM sys.schemas WHERE name = @P1", [inputs.name]);
      return result.rows.length ? { exists: true, outputs: { name: String(result.rows[0].name) } } : { exists: false };
    },
    async delete({ inputs }) {
      await sql.mssqlExec(inputs.conn, `DROP SCHEMA ${quoteBracketIdent(inputs.name)}`);
    },
  });
}
