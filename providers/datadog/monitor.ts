import { declare } from "./client.ts";
import type { DatadogAuth } from "./client.ts";

/** Query, message, tags and options must not contain credentials. */
export interface MonitorProps extends DatadogAuth { name: string; type: string; query: string; message?: string; tags?: string[]; options?: Record<string, unknown> }
/** Manage a monitor. Only name/type/query/message/tags are observed for drift. */
export function monitor(fqn: string, props: MonitorProps) {
  return declare(fqn, props, {
    kind: "monitor", collection: "/monitor", replace: ["type"],
    body: (p) => ({ name: p.name, type: p.type, query: p.query, message: p.message, tags: p.tags, options: p.options }),
    observe: (data) => ({ name: data.name as string, type: data.type as string, query: data.query as string, message: data.message as string, tags: data.tags as string[] }),
  });
}
