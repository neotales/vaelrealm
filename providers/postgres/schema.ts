import { realm } from "vael:realm";
import { sql } from "vael:realm/sql";
import type { PgConnOpts } from "vael:realm/sql";
import { quoteIdent } from "./common.ts";

export interface SchemaProps { conn: PgConnOpts; name: string; owner?: string }
interface SchemaState { name: string; owner: string }

/** Declare a PostgreSQL schema. */
export function schema(fqn: string, props: SchemaProps) {
  return realm.resource<SchemaProps, SchemaState>(fqn, {
    type: "postgres.schema", inputs: props, replaceOnChange: ["name", "owner"],
    async create({ inputs }) {
      await sql.pgExec(inputs.conn, `CREATE SCHEMA ${quoteIdent(inputs.name)}${inputs.owner ? ` AUTHORIZATION ${quoteIdent(inputs.owner)}` : ""}`);
      return { outputs: { name: inputs.name, owner: inputs.owner ?? inputs.conn.user } };
    },
    async read({ inputs }) {
      const r = await sql.pgQuery(inputs.conn, "SELECT schema_owner FROM information_schema.schemata WHERE schema_name = $1", [inputs.name]);
      if (!r.rows.length)
        return { exists: false };
      const owner = String(r.rows[0].schema_owner);
      return { exists: true, outputs: { name: inputs.name, owner }, observedInputs: { owner } };
    },
    async delete({ inputs }) { await sql.pgExec(inputs.conn, `DROP SCHEMA IF EXISTS ${quoteIdent(inputs.name)}`); },
  });
}
