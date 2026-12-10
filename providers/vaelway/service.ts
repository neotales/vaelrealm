import { declare, upstreamSchema } from "./client.ts";
import type { NamedProps, ResourceOptions, Upstream } from "./client.ts";

/** Basic single-pool ServiceConfig subset; advanced policies are not supported. */
export interface ServiceConfig {
  preserve_host?: boolean;
  protocol?: "http1" | "h2c" | "grpc" | "https";
  lb?: "round_robin" | "weighted" | "least_conn" | "ip_hash";
  upstreams: Upstream[];
}
export type ServiceProps = NamedProps<ServiceConfig>;

/** Own an HTTP upstream service via PUT; routes must depend on its FQN. */
export function service(
  fqn: string,
  props: ServiceProps,
  options: ResourceOptions = {},
) {
  return declare(
    fqn,
    props,
    "service",
    "services",
    {
      preserve_host: true,
      protocol: "http1",
      lb: "round_robin",
      upstreams: upstreamSchema,
    },
    options,
    (config) => {
      if (
        !["http1", "h2c", "grpc", "https"].includes(config.protocol!) ||
        !["round_robin", "weighted", "least_conn", "ip_hash"].includes(
          config.lb!,
        )
      ) {
        throw new Error(
          "VAELWAY_CONFIG: invalid service protocol or balancing algorithm",
        );
      }
    },
  );
}
