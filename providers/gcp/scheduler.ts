import { locationPath, restResource } from "./resource.ts";
import type { RestProps } from "./resource.ts";

export interface SchedulerJobProps extends RestProps {
  location: string;
  schedule: string;
  timeZone?: string;
  description?: string;
  pubsubTarget: { topicName: string; data?: string; attributes?: Record<string, string> };
}
const collection = (p: SchedulerJobProps) => `${locationPath(p)}/jobs`;
const path = (p: SchedulerJobProps) => `${collection(p)}/${encodeURIComponent(p.name)}`;
const body = (p: SchedulerJobProps) => ({ name: path(p).slice(4), schedule: p.schedule, timeZone: p.timeZone, description: p.description, pubsubTarget: p.pubsubTarget });
/** Pub/Sub scheduled job; data is base64. No HTTP targets or credentials are stored. */
export function schedulerJob(fqn: string, props: SchedulerJobProps) {
  return restResource(fqn, "schedulerJob", props, {
    service: "cloudscheduler", path, fields: ["schedule", "timeZone", "description", "pubsubTarget"], replace: ["location"],
    create: (p) => ({ path: collection(p), json: body(p) }),
    update: (p) => ({ path: `${path(p)}?updateMask=${["schedule", "timeZone", "description", "pubsubTarget"].filter((key) => p[key as keyof SchedulerJobProps] !== undefined).join(",")}`, json: body(p) }),
    normalize: (s) => ({ ...s, description: s.description ?? "", timeZone: s.timeZone ?? "UTC" }),
  });
}
