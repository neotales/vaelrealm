import type { SecretRef } from "vael:realm";
import { http } from "vael:realm/http";
import type { HttpRequestOptions } from "vael:realm/http";

/** API/OAuth token; baseUrl includes /api/v2. */
export interface TailscaleAuth { token: SecretRef; baseUrl?: string }
/** Send a request with sealed Bearer authentication; never expose error bodies. */
export async function request(p: TailscaleAuth, path: string, opts: HttpRequestOptions = {}) {
  const response = await http.request({ ...opts, url: `${(p.baseUrl ?? "https://api.tailscale.com/api/v2").replace(/\/$/, "")}${path}`, auth: { type: "bearer", token: p.token }, maxRetries: 0 });
  if (!response.ok && !(response.status === 404 && (opts.method ?? "GET") === "GET"))
    throw new Error(`TAILSCALE_HTTP: request failed (${response.status})`);
  return response;
}
/** Validate API object responses. */
export function object(value: unknown): Record<string, unknown> {
  if (!value || typeof value !== "object" || Array.isArray(value))
    throw new Error("TAILSCALE_RESPONSE: expected object");
  return value as Record<string, unknown>;
}
/** Validate the DNS response without persisting arbitrary response properties. */
export function nameservers(value: unknown): string[] {
  const dns = object(value).dns;
  if (!Array.isArray(dns) || dns.some((item) => typeof item !== "string"))
    throw new Error("TAILSCALE_RESPONSE: expected nameservers");
  return dns as string[];
}
