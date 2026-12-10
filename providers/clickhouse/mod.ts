import { database } from "./database.ts";
import { table } from "./table.ts";
import { user } from "./user.ts";
export { database, table, user };
/**
 * Quotes one ClickHouse identifier, not arbitrary SQL or a bound value.
 * @param value Identifier to escape.
 * @returns A backtick-quoted identifier.
 * @example
 * import { quoteIdent } from "./providers/clickhouse/mod.ts";
 * const identifier = quoteIdent("events");
 */
export { quoteIdent } from "./client.ts";
export type { ClickHouseAuth } from "./client.ts";
export type { DatabaseProps } from "./database.ts";
export type { TableProps } from "./table.ts";
export type { UserProps } from "./user.ts";
/**
 * Experimental ClickHouse declarations; reads observe existence, not definition drift.
 * DDL uses POST during apply/destroy; passwords are resolved in the host.
 * @example
 * import { vault } from "vael:realm/vault";
 * import { clickhouse } from "./providers/clickhouse/mod.ts";
 * const app = clickhouse.database("demo.database", {
 *   baseUrl: "https://127.0.0.1:8443", username: "default",
 *   password: vault.fromEnv("CLICKHOUSE_PASSWORD"), name: "app",
 * });
 */
export const clickhouse = {
  /**
   * Owns a database; destroy drops every contained object.
   * @param fqn Unique realm resource identity.
   * @param props Endpoint, administrative credentials and database name.
   * @returns A database handle.
   */
  database,
  /**
   * Owns a table; definition changes replace it and lose rows.
   * @param fqn Unique realm resource identity.
   * @param props Credentials, database/name and trusted CREATE TABLE definition suffix.
   * @returns A table handle; definitions must never contain untrusted SQL.
   */
  table,
  /**
   * Owns a passwordless HOST LOCAL user, not remote auth, grants or roles.
   * @param fqn Unique realm resource identity.
   * @param props Endpoint, administrator credentials and desired username.
   * @returns A user handle; no generated credentials.
   */
  user,
};
