import { realm } from "vael:realm";
import type { SecretRef } from "vael:realm";
import { docker } from "vael:realm/docker";
import { http } from "vael:realm/http";
import { setTimeout as delay } from "node:timers";
import { URL } from "node:url";

/** Emulator container configuration; the engine owns the container's lifecycle. */
export interface FlociProps {
  /** Docker container name, distinct from the realm resource identity. */
  name: string;
  /** Fully qualified, pinned image, including a version tag or digest. */
  image: string;
  /** Endpoint reachable by the realm host, including the published port. */
  endpoint: string;
  /** Optional Docker daemon host; endpoint must still be reachable by the realm host. */
  host?: string;
  /** Container environment; sensitive entries must use secret handles. */
  env?: Record<string, string | SecretRef>;
  /** HTTP path returning 2xx when ready; defaults to "/". */
  readinessPath?: string;
  /** Maximum readiness probes; defaults to 60. */
  readinessAttempts?: number;
  /** Delay between failed probes in milliseconds; defaults to 1000. */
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

/**
 * Declares a pinned AWS emulator, publishing container port 4566.
 * @param fqn Unique realm resource identity.
 * @param props Pinned floci/floci image, container name and endpoint with an explicit port.
 * @returns A handle with id, endpoint and running outputs after readiness.
 * @example
 * import { floci } from "./providers/floci/mod.ts";
 * function declareAws(image: string) {
 *   return floci.aws("demo.aws", { name: "demo-aws", image, endpoint: "http://127.0.0.1:4566" });
 * }
 */
export function aws(fqn: string, props: FlociProps) { return declare(fqn, props, "floci/floci", 4566); }
/**
 * Declares a pinned Azure emulator, publishing container port 4577.
 * @param fqn Unique realm resource identity.
 * @param props Pinned floci/floci-az image, container name and explicit-port endpoint.
 * @returns A handle with id, endpoint and running outputs after readiness.
 * @example
 * import { floci } from "./providers/floci/mod.ts";
 * const emulator = floci.azure("demo.azure", {
 *   name: "demo-azure", image: "floci/floci-az:0.17.0", endpoint: "http://127.0.0.1:4577",
 * });
 */
export function azure(fqn: string, props: FlociProps) { return declare(fqn, props, "floci/floci-az", 4577); }
/**
 * Declares a pinned GCP emulator, publishing container port 4588.
 * @param fqn Unique realm resource identity.
 * @param props Pinned floci/floci-gcp image, container name and explicit-port endpoint.
 * @returns A handle with id, endpoint and running outputs after readiness.
 * @example
 * import { floci } from "./providers/floci/mod.ts";
 * const emulator = floci.gcp("demo.gcp", {
 *   name: "demo-gcp", image: "floci/floci-gcp:0.13.0", endpoint: "http://127.0.0.1:4588",
 * });
 */
export function gcp(fqn: string, props: FlociProps) { return declare(fqn, props, "floci/floci-gcp", 4588); }
/** Pinned emulator factories; mutable "latest" tags are rejected. Destroy stops/removes the container. */
export const floci = { aws, azure, gcp };
