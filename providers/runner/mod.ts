import { localExec } from "./local.ts";
import { sshExec } from "./ssh.ts";
export { localExec, sshExec };
export type { LocalExecProps } from "./local.ts";
export type { SshExecProps } from "./ssh.ts";
export const runnerProvider = { localExec, sshExec };
