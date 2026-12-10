import { request } from "./client.ts";
import { completed } from "./operation.ts";
import { locationPath, restResource } from "./resource.ts";
import type { RestProps, State } from "./resource.ts";

export interface CloudRunServiceProps extends RestProps {
  location: string;
  template: { containers: { image: string; args?: string[]; command?: string[] }[]; serviceAccount?: string };
  description?: string;
  labels?: Record<string, string>;
}
const collection = (p: CloudRunServiceProps) => `${locationPath(p, "v2")}/services`;
const path = (p: CloudRunServiceProps) => `${collection(p)}/${encodeURIComponent(p.name)}`;
const body = (p: CloudRunServiceProps) => ({ template: p.template, description: p.description, labels: p.labels });
/** Own a Cloud Run v2 service; delete removes revisions, not container images. */
export function cloudRunService(fqn: string, props: CloudRunServiceProps) {
  return restResource(fqn, "cloudRunService", props, {
    service: "run", path, fields: ["template", "description", "labels"], replace: ["location"],
    create: (p) => ({ path: `${collection(p)}?serviceId=${encodeURIComponent(p.name)}`, json: body(p) }),
    update: (p) => ({ path: `${path(p)}?updateMask=${["template", "description", "labels"].filter((k) => p[k as keyof CloudRunServiceProps] !== undefined).join(",")}`, json: body(p) }),
    normalize: async (s, p) => {
      if (s.name !== path(p).slice(4)) {
        await completed(p, "run", "v2", s);
        s = (await request(p, "run", path(p))).json as State;
      }
      // Server-populated revision defaults are not owned by this adapter.
      const template = s.template as CloudRunServiceProps["template"];
      return { ...s, description: s.description ?? "", labels: s.labels ?? {}, template: {
        containers: template.containers.map((c, i) => ({
          image: c.image,
          ...(p.template.containers[i]?.args !== undefined ? { args: c.args ?? [] } : {}),
          ...(p.template.containers[i]?.command !== undefined ? { command: c.command ?? [] } : {}),
        })),
        ...(p.template.serviceAccount !== undefined ? { serviceAccount: template.serviceAccount } : {}),
      } };
    },
    remove: async (p) => {
      const r = await request(p, "run", path(p), { method: "DELETE" });
      if (r.status !== 404)
        await completed(p, "run", "v2", r.json as State);
    },
  });
}
