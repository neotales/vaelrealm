import { declare, id } from "./client.ts";
import type { GitlabAuth } from "./client.ts";
import type { SecretRef } from "vael:realm";

/** Variable values require a sealed handle and are never read back into state. */
export interface VariableProps extends GitlabAuth { project: string; key: string; value: SecretRef; environment_scope?: string; protected?: boolean; masked?: boolean; raw?: boolean }
const collection = (p: VariableProps) => `/projects/${encodeURIComponent(p.project)}/variables`;
/** Manage one environment-scoped variable. Value drift cannot be observed safely. */
export function variable(fqn: string, props: VariableProps) {
  if (!/^[A-Za-z0-9_]{1,255}$/.test(props.key))
    throw new Error("GITLAB_INPUT: invalid variable key");
  return declare(fqn, props, {
    kind: "variable", replace: ["project", "key", "environment_scope"],
    createPath: collection,
    path: (p) => `${collection(p)}/${encodeURIComponent(p.key)}?filter%5Benvironment_scope%5D=${encodeURIComponent(p.environment_scope ?? "*")}`,
    body: (p) => ({ key: p.key, value: p.value, environment_scope: p.environment_scope ?? "*", protected: p.protected, masked: p.masked, raw: p.raw }),
    identity: (data) => ({ id: id(data.key) }),
    observe: (data) => ({ key: id(data.key), environment_scope: id(data.environment_scope), protected: data.protected as boolean, masked: data.masked as boolean, raw: data.raw as boolean }),
  });
}
