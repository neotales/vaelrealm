import { realm } from "vael:realm";
import { docker } from "vael:realm/docker";

export interface NetworkProps { host?: string; name: string; driver?: string; labels?: Record<string, string> }

/** Declare a Docker network. Name and driver changes require replacement. */
export function network(fqn: string, props: NetworkProps) {
  return realm.resource<NetworkProps, { id: string }>(fqn, {
    type: "docker.network", inputs: props, replaceOnChange: ["name", "driver"],
    async create({ inputs }) {
      const result = await docker.createNetwork(inputs);
      return { outputs: { id: result.id } };
    },
    async read({ inputs, state }) {
      const networks = await docker.listNetworks({ host: inputs.host });
      const found = networks.find((n) => state ? n.Id === state.id || n.ID === state.id : n.Name === inputs.name);
      return found ? { exists: true, outputs: { id: String(found.Id ?? found.ID) } } : { exists: false };
    },
    async delete({ inputs, state }) {
      if (state) await docker.removeNetwork(state.id, { host: inputs.host });
    },
  });
}
