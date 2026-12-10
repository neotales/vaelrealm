import { realm } from "vael:realm";
import { docker } from "vael:realm/docker";
import { http } from "vael:realm/http";
import { setTimeout as delay } from "node:timers";

export interface WorkerdEmulatorProps {
  name: string;
  /** Caller-selected pinned image with a workerd entrypoint; no floating default. */
  image: string;
  /** Host config file. The Docker daemon must be able to read it. */
  configPath: string;
  /** Host port, defaults to 8787. Docker host bindings may expose it beyond loopback. */
  port?: number;
  /** Must match the socket port in the capnp config, defaults to 8080. */
  containerPort?: number;
  /** Readiness URL defaults to http://127.0.0.1:{port}/. Must be reachable by the realm host. */
  readinessUrl?: string;
  readinessAttempts?: number;
  readinessIntervalMs?: number;
  host?: string;
}
interface State { id: string; endpoint: string; running: boolean; ready: boolean }
const endpoint = (p: WorkerdEmulatorProps) => p.readinessUrl ?? `http://127.0.0.1:${p.port ?? 8787}/`;
async function probe(p: WorkerdEmulatorProps): Promise<boolean> {
  try { return (await http.get(endpoint(p), { timeoutMs: 2000, maxRetries: 0 })).ok; }
  catch { return false; }
}
async function ready(p: WorkerdEmulatorProps) {
  const attempts = p.readinessAttempts ?? 30;
  for (let i = 0; i < attempts; i++) {
    if (await probe(p))
      return;
    if (i + 1 < attempts)
      await new Promise<void>((resolve) => delay(resolve, p.readinessIntervalMs ?? 1000));
  }
  throw new Error("workerd readiness timed out");
}

/** Owns one workerd container; config changes require an explicit new configPath/image. Mounts the config read-only. */
export function workerdEmulator(fqn: string, props: WorkerdEmulatorProps) {
  if (!/(?:@sha256:[a-f0-9]{64}|:[^/:]+)$/.test(props.image) || props.image.endsWith(":latest"))
    throw new Error("workerd requires a pinned image tag or digest");
  for (const port of [props.port ?? 8787, props.containerPort ?? 8080]) {
    if (!Number.isInteger(port) || port < 1 || port > 65535)
      throw new Error("workerd ports must be integers from 1 to 65535");
  }
  if (!Number.isInteger(props.readinessAttempts ?? 30) || (props.readinessAttempts ?? 30) < 1 || (props.readinessAttempts ?? 30) > 300)
    throw new Error("workerd readinessAttempts must be from 1 to 300");
  if (!Number.isFinite(props.readinessIntervalMs ?? 1000) || (props.readinessIntervalMs ?? 1000) < 0 || (props.readinessIntervalMs ?? 1000) > 60000)
    throw new Error("Invalid workerd readiness interval");
  if (!props.configPath)
    throw new Error("workerd configPath is required");
  return realm.resource<WorkerdEmulatorProps, State>(fqn, {
    type: "cloudflare.workerdEmulator", inputs: props,
    replaceOnChange: ["host", "name", "image", "configPath", "port", "containerPort"],
    async create({ inputs }) {
      await docker.pullImage(inputs.image, { host: inputs.host });
      const { id } = await docker.createContainer({
        host: inputs.host, name: inputs.name, image: inputs.image,
        cmd: ["serve", "/config/config.capnp"],
        ports: { [`${inputs.containerPort ?? 8080}/tcp`]: inputs.port ?? 8787 },
        mounts: [{ source: inputs.configPath, target: "/config/config.capnp", readOnly: true }],
      });
      try {
        await docker.startContainer(id, { host: inputs.host });
        await ready(inputs);
      } catch (cause) {
        try { await docker.removeContainer(id, { host: inputs.host, force: true }); }
        catch { throw new Error("workerd startup failed and container cleanup failed; inspect the configured container", { cause }); }
        throw cause;
      }
      return { outputs: { id, endpoint: endpoint(inputs), running: true, ready: true } };
    },
    async read({ inputs, state }) {
      if (!state)
        return { exists: false };
      const c = await docker.inspectContainer(state.id, { host: inputs.host });
      if (!c)
        return { exists: false };
      const running = (c.State as { Running?: boolean } | undefined)?.Running === true;
      return { exists: true, outputs: { id: state.id, endpoint: endpoint(inputs), running, ready: running && await probe(inputs) } };
    },
    async update({ inputs, state }) {
      if (!state)
        throw new Error("workerd update requires state");
      await docker.startContainer(state.id, { host: inputs.host }); await ready(inputs);
      return { outputs: { id: state.id, endpoint: endpoint(inputs), running: true, ready: true } };
    },
    async delete({ inputs, state }) {
      if (!state)
        return;
      const c = await docker.inspectContainer(state.id, { host: inputs.host }); if (!c)
        return;
      if ((c.State as { Running?: boolean } | undefined)?.Running)
        await docker.stopContainer(state.id, { host: inputs.host });
      await docker.removeContainer(state.id, { host: inputs.host });
    },
  });
}
