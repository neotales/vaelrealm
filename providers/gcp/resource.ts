import { realm } from "vael:realm";
import { request } from "./client.ts";
import type { GcpConfig, Service } from "./client.ts";

/** Internal REST lifecycle shared by the metadata-only resource adapters. */
export interface RestProps extends GcpConfig {
  name: string;
  dependsOn?: string[];
}
export type State = Record<string, unknown>;
interface Definition<P> {
  service: Service;
  path(inputs: P): string;
  create(inputs: P): { path: string; method?: "POST" | "PUT"; json: unknown };
  fields: (keyof P & string)[];
  replace?: (keyof P & string)[];
  normalize?(json: State, inputs: P): State | Promise<State>;
  lookup?(inputs: P): Promise<State | null>;
  update?(inputs: P): { path?: string; method?: "PATCH" | "PUT" | "POST"; json: unknown } | Promise<{ path?: string; method?: "PATCH" | "PUT" | "POST"; json: unknown }>;
  remove?(inputs: P): Promise<void>;
}

function object(json: unknown): State {
  if (!json || typeof json !== "object" || Array.isArray(json))
    throw new Error("GCP response missing resource object");
  return json as State;
}

/** Register a REST resource with allowlisted outputs and managed-field drift detection. */
export function restResource<P extends RestProps>(fqn: string, type: string, props: P, def: Definition<P>) {
  const state = async (json: unknown, inputs: P) => {
    const result = def.normalize ? await def.normalize(object(json), inputs) : object(json);
    if (!result.name && !result.id && !result.datasetReference && !result.tableReference && !result.projectId)
      throw new Error("GCP response missing resource identity");
    // Persist stable identity and explicitly managed fields only. Full server
    // responses include timestamps, operation @type markers and unmanaged
    // defaults which otherwise cause perpetual or destructive false drift.
    const outputs: State = {};
    for (const field of ["name", "id", "email", "uniqueId", "projectId", "projectNumber", "datasetReference", "tableReference"]) {
      if (result[field] !== undefined)
        outputs[field] = result[field];
    }
    for (const field of def.fields) {
      if (inputs[field] !== undefined)
        outputs[field] = result[field];
    }
    return outputs;
  };
  async function create(inputs: P) {
    const spec = def.create(inputs);
    const response = await request(inputs, def.service, spec.path, { method: spec.method ?? "POST", json: spec.json });
    return { outputs: await state(response.json, inputs) };
  }
  async function lookup(inputs: P) {
    if (def.lookup)
      return def.lookup(inputs);
    const response = await request(inputs, def.service, def.path(inputs));
    return response.status === 404 ? null : object(response.json);
  }
  return realm.resource<P, State>(fqn, {
    type: `gcp.${type}`, inputs: props, dependsOn: props.dependsOn,
    replaceOnChange: ["endpointUrl", "project", "name", ...(def.replace ?? []), ...(!def.update ? def.fields : [])],
    create: ({ inputs }) => create(inputs),
    async read({ inputs }) {
      const json = await lookup(inputs);
      if (json === null)
        return { exists: false };
      const outputs = await state(json, inputs);
      const observedInputs: Record<string, unknown> = {};
      for (const field of def.fields) {
        if (inputs[field] !== undefined)
          observedInputs[field] = outputs[field];
      }
      return { exists: true, outputs, observedInputs: observedInputs as Partial<P> };
    },
    update: def.update ? async ({ inputs }) => {
      // The engine represents remote absence as drift and invokes update for
      // autofix. A missing object needs create, not a PATCH or stale outputs.
      const existing = await lookup(inputs);
      if (existing === null)
        return create(inputs);
      const mutable = def.fields.filter((field) => !def.replace?.includes(field));
      if (!mutable.some((field) => inputs[field] !== undefined))
        return { outputs: await state(existing, inputs) };
      const spec = await def.update!(inputs);
      const response = await request(inputs, def.service, spec.path ?? def.path(inputs), { method: spec.method ?? "PATCH", json: spec.json });
      return { outputs: await state(response.json, inputs) };
    } : undefined,
    async delete({ inputs }) {
      if (def.remove)
        await def.remove(inputs);
      else
        await request(inputs, def.service, def.path(inputs), { method: "DELETE" });
    },
  });
}

/** Encode a project's canonical REST prefix. */
export const projectPath = (p: GcpConfig, version = "v1") => `/${version}/projects/${encodeURIComponent(p.project)}`;
/** Encode a regional resource's canonical REST prefix. */
export const locationPath = (p: GcpConfig & { location: string }, version = "v1") => `${projectPath(p, version)}/locations/${encodeURIComponent(p.location)}`;
