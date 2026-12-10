import { database } from "./database.ts";
import { table } from "./table.ts";
export { database, table };
export { quoteIdent } from "./client.ts";
export type { ClickHouseAuth } from "./client.ts";
export type { DatabaseProps } from "./database.ts";
export type { TableProps } from "./table.ts";
export const clickhouse = { database, table };
