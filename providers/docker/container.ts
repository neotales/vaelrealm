import { realm } from "vael:realm";
import type { DriftPolicy } from "vael:realm";
import { docker } from "vael:realm/docker";

export type ContainerProps = Parameters<typeof docker.createContainer>[0] & {
  dependsOn?: string[];
  driftPolicy?: DriftPolicy;
};

/** Own a running container. All Engine create-only settings replace delete-first. */
export function container(fqn: string, props: ContainerProps) {
  return realm.resource<ContainerProps, { id: string; running: boolean }>(fqn, {
    type: "docker.container",
    inputs: props,
    dependsOn: props.dependsOn,
    replaceOnChange: [
      "host", "name", "image", "cmd", "entrypoint", "workingDir", "user",
      "hostname", "env", "labels", "ports", "mounts", "network", "restartPolicy",
    ],
    driftPolicy: props.driftPolicy,
    async create({ inputs }) {
      if (!await docker.inspectImage(inputs.image, { host: inputs.host }))
        await docker.pullImage(inputs.image, { host: inputs.host });
      const { id } = await docker.createContainer(inputs);
      await docker.startContainer(id, { host: inputs.host });
      return { outputs: { id, running: true } };
    },
    async read({ inputs, state }) {
      const found = await docker.inspectContainer(state?.id ?? inputs.name, { host: inputs.host });
      if (!found)
        return { exists: false };
      const status = found.State as Record<string, unknown> | undefined;
      return {
        exists: true,
        outputs: { id: String(found.Id ?? found.ID), running: status?.Running === true },
      };
    },
    async update({ inputs, state }) {
      if (!state)
        throw new Error("Container reconciliation requires prior state");
      await docker.startContainer(state.id, { host: inputs.host });
      return { outputs: { id: state.id, running: true } };
    },
    async delete({ inputs, state }) {
      if (!state)
        return;
      const found = await docker.inspectContainer(state.id, { host: inputs.host });
      if (!found)
        return;
      const status = found.State as Record<string, unknown> | undefined;
      if (status?.Running === true)
        await docker.stopContainer(state.id, { host: inputs.host });
      await docker.removeContainer(state.id, { host: inputs.host });
    },
  });
}
