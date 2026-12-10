import { http } from "vael:realm/http";
import type { HttpRequestOptions, HttpResponse } from "vael:realm/http";

/** Configuration for an unsigned Floci endpoint; this is not AWS authentication. */
export interface AwsConfig {
  endpointUrl: string;
  region: string;
  /** Synthetic account-routing identifier, not a secret access key. */
  accountId?: string;
}

/** Send an unsigned Floci request with synthetic scope metadata, not a valid signature. */
export async function request(config: AwsConfig, service: string, path: string, options: HttpRequestOptions = {}): Promise<HttpResponse> {
  if (!/^[a-z0-9-]+$/.test(config.region)) throw new Error("Invalid AWS region");
  if (config.accountId !== undefined && !/^\d{12}$/.test(config.accountId)) throw new Error("Floci accountId must contain 12 digits");
  const account = config.accountId ?? "000000000000";
  const authorization = `AWS4-HMAC-SHA256 Credential=${account}/20000101/${config.region}/${service}/aws4_request, SignedHeaders=host, Signature=00`;
  return await http.request({ ...options, url: `${config.endpointUrl.replace(/\/$/, "")}${path}`, headers: { ...options.headers, authorization } });
}

/** Issue an AWS JSON-protocol operation to an unsigned Floci endpoint. */
export async function jsonRequest(config: AwsConfig, service: "sqs" | "secretsmanager", operation: string, body: Record<string, unknown>): Promise<HttpResponse> {
  const target = service === "sqs" ? `AmazonSQS.${operation}` : `secretsmanager.${operation}`;
  return await request(config, service, "/", { method: "POST", headers: { "content-type": service === "sqs" ? "application/x-amz-json-1.0" : "application/x-amz-json-1.1", "x-amz-target": target }, json: body });
}

/** Match an AWS JSON error code without treating other client errors as absence. */
export function errorIs(response: HttpResponse, ...codes: string[]): boolean {
  const body = response.json as { __type?: unknown; code?: unknown; Code?: unknown } | null;
  const value = body?.__type ?? body?.code ?? body?.Code;
  if (typeof value !== "string") return false;
  return codes.includes(value.split("#").pop() ?? value);
}

/** Reject unsuccessful responses without including potentially sensitive response bodies. */
export function requireOk(response: HttpResponse): void {
  if (!response.ok) throw new Error(`AWS endpoint request failed (${response.status})`);
}
