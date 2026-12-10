import { localExec } from "./local.ts";
import { sshExec } from "./ssh.ts";
export { localExec, sshExec };
export type { LocalExecProps } from "./local.ts";
export type { SshExecProps } from "./ssh.ts";
/**
 * Command-backed provisioners; read commands fingerprint stdout/stderr for drift.
 * Mutations must exit zero; read exit 1 means absent and other failures abort.
 * Without deleteCmd, destroy forgets state without reversing effects.
 * @example
 * import { runnerProvider } from "./providers/runner/mod.ts";
 * const config = runnerProvider.localExec("demo.config", {
 *   createCmd: { cmd: "sh", args: ["-c", "printf desired > config.txt"] },
 *   readCmd: { cmd: "cat", args: ["config.txt"] },
 *   deleteCmd: { cmd: "rm", args: ["-f", "config.txt"] },
 *   triggers: { revision: "1" },
 * });
 */
export const runnerProvider = {
  /**
   * Declares local process effects; no shell is added automatically.
   * @param fqn Unique realm resource identity.
   * @param props Lifecycle commands and triggers; missing updateCmd reruns createCmd, so make it idempotent.
   * @returns A handle with process-result outputs; no readCmd means no external drift detection.
   */
  localExec,
  /**
   * Declares remote shell effects over SSH; trust verification is required by default.
   * @param fqn Unique realm resource identity.
   * @param props Connection, secret-backed auth, knownHosts document, lifecycle commands and triggers.
   * @returns A command resource handle; timeout may leave remote work running.
   */
  sshExec,
};
