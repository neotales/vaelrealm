import type { SecretRef } from "vael:realm";
import { http } from "vael:realm/http";
import type { HttpRequestOptions } from "vael:realm/http";
import { setTimeout as delay } from "node:timers";

export interface ProxmoxAuth { baseUrl: string; tokenId: string; secret: string | SecretRef; insecureSkipVerify?: boolean }
export interface PollOptions { insecureSkipVerify?: boolean; intervalMs?: number; maxAttempts?: number }
const encode = encodeURIComponent;

/** Send a Proxmox API request using API-token authentication. */
export async function request(config: ProxmoxAuth, path: string, opts: HttpRequestOptions = {}) {
  const response = await http.request({ ...opts, url: `${config.baseUrl.replace(/\/$/, "")}${path}`, insecureSkipVerify: config.insecureSkipVerify, auth: { type: "pveApiToken", tokenId: config.tokenId, secret: config.secret } });
  if (!response.ok && response.status !== 404)
    throw new Error(`Proxmox API request failed (${response.status})`);
  if (response.status === 404 && opts.method && opts.method !== "GET" && opts.method !== "DELETE")
    throw new Error("Proxmox API request failed (404)");
  return response;
}
/** Extract the Proxmox API data envelope. */
export function data<T>(json: unknown): T { return (json as { data: T }).data; }

/** Poll an asynchronous task until it succeeds or fails. */
export async function waitForUpid(baseUrl: string, auth: { tokenId: string; secret: string | SecretRef }, node: string, upid: string, opts: PollOptions = {}) {
  const config = { baseUrl, ...auth, insecureSkipVerify: opts.insecureSkipVerify };
  const attempts = opts.maxAttempts ?? 120;
  for (let i = 0; i < attempts; i++) {
    const response = await request(config, `/nodes/${encode(node)}/tasks/${encode(upid)}/status`);
    if (response.status === 404)
      throw new Error("Proxmox task not found");
    const task = data<{ status: string; exitstatus?: string }>(response.json);
    if (task.status === "stopped") {
      if (task.exitstatus !== "OK")
        throw new Error("Proxmox task failed");
      return;
    }
    if (i + 1 < attempts)
      await new Promise<void>((resolve) => delay(() => resolve(), opts.intervalMs ?? 1000));
  }
  throw new Error("Proxmox task timed out");
}

/** Wait when an API response contains an asynchronous task ID. */
export async function wait(config: ProxmoxAuth, node: string, json: unknown) {
  const upid = data<unknown>(json);
  if (typeof upid === "string" && upid.startsWith("UPID:"))
    await waitForUpid(config.baseUrl, config, node, upid, { insecureSkipVerify: config.insecureSkipVerify });
}
