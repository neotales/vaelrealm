import { realm } from "vael:realm";
import type { AzureConfig } from "./client.ts";
import { request } from "./client.ts";

/** Shared ARM identity; location is absent on subscription-scoped RBAC and DNS records. */
export interface ArmDocumentProps extends AzureConfig {
  subscriptionId: string;
  name: string;
  resourceGroup?: string;
  location?: string;
  tags?: Record<string, string>;
}

interface Document {
  id: string;
  name: string;
  location?: string;
  tags?: Record<string, string>;
  properties?: Record<string, unknown>;
  [key: string]: unknown;
}

/** Build an encoded subscription-scoped ARM resource path. */
export function subscriptionResourcePath(props: ArmDocumentProps, provider: string, version: string): string {
  return `/subscriptions/${encodeURIComponent(props.subscriptionId)}/providers/${provider}/${encodeURIComponent(props.name)}?api-version=${version}`;
}

/** Build an encoded resource-group-scoped ARM resource path. */
export function groupResourcePath(props: ArmDocumentProps, provider: string, version: string): string {
  if (!props.resourceGroup)
    throw new Error("ARM resourceGroup is required");
  return `/subscriptions/${encodeURIComponent(props.subscriptionId)}/resourceGroups/${encodeURIComponent(props.resourceGroup)}/providers/${provider}/${encodeURIComponent(props.name)}?api-version=${version}`;
}

// Observe only explicitly owned properties, ignoring server-populated defaults.
// Maps with no declared keys own no fields; tags are handled separately as a whole.
function project(wanted: unknown, actual: unknown): unknown {
  if (Array.isArray(wanted)) {
    if (!Array.isArray(actual))
      return null;
    return actual.map((item, index) => index < wanted.length ? project(wanted[index], item) : null);
  }
  if (wanted !== null && typeof wanted === "object") {
    if (actual === null || typeof actual !== "object")
      return null;
    const result: Record<string, unknown> = {};
    const source = actual !== null && typeof actual === "object" ? actual as Record<string, unknown> : {};
    for (const [key, value] of Object.entries(wanted)) {
      if (value !== undefined)
        result[key] = project(value, source[key]);
    }
    return result;
  }
  return actual ?? null;
}

function validateProperties(value: unknown): void {
  if (value === null || typeof value !== "object")
    return;
  for (const [key, child] of Object.entries(value)) {
    if (/password|secret|credential|customdata|protectedsettings|serviceprincipalprofile/i.test(key))
      throw new Error("ARM document properties must be readable and non-secret");
    validateProperties(child);
  }
}

function canonical(value: unknown): string {
  if (Array.isArray(value))
    return `[${value.map(canonical).join(",")}]`;
  if (value !== null && typeof value === "object")
    return `{${Object.entries(value).filter(([, child]) => child !== undefined).sort(([a], [b]) => a.localeCompare(b)).map(([key, child]) => `${JSON.stringify(key)}:${canonical(child)}`).join(",")}}`;
  return JSON.stringify(value);
}

/** Register ARM document CRUD; GET confirms writes/deletes within 30 fast-emulator polls.
 * Not a production Azure LRO implementation. Properties must be non-secret, readable ARM fields.
 * Outputs deliberately exclude request/response profiles and credential-bearing properties.
 */
export function armDocument<P extends ArmDocumentProps>(
  fqn: string, props: P, type: string, path: (inputs: P) => string,
  body: (inputs: P) => Record<string, unknown>, replace: string[] = [],
  identityOutputs = false,
) {
  function outputs(json: unknown, inputs: P) {
    const doc = json as Document;
    if (!doc?.id || !doc.name)
      throw new Error("ARM response missing resource identity");
    const principal = identityOutputs ? doc.properties : undefined;
    if (identityOutputs && (!principal?.principalId || !principal.clientId))
      throw new Error("ARM identity response missing principalId or clientId");
    const desired = body(inputs);
    validateProperties(desired.properties);
    const managed = project(desired, doc) as Record<string, unknown>;
    if ("tags" in desired)
      managed.tags = doc.tags ?? {};
    return {
      id: doc.id, name: doc.name,
      managed,
      ...(doc.location ? { location: doc.location } : {}),
      ...(doc.tags ? { tags: doc.tags } : {}),
      ...(identityOutputs ? {
        principalId: principal!.principalId, clientId: principal!.clientId, tenantId: principal!.tenantId,
      } : {}),
    };
  }
  function ready(json: unknown) {
    const state = (json as Document)?.properties?.provisioningState;
    if (state === "Failed" || state === "Canceled")
      throw new Error("ARM provisioning failed");
    return state === undefined || state === "Succeeded";
  }
  async function put(inputs: P, method = "PUT") {
    const desired = body(inputs);
    validateProperties(desired.properties);
    await request(inputs, "arm", path(inputs), {
      method, json: method === "PATCH" ? { tags: inputs.tags ?? {} } : desired,
    });
    for (let attempt = 0; attempt < 30; attempt++) {
      const current = await request(inputs, "arm", path(inputs));
      if (current.status !== 404 && ready(current.json)) {
        const confirmed = project(desired, current.json) as Record<string, unknown>;
        if ("tags" in desired)
          confirmed.tags = (current.json as Document).tags ?? {};
        if (canonical(confirmed) !== canonical(desired))
          throw new Error("ARM response did not retain the requested configuration");
        return { outputs: outputs(current.json, inputs) };
      }
    }
    throw new Error("ARM provisioning confirmation limit exceeded");
  }
  return realm.resource(fqn, {
    type, inputs: props, dependsOn: props.dependsOn,
    replaceOnChange: ["endpointUrl", "accountName", "subscriptionId", "resourceGroup", "name", "location", ...replace],
    create: ({ inputs }) => put(inputs),
    update: ({ inputs }) => put(inputs, identityOutputs ? "PATCH" : "PUT"),
    async read({ inputs }) {
      const current = await request(inputs, "arm", path(inputs));
      if (current.status === 404)
        return { exists: false };
      if (!ready(current.json))
        throw new Error("ARM resource is still provisioning");
      const doc = current.json as Document;
      return { exists: true, outputs: outputs(doc, inputs) };
    },
    async delete({ inputs }) {
      await request(inputs, "arm", path(inputs), { method: "DELETE" });
      for (let attempt = 0; attempt < 30; attempt++) {
        const current = await request(inputs, "arm", path(inputs));
        if (current.status === 404)
          return;
      }
      throw new Error("ARM deletion confirmation limit exceeded");
    },
  });
}
