import { role } from "./role.ts";
import { database } from "./database.ts";
import { schema } from "./schema.ts";
export { role, database, schema };
export { quoteIdent } from "./common.ts";
export const postgres = { role, database, schema };
