import { realm } from "vael:realm";
import { sql } from "vael:realm/sql";
import type { MssqlConnOpts } from "vael:realm/sql";
import { quoteBracketIdent } from "./common.ts";

export interface DatabaseProps { conn: MssqlConnOpts; name: string }
interface DatabaseState { name: string }

/** Connect through an existing administrative database, normally master. */
export function database(fqn: string, props: DatabaseProps) {
  return realm.resource<DatabaseProps, DatabaseState>(fqn, {
    type: "mssql.database", inputs: props, replaceOnChange: ["name", "conn"],
    async create({ inputs }) {
      await sql.mssqlExec(inputs.conn, `CREATE DATABASE ${quoteBracketIdent(inputs.name)}`);
      return { outputs: { name: inputs.name } };
    },
    async read({ inputs }) {
      const result = await sql.mssqlQuery(inputs.conn, "SELECT name FROM sys.databases WHERE name = @P1", [inputs.name]);
      return result.rows.length ? { exists: true, outputs: { name: String(result.rows[0].name) } } : { exists: false };
    },
    async delete({ inputs }) {
      await sql.mssqlExec(inputs.conn, `DROP DATABASE ${quoteBracketIdent(inputs.name)}`);
    },
  });
}
