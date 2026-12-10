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
      // The daemon reports lowercase `id` and `name`; older payloads used
      // `Id`/`ID`, so accept all three while the state ID leads the match.
      const found = networks.find((n) => {
        const id = String(n.id ?? n.Id ?? n.ID ?? "");
        if (state)
          return id === state.id;
        return n.name === inputs.name || n.Name === inputs.name;
      });
      return found ? { exists: true, outputs: { id: String(found.id ?? found.Id ?? found.ID) } } : { exists: false };
    },
    async delete({ inputs, state }) {
      if (state)
        await docker.removeNetwork(state.id, { host: inputs.host });
    },
  });
}
