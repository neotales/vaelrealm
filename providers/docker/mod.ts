import { container } from "./container.ts";
import { network } from "./network.ts";
import { volume } from "./volume.ts";
import { image } from "./image.ts";
import { stack } from "./stack.ts";

export { container, network, volume, image, stack };
export type { ContainerProps } from "./container.ts";
export type { NetworkProps } from "./network.ts";
export type { VolumeProps } from "./volume.ts";
export type { ImageProps } from "./image.ts";
export type { StackProps } from "./stack.ts";
/**
 * Docker desired-state factories using the host daemon or an explicit host.
 * Calls register resources; lifecycle callbacks own creation and reverse teardown.
 * @example
 * import { dockerProvider } from "./providers/docker/mod.ts";
 * const worker = dockerProvider.container("demo.worker", {
 *   name: "demo-worker", image: "alpine:3.21", cmd: ["sleep", "3600"],
 * });
 */
export const dockerProvider = {
  /**
   * Owns a running container; create-only changes replace delete-first.
   * @param fqn Unique realm resource identity.
   * @param props Container settings; use secret handles in sensitive env entries.
   * @returns A handle with id/running outputs; does not wait for application readiness.
   */
  container,
  /**
   * Owns a network; configuration changes replace it.
   * @param fqn Unique realm resource identity.
   * @param props Name, driver, isolation settings and optional daemon host.
   * @returns A handle with the network ID.
   */
  network,
  /**
   * Owns a named volume; replacement/destroy deletes its data.
   * @param fqn Unique realm resource identity.
   * @param props Name, driver, options and optional daemon host.
   * @returns A handle with the volume name.
   */
  volume,
  /**
   * Owns a local image reference, not every tag pointing to the same image.
   * @param fqn Unique realm resource identity.
   * @param props Image reference, optional platform, daemon host and dependencies.
   * @returns A handle with image ID, digest and tag metadata.
   */
  image,
  /**
   * Wires network, volumes, images and services with ordered dependencies.
   * @param fqn Identity prefix for generated child resources.
   * @param props Stack name and child specifications; service dependencies order, not readiness.
   * @returns Grouped network/volumes/images/services handles, not a single resource handle.
   */
  stack,
};
