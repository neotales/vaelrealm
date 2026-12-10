import { realm } from "vael:realm";
import { sql } from "vael:realm/sql";
import type { PgConnOpts } from "vael:realm/sql";
import { quoteIdent } from "./common.ts";

export interface DatabaseProps { conn: PgConnOpts; name: string; owner?: string }
interface DatabaseState { name: string; owner: string }

/** Declare a PostgreSQL database, connecting through an existing database. */
export function database(fqn: string, props: DatabaseProps) {
  return realm.resource<DatabaseProps, DatabaseState>(fqn, {
    type: "postgres.database", inputs: props, replaceOnChange: ["name"],
    async create({ inputs }) {
      await sql.pgExec(inputs.conn, `CREATE DATABASE ${quoteIdent(inputs.name)}${inputs.owner ? ` OWNER ${quoteIdent(inputs.owner)}` : ""}`);
      return { outputs: { name: inputs.name, owner: inputs.owner ?? inputs.conn.user } };
    },
    async read({ inputs }) {
      const r = await sql.pgQuery(inputs.conn, "SELECT d.datname, r.rolname AS owner FROM pg_database d JOIN pg_roles r ON r.oid = d.datdba WHERE d.datname = $1", [inputs.name]);
      if (!r.rows.length)
        return { exists: false };
      const owner = String(r.rows[0].owner);
      return { exists: true, outputs: { name: inputs.name, owner }, observedInputs: { owner } };
    },
    async update({ inputs }) {
      if (inputs.owner)
        await sql.pgExec(inputs.conn, `ALTER DATABASE ${quoteIdent(inputs.name)} OWNER TO ${quoteIdent(inputs.owner)}`);
      return { outputs: { name: inputs.name, owner: inputs.owner ?? inputs.conn.user } };
    },
    async delete({ inputs }) { await sql.pgExec(inputs.conn, `DROP DATABASE IF EXISTS ${quoteIdent(inputs.name)}`); },
  });
}
