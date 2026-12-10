import { realm } from "vael:realm";
import type { DriftPolicy } from "vael:realm";
import { runner } from "vael:realm/runner";
import type { SshRunOptions, RunResult } from "vael:realm/runner";
import { checked } from "./local.ts";

export interface SshExecProps extends Omit<SshRunOptions, "cmd" | "readOnly"> {
  createCmd: string;
  readCmd?: string;
  updateCmd?: string;
  deleteCmd?: string;
  triggers?: Record<string, unknown>;
  driftPolicy?: DriftPolicy;
}

/** Commands use the SSH server's shell. Read/failure semantics match localExec. */
export function sshExec(fqn: string, props: SshExecProps) {
  function options(inputs: SshExecProps, cmd: string, readOnly: boolean): SshRunOptions {
    const { createCmd: _create, readCmd: _read, updateCmd: _update, deleteCmd: _delete, triggers: _triggers, driftPolicy: _drift, ...connection } = inputs;
    return { ...connection, cmd, readOnly };
  }
  return realm.resource<SshExecProps, RunResult>(fqn, {
    type: "runner.sshExec", inputs: props, driftPolicy: props.driftPolicy,
    async create({ inputs }) {
      const result = checked(await runner.ssh(options(inputs, inputs.createCmd, false)));
      return { outputs: inputs.readCmd ? checked(await runner.ssh(options(inputs, inputs.readCmd, true))) : result };
    },
    async read({ inputs }) {
      if (!inputs.readCmd)
        return { exists: true, unchanged: true };
      const result = await runner.ssh(options(inputs, inputs.readCmd, true));
      if (result.exitCode === 1)
        return { exists: false };
      return { exists: true, outputs: checked(result) };
    },
    async update({ inputs }) {
      const result = checked(await runner.ssh(options(inputs, inputs.updateCmd ?? inputs.createCmd, false)));
      return { outputs: inputs.readCmd ? checked(await runner.ssh(options(inputs, inputs.readCmd, true))) : result };
    },
    async delete({ inputs }) {
      if (inputs.deleteCmd)
        checked(await runner.ssh(options(inputs, inputs.deleteCmd, false)));
    },
  });
}
