import type { SecretRef } from "vael:realm";
import { http } from "vael:realm/http";
import type { HttpRequestOptions } from "vael:realm/http";

/** Grafana deployment URL and service-account token. */
export interface GrafanaAuth { baseUrl: string; token: SecretRef }
/** Send a legacy Grafana HTTP API request; error bodies are never exposed. */
export async function request(p: GrafanaAuth, path: string, opts: HttpRequestOptions = {}) {
  const response = await http.request({ ...opts, url: `${p.baseUrl.replace(/\/$/, "")}${path}`, auth: { type: "bearer", token: p.token }, maxRetries: 0 });
  if (!response.ok && !(response.status === 404 && ["GET", "DELETE"].includes(opts.method ?? "GET")))
    throw new Error(`GRAFANA_HTTP: request failed (${response.status})`);
  return response;
}
/** Validate a JSON object at the HTTP boundary. */
export function object(value: unknown): Record<string, unknown> {
  if (!value || typeof value !== "object" || Array.isArray(value))
    throw new Error("GRAFANA_RESPONSE: expected object");
  return value as Record<string, unknown>;
}
/** Require a nonempty Grafana UID. */
export function uid(value: unknown): string {
  if (typeof value !== "string" || !value)
    throw new Error("GRAFANA_RESPONSE: missing UID");
  return value;
}
