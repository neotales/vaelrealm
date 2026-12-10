import { qemuVm } from "./qemu.ts";
import { lxcContainer } from "./lxc.ts";
import { pool } from "./pool.ts";
export { qemuVm, lxcContainer, pool };
/**
 * Polls a Proxmox task until stopped with exitstatus OK; errors/timeouts reject.
 * @param baseUrl Proxmox API root.
 * @param auth Token ID and secret-backed credential.
 * @param node Node owning the task.
 * @param upid Task identifier returned by a mutation.
 * @param opts Poll interval in milliseconds, attempt cap and explicit TLS override.
 * @returns Completion only after the task reports success.
 * @example
 * import { waitForUpid } from "./providers/proxmox/mod.ts";
 * import type { SecretRef } from "vael:realm";
 * async function finishTask(baseUrl: string, tokenId: string, secret: SecretRef, node: string, upid: string) {
 *   await waitForUpid(baseUrl, { tokenId, secret }, node, upid);
 * }
 */
export { waitForUpid } from "./client.ts";
/**
 * Proxmox resource declarations with API-token authentication.
 * Prefer verified TLS; insecureSkipVerify is only for explicitly trusted development.
 * @example
 * import { vault } from "vael:realm/vault";
 * import { proxmox } from "./providers/proxmox/mod.ts";
 * const pool = proxmox.pool("demo.pool", {
 *   baseUrl: "https://127.0.0.1:8006/api2/json", tokenId: "demo@pve!realm",
 *   secret: vault.fromEnv("PROXMOX_TOKEN_SECRET"), name: "demo",
 * });
 */
export const proxmox = {
  /**
   * Owns a QEMU virtual machine.
   * @param fqn Unique realm resource identity.
   * @param props API credentials, node, VM identity and configuration.
   * @returns A VM resource handle.
   */
  qemuVm,
  /**
   * Owns an LXC container.
   * @param fqn Unique realm resource identity.
   * @param props API credentials, node, container identity and configuration.
   * @returns A container resource handle.
   */
  lxcContainer,
  /**
   * Owns a resource pool and its comment.
   * @param fqn Unique realm resource identity.
   * @param props API credentials, pool name and optional comment.
   * @returns A pool handle; renaming replaces it.
   */
  pool,
};
