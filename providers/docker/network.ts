import { realm } from "vael:realm";
import { docker } from "vael:realm/docker";

export type NetworkProps = Parameters<typeof docker.createNetwork>[0] & {
  dependsOn?: string[];
};

/** Own a network. Docker cannot update driver options or labels in place. */
export function network(fqn: string, props: NetworkProps) {
  return realm.resource<NetworkProps, { id: string }>(fqn, {
    type: "docker.network",
    inputs: props,
    dependsOn: props.dependsOn,
    replaceOnChange: ["host", "name", "driver", "internal", "labels", "options"],
    async create({ inputs }) {
      const result = await docker.createNetwork(inputs);
      return { outputs: { id: result.id } };
    },
    async read({ inputs, state }) {
      const found = await docker.inspectNetwork(state?.id ?? inputs.name, { host: inputs.host });
      if (!found)
        return { exists: false };
      // The native typed inspection nests stable fields under `network`.
      const summary = found.network as Record<string, unknown>;
      return { exists: true, outputs: { id: String(summary.id) } };
    },
    async delete({ inputs, state }) {
      if (state && await docker.inspectNetwork(state.id, { host: inputs.host }))
        await docker.removeNetwork(state.id, { host: inputs.host });
    },
  });
}
