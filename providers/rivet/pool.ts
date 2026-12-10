import { realm } from "vael:realm";
import { label, object, request, scope, text } from "./client.ts";
import type { RivetAuth } from "./client.ts";

/** Pool tuning in seconds. Opaque metadata is intentionally unsupported. */
export interface PoolProps extends RivetAuth {
  namespace: string;
  name: string;
  drain_on_version_upgrade?: boolean;
  actor_eviction_delay?: number;
  actor_eviction_period?: number;
  actor_eviction_rate?: number;
}
interface PoolState {
  name: string;
  drain_on_version_upgrade: boolean;
  actor_eviction_delay: number;
  actor_eviction_period: number;
  actor_eviction_rate: number;
}

function stateOf(data: Record<string, unknown>): PoolState {
  if (typeof data.drain_on_version_upgrade !== "boolean" ||
    ![data.actor_eviction_delay, data.actor_eviction_period, data.actor_eviction_rate].every((v) => typeof v === "number" && Number.isFinite(v)))
    throw new Error("RIVET_RESPONSE: invalid pool tuning");
  return {
    name: text(data.name),
    drain_on_version_upgrade: data.drain_on_version_upgrade,
    actor_eviction_delay: data.actor_eviction_delay as number,
    actor_eviction_period: data.actor_eviction_period as number,
    actor_eviction_rate: data.actor_eviction_rate as number,
  };
}

/** Upsert a pool; destroy fails while nodes remain connected. Outputs contain identity and public tuning. */
export function pool(fqn: string, props: PoolProps) {
  label(props.namespace);
  label(props.name);
  for (const seconds of [props.actor_eviction_delay, props.actor_eviction_period]) {
    if (seconds !== undefined && (!Number.isInteger(seconds) || seconds < 0 || seconds > 86400))
      throw new Error("RIVET_INPUT: eviction seconds out of range");
  }
  if (props.actor_eviction_rate !== undefined && (!Number.isFinite(props.actor_eviction_rate) || props.actor_eviction_rate <= 0))
    throw new Error("RIVET_INPUT: eviction rate must be finite and positive");
  const inputs = {
    ...props,
    drain_on_version_upgrade: props.drain_on_version_upgrade ?? false,
    actor_eviction_delay: props.actor_eviction_delay ?? 0,
    actor_eviction_period: props.actor_eviction_period ?? 0,
    actor_eviction_rate: props.actor_eviction_rate ?? 1,
  };
  const body = (p: PoolProps) => ({
    drain_on_version_upgrade: p.drain_on_version_upgrade,
    actor_eviction_delay: p.actor_eviction_delay,
    actor_eviction_period: p.actor_eviction_period,
    actor_eviction_rate: p.actor_eviction_rate,
  });
  const path = (p: PoolProps, name: string) => `/pools/${encodeURIComponent(name)}${scope(p.namespace)}`;
  const write = async (p: PoolProps) => {
    const response = await request(p, path(p, p.name), { method: "PUT", json: body(p) });
    return { outputs: stateOf(object(object(response.json).pool)) };
  };
  return realm.resource<PoolProps, PoolState>(fqn, {
    type: "rivet.pool", inputs, dependsOn: props.dependsOn,
    replaceOnChange: ["baseUrl", "namespace", "name"],
    async create({ inputs }) { return await write(inputs); },
    async update({ inputs }) { return await write(inputs); },
    async read({ inputs, state }) {
      if (!state)
        return { exists: false };
      const response = await request(inputs, path(inputs, state.name), { method: "GET" });
      if (response.status === 404)
        return { exists: false };
      return { exists: true, outputs: stateOf(object(object(response.json).pool)) };
    },
    async delete({ inputs, state }) {
      if (state)
        await request(inputs, path(inputs, state.name), { method: "DELETE" });
    },
  });
}
