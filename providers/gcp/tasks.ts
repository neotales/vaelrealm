import { locationPath, restResource } from "./resource.ts";
import type { RestProps } from "./resource.ts";

export interface TasksQueueProps extends RestProps { location: string; maxDispatchesPerSecond?: number; maxConcurrentDispatches?: number }
const collection = (p: TasksQueueProps) => `${locationPath(p, "v2")}/queues`;
const path = (p: TasksQueueProps) => `${collection(p)}/${encodeURIComponent(p.name)}`;
const body = (p: TasksQueueProps) => ({ name: path(p).slice(4), rateLimits: { maxDispatchesPerSecond: p.maxDispatchesPerSecond, maxConcurrentDispatches: p.maxConcurrentDispatches } });
/** Queue dispatch limits only; deletion also removes queued tasks. */
export function tasksQueue(fqn: string, props: TasksQueueProps) {
  return restResource(fqn, "tasksQueue", props, {
    service: "cloudtasks", path, fields: ["maxDispatchesPerSecond", "maxConcurrentDispatches"], replace: ["location"],
    create: (p) => ({ path: collection(p), json: body(p) }),
    update: (p) => ({ path: `${path(p)}?updateMask=${["maxDispatchesPerSecond", "maxConcurrentDispatches"].filter((key) => p[key as keyof TasksQueueProps] !== undefined).map((key) => `rateLimits.${key}`).join(",")}`, json: body(p) }),
    normalize: (s) => ({ ...s, ...(s.rateLimits as Record<string, unknown> ?? {}) }),
  });
}
