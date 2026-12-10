import { request } from "./client.ts";
import { completed } from "./operation.ts";
import { locationPath, restResource } from "./resource.ts";
import type { RestProps, State } from "./resource.ts";

export interface CloudFunctionProps extends RestProps {
  location: string;
  buildConfig: { runtime: string; entryPoint: string; source: { storageSource: { bucket: string; object: string; generation?: string } } };
  description?: string;
  labels?: Record<string, string>;
}
const collection = (p: CloudFunctionProps) => `${locationPath(p, "v2")}/functions`;
const path = (p: CloudFunctionProps) => `${collection(p)}/${encodeURIComponent(p.name)}`;
const body = (p: CloudFunctionProps) => ({ buildConfig: p.buildConfig, description: p.description, labels: p.labels });
/** Own Functions v2 metadata and build source; does not upload source or invoke code. */
export function cloudFunction(fqn: string, props: CloudFunctionProps) {
  return restResource(fqn, "cloudFunction", props, {
    service: "cloudfunctions", path, fields: ["buildConfig", "description", "labels"], replace: ["location", "buildConfig"],
    create: (p) => ({ path: `${collection(p)}?functionId=${encodeURIComponent(p.name)}`, json: body(p) }),
    update: (p) => ({ path: `${path(p)}?updateMask=${["description", "labels"].filter((k) => p[k as keyof CloudFunctionProps] !== undefined).join(",")}`, json: { description: p.description, labels: p.labels } }),
    normalize: async (s, p) => {
      if (s.name !== path(p).slice(4)) {
        await completed(p, "cloudfunctions", "v2", s);
        s = (await request(p, "cloudfunctions", path(p))).json as State;
      }
      const build = s.buildConfig as CloudFunctionProps["buildConfig"];
      return { ...s, description: s.description ?? "", labels: s.labels ?? {}, buildConfig: {
        runtime: build.runtime, entryPoint: build.entryPoint,
        source: { storageSource: {
          bucket: build.source.storageSource.bucket, object: build.source.storageSource.object,
          ...(p.buildConfig.source.storageSource.generation !== undefined ? { generation: build.source.storageSource.generation } : {}),
        } },
      } };
    },
    remove: async (p) => {
      const r = await request(p, "cloudfunctions", path(p), { method: "DELETE" });
      if (r.status !== 404)
        await completed(p, "cloudfunctions", "v2", r.json as State);
    },
  });
}
