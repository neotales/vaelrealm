import type { ResourceHandle } from "vael:realm";
import { container } from "./container.ts";
import type { ContainerProps } from "./container.ts";
import { image } from "./image.ts";
import type { ImageProps } from "./image.ts";
import { network } from "./network.ts";
import type { NetworkProps } from "./network.ts";
import { volume } from "./volume.ts";
import type { VolumeProps } from "./volume.ts";

export interface StackProps {
  name: string;
  host?: string;
  network?: Omit<NetworkProps, "host" | "name"> & { name?: string };
  volumes?: Record<string, Omit<VolumeProps, "host" | "name"> & { name?: string }>;
  images?: Record<string, Omit<ImageProps, "host">>;
  /** Image/mount source keys select stack images/volumes; other strings are external. */
  services: Record<string, Omit<ContainerProps, "host" | "name" | "network"> & { name?: string }>;
  dependsOn?: string[];
}

/**
 * Expand a compose-style stack into ordinary resources, not a hidden orchestrator.
 * Service dependsOn accepts service keys or external FQNs. Volumes depend on the
 * shared network, ensuring teardown is containers -> volumes -> network.
 */
export function stack(fqn: string, props: StackProps) {
  const serviceFqn = (key: string) => `${fqn}/services/${key}`;
  const networkName = props.network?.name ?? `${props.name}-network`;
  const sharedNetwork = network(`${fqn}/network`, {
    ...props.network,
    host: props.host,
    name: networkName,
    dependsOn: [...(props.dependsOn ?? []), ...(props.network?.dependsOn ?? [])],
  });
  const volumes: Record<string, ResourceHandle> = Object.create(null);
  const volumeNames: Record<string, string> = Object.create(null);
  for (const [key, spec] of Object.entries(props.volumes ?? {})) {
    volumeNames[key] = spec.name ?? `${props.name}-${key}`;
    volumes[key] = volume(`${fqn}/volumes/${key}`, {
      ...spec, host: props.host, name: volumeNames[key],
      dependsOn: [sharedNetwork.fqn, ...(spec.dependsOn ?? [])],
    });
  }
  const images: Record<string, ResourceHandle> = Object.create(null);
  for (const [key, spec] of Object.entries(props.images ?? {})) {
    images[key] = image(`${fqn}/images/${key}`, {
      ...spec, host: props.host,
      dependsOn: [...(props.dependsOn ?? []), ...(spec.dependsOn ?? [])],
    });
  }
  const services: Record<string, ResourceHandle> = Object.create(null);
  for (const [key, spec] of Object.entries(props.services)) {
    const dependencies = [
      sharedNetwork.fqn,
      ...(props.dependsOn ?? []),
      ...(spec.dependsOn ?? []).map((dep) => Object.hasOwn(props.services, dep) ? serviceFqn(dep) : dep),
    ];
    const mounts = spec.mounts?.map((mount) => {
      if (mount.source in volumes)
        dependencies.push(volumes[mount.source].fqn);
      return { ...mount, source: volumeNames[mount.source] ?? mount.source };
    });
    if (spec.image in images)
      dependencies.push(images[spec.image].fqn);
    services[key] = container(serviceFqn(key), {
      ...spec,
      host: props.host,
      name: spec.name ?? `${props.name}-${key}`,
      network: networkName,
      image: props.images?.[spec.image]?.image ?? spec.image,
      mounts,
      dependsOn: [...new Set(dependencies)],
    });
  }
  return { network: sharedNetwork, volumes, images, services };
}
