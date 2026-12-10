import type { SecretRef } from "vael:realm";
import { http } from "vael:realm/http";
import type { HttpRequestOptions } from "vael:realm/http";

/** PAT uses HTTP Basic with an empty username. baseUrl includes the organization. */
export interface AzureDevopsAuth { organization: string; pat: SecretRef; baseUrl?: string }
/** Send an Azure DevOps 7.1 request; errors never echo response bodies. */
export async function request(p: AzureDevopsAuth, path: string, opts: HttpRequestOptions = {}) {
  const base = p.baseUrl ?? `https://dev.azure.com/${encodeURIComponent(p.organization)}`;
  const response = await http.request({
    ...opts, url: `${base.replace(/\/$/, "")}${path}${path.includes("?") ? "&" : "?"}api-version=7.1`,
    auth: { type: "basic", username: "", password: p.pat }, maxRetries: 0,
  });
  if (!response.ok && !(response.status === 404 && ["GET", "DELETE"].includes(opts.method ?? "GET")))
    throw new Error(`AZUREDEVOPS_HTTP: request failed (${response.status})`);
  return response;
}
/** Validate an API JSON object. */
export function object(value: unknown): Record<string, unknown> {
  if (!value || typeof value !== "object" || Array.isArray(value))
    throw new Error("AZUREDEVOPS_RESPONSE: expected object");
  return value as Record<string, unknown>;
}
/** Require a resource identifier without echoing invalid input. */
export function id(value: unknown): string {
  if ((typeof value !== "string" && typeof value !== "number") || !String(value))
    throw new Error("AZUREDEVOPS_RESPONSE: missing identifier");
  return String(value);
}
/** Poll an asynchronous project operation, bounded to 60 GETs. Failure may leave remote changes. */
export async function finishOperation(p: AzureDevopsAuth, value: unknown) {
  const operation = object(value);
  const operationId = id(operation.id);
  for (let attempt = 0; attempt < 60; attempt++) {
    const response = await request(p, `/_apis/operations/${encodeURIComponent(operationId)}`, { method: "GET" });
    const status = object(response.json).status;
    if (status === "succeeded")
      return;
    if (status === "failed" || status === "cancelled")
      throw new Error("AZUREDEVOPS_OPERATION: project operation failed");
  }
  throw new Error("AZUREDEVOPS_OPERATION: polling limit reached; reconcile remote project before retrying");
}
