# Tailscale

Experimental API v2 `dnsNameservers` and `aclPolicy` resources, exported
individually and on `tailscale` from `mod.ts`. Not live-vendor qualified.

```ts
import type { SecretRef } from "vael:realm";
import { tailscale } from "./mod.ts";

export function declareDns(token: SecretRef, tailnet: string) {
  return tailscale.dnsNameservers("dns", { token, tailnet, dns: [] });
}
```

`token` is a sealed Bearer API/OAuth token. Optional `baseUrl` defaults to
`https://api.tailscale.com/api/v2`. Use DNS write or `policy_file` permissions
as appropriate, with matching read permissions.

- DNS owns the entire global nameserver list. Create/update POST; read GET.
  Destroy POSTs an empty list, which can disable MagicDNS. It does not restore the
  previous list. Prefer a disposable tailnet for qualification.
- ACL create/update POSTs a complete JSON policy (not HuJSON); read uses GET
  with `Accept: application/json`. Only declared policy keys are observed for
  drift. Policies must contain no credentials. Concurrent edits are not protected
  by ETags; use one writer per tailnet.
- **ACL destroy retains the policy**, because deleting/resetting access controls
  could open access. Removing the resource from state does not revoke its rules.
- Base URL/tailnet changes replace resources. Outputs contain only tailnet ID,
  never tokens or policy documents. Read 404 means absent. Failures raise
  `TAILSCALE_HTTP` with status only. No automatic retries or rollback; an errored
  mutation may already have taken effect.

Reference: [official API schema](https://api.tailscale.com/api/v2?outputOpenapiSchema=true).
