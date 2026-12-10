import { realm } from "vael:realm";
import { label, object, request, text } from "./client.ts";
import type { RivetAuth } from "./client.ts";

export interface NamespaceProps extends RivetAuth { name: string }
interface NamespaceState { name: string; active: boolean }

function stateOf(data: Record<string, unknown>): NamespaceState {
  const status = text(data.status);
  if (!["creating", "forking", "live", "archiving", "archived", "failed"].includes(status))
    throw new Error("RIVET_RESPONSE: unknown namespace status");
  return {
    name: text(data.name),
    active: ["creating", "forking", "live"].includes(status),
  };
}

/** Manage an immutable namespace; destroy irreversibly archives it and retires its name. */
export function namespace(fqn: string, props: NamespaceProps) {
  label(props.name);
  const create = async (p: NamespaceProps) => {
    const response = await request(p, "/namespaces", { method: "POST", json: { name: p.name } });
    return { outputs: stateOf(object(object(response.json).namespace)) };
  };
  const lookup = async (p: NamespaceProps, name: string) => {
    const response = await request(p, `/namespaces?name=${encodeURIComponent(name)}`, { method: "GET" });
    // A missing namespace is an empty list, not a missing collection endpoint.
    if (response.status === 404)
      throw new Error("RIVET_RESPONSE: namespace collection unavailable");
    const namespaces = object(response.json).namespaces;
    if (!Array.isArray(namespaces))
      throw new Error("RIVET_RESPONSE: expected namespaces");
    const found = namespaces.map(object).find((item) => item.name === name);
    return found;
  };
  return realm.resource<NamespaceProps, NamespaceState>(fqn, {
    type: "rivet.namespace", inputs: props, dependsOn: props.dependsOn,
    replaceOnChange: ["baseUrl", "name"],
    async create({ inputs }) {
      return await create(inputs);
    },
    async update({ inputs, state }) {
      if (!state)
        throw new Error("RIVET_STATE: update requires state");
      // Credential/dependency changes must not archive a healthy namespace.
      const found = await lookup(inputs, state.name);
      if (!found)
        return await create(inputs);
      const outputs = stateOf(found);
      if (!outputs.active)
        throw new Error("RIVET_NAMESPACE_RETIRED: choose a new namespace name");
      return { outputs };
    },
    async read({ inputs, state }) {
      if (!state)
        return { exists: false };
      const found = await lookup(inputs, state.name);
      if (!found)
        return { exists: false };
      return { exists: true, outputs: stateOf(found) };
    },
    async delete({ inputs, state }) {
      if (state)
        await request(inputs, `/namespaces/${encodeURIComponent(state.name)}/archive`, { method: "POST" });
    },
  });
}
