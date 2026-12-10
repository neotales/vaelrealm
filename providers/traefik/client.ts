import { realm } from "vael:realm";
import type { SecretRef } from "vael:realm";
import { http } from "vael:realm/http";
/** Writable HTTP JSON document store consumed by Traefik's HTTP provider. Not the read-only dashboard API. */
export interface HttpBackend {
  type: "http";
  url: string;
}
/** etcd v2-compatible key API; bridge to v3 is required with current Traefik etcd providers. */
export interface KvBackend {
  type: "kv";
  url: string;
  prefix?: string;
}
/** Backend credentials are resolved only by the host. Names must not include provider suffixes. */
export interface TraefikProps {
  backend: HttpBackend | KvBackend;
  token?: SecretRef;
  name: string;
  config: Record<string, unknown>;
}
interface State {
  name: string;
  config: Record<string, unknown>;
}
type Document = Record<string, unknown>;
async function request(
  p: { token?: SecretRef },
  url: string,
  method = "GET",
  json?: unknown,
  body?: string,
) {
  const r = await http.request({
    url,
    method,
    json,
    body,
    headers: body === undefined
      ? {}
      : { "Content-Type": "application/x-www-form-urlencoded" },
    auth: p.token ? { type: "bearer", token: p.token } : undefined,
  });
  if (
    !r.ok && !(r.status === 404 && (method === "GET" || method === "DELETE"))
  ) throw new Error(`TRAEFIK_HTTP: request failed (${r.status})`);
  return r;
}
/** Inspect a runtime HTTP object in Traefik's read-only dashboard API; never writes to it. */
export async function inspect(
  baseUrl: string,
  kind: "routers" | "services" | "middlewares",
  name: string,
  token?: SecretRef,
): Promise<unknown | null> {
  const r = await request(
    { token },
    `${baseUrl.replace(/\/$/, "")}/api/http/${kind}/${
      encodeURIComponent(name)
    }`,
  );
  return r.status === 404 ? null : r.json;
}
function object(value: unknown): Document {
  if (!value || typeof value !== "object" || Array.isArray(value)) {
    throw new Error("TRAEFIK_RESPONSE: expected JSON object");
  }
  return value as Document;
}
function flatten(
  value: unknown,
  path = "",
  result: Record<string, string> = {},
): Record<string, string> {
  if (Array.isArray(value)) {
    value.forEach((item, index) => flatten(item, `${path}/${index}`, result));
  } else if (value && typeof value === "object") {
    for (const [key, item] of Object.entries(value)) {
      if (!/^[a-zA-Z0-9_-]+$/.test(key)) {
        throw new Error("TRAEFIK_KEY: invalid config key");
      }
      flatten(item, `${path}/${key.toLowerCase()}`, result);
    }
  } else if (
    typeof value === "string" || typeof value === "number" ||
    typeof value === "boolean"
  ) result[path] = String(value);
  else {throw new Error(
      "TRAEFIK_VALUE: KV config leaves must be strings, numbers or booleans",
    );}
  return result;
}
/** Internal resource lifecycle. HTTP stores own a shared document; KV stores own a subtree. */
export function declare(
  fqn: string,
  props: TraefikProps,
  kind: string,
  section: string,
) {
  if (!/^[a-zA-Z0-9_-]+$/.test(props.name)) {
    throw new Error("TRAEFIK_NAME: invalid resource name");
  }
  const kvUrl = (p: TraefikProps) => {
    if (p.backend.type !== "kv") {
      throw new Error("TRAEFIK_BACKEND: expected KV backend");
    }
    const prefix = p.backend.prefix ?? "/traefik";
    if (
      !/^\/[a-zA-Z0-9_/-]+$/.test(prefix) || prefix.split("/").includes("..")
    ) throw new Error("TRAEFIK_PREFIX: invalid key prefix");
    return `${p.backend.url.replace(/\/$/, "")}/v2/keys${
      prefix.replace(/\/$/, "")
    }/http/${section}/${encodeURIComponent(p.name)}`;
  };
  const loadDocument = async (p: TraefikProps) => {
    const r = await request(p, p.backend.url);
    if (r.status === 404)
      return {};
    return object(r.json);
  };
  const write = async (p: TraefikProps, remove = false) => {
    if (p.backend.type === "http") {
      const doc = await loadDocument(p);
      const httpConfig = doc.http === undefined ? {} : object(doc.http);
      const entries = httpConfig[section] === undefined
        ? {}
        : object(httpConfig[section]);
      const next = { ...entries };
      if (remove)
        delete next[p.name];
      else next[p.name] = p.config;
      await request(p, p.backend.url, "PUT", {
        ...doc,
        http: { ...httpConfig, [section]: next },
      });
    } else {
      // Remove stale leaves before writing a replacement. Failure can leave a partial subtree.
      const leaves = remove ? {} : flatten(p.config);
      await request(p, `${kvUrl(p)}?recursive=true`, "DELETE");
      for (const [path, value] of Object.entries(leaves)) {
        await request(
          p,
          `${kvUrl(p)}${path}`,
          "PUT",
          undefined,
          `value=${encodeURIComponent(value)}`,
        );
      }
    }
    return { outputs: { name: p.name, config: p.config } };
  };
  return realm.resource<TraefikProps, State>(fqn, {
    type: `traefik.${kind}`,
    inputs: props,
    replaceOnChange: ["backend", "name"],
    async create({ inputs }) {
      return await write(inputs);
    },
    async read({ inputs }) {
      if (inputs.backend.type === "http") {
        const doc = await loadDocument(inputs);
        const entries = (doc.http as Document | undefined)?.[section] as
          | Document
          | undefined;
        const config = entries?.[inputs.name];
        if (config === undefined)
          return { exists: false };
        return {
          exists: true,
          outputs: { name: inputs.name, config: object(config) },
          observedInputs: { config: object(config) },
        };
      }
      const r = await request(inputs, `${kvUrl(inputs)}?recursive=true`);
      if (r.status === 404)
        return { exists: false };
      // KV canonicalizes field casing/scalar types; compare encoded leaves, not raw JSON.
      const actual: Record<string, string> = {};
      const walk = (
        node: { key?: string; value?: string; nodes?: unknown[] },
      ) => {
        if (typeof node.key === "string" && typeof node.value === "string") {
          const marker = `/http/${section}/${inputs.name}`;
          const index = node.key.lastIndexOf(marker);
          if (index >= 0) {
            actual[node.key.slice(index + marker.length)] = node.value;
          }
        }
        for (const child of node.nodes ?? []) walk(child as typeof node);
      };
      walk((r.json as { node: Parameters<typeof walk>[0] }).node);
      const expected = flatten(inputs.config);
      const same =
        Object.keys(actual).length === Object.keys(expected).length &&
        Object.keys(expected).every((key) => actual[key] === expected[key]);
      return {
        exists: true,
        outputs: { name: inputs.name, config: inputs.config },
        observedInputs: { config: same ? inputs.config : { kvLeaves: actual } },
      };
    },
    async update({ inputs }) {
      return await write(inputs);
    },
    async delete({ inputs }) {
      await write(inputs, true);
    },
  });
}
