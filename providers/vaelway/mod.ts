import { service } from "./service.ts";
import { route } from "./route.ts";
import { tcpService } from "./tcp_service.ts";

export { route, service, tcpService };
export type { ResourceOptions, Upstream, VaelwayAuth } from "./client.ts";
export type { ServiceConfig, ServiceProps } from "./service.ts";
export type { RouteConfig, RouteProps } from "./route.ts";
export type { TcpServiceConfig, TcpServiceProps } from "./tcp_service.ts";

/** Experimental declarative Vaelway Admin API resources; see README for the supported subset. */
export const vaelway = { service, route, tcpService };
