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
export const dockerProvider = { container, network, volume, image, stack };
