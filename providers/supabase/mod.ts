import { project } from "./project.ts";
import { secret } from "./secret.ts";
import { edgeFunction } from "./function.ts";
export { project, secret, edgeFunction };
export type { SupabaseAuth } from "./client.ts";
export type { ProjectProps } from "./project.ts";
export type { SecretProps } from "./secret.ts";
export type { FunctionProps } from "./function.ts";
/** Supabase Management API resource declarations. */
export const supabase = { project, secret, edgeFunction, function: edgeFunction };
