import { declare, upstreamSchema } from "./client.ts";
import type { NamedProps, ResourceOptions, Upstream } from "./client.ts";

/** Basic TcpServiceConfig subset; the named listener must already exist. */
export interface TcpServiceConfig {
  listener: string;
  mode?: "tcp" | "raw_tls" | "redis" | "sni_passthrough" | "postgres" | "mysql";
  sni?: string[];
  lb?: "round_robin" | "weighted" | "least_conn" | "ip_hash";
  upstreams: Upstream[];
  require_tls?: boolean;
}
export type TcpServiceProps = NamedProps<TcpServiceConfig>;

/** Own a TCP service via PUT; listener and mode changes are in-place updates. */
export function tcpService(
  fqn: string,
  props: TcpServiceProps,
  options: ResourceOptions = {},
) {
  return declare(
    fqn,
    props,
    "tcpService",
    "tcp-services",
    {
      listener: "",
      mode: "tcp",
      sni: [""],
      lb: "round_robin",
      upstreams: upstreamSchema,
      require_tls: true,
    },
    options,
    (config) => {
      if (
        !config.listener ||
        !["tcp", "raw_tls", "redis", "sni_passthrough", "postgres", "mysql"]
          .includes(config.mode!) ||
        !["round_robin", "weighted", "least_conn", "ip_hash"].includes(
          config.lb!,
        )
      ) {
        throw new Error(
          "VAELWAY_CONFIG: invalid TCP listener, mode or balancing algorithm",
        );
      }
    },
  );
}
