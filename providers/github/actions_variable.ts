import { declare } from "./client.ts";
import type { GithubAuth } from "./client.ts";

/** Actions variables are public configuration, never secrets. */
export interface ActionsVariableProps extends GithubAuth { owner: string; repository: string; name: string; value: string }
const collection = (p: ActionsVariableProps) => `/repos/${encodeURIComponent(p.owner)}/${encodeURIComponent(p.repository)}/actions/variables`;
/** Manage a repository Actions variable; value is readable by GitHub users. */
export function actionsVariable(fqn: string, props: ActionsVariableProps) {
  return declare(fqn, props, {
    kind: "actionsVariable", replace: ["owner", "repository", "name"], createPath: collection,
    path: (p) => `${collection(p)}/${encodeURIComponent(p.name)}`,
    body: (p) => ({ name: p.name, value: p.value }),
    identity: (_, p) => ({ id: p.name, name: p.name }),
    observe: (data) => ({ name: data.name as string, value: data.value as string }),
  });
}
