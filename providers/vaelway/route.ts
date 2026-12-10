import { declare } from "./client.ts";
import type { NamedProps, ResourceOptions } from "./client.ts";

/** Service-forwarding HttpRouteConfig subset; auth/static actions are not supported. */
export interface RouteConfig {
  service: string;
  hosts?: string[];
  paths?: string[];
  methods?: string[];
  priority?: number;
  websocket?: boolean;
}
export type RouteProps = NamedProps<RouteConfig>;

/** Own a forwarding route; dependsOn must include its service for safe destroy order. */
export function route(
  fqn: string,
  props: RouteProps,
  options: ResourceOptions = {},
) {
  return declare(
    fqn,
    props,
    "route",
    "routes",
    {
      service: "",
      hosts: [""],
      paths: [""],
      methods: [""],
      priority: 0,
      websocket: true,
    },
    options,
    (config) => {
      if (
        !config.service || !Number.isInteger(config.priority) ||
        config.priority! < -2147483648 || config.priority! > 2147483647
      ) {
        throw new Error(
          "VAELWAY_CONFIG: route requires a service and an int32 priority",
        );
      }
    },
  );
}
