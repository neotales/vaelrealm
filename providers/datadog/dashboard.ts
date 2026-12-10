import { declare } from "./client.ts";
import type { DatadogAuth } from "./client.ts";

/** Widget definitions and description must contain no credentials. */
export interface DashboardProps extends DatadogAuth { title: string; layout_type: "ordered" | "free"; widgets: Record<string, unknown>[]; description?: string }
/** Manage a dashboard; drift observation excludes widget definitions. */
export function dashboard(fqn: string, props: DashboardProps) {
  return declare(fqn, props, {
    kind: "dashboard", collection: "/dashboard", replace: ["layout_type"],
    body: (p) => ({ title: p.title, layout_type: p.layout_type, widgets: p.widgets, description: p.description }),
    observe: (data) => ({ title: data.title as string, layout_type: data.layout_type as DashboardProps["layout_type"], description: data.description as string ?? "" }),
  });
}
