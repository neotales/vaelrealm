import { projectPath, restResource } from "./resource.ts";
import type { RestProps } from "./resource.ts";
import { realm } from "vael:realm";
import { request } from "./client.ts";

export interface ServiceAccountProps extends RestProps { displayName?: string; description?: string }
const collection = (p: ServiceAccountProps) => `${projectPath(p)}/serviceAccounts`;
const path = (p: ServiceAccountProps) => `${collection(p)}/${encodeURIComponent(`${p.name}@${p.project}.iam.gserviceaccount.com`)}`;
/** Manage account metadata, never keys or IAM bindings. Deletion revokes the account. */
export function serviceAccount(fqn: string, props: ServiceAccountProps) {
  return restResource(fqn, "serviceAccount", props, {
    service: "iam", path, fields: ["displayName", "description"],
    create: (p) => ({ path: collection(p), json: { accountId: p.name, serviceAccount: { displayName: p.displayName, description: p.description } } }),
    update: (p) => ({ path: `${path(p)}?updateMask=${["displayName", "description"].filter((key) => p[key as keyof ServiceAccountProps] !== undefined).join(",")}`, json: { serviceAccount: { displayName: p.displayName, description: p.description } } }),
    normalize: (s) => ({ ...s, displayName: s.displayName ?? "", description: s.description ?? "" }),
  });
}

export interface IamRoleProps extends RestProps {
  title: string;
  description?: string;
  includedPermissions: string[];
  stage?: "ALPHA" | "BETA" | "GA" | "DEPRECATED" | "DISABLED";
}
const roleCollection = (p: IamRoleProps) => `${projectPath(p)}/roles`;
const rolePath = (p: IamRoleProps) => `${roleCollection(p)}/${encodeURIComponent(p.name)}`;
const roleBody = (p: IamRoleProps) => ({ title: p.title, description: p.description, includedPermissions: p.includedPermissions, stage: p.stage });
/** Own a project custom role, not bindings. Google retains deleted role IDs temporarily. */
export function iamRole(fqn: string, props: IamRoleProps) {
  return restResource(fqn, "iamRole", props, {
    service: "iam", path: rolePath, fields: ["title", "description", "includedPermissions", "stage"],
    create: (p) => ({ path: roleCollection(p), json: { roleId: p.name, role: roleBody(p) } }),
    update: (p) => ({ path: `${rolePath(p)}?updateMask=${["title", "description", "includedPermissions", "stage"].filter((k) => p[k as keyof IamRoleProps] !== undefined).join(",")}`, json: roleBody(p) }),
    lookup: async (p) => {
      const r = await request(p, "iam", rolePath(p));
      const s = r.json as Record<string, unknown>;
      return r.status === 404 || s.deleted === true ? null : s;
    },
    normalize: (s) => ({ ...s, description: s.description ?? "", includedPermissions: s.includedPermissions ?? [] }),
  });
}

export interface ServiceAccountKeyProps extends RestProps {
  /** Account email; changing name rotates the key. Private key data is discarded. */
  serviceAccount: string;
}
interface KeyState { name: string }
const keys = (p: ServiceAccountKeyProps) => `${projectPath(p)}/serviceAccounts/${encodeURIComponent(p.serviceAccount)}/keys`;
function keyPath(p: ServiceAccountKeyProps, state: KeyState): string {
  const prefix = `projects/${p.project}/serviceAccounts/${p.serviceAccount}/keys/`;
  if (!state.name.startsWith(prefix) || !/^[a-zA-Z0-9_-]+$/.test(state.name.slice(prefix.length)))
    throw new Error("GCP key response missing valid key identity");
  return `${keys(p)}/${encodeURIComponent(state.name.slice(prefix.length))}`;
}
async function createKey(p: ServiceAccountKeyProps) {
  const r = await request(p, "iam", keys(p), { method: "POST", json: { keyAlgorithm: "KEY_ALG_RSA_2048", privateKeyType: "TYPE_GOOGLE_CREDENTIALS_FILE" } });
  // Deliberate allowlist: never spread a key response into state or an error.
  const name = (r.json as KeyState).name;
  if (typeof name !== "string")
    throw new Error("GCP key response missing identity");
  keyPath(p, { name });
  return { outputs: { name } };
}
/** Manage a generated key's identity only; private material is irretrievably discarded. */
export function serviceAccountKey(fqn: string, props: ServiceAccountKeyProps) {
  return realm.resource<ServiceAccountKeyProps, KeyState>(fqn, {
    type: "gcp.serviceAccountKey", inputs: props, dependsOn: props.dependsOn,
    replaceOnChange: ["endpointUrl", "project", "name", "serviceAccount"],
    create: ({ inputs }) => createKey(inputs),
    async read({ inputs, outputs }) {
      if (!outputs)
        return { exists: false };
      const r = await request(inputs, "iam", keyPath(inputs, outputs));
      if (r.status !== 404 && (r.json as KeyState).name !== outputs.name)
        throw new Error("GCP key response identity mismatch");
      return r.status === 404 ? { exists: false } : { exists: true, outputs: { name: outputs.name } };
    },
    update: ({ inputs }) => createKey(inputs),
    async delete({ inputs, outputs }) {
      if (outputs)
        await request(inputs, "iam", keyPath(inputs, outputs), { method: "DELETE" });
    },
  });
}
