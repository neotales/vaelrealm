import type { ReadResult, SecretRef } from "vael:realm";
import { realm } from "vael:realm";
import { http } from "vael:realm/http";
import type { HttpRequestOptions } from "vael:realm/http";

/** Connection and desired API object. Namespaced objects default to `default`. */
export interface K8sProps {
  baseUrl: string;
  token: SecretRef;
  /** Explicit opt-in for disposable/self-signed clusters; disables certificate verification. */
  insecureSkipVerify?: boolean;
  namespace?: string;
  name: string;
  manifest: Record<string, unknown>;
  dependsOn?: string[];
}

type ObjectState = Record<string, unknown>;
type ApiInputs = K8sProps & { apiPath?: string };
type Metadata = { name?: string; namespace?: string; uid?: string; resourceVersion?: string };
const metadata = (object: ObjectState): Metadata => (object.metadata ?? {}) as Metadata;
const version = (object: ObjectState) =>
  metadata(object).resourceVersion ?? (typeof object.resourceVersion === "string" ? object.resourceVersion : undefined);
const isSecret = (props: K8sProps, kind: string) => kind === "secret" ||
  props.manifest.kind === "Secret" ||
  /^\/api\/v1\/namespaces\/[^/]+\/secrets$/.test((props as ApiInputs).apiPath ?? "");

async function request(props: K8sProps, path: string, options: HttpRequestOptions = {}) {
  const response = await http.request({
    ...options,
    url: `${props.baseUrl.replace(/\/+$/, "")}${path}`,
    auth: { type: "bearer", token: props.token },
    insecureSkipVerify: props.insecureSkipVerify,
  });
  const missingAllowed = response.status === 404 &&
    (!options.method || options.method === "GET" || options.method === "DELETE");
  if (!response.ok && !missingAllowed)
    // API bodies can echo Secret values. Never interpolate response bodies or URLs.
    throw new Error(`Kubernetes API request failed (${response.status})`);
  return response;
}

function objectResponse(value: unknown): ObjectState {
  if (!value || typeof value !== "object" || Array.isArray(value))
    throw new Error("Kubernetes API returned an invalid object");
  return value as ObjectState;
}

function requireVersion(object: ObjectState): string {
  const resourceVersion = version(object);
  if (!resourceVersion)
    throw new Error("Kubernetes API object is missing resourceVersion");
  return resourceVersion;
}

/** Seal both Secret write forms before registration (including the manifest escape hatch). */
function sealedManifest(original: ObjectState): ObjectState {
  const manifest = { ...original };
  for (const field of ["data", "stringData"]) {
    const values = manifest[field];
    if (values === undefined)
      continue;
    if (!values || typeof values !== "object" || Array.isArray(values))
      throw new Error("Kubernetes Secret values must be a map");
    manifest[field] = Object.fromEntries(Object.entries(values).map(([key, value]) => {
      if (typeof value === "string")
        return [key, realm.secret(value)];
      if (value && typeof value === "object" && typeof value.$vaelSecret === "string")
        return [key, value];
      throw new Error("Kubernetes Secret values must be strings or SecretRefs");
    }));
  }
  const meta = { ...(manifest.metadata as ObjectState | undefined) };
  const annotations = { ...(meta.annotations as ObjectState | undefined) };
  delete annotations["kubectl.kubernetes.io/last-applied-configuration"];
  meta.annotations = annotations;
  manifest.metadata = meta;
  return manifest;
}

/** An allowlist, not a blocklist: annotations and unknown fields can contain plaintext. */
function persisted(object: ObjectState, secret: boolean): ObjectState {
  if (!secret && object.kind !== "Secret")
    return { ...object, resourceVersion: requireVersion(object) };
  const meta = metadata(object);
  return {
    name: meta.name,
    namespace: meta.namespace,
    uid: meta.uid,
    resourceVersion: requireVersion(object),
    keys: [...new Set([
      ...Object.keys((object.data ?? {}) as object),
      ...Object.keys((object.stringData ?? {}) as object),
    ])].sort(),
  };
}

function body(props: K8sProps, clusterScoped: boolean, live?: ObjectState): ObjectState {
  const meta = {
    ...metadata(props.manifest),
    name: props.name,
    ...(clusterScoped ? {} : { namespace: props.namespace ?? "default" }),
  };
  // Version belongs to the current observation, never the caller's desired manifest.
  delete meta.resourceVersion;
  if (clusterScoped)
    delete meta.namespace;
  if (live)
    meta.resourceVersion = requireVersion(live);
  const result: ObjectState = { ...props.manifest, metadata: meta };
  // Preserve API-assigned Service identity across a full-object PUT. Other omitted
  // desired fields are deliberately removed; arbitrary recursive merging hides drift.
  if (live && result.kind === "Service") {
    const desired = { ...(result.spec as ObjectState | undefined) };
    const prior = (live.spec ?? {}) as ObjectState;
    for (const field of ["clusterIP", "clusterIPs", "ipFamilies", "ipFamilyPolicy", "healthCheckNodePort"]) {
      if (desired[field] === undefined && prior[field] !== undefined)
        desired[field] = prior[field];
    }
    result.spec = desired;
  }
  return result;
}

/**
 * Internal registration shared by the typed wrappers. PUT re-reads the item;
 * DELETE uses the last observed version. A concurrent write still fails 409.
 * DELETE accepts absence and completes on API acceptance, not finalizer completion.
 */
