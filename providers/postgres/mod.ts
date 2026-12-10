import { role } from "./role.ts";
import { database } from "./database.ts";
import { schema } from "./schema.ts";
export { role, database, schema };
/**
 * Quotes one PostgreSQL identifier; values belong in bound parameters instead.
 * @param value Identifier to escape, not a dotted SQL expression.
 * @returns A double-quoted SQL identifier.
 * @example
 * import { quoteIdent } from "./providers/postgres/mod.ts";
 * const identifier = quoteIdent("app");
 */
export { quoteIdent } from "./common.ts";
/**
 * PostgreSQL desired-state factories using host-managed SQL connections.
 * Supply secret-backed passwords; database creation/deletion connects through another database.
 * @example
 * import { vault } from "vael:realm/vault";
 * import { postgres } from "./providers/postgres/mod.ts";
 * const app = postgres.database("demo.database", {
 *   conn: { host: "localhost", user: "admin", database: "postgres", password: vault.fromEnv("PG_PASSWORD") },
 *   name: "app",
 * });
 */
export const postgres = {
  /**
   * Owns a role; password updates are host-rendered and excluded from drift reads.
   * @param fqn Unique realm resource identity.
   * @param props Administrative connection, role name and optional password.
   * @returns A role handle without plaintext password output.
   */
  role,
  /**
   * Owns a database; destroy drops its contents and can fail with active users.
   * @param fqn Unique realm resource identity.
   * @param props Connection to another database, name and optional owner.
   * @returns A handle with database name and owner outputs.
   */
  database,
  /**
   * Owns a schema within the connected database.
   * @param fqn Unique realm resource identity.
   * @param props Connection, schema name and optional owner.
   * @returns A schema resource handle.
   */
  schema,
};
