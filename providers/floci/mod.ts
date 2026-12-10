import { realm } from "vael:realm";
import type { SecretRef } from "vael:realm";
import { docker } from "vael:realm/docker";
import { http } from "vael:realm/http";
import { setTimeout as delay } from "node:timers";
import { URL } from "node:url";

export interface FlociProps {
  name: string;
  /** Fully qualified, pinned image, including a version tag or digest. */
  image: string;
  /** Endpoint reachable by the realm host, including the published port. */
  endpoint: string;
  host?: string;
  env?: Record<string, string | SecretRef>;
  readinessPath?: string;
  readinessAttempts?: number;
  readinessIntervalMs?: number;
}
interface FlociState { id: string; endpoint: string; running: boolean }

async function ready(p: FlociProps) {
  const attempts = p.readinessAttempts ?? 60;
  for (let i = 0; i < attempts; i++) {
    try {
      const response = await http.get(`${p.endpoint.replace(/\/$/, "")}${p.readinessPath ?? "/"}`);
      if (response.ok)
        return;
    } catch { /* The service may not be listening yet. */ }
    if (i + 1 < attempts)
      await new Promise<void>((resolve) => delay(() => resolve(), p.readinessIntervalMs ?? 1000));
  }
  throw new Error("Floci readiness timed out");
}

function declare(fqn: string, p: FlociProps, imageName: string, port: number) {
  if (!(p.image.startsWith(`${imageName}:`) && !p.image.endsWith(":latest")) && !p.image.startsWith(`${imageName}@sha256:`))
    throw new Error("Floci requires a pinned image");
  const endpoint = new URL(p.endpoint);
  const hostPort = Number(endpoint.port);
  if (!Number.isInteger(hostPort) || hostPort < 1 || hostPort > 65535)
    throw new Error("Floci endpoint must specify a published port");
  return realm.resource<FlociProps, FlociState>(fqn, {
    type: `floci.${imageName.split("/")[1]}`, inputs: p,
    replaceOnChange: ["name", "image", "endpoint", "host", "env"],
    async create({ inputs }) {
      await docker.pullImage(inputs.image, { host: inputs.host });
      const { id } = await docker.createContainer({ host: inputs.host, name: inputs.name, image: inputs.image, env: inputs.env, ports: { [`${port}/tcp`]: hostPort } });
      await docker.startContainer(id, { host: inputs.host });
      await ready(inputs);
      return { outputs: { id, endpoint: inputs.endpoint, running: true } };
    },
    async read({ inputs, state }) {
      if (!state)
        return { exists: false };
      const c = await docker.inspectContainer(state.id, { host: inputs.host });
      if (!c)
        return { exists: false };
      const running = (c.State as Record<string, unknown> | undefined)?.Running === true;
      return { exists: true, outputs: { id: state.id, endpoint: inputs.endpoint, running } };
    },
    async delete({ inputs, state }) {
      if (!state)
        return;
      const c = await docker.inspectContainer(state.id, { host: inputs.host });
      if (!c)
        return;
      if ((c.State as Record<string, unknown> | undefined)?.Running === true)
        await docker.stopContainer(state.id, { host: inputs.host });
      await docker.removeContainer(state.id, { host: inputs.host });
    },
  });
}

/** Declare a pinned Floci AWS emulator. */
export function aws(fqn: string, props: FlociProps) { return declare(fqn, props, "floci/floci", 4566); }
/** Declare a pinned Floci Azure emulator. */
export function azure(fqn: string, props: FlociProps) { return declare(fqn, props, "floci/floci-az", 4577); }
/** Declare a pinned Floci GCP emulator. */
export function gcp(fqn: string, props: FlociProps) { return declare(fqn, props, "floci/floci-gcp", 4588); }
export const floci = { aws, azure, gcp };