export function declare(
  fqn: string, original: K8sProps, kind: string, api: string, plural: string,
  clusterScoped = false, apiPath?: string,
) {
  if (!original.name || original.name === "." || original.name === ".." || /[/\\?#]/.test(original.name))
    throw new Error("Kubernetes resource name must be a nonempty path segment");
  if (!clusterScoped && original.namespace !== undefined &&
      (!original.namespace || original.namespace === "." || original.namespace === ".." || /[/\\?#]/.test(original.namespace)))
    throw new Error("Kubernetes namespace must be a nonempty path segment");
  const secret = isSecret(original, kind);
  const props = secret ? { ...original, manifest: sealedManifest(original.manifest) } : original;
  const list = (p: K8sProps) => (p as ApiInputs).apiPath ?? apiPath ??
    `${api}${clusterScoped ? "" : `/namespaces/${encodeURIComponent(p.namespace ?? "default")}`}/${plural}`;
  const item = (p: K8sProps) => `${list(p)}/${encodeURIComponent(p.name)}`;
  const output = (value: unknown, p: K8sProps) => {
    const object = objectResponse(value);
    // Kubernetes list items omit TypeMeta even though single-object responses
    // include it. Normalize every path so batching cannot manufacture drift.
    return persisted({
      ...object,
      apiVersion: object.apiVersion ?? p.manifest.apiVersion,
      kind: object.kind ?? p.manifest.kind,
    }, isSecret(p, kind));
  };

  return realm.resource<K8sProps, ObjectState>(fqn, {
    type: `k8s.${kind}`,
    inputs: props,
    dependsOn: props.dependsOn,
    replaceOnChange: [
      "baseUrl", "name", "apiPath", "manifest.apiVersion", "manifest.kind",
      ...(clusterScoped ? [] : ["namespace"]),
    ],
    // Controllers change these continuously. Keep them available to output refs,
    // but never reconcile status or version-only churn on ordinary resources.
    // Secrets intentionally track resourceVersion: values must never enter outputs.
    driftPolicy: secret ? "autofix" : { ignoreFields: [
      "resourceVersion", "metadata.resourceVersion", "metadata.managedFields",
      "metadata.generation", "metadata.creationTimestamp", "status",
    ] },
    async create({ inputs }) {
      const response = await request(inputs, list(inputs), {
        method: "POST", json: body(inputs, clusterScoped),
      });
      const outputs = output(response.json, inputs);
      return { outputs, etag: requireVersion(outputs) };
    },
    async read({ inputs }) {
      const response = await request(inputs, item(inputs));
      if (response.status === 404)
        return { exists: false };
      const outputs = output(response.json, inputs);
      return { exists: true, outputs, etag: requireVersion(outputs) };
    },
    async update({ inputs }) {
      const live = await request(inputs, item(inputs));
      if (live.status === 404)
        throw new Error("Kubernetes update target no longer exists");
      const response = await request(inputs, item(inputs), {
        method: "PUT", json: body(inputs, clusterScoped, objectResponse(live.json)),
      });
      const outputs = output(response.json, inputs);
      return { outputs, etag: requireVersion(outputs) };
    },
    async delete({ inputs, state, etag }) {
      const resourceVersion = etag || (state && version(state));
      if (!resourceVersion)
        throw new Error("Kubernetes delete requires resourceVersion");
      await request(inputs, item(inputs), {
        method: "DELETE",
        json: { preconditions: { resourceVersion } },
      });
    },
    async batchRead(items) {
      const results: Record<string, ReadResult<K8sProps, ObjectState>> = {};
      const groups = new Map<string, typeof items>();
      for (const entry of items) {
        const p = entry.inputs;
        const key = JSON.stringify([p.baseUrl, list(p), p.token.$vaelSecret, p.insecureSkipVerify]);
        const group = groups.get(key) ?? [];
        group.push(entry);
        groups.set(key, group);
      }
      for (const group of groups.values()) {
        const objects = new Map<string | undefined, ObjectState>();
        const seen = new Set<string>();
        let next = "";
        let pages = 0;
        let records = 0;
        do {
          if (++pages > 100 || seen.has(next))
            throw new Error("Kubernetes list pagination limit exceeded");
          seen.add(next);
          const response = await request(group[0].inputs,
            `${list(group[0].inputs)}${next ? `?continue=${encodeURIComponent(next)}` : ""}`);
          if (response.status === 404)
            break;
          const page = objectResponse(response.json);
          if (!Array.isArray(page.items))
            throw new Error("Kubernetes API returned an invalid list");
          records += page.items.length;
          if (records > 50_000)
            throw new Error("Kubernetes list record limit exceeded");
          for (const value of page.items) {
            const object = objectResponse(value);
            objects.set(metadata(object).name, object);
          }
          next = (page.metadata as { continue?: string } | undefined)?.continue ?? "";
          if (typeof next !== "string")
            throw new Error("Kubernetes API returned an invalid continuation");
        } while (next);
        for (const entry of group) {
          const found = objects.get(entry.inputs.name);
          const outputs = found ? output(found, entry.inputs) : undefined;
          results[entry.fqn] = outputs
            ? { exists: true, outputs, etag: requireVersion(outputs) }
            : { exists: false };
        }
      }
      return results;
    },
  });
}
