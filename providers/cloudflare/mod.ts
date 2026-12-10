import { dnsRecord } from "./dns.ts";
import { kvNamespace } from "./kv.ts";
import { r2Bucket } from "./r2.ts";
import { workerScript } from "./worker.ts";
import { d1Database } from "./d1.ts";
import { workerdEmulator } from "./workerd.ts";
export { dnsRecord, kvNamespace, r2Bucket, workerScript, d1Database, workerdEmulator };
export type { WorkerScriptProps } from "./worker.ts";
export type { D1DatabaseProps } from "./d1.ts";
export type { WorkerdEmulatorProps } from "./workerd.ts";
/**
 * Cloudflare resource declarations plus a local workerd runtime wrapper.
 * API resources require an appropriately scoped token; workerd uses Docker instead.
 * @example
 * import { vault } from "vael:realm/vault";
 * import { cloudflare } from "./providers/cloudflare/mod.ts";
 * const record = cloudflare.dnsRecord("demo.dns", {
 *   token: vault.fromEnv("CLOUDFLARE_API_TOKEN"), zoneId: "example-zone-id",
 *   name: "app.example.com", type: "A", content: "192.0.2.1",
 * });
 */
export const cloudflare = {
  /**
   * Owns a DNS record with conditional and bounded batch reads.
   * @param fqn Unique realm resource identity.
   * @param props Token, zone, name, type, content and optional TTL/proxy settings.
   * @returns A record handle; batch pagination fails beyond documented limits.
   */
  dnsRecord,
  /**
   * Owns a KV namespace, not individual entries.
   * @param fqn Unique realm resource identity.
   * @param props Token, account ID and namespace title.
   * @returns A namespace handle.
   */
  kvNamespace,
  /**
   * Owns an R2 bucket.
   * @param fqn Unique realm resource identity.
   * @param props Token, account ID and bucket name.
   * @returns A bucket handle.
   */
  r2Bucket,
  /**
   * Owns a legacy service-worker script, not ES-module Workers or bindings.
   * @param fqn Unique realm resource identity.
   * @param props Token, accountId, scriptName and trusted script source.
   * @returns A script handle; source is persisted in inputs, so never embed secrets.
   */
  workerScript,
  /**
   * Owns D1 database existence, not schema migrations or queries.
   * @param fqn Unique realm resource identity.
   * @param props Token, account ID and database name.
   * @returns A database handle; destroy deletes database contents.
   */
  d1Database,
  /**
   * Owns a Docker workerd runtime, not a Cloudflare control-plane emulator.
   * @param fqn Unique realm resource identity.
   * @param props Pinned image, daemon-readable configPath, name and readiness options.
   * @returns A runtime handle; mounted config content edits are not tracked.
   */
  workerdEmulator,
};
