import { realm } from "vael:realm";
import type { SecretRef } from "vael:realm";
import { label, object, request, scope, text } from "./client.ts";
import type { RivetAuth } from "./client.ts";

/** Actor input is padded standard base64; use SecretRef for sensitive input. */
export interface ActorProps extends RivetAuth {
  namespace: string;
  name: string;
  key?: string;
  pool?: string;
  input?: string | SecretRef;
}
interface ActorState { actor_id: string; name: string; namespace: string; pool: string; key: string }

function stateOf(data: Record<string, unknown>): ActorState {
  if (typeof data.key !== "string")
    throw new Error("RIVET_RESPONSE: invalid actor key");
  return {
    actor_id: text(data.actor_id), name: text(data.name),
    namespace: text(data.namespace), pool: text(data.pool), key: data.key,
  };
}

/** Create an immutable actor; changes destroy/recreate it. Reads never wake sleeping actors. */
export function actor(fqn: string, props: ActorProps) {
  label(props.namespace);
  label(props.pool ?? "default");
  if (!props.name || encodeURIComponent(props.name).replace(/%[0-9A-F]{2}|./g, "x").length > 64)
    throw new Error("RIVET_INPUT: actor name must be 1 to 64 bytes");
  const inputs = { ...props, pool: props.pool ?? "default" };
  const path = (p: ActorProps, id: string) => `/actors/${encodeURIComponent(id)}${scope(p.namespace)}`;
  const create = async (p: ActorProps) => {
    const response = await request(p, `/actors${scope(p.namespace)}`, {
      method: "POST", json: { name: p.name, key: p.key, pool: p.pool, input: p.input },
    });
    return { outputs: stateOf(object(object(response.json).actor)) };
  };
  return realm.resource<ActorProps, ActorState>(fqn, {
    type: "rivet.actor", inputs, dependsOn: props.dependsOn,
    replaceOnChange: ["baseUrl", "namespace", "name", "key", "pool", "input"],
    async create({ inputs }) {
      return await create(inputs);
    },
    async update({ inputs, state }) {
      if (!state)
        throw new Error("RIVET_STATE: update requires state");
      // Credential/dependency changes must not destroy an otherwise healthy actor.
      const response = await request(inputs, path(inputs, state.actor_id), { method: "GET" });
      if (response.status === 404)
        return await create(inputs);
      const data = object(object(response.json).actor);
      if (data.destroy_ts != null)
        return await create(inputs);
      if (data.name !== inputs.name || data.namespace !== inputs.namespace ||
        data.pool !== inputs.pool || data.key !== (inputs.key ?? "")) {
        await request(inputs, path(inputs, state.actor_id), { method: "DELETE" });
        return await create(inputs);
      }
      return { outputs: stateOf(data) };
    },
    async read({ inputs, state }) {
      if (!state)
        return { exists: false };
      const response = await request(inputs, path(inputs, state.actor_id), { method: "GET" });
      if (response.status === 404)
        return { exists: false };
      const data = object(object(response.json).actor);
      if (data.destroy_ts != null)
        return { exists: false };
      return { exists: true, outputs: stateOf(data) };
    },
    async delete({ inputs, state }) {
      if (state)
        await request(inputs, path(inputs, state.actor_id), { method: "DELETE" });
    },
  });
}
