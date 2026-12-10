import { projectPath, restResource } from "./resource.ts";
import type { RestProps } from "./resource.ts";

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
