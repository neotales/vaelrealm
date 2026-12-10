import { realm } from "vael:realm";
import type { DriftPolicy, SecretRef } from "vael:realm";
import { docker } from "vael:realm/docker";

export interface ContainerProps {
  host?: string; name: string; image: string; cmd?: string[];
  env?: Record<string, string | SecretRef>; labels?: Record<string, string>;
  ports?: Record<string, number>; network?: string;
  mounts?: Array<{ source: string; target: string; readOnly?: boolean }>;
  dependsOn?: string[];
  driftPolicy?: DriftPolicy;
}

/** Declare a running Docker container. */
export function container(fqn: string, props: ContainerProps) {
  return realm.resource<ContainerProps, { id: string; running: boolean }>(fqn, {
    type: "docker.container", inputs: props,
    dependsOn: props.dependsOn,
    replaceOnChange: ["host", "name", "image", "cmd", "ports", "network", "env", "labels", "mounts", "dependsOn", "driftPolicy"],
    driftPolicy: props.driftPolicy,
    async create({ inputs }) {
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
      return { exists: true, outputs: { id: String(found.Id ?? found.ID ?? state?.id ?? inputs.name), running: status?.Running === true } };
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
