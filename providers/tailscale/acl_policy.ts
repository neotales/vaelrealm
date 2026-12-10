import { realm } from "vael:realm";
import { object, request } from "./client.ts";
import type { TailscaleAuth } from "./client.ts";

/** Complete JSON policy, not HuJSON. Policy documents must contain no credentials. */
export interface AclPolicyProps extends TailscaleAuth { tailnet: string; policy: Record<string, unknown> }
interface State { id: string }
const path = (p: AclPolicyProps) => `/tailnet/${encodeURIComponent(p.tailnet)}/acl`;
/** Own the complete policy. Destroy intentionally retains it to avoid opening access. */
export function aclPolicy(fqn: string, props: AclPolicyProps) {
  const write = async (p: AclPolicyProps) => {
    await request(p, path(p), { method: "POST", json: p.policy, headers: { Accept: "application/json" } });
    return { outputs: { id: p.tailnet } };
  };
  return realm.resource<AclPolicyProps, State>(fqn, {
    type: "tailscale.aclPolicy", inputs: props, replaceOnChange: ["baseUrl", "tailnet"],
    create: ({ inputs }) => write(inputs),
    update: ({ inputs }) => write(inputs),
    async read({ inputs: p, state }) {
      if (!state)
        return { exists: false };
      const response = await request(p, path(p), { method: "GET", headers: { Accept: "application/json" } });
      if (response.status === 404)
        return { exists: false };
      // Observe only declared policy keys, never unrelated response metadata.
      const data = object(response.json);
      const policy = Object.fromEntries(Object.keys(p.policy).map((key) => [key, data[key]]));
      return { exists: true, outputs: { id: p.tailnet }, observedInputs: { policy } };
    },
    delete() { /* No safe delete operation exists for a tailnet policy. Retain it. */ },
  });
}
