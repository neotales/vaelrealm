import { database } from "./database.ts";
import { login } from "./login.ts";
import { schema } from "./schema.ts";
export { database, login, schema };
/**
 * Quotes one SQL Server identifier; doubles closing brackets and rejects control characters.
 * @param value Identifier, not a SQL expression.
 * @returns A bracket-quoted identifier; bind values separately.
 * @example
 * import { quoteBracketIdent } from "./providers/mssql/mod.ts";
 * const identifier = quoteBracketIdent("app");
 */
export { quoteBracketIdent } from "./common.ts";
/**
 * SQL Server resource declarations; verified TLS is the connection default.
 * Destroy does not force-disconnect users or drop contained schema objects.
 * @example
 * import { vault } from "vael:realm/vault";
 * import { mssql } from "./providers/mssql/mod.ts";
 * const app = mssql.database("demo.database", {
 *   conn: { host: "localhost", user: "admin", database: "master", password: vault.fromEnv("MSSQL_PASSWORD") },
 *   name: "app",
 * });
 */
export const mssql = {
  /**
   * Owns a database; destroy drops its data, not active connections.
   * @param fqn Unique realm resource identity.
   * @param props Administrative connection to an existing database and desired name.
   * @returns A database handle; identity/connection changes replace it.
   */
  database,
  /**
   * Owns a SQL-auth login; password DDL is rendered only in Rust.
   * @param fqn Unique realm resource identity.
   * @param props Administrative connection, login name and SecretRef password.
   * @returns A login handle; password drift cannot be observed.
   */
  login,
  /**
   * Owns an empty schema; owner changes replace it.
   * @param fqn Unique realm resource identity.
   * @param props Connection, schema name and optional owner.
   * @returns A schema handle; owner drift is not observed.
   */
  schema,
};
