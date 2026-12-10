import { container } from "./container.ts";
import { network } from "./network.ts";
import { volume } from "./volume.ts";

export { container, network, volume };
export type { ContainerProps } from "./container.ts";
export type { NetworkProps } from "./network.ts";
export type { VolumeProps } from "./volume.ts";
export const dockerProvider = { container, network, volume };
