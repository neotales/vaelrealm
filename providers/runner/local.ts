import { realm } from "vael:realm";
import type { DriftPolicy } from "vael:realm";
import { runner } from "vael:realm/runner";
import type { LocalRunOptions, RunResult } from "vael:realm/runner";

export interface LocalExecProps {
  createCmd: LocalRunOptions;
  readCmd?: LocalRunOptions;
  updateCmd?: LocalRunOptions;
  deleteCmd?: LocalRunOptions;
  triggers?: Record<string, unknown>;
  driftPolicy?: DriftPolicy;
}

/** Nonzero mutations fail without persisting success. No shell is added. */
export function checked(result: RunResult): RunResult {
  if (result.exitCode !== 0)
    throw new Error(`Runner command failed (exit ${result.exitCode})`);
  return result;
}

/**
 * A read command's stdout/stderr is the observation fingerprint; exit 1 means
 * absent, other failures abort planning. Reads must be genuinely read-only.
 * Without readCmd, no remote drift is observable. Missing updateCmd reruns create.
 */
export function localExec(fqn: string, props: LocalExecProps) {
  return realm.resource<LocalExecProps, RunResult>(fqn, {
    type: "runner.localExec", inputs: props, driftPolicy: props.driftPolicy,
    async create({ inputs }) {
      const result = checked(await runner.local({ ...inputs.createCmd, readOnly: false }));
      return { outputs: inputs.readCmd ? checked(await runner.local({ ...inputs.readCmd, readOnly: true })) : result };
    },
    async read({ inputs }) {
      if (!inputs.readCmd)
        return { exists: true, unchanged: true };
      const result = await runner.local({ ...inputs.readCmd, readOnly: true });
      if (result.exitCode === 1)
        return { exists: false };
      return { exists: true, outputs: checked(result) };
    },
    async update({ inputs }) {
      const result = checked(await runner.local({ ...(inputs.updateCmd ?? inputs.createCmd), readOnly: false }));
      return { outputs: inputs.readCmd ? checked(await runner.local({ ...inputs.readCmd, readOnly: true })) : result };
    },
    async delete({ inputs }) {
      if (inputs.deleteCmd)
        checked(await runner.local({ ...inputs.deleteCmd, readOnly: false }));
    },
  });
}
