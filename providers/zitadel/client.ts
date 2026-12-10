import type { SecretRef } from "vael:realm";
import { http } from "vael:realm/http";
/** Instance origin, PAT, and optional management organization scope. */
export interface ZitadelAuth {
  baseUrl: string;
  token: SecretRef;
  organizationId?: string;
}
/** Issue an authenticated API request. Only GET/DELETE tolerate absence. */
export async function request(
  p: ZitadelAuth,
  path: string,
  method = "GET",
  json?: unknown,
) {
  const r = await http.request({
    url: `${p.baseUrl.replace(/\/$/, "")}${path}`,
    method,
    json,
    auth: { type: "bearer", token: p.token },
    headers: p.organizationId ? { "x-zitadel-orgid": p.organizationId } : {},
    maxRetries: method === "POST" ? 0 : undefined,
  });
  if (
    !r.ok && !(r.status === 404 && (method === "GET" || method === "DELETE"))
  ) throw new Error(`ZITADEL_HTTP: request failed (${r.status})`);
  return r;
}
/** Extract a generated identifier without retaining credential-bearing responses. */
export function identifier(json: unknown, field: string): string {
  const value = (json as Record<string, unknown> | null)?.[field];
  if (typeof value !== "string" || !value) {
    throw new Error("ZITADEL_RESPONSE: missing resource identifier");
  }
  return value;
}
