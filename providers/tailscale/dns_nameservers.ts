import { realm } from "vael:realm";
import { nameservers, request } from "./client.ts";
import type { TailscaleAuth } from "./client.ts";

/** Owns the complete global nameserver list of a tailnet. */
export interface DnsNameserversProps extends TailscaleAuth { tailnet: string; dns: string[] }
interface State { id: string }
const path = (p: DnsNameserversProps) => `/tailnet/${encodeURIComponent(p.tailnet)}/dns/nameservers`;
/** Replace global DNS servers. Destroy clears them and can disable MagicDNS. */
export function dnsNameservers(fqn: string, props: DnsNameserversProps) {
  const write = async (p: DnsNameserversProps) => {
    await request(p, path(p), { method: "POST", json: { dns: p.dns } });
    return { outputs: { id: p.tailnet } };
  };
  return realm.resource<DnsNameserversProps, State>(fqn, {
    type: "tailscale.dnsNameservers", inputs: props, replaceOnChange: ["baseUrl", "tailnet"],
    create: ({ inputs }) => write(inputs),
    update: ({ inputs }) => write(inputs),
    async read({ inputs: p, state }) {
      if (!state)
        return { exists: false };
      const response = await request(p, path(p), { method: "GET" });
      if (response.status === 404)
        return { exists: false };
      return { exists: true, outputs: { id: p.tailnet }, observedInputs: { dns: nameservers(response.json) } };
    },
    async delete({ inputs: p, state }) {
      if (state)
        await request(p, path(p), { method: "POST", json: { dns: [] } });
    },
  });
}
