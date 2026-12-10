import { http } from "vael:realm/http";
import type { HttpRequestOptions, HttpResponse } from "vael:realm/http";

/** Configuration for an unsigned Floci endpoint; this is not AWS authentication. */
export interface AwsConfig {
  endpointUrl?: string;
  region: string;
  /** Synthetic account-routing identifier, not a secret access key. */
  accountId?: string;
}

/** Send an unsigned Floci request with synthetic scope metadata, not a valid signature. */
export async function request(config: AwsConfig, service: string, path: string, options: HttpRequestOptions = {}): Promise<HttpResponse> {
  if (!/^[a-z0-9-]+$/.test(config.region))
    throw new Error("Invalid AWS region");
  if (config.accountId !== undefined && !/^\d{12}$/.test(config.accountId))
    throw new Error("Floci accountId must contain 12 digits");
  const account = config.accountId ?? "000000000000";
  const authorization = `AWS4-HMAC-SHA256 Credential=${account}/20000101/${config.region}/${service}/aws4_request, SignedHeaders=host, Signature=00`;
  const endpoint = config.endpointUrl ?? "http://127.0.0.1:4566";
  if (!/^http:\/\/(127\.0\.0\.1|localhost|\[::1\])(?::\d+)?\/?$/.test(endpoint))
    throw new Error("Unsigned AWS requests require a loopback Floci endpoint; production AWS requires SigV4 support");
  return await http.request({ ...options, url: `${endpoint.replace(/\/$/, "")}${path}`, headers: { ...options.headers, authorization } });
}

/** Issue an AWS JSON-protocol operation to an unsigned Floci endpoint. */
export async function jsonRequest(config: AwsConfig, service: "sqs" | "secretsmanager" | "dynamodb" | "ssm" | "kms" | "logs" | "events" | "ecr" | "kinesis" | "ecs" | "cognito-idp", operation: string, body: Record<string, unknown>, options: { awsReadOnly?: boolean } = {}): Promise<HttpResponse> {
  const prefix = { sqs: "AmazonSQS", secretsmanager: "secretsmanager", dynamodb: "DynamoDB_20120810", ssm: "AmazonSSM", kms: "TrentService", logs: "Logs_20140328", events: "AWSEvents", ecr: "AmazonEC2ContainerRegistry_V20150921", kinesis: "Kinesis_20131202", ecs: "AmazonEC2ContainerServiceV20141113", "cognito-idp": "AWSCognitoIdentityProviderService" }[service];
  const target = `${prefix}.${operation}`;
  return await request(config, service, "/", { method: "POST", awsReadOnly: options.awsReadOnly, headers: { "content-type": service === "sqs" || service === "dynamodb" ? "application/x-amz-json-1.0" : "application/x-amz-json-1.1", "x-amz-target": target }, json: body });
}

/** AWS Query protocol. Only explicit read operations may use GET (plan-safe). */
export async function queryRequest(config: AwsConfig, service: "sqs" | "sns" | "iam" | "ec2", action: string, params: Record<string, string> = {}, read = false): Promise<HttpResponse> {
  const reads: Record<string, string[]> = { sqs: ["GetQueueUrl", "GetQueueAttributes"], sns: ["GetTopicAttributes"], iam: ["GetRole", "GetUser", "GetPolicy", "GetPolicyVersion", "ListPolicyVersions", "ListAttachedRolePolicies"], ec2: ["DescribeVpcs", "DescribeSubnets", "DescribeSecurityGroups", "DescribeInstances"] };
  if (read && !reads[service].includes(action))
    throw new Error("AWS Query GET requires a supported read operation");
  const version = { sqs: "2012-11-05", sns: "2010-03-31", iam: "2010-05-08", ec2: "2016-11-15" }[service];
  const body = Object.entries({ Action: action, Version: version, ...params }).map(([key, value]) => `${encodeURIComponent(key)}=${encodeURIComponent(value)}`).join("&");
  return await request(config, service, read ? `/?${body}` : "/", read ? { method: "GET" } : { method: "POST", headers: { "content-type": "application/x-www-form-urlencoded" }, body });
}

/** Extract a scalar from AWS Query XML, decoding XML text entities. */
export function xmlValue(text: string, tag: string): string | undefined {
  const value = new RegExp(`<${tag}>([\\s\\S]*?)</${tag}>`).exec(text)?.[1];
  return value?.replace(/&lt;/g, "<").replace(/&gt;/g, ">").replace(/&quot;/g, '"').replace(/&apos;/g, "'").replace(/&amp;/g, "&");
}

/** Escape XML text when constructing AWS REST-XML request bodies. */
export function xmlEscape(value: string): string {
  return value.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;").replace(/'/g, "&apos;");
}

/** Match an AWS JSON error code without treating other client errors as absence. */
export function errorIs(response: HttpResponse, ...codes: string[]): boolean {
  const body = response.json as { __type?: unknown; code?: unknown; Code?: unknown } | null;
  const value = body?.__type ?? body?.code ?? body?.Code;
  if (typeof value !== "string")
    return codes.includes(xmlValue(response.text, "Code") ?? "");
  return codes.includes(value.split("#").pop() ?? value);
}

/** Reject unsuccessful responses without including potentially sensitive response bodies. */
export function requireOk(response: HttpResponse): void {
  if (!response.ok)
    throw new Error(`AWS endpoint request failed (${response.status})`);
}
