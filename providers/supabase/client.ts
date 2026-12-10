import type { SecretRef } from "vael:realm";
import { http } from "vael:realm/http";
import type { HttpRequestOptions } from "vael:realm/http";

/** Management API token; baseUrl includes /v1 and defaults to the hosted API. */
export interface SupabaseAuth { token: SecretRef; baseUrl?: string }
/** Send a management request without exposing response bodies in errors. */
export async function request(p: SupabaseAuth, path: string, opts: HttpRequestOptions = {}) {
  const response = await http.request({
    ...opts, url: `${(p.baseUrl ?? "https://api.supabase.com/v1").replace(/\/$/, "")}${path}`,
    auth: { type: "bearer", token: p.token }, maxRetries: 0,
  });
  if (!response.ok && !(response.status === 404 && ["GET", "DELETE"].includes(opts.method ?? "GET")))
    throw new Error(`SUPABASE_HTTP: request failed (${response.status})`);
  return response;
}
/** Validate JSON object responses before projecting public metadata. */
export function object(value: unknown): Record<string, unknown> {
  if (!value || typeof value !== "object" || Array.isArray(value))
    throw new Error("SUPABASE_RESPONSE: expected object");
  return value as Record<string, unknown>;
}
/** Require a nonempty identifier without echoing the invalid value. */
export function text(value: unknown): string {
  if (typeof value !== "string" || !value)
    throw new Error("SUPABASE_RESPONSE: missing identifier");
  return value;
}
