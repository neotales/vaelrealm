import { realm } from "vael:realm";
import type { SecretRef } from "vael:realm";
import { sql } from "vael:realm/sql";
import type { PgConnOpts } from "vael:realm/sql";
import { quoteIdent } from "./common.ts";

export interface RoleProps { conn: PgConnOpts; name: string; password?: string | SecretRef; login?: boolean }
interface RoleState { name: string; login: boolean }

/** Declare a PostgreSQL role without a password. Password assignment requires host support. */
export function role(fqn: string, props: RoleProps) {
  return realm.resource<RoleProps, RoleState>(fqn, {
    type: "postgres.role", inputs: props, replaceOnChange: ["name"],
    async create({ inputs }) {
      if (inputs.password !== undefined) throw new Error("Role password assignment requires a host SQL primitive");
      await sql.pgExec(inputs.conn, `CREATE ROLE ${quoteIdent(inputs.name)} ${inputs.login ? "LOGIN" : "NOLOGIN"}`);
      return { outputs: { name: inputs.name, login: inputs.login ?? false } };
    },
    async read({ inputs }) {
      const r = await sql.pgQuery(inputs.conn, "SELECT rolname, rolcanlogin FROM pg_roles WHERE rolname = $1", [inputs.name]);
      if (!r.rows.length) return { exists: false };
      const login = r.rows[0].rolcanlogin === true;
      return { exists: true, outputs: { name: inputs.name, login }, observedInputs: { login } };
    },
    async update({ inputs }) {
      if (inputs.password !== undefined) throw new Error("Role password assignment requires a host SQL primitive");
      await sql.pgExec(inputs.conn, `ALTER ROLE ${quoteIdent(inputs.name)} ${inputs.login ? "LOGIN" : "NOLOGIN"}`);
      return { outputs: { name: inputs.name, login: inputs.login ?? false } };
    },
    async delete({ inputs }) { await sql.pgExec(inputs.conn, `DROP ROLE IF EXISTS ${quoteIdent(inputs.name)}`); },
  });
}
