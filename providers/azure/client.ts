import { http } from "vael:realm/http";
import type { HttpRequestOptions } from "vael:realm/http";
import type { SecretRef } from "vael:realm";

export interface AzureConfig {
  accountName: string;
  /** Service endpoint, or bare Floci origin. Defaults to Floci on loopback :4577. */
  endpointUrl?: string;
  /** Entra access token. Required for non-loopback HTTPS endpoints. */
  token?: SecretRef;
  /** Resource FQNs that must exist first (notably ARM parent resource groups). */
  dependsOn?: string[];
}
type Service = "blob" | "queue" | "keyvault" | "table" | "appconfig" | "cosmos" | "arm";

/** Append Floci's path routing only for exact loopback origins. Never rewrite production hosts or TLS. */
export function endpoint(config: AzureConfig, service: Service): string {
  if (!/^[a-zA-Z0-9-]+$/.test(config.accountName))
    throw new Error("Invalid Azure account name");
  const base = (config.endpointUrl ?? "http://127.0.0.1:4577").replace(/\/+$/, "");
  const loopback = /^(https?:\/\/(?:127\.0\.0\.1|localhost|\[::1\])(?::\d+)?)(\/[^?#]*)?$/.exec(base);
  const route = `${config.accountName}${service === "blob" ? "" : `-${service}`}`;
  if (loopback) {
    if (service === "arm") {
      if (loopback[2])
        throw new Error("Azure ARM endpoint must be an origin");
      return base;
    }
    if (!loopback[2])
      return `${base}/${route}`;
    if (loopback[2] !== `/${route}`)
      throw new Error("Azure loopback endpoint has an incompatible service path");
    return base;
  }
  if (!/^https:\/\/[a-zA-Z0-9.-]+(?::\d+)?$/.test(base) || !config.token)
    throw new Error("Production Azure endpoints require HTTPS and a token");
  return base;
}

/** Send Azure REST; only GET/HEAD/DELETE 404s represent absence. */
export async function request(config: AzureConfig, service: Service, path: string, options: HttpRequestOptions = {}, acceptedStatuses: readonly number[] = []) {
  const base = endpoint(config, service);
  const r = await http.request({
    ...options, url: `${base}${path}`,
    auth: config.token ? { type: "bearer", token: config.token } : undefined,
    headers: { "x-ms-version": "2021-12-02", "x-ms-date": new Date().toUTCString(), ...options.headers },
  });
  const absent = r.status === 404 && ["GET", "HEAD", "DELETE"].includes(options.method ?? "GET");
  if (!r.ok && !absent && !acceptedStatuses.includes(r.status))
    throw new Error(`Azure API request failed (${r.status})`);
  return r;
}
