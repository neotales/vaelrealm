import type { SecretRef } from "vael:realm";
import { http } from "vael:realm/http";
import type { HttpRequestOptions } from "vael:realm/http";

export interface CloudflareAuth { token: string | SecretRef; baseUrl?: string }

/** Send an authenticated Cloudflare API request and validate its envelope. */
export async function request(config: CloudflareAuth, path: string, opts: HttpRequestOptions = {}) {
  const response = await http.request({ ...opts, url: `${(config.baseUrl ?? "https://api.cloudflare.com/client/v4").replace(/\/$/, "")}${path}`, auth: { type: "bearer", token: config.token } });
  if (response.notModified || response.status === 304 || (response.status === 404 && (!opts.method || opts.method === "GET" || opts.method === "DELETE")))
    return response;
  if (!response.ok || (response.json as { success?: boolean } | null)?.success === false)
    throw new Error(`Cloudflare API request failed (${response.status})`);
  return response;
}

/** Extract the result from a successful Cloudflare response. */
export function result<T>(value: unknown): T { return (value as { result: T }).result; }
