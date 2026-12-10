import type { SecretRef, ReadResult } from "vael:realm";
import { realm } from "vael:realm";
import { http } from "vael:realm/http";
import type { HttpRequestOptions } from "vael:realm/http";

export interface K8sProps { baseUrl: string; token: SecretRef; insecureSkipVerify?: boolean; namespace?: string; name: string; manifest: Record<string, unknown> }
type ObjectState = Record<string, unknown>;
type Metadata = { name?: string; namespace?: string; uid?: string; resourceVersion?: string };
const metadata = (obj: ObjectState): Metadata => (obj.metadata ?? {}) as Metadata;
const collection = (p: K8sProps, path: string) => `${path}/namespaces/${encodeURIComponent(p.namespace ?? "default")}`;
async function request(p: K8sProps, path: string, opts: HttpRequestOptions = {}) {
  const response = await http.request({ ...opts, url: `${p.baseUrl.replace(/\/$/, "")}${path}`, auth: { type: "bearer", token: p.token }, insecureSkipVerify: p.insecureSkipVerify });
  if (!response.ok && response.status !== 304 && !(response.status === 404 && (!opts.method || opts.method === "GET" || opts.method === "DELETE")))
    throw new Error(`Kubernetes API request failed (${response.status})`);
  return response;
}
const version = (obj: ObjectState) => typeof obj.resourceVersion === "string" ? obj.resourceVersion : metadata(obj).resourceVersion;
const body = (p: K8sProps, resourceVersion?: string, clusterScoped = false) => {
  const meta = { ...metadata(p.manifest), name: p.name, ...(clusterScoped ? {} : { namespace: p.namespace ?? "default" }), ...(resourceVersion ? { resourceVersion } : {}) };
  if (clusterScoped)
    delete meta.namespace;
  return { ...p.manifest, metadata: meta };
};

/** Secret outputs are an allowlist: annotations may contain last-applied plaintext too. */
function persisted(obj: ObjectState, kind: string): ObjectState {
  if (kind !== "secret")
    return { ...obj, resourceVersion: version(obj) };
  const meta = metadata(obj);
  return {
    name: meta.name, namespace: meta.namespace, uid: meta.uid, resourceVersion: meta.resourceVersion,
    keys: [...new Set([...Object.keys((obj.data ?? {}) as object), ...Object.keys((obj.stringData ?? {}) as object)])].sort(),
  };
}

/** Declare a Kubernetes resource, using resourceVersion for optimistic updates. */
export function declare(fqn: string, props: K8sProps, kind: string, api: string, plural: string, clusterScoped = false) {
  const list = (p: K8sProps) => `${clusterScoped ? api : collection(p, api)}/${plural}`;
  const item = (p: K8sProps) => `${list(p)}/${encodeURIComponent(p.name)}`;
  return realm.resource<K8sProps, ObjectState>(fqn, {
    type: `k8s.${kind}`, inputs: props, replaceOnChange: clusterScoped ? ["baseUrl", "name"] : ["baseUrl", "namespace", "name"],
    async create({ inputs }) { const r = await request(inputs, list(inputs), { method: "POST", json: body(inputs, undefined, clusterScoped) }); const outputs = persisted(r.json as ObjectState, kind); return { outputs, etag: version(outputs) }; },
    async read({ inputs }) { const r = await request(inputs, item(inputs)); if (r.status === 404)
      return { exists: false }; const outputs = persisted(r.json as ObjectState, kind); return { exists: true, outputs, etag: version(outputs) }; },
    async update({ inputs, state, etag }) { const rv = etag || (state && version(state)); if (!rv)
      throw new Error("Kubernetes update requires resourceVersion"); const r = await request(inputs, item(inputs), { method: "PUT", json: body(inputs, rv, clusterScoped) }); const outputs = persisted(r.json as ObjectState, kind); return { outputs, etag: version(outputs) }; },
    async delete({ inputs, state, etag }) { const rv = etag || (state && version(state)); await request(inputs, item(inputs), { method: "DELETE", json: rv ? { preconditions: { resourceVersion: rv } } : {} }); },
    async batchRead(items) {
      const results: Record<string, ReadResult<K8sProps, ObjectState>> = {};
      const groups = new Map<string, typeof items>();
      for (const entry of items) { const p = entry.inputs; const key = JSON.stringify([p.baseUrl, p.namespace ?? "default", p.token.$vaelSecret, p.insecureSkipVerify]); const group = groups.get(key) ?? []; group.push(entry); groups.set(key, group); }
      for (const group of groups.values()) {
        const objects: ObjectState[] = []; let next = "";
        do { const r = await request(group[0].inputs, `${list(group[0].inputs)}${next ? `?continue=${encodeURIComponent(next)}` : ""}`); if (r.status === 404)
          break; const page = r.json as { items: ObjectState[]; metadata?: { continue?: string } }; objects.push(...page.items); next = page.metadata?.continue ?? ""; } while (next);
        for (const entry of group) { const found = objects.find((obj) => metadata(obj).name === entry.inputs.name); results[entry.fqn] = found ? { exists: true, outputs: persisted(found, kind), etag: version(found) } : { exists: false }; }
      }
      return results;
    },
  });
}
