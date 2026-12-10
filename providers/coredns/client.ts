import type { SecretRef } from "vael:realm";
import { http } from "vael:realm/http";
/** etcd v2-compatible HTTP JSON endpoint. Modern CoreDNS requires a bridge to the v3 keyspace. */
export interface CoreDnsAuth {
  baseUrl: string;
  token?: SecretRef;
}
/** Read/write one key through the documented etcd v2 wire protocol. */
export async function request(
  p: CoreDnsAuth,
  key: string,
  method = "GET",
  value?: unknown,
) {
  const path = key.split("/").map(encodeURIComponent).join("/");
  const r = await http.request({
    url: `${p.baseUrl.replace(/\/$/, "")}/v2/keys${path}`,
    method,
    auth: p.token ? { type: "bearer", token: p.token } : undefined,
    headers: value === undefined
      ? {}
      : { "Content-Type": "application/x-www-form-urlencoded" },
    body: value === undefined
      ? undefined
      : `value=${encodeURIComponent(JSON.stringify(value))}`,
  });
  if (
    !r.ok && !(r.status === 404 && (method === "GET" || method === "DELETE"))
  ) throw new Error(`COREDNS_HTTP: request failed (${r.status})`);
  return r;
}
/** Construct a SkyDNS key with reverse-order DNS labels and an optional record-set member. */
export function recordKey(name: string, member?: string): string {
  const labels = name.replace(/\.$/, "").toLowerCase().split(".");
  if (
    !labels.length ||
    labels.some((label) => !/^[a-z0-9_-]{1,63}$/.test(label)) ||
    (member !== undefined && !/^[a-zA-Z0-9_-]+$/.test(member))
  ) throw new Error("COREDNS_NAME: invalid DNS name or member");
  return `/skydns/${labels.reverse().join("/")}${
    member === undefined ? "" : `/${member}`
  }`;
}
