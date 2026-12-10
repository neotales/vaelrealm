import { database } from "./database.ts";
import { login } from "./login.ts";
import { schema } from "./schema.ts";
export { database, login, schema };
export { quoteBracketIdent } from "./common.ts";
export const mssql = { database, login, schema };
