import type { SecretRef } from "vael:realm";
import { http } from "vael:realm/http";
import type { HttpRequestOptions } from "vael:realm/http";

/** Rivet 2.3.31 control-plane authentication; namespace management needs an admin token. */
export interface RivetAuth {
  token: SecretRef;
  baseUrl?: string;
  dependsOn?: string[];
}

/** Send a bounded, non-retried request without reflecting response bodies or credentials. */
export async function request(props: RivetAuth, path: string, options: HttpRequestOptions = {}) {
  const response = await http.request({
    ...options,
    url: `${(props.baseUrl ?? "https://api.rivet.dev").replace(/\/+$/, "")}${path}`,
    auth: { type: "bearer", token: props.token },
    maxRetries: 0,
  });
  if (!response.ok && !(response.status === 404 && ["GET", "DELETE"].includes(options.method ?? "GET")))
    throw new Error(`RIVET_HTTP: request failed (${response.status})`);
  return response;
}

/** Validate a response object before projecting its public metadata. */
export function object(value: unknown): Record<string, unknown> {
  if (!value || typeof value !== "object" || Array.isArray(value))
    throw new Error("RIVET_RESPONSE: expected object");
  return value as Record<string, unknown>;
}

/** Require a response identifier without echoing remote data. */
export function text(value: unknown): string {
  if (typeof value !== "string" || !value)
    throw new Error("RIVET_RESPONSE: missing identifier");
  return value;
}

/** Validate a namespace or pool DNS label without reflecting caller data. */
export function label(value: string): void {
  if (!/^[a-z0-9]([a-z0-9-]{0,61}[a-z0-9])?$/.test(value))
    throw new Error("RIVET_INPUT: expected DNS label");
}

/** Encode the verified namespace query parameter. */
export function scope(namespace: string): string {
  return `?namespace=${encodeURIComponent(namespace)}`;
}
