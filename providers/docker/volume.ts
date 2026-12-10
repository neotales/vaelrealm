import { realm } from "vael:realm";
import { docker } from "vael:realm/docker";

export interface VolumeProps { host?: string; name: string; driver?: string; labels?: Record<string, string> }

/** Declare a Docker volume. Name and driver changes require replacement. */
export function volume(fqn: string, props: VolumeProps) {
  return realm.resource<VolumeProps, { name: string }>(fqn, {
    type: "docker.volume", inputs: props, replaceOnChange: ["name", "driver"],
    async create({ inputs }) { await docker.createVolume(inputs); return { outputs: { name: inputs.name } }; },
    async read({ inputs }) {
      const found = await docker.inspectVolume(inputs.name, { host: inputs.host });
      return found ? { exists: true, outputs: { name: inputs.name } } : { exists: false };
    },
    async delete({ inputs, state }) {
      if (state)
        await docker.removeVolume(state.name, { host: inputs.host });
    },
  });
}
