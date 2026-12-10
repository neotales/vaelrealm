import type { SecretRef } from "vael:realm";
import { http } from "vael:realm/http";
import type { HttpRequestOptions } from "vael:realm/http";

export interface GcpConfig {
  project: string;
  /** Bare emulator origin; omit for production service endpoints. */
  endpointUrl?: string;
  /** Access token required outside the loopback emulator. */
  token?: SecretRef;
}
export type Service = "storage" | "pubsub" | "secretmanager" | "cloudkms" | "iam" | "bigquery" | "cloudscheduler" | "cloudtasks" | "dns" | "cloudresourcemanager" | "run" | "cloudfunctions" | "container";
/** Send an authenticated Google REST request, or an explicit loopback emulator request. */
export async function request(config: GcpConfig, service: Service, path: string, options: HttpRequestOptions = {}) {
  const base = (config.endpointUrl ?? `https://${service === "storage" ? "storage" : service}.googleapis.com`).replace(/\/+$/, "");
  const local = /^http:\/\/(?:127\.0\.0\.1|localhost|\[::1\])(?::\d+)?$/.test(base);
  if (!local && (!/^https:\/\/[a-zA-Z0-9.-]+(?::\d+)?$/.test(base) || !config.token))
    throw new Error("Production GCP endpoints require HTTPS and a token");
  const r = await http.request({ ...options, url: `${base}${path}`, auth: config.token ? { type: "bearer", token: config.token } : undefined });
  if (!r.ok && !(r.status === 404 && ["GET", "DELETE"].includes(options.method ?? "GET")))
    throw new Error(`GCP API request failed (${r.status})`);
  return r;
}
/** Explicit unauthenticated Floci-GCP configuration; production defaults remain HTTPS. */
export function flociConfig(project: string, endpointUrl = "http://127.0.0.1:4588"): GcpConfig {
  if (!/^http:\/\/(?:127\.0\.0\.1|localhost|\[::1\])(?::\d+)?\/?$/.test(endpointUrl))
    throw new Error("Floci-GCP requires a loopback HTTP origin");
  return { project, endpointUrl };
}
