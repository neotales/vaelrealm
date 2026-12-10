import { database } from "./database.ts";
import { branch } from "./branch.ts";
export { database, branch };
export type { PlanetscaleAuth } from "./client.ts";
export type { DatabaseProps } from "./database.ts";
export type { BranchProps } from "./branch.ts";
/** PlanetScale v1 database and branch resources. */
export const planetscale = { database, branch };
