import { monitor } from "./monitor.ts";
import { dashboard } from "./dashboard.ts";
export { monitor, dashboard };
export type { DatadogAuth } from "./client.ts";
export type { MonitorProps } from "./monitor.ts";
export type { DashboardProps } from "./dashboard.ts";
/** Datadog v1 monitor and dashboard resources. */
export const datadog = { monitor, dashboard };
