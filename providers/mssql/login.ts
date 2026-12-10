import { realm } from "vael:realm";
import type { SecretRef } from "vael:realm";
import { sql } from "vael:realm/sql";
import type { MssqlConnOpts } from "vael:realm/sql";
import { quoteBracketIdent } from "./common.ts";

export interface LoginProps { conn: MssqlConnOpts; name: string; password: SecretRef }
interface LoginState { name: string }

/** SQL-authentication login. Password DDL is rendered only inside Rust. */
export function login(fqn: string, props: LoginProps) {
  quoteBracketIdent(props.name);
  return realm.resource<LoginProps, LoginState>(fqn, {
    type: "mssql.login", inputs: props, replaceOnChange: ["name", "conn"],
    async create({ inputs }) {
      await sql.mssqlLogin(inputs.conn, inputs.name, inputs.password, true);
      return { outputs: { name: inputs.name } };
    },
    async read({ inputs }) {
      const result = await sql.mssqlQuery(inputs.conn, "SELECT name FROM sys.sql_logins WHERE name = @P1", [inputs.name]);
      return result.rows.length ? { exists: true, outputs: { name: String(result.rows[0].name) } } : { exists: false };
    },
    async update({ inputs }) {
      await sql.mssqlLogin(inputs.conn, inputs.name, inputs.password, false);
      return { outputs: { name: inputs.name } };
    },
    async delete({ inputs }) {
      await sql.mssqlExec(inputs.conn, `DROP LOGIN ${quoteBracketIdent(inputs.name)}`);
    },
  });
}
