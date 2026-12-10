import { restResource } from "./resource.ts";
import type { RestProps, State } from "./resource.ts";
import { request } from "./client.ts";

export interface ProjectProps extends RestProps {
  displayName: string;
  labels?: Record<string, string>;
  /** Google defaults to v3; Floci-GCP 0.13.0 implements only v1. */
  apiVersion?: "v1" | "v3";
}
const collection = (p: ProjectProps) => `/${p.apiVersion ?? "v3"}/projects`;
const path = (p: ProjectProps) => `${collection(p)}/${encodeURIComponent(p.name)}`;
const body = (p: ProjectProps) => ({ projectId: p.name, ...(p.apiVersion === "v1" ? { name: p.displayName } : { displayName: p.displayName }), labels: p.labels });
async function completed(p: ProjectProps, json: State): Promise<State> {
  let operation = json;
  // Both APIs return long-running operations. Bound polling and validate names
  // before building a URL; errors never echo provider response data.
  for (let attempt = 0; attempt < 30; attempt++) {
    if (!("done" in operation) && !String(operation.name ?? "").startsWith("operations/"))
      return operation;
    if (operation.error)
      throw new Error("GCP project operation failed");
    if (operation.done === true)
      return (operation.response ?? {}) as State;
    if (typeof operation.name !== "string" || !/^operations\/[a-zA-Z0-9._-]+$/.test(operation.name))
      throw new Error("GCP project operation missing valid name");
    const response = await request(p, "cloudresourcemanager", `/${p.apiVersion ?? "v3"}/${operation.name}`);
    if (!response.ok)
      throw new Error("GCP project operation was not found");
    operation = response.json as State;
  }
  throw new Error("GCP project operation still pending after 30 reads; inspect before retrying");
}
/** Project metadata. Delete requests soft deletion; project ID cannot immediately be reused. */
export function project(fqn: string, props: ProjectProps) {
  if (!/^[a-z][a-z0-9-]{4,28}[a-z0-9]$/.test(props.name))
    throw new Error("GCP project ID must be 6-30 lowercase letters, digits or hyphens");
  return restResource(fqn, "project", props, {
    service: "cloudresourcemanager", path, fields: ["displayName", "labels"], replace: ["apiVersion"],
    create: (p) => ({ path: collection(p), json: body(p) }),
    update: (p) => ({ method: p.apiVersion === "v1" ? "PUT" : "PATCH", path: `${path(p)}?updateMask=displayName,labels`, json: body(p) }),
    lookup: async (p) => {
      if (p.apiVersion !== "v1") {
        const response = await request(p, "cloudresourcemanager", path(p));
        return response.status === 404 ? null : response.json as State;
      }
      // Floci's GET auto-registers unknown projects (or returns 403 in strict
      // mode). A filtered list avoids that read-side mutation without treating
      // authorization failures as absence.
      const response = await request(p, "cloudresourcemanager", `${collection(p)}?filter=${encodeURIComponent(`id:${p.name}`)}&pageSize=100`);
      const result = response.json as { projects?: State[]; nextPageToken?: string };
      if (result.nextPageToken)
        throw new Error("GCP project lookup unexpectedly paginated; refusing ambiguous absence");
      if (result.projects !== undefined && !Array.isArray(result.projects))
        throw new Error("GCP project list missing valid projects array");
      return result.projects?.find((item) => item.projectId === p.name) ?? null;
    },
    normalize: async (json, p) => {
      const s = await completed(p, json);
      return { ...s, displayName: s.displayName ?? s.name ?? "", labels: s.labels ?? {} };
    },
    remove: async (p) => {
      const response = await request(p, "cloudresourcemanager", path(p), { method: "DELETE" });
      if (response.status !== 404 && response.json)
        await completed(p, response.json as State);
    },
  });
}
