import { realm } from "vael:realm";
import type { DriftPolicy, SecretRef } from "vael:realm";
import { http } from "vael:realm/http";
import { URL } from "node:url";

/** Admin origin and host-resolved Bearer credential; redirects are not followed. */
export interface VaelwayAuth {
  baseUrl: string;
  token: SecretRef;
  timeoutMs?: number;
}

/** Definition metadata, never sent to Vaelway. Default drift policy is error. */
export interface ResourceOptions {
  dependsOn?: string[];
  driftPolicy?: DriftPolicy;
}

/** Named configuration; PUT owns the entire object, including omitted defaults. */
export interface NamedProps<T> extends VaelwayAuth {
  name: string;
  config: T;
}

/** Native upstream endpoint. Do not embed credentials in addresses. */
export interface Upstream {
  address: string;
  weight?: number;
  max_conns?: number | null;
}

/** Internal, recursive allowlist used for both validation and safe response projection. */
export type Schema = string | number | boolean | null | Schema[] | {
  [key: string]: Schema;
};

/** Native upstream defaults from Vaelway's UpstreamConfig. */
export const upstreamSchema: Schema = [{
  address: "",
  weight: 1,
  max_conns: null,
}];

function project(value: unknown, schema: Schema, strict: boolean): unknown {
  if (value === undefined) {
    if (Array.isArray(schema)) {
      return [];
    }
    if (schema !== null && typeof schema === "object") {
      value = {};
    } else {
      return schema;
    }
  }
  if (schema === null) {
    if (
      value !== null &&
      (typeof value !== "number" || !Number.isSafeInteger(value) || value < 0)
    ) {
      throw new Error("VAELWAY_CONFIG: expected a nonnegative integer or null");
    }
    return value;
  }
  if (Array.isArray(schema)) {
    if (!Array.isArray(value)) {
      throw new Error("VAELWAY_CONFIG: expected an array");
    }
    return value.map((item) => project(item, schema[0], strict));
  }
  if (typeof schema === "object") {
    if (!value || typeof value !== "object" || Array.isArray(value)) {
      throw new Error("VAELWAY_CONFIG: expected an object");
    }
    const object = value as Record<string, unknown>;
    if (
      strict && Object.keys(object).some((key) => !Object.hasOwn(schema, key))
    ) {
      throw new Error("VAELWAY_CONFIG: unsupported configuration field");
    }
    const result: Record<string, unknown> = {};
    for (const key of Object.keys(schema)) {
      result[key] = project(object[key], schema[key], strict);
    }
    return result;
  }
  if (
    typeof value !== typeof schema ||
    (typeof value === "number" && !Number.isFinite(value))
  ) {
    throw new Error("VAELWAY_CONFIG: invalid configuration value");
  }
  return value;
}

interface State {
  name: string;
  config: unknown;
}

/** Register conditional per-name CRUD; outputs contain only allowlisted configuration. */
export function declare<T>(
  fqn: string,
  props: NamedProps<T>,
  kind: string,
  collection: string,
  schema: Schema,
  options: ResourceOptions,
  validate: (config: T) => void,
) {
  let origin: URL;
  try {
    origin = new URL(props.baseUrl);
  } catch {
    throw new Error("VAELWAY_CONFIG: invalid admin URL");
  }
  if (
    !["http:", "https:"].includes(origin.protocol) || origin.username ||
    origin.password ||
    origin.search || origin.hash
  ) {
    throw new Error(
      "VAELWAY_CONFIG: expected an HTTP admin URL without credentials, query or fragment",
    );
  }
  if (!props.token || typeof props.token.$vaelSecret !== "string") {
    throw new Error("VAELWAY_CONFIG: token must be a SecretRef");
  }
  if (!props.name || props.name === "." || props.name === "..") {
    throw new Error("VAELWAY_CONFIG: invalid resource name");
  }
  const normalized = project(props.config, schema, true) as T;
  validate(normalized);
  const inputs = {
    baseUrl: props.baseUrl,
    token: props.token,
    timeoutMs: props.timeoutMs,
    name: props.name,
    config: normalized,
  };
  const request = async (
    p: NamedProps<T>,
    method: string,
    etag = "",
    json?: unknown,
  ) => {
    const response = await http.request({
      url: `${p.baseUrl.replace(/\/+$/, "")}/api/v1/${collection}/${
        encodeURIComponent(p.name)
      }`,
      method,
      json,
      ifNoneMatch: method === "GET" ? etag || undefined : undefined,
      // Update uses a fresh GET token: the stored token can predate known drift.
      headers: method === "PUT" && etag ? { "If-Match": etag } : undefined,
      auth: { type: "bearer", token: p.token },
      timeoutMs: p.timeoutMs ?? 30_000,
      maxRetries: 0,
    });
    if (response.status === 412) {
      throw new Error(
        "VAELWAY_CONCURRENT: resource changed; re-plan before retrying",
      );
    }
    if (
      !response.ok && response.status !== 304 &&
      !(response.status === 404 && (method === "GET" || method === "DELETE"))
    ) {
      throw new Error(`VAELWAY_HTTP: request failed (${response.status})`);
    }
    return response;
  };
  const write = async (p: NamedProps<T>, update: boolean) => {
    // Fresh conditional-write baseline avoids overwriting a concurrent writer.
    const current = update ? await request(p, "GET") : undefined;
    const response = await request(
      p,
      "PUT",
      current?.status === 200 ? current.etag ?? "" : "",
      p.config,
    );
    const resource = (response.json as { resource?: unknown } | null)?.resource;
    if (!resource || typeof resource !== "object") {
      throw new Error("VAELWAY_RESPONSE: missing resource");
    }
    return {
      outputs: { name: p.name, config: project(resource, schema, false) },
      etag: response.etag,
    };
  };
  return realm.resource<NamedProps<T>, State>(fqn, {
    type: `vaelway.${kind}`,
    inputs,
    ...options,
    driftPolicy: options.driftPolicy ?? "error",
    replaceOnChange: ["baseUrl", "name"],
    create: ({ inputs }) => write(inputs, false),
    update: ({ inputs }) => write(inputs, true),
    async read({ inputs, state, etag }) {
      if (!state) {
        return { exists: false };
      }
      const response = await request(inputs, "GET", etag);
      if (response.status === 404) {
        return { exists: false };
      }
      if (response.status === 304) {
        return { exists: true, unchanged: true, etag: response.etag ?? etag };
      }
      if (!response.json || typeof response.json !== "object") {
        throw new Error("VAELWAY_RESPONSE: missing resource");
      }
      return {
        exists: true,
        outputs: {
          name: state.name,
          config: project(response.json, schema, false),
        },
        etag: response.etag,
      };
    },
    async delete({ inputs, state }) {
      if (state) {
        await request(inputs, "DELETE");
      }
    },
  });
}
