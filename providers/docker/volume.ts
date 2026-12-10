import { realm } from "vael:realm";
import { docker } from "vael:realm/docker";

export type VolumeProps = Parameters<typeof docker.createVolume>[0] & {
  dependsOn?: string[];
};

/** Own a volume. Replacement destroys its data; back it up before changing config. */
export function volume(fqn: string, props: VolumeProps) {
  return realm.resource<VolumeProps, { name: string }>(fqn, {
    type: "docker.volume",
    inputs: props,
    dependsOn: props.dependsOn,
    replaceOnChange: ["host", "name", "driver", "labels", "driverOpts"],
    async create({ inputs }) {
      const result = await docker.createVolume(inputs);
      return { outputs: { name: result.name } };
    },
    async read({ inputs, state }) {
      const name = state?.name ?? inputs.name;
      const found = await docker.inspectVolume(name, { host: inputs.host });
      return found ? { exists: true, outputs: { name } } : { exists: false };
    },
    async delete({ inputs, state }) {
      if (state && await docker.inspectVolume(state.name, { host: inputs.host }))
        await docker.removeVolume(state.name, { host: inputs.host });
    },
  });
}
