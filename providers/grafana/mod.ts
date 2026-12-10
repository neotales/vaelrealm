import { folder } from "./folder.ts";
import { dashboard } from "./dashboard.ts";
import { datasource } from "./datasource.ts";
export { folder, dashboard, datasource };
export type { GrafanaAuth } from "./client.ts";
export type { FolderProps } from "./folder.ts";
export type { DashboardProps } from "./dashboard.ts";
export type { DatasourceProps } from "./datasource.ts";
/** Legacy Grafana HTTP API resource declarations. */
export const grafana = { folder, dashboard, datasource };
