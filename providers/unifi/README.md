# UniFi Network

Experimental `network`, `wlan`, and `firewallRule` resources from `./mod.ts`.
Supply the controller-root `baseUrl` and `apiKey: SecretRef`; `site` defaults
to `default`. Requests use `/proxy/network/api/s/{site}/rest/` with the
`X-API-KEY` header as requested. **API-key acceptance on these legacy endpoints
is controller/version dependent and unverified.** They are not the official
`/integration/v1` endpoints. Controllers requiring session-cookie/CSRF
authentication are not supported. Check your controller's integration docs
before use; no login mutation occurs in plan.

```ts
import { realm } from "vael:realm";
import { unifi } from "./mod.ts";

unifi.network("isolated", {
  baseUrl: "https://controller.example.com",
  apiKey: realm.secret("unifi-api-key"),
  name: "Isolated",
  purpose: "vlan-only",
  vlan_enabled: true,
  vlan: 100,
});
```

Read hooks only GET, and both HTTP and `meta.rc` errors are checked.
`insecureSkipVerify: true` explicitly opts into untrusted controller TLS
certificates; default is false. Prefer installing a trusted certificate.
WLAN PSKs use `x_passphrase: SecretRef`; outputs only contain ID/name and never
the controller's echoed passphrase. Remote passphrase drift is not observable.
Changes can disconnect clients, reprovision APs, or remove firewall protection.
These legacy resources are not zone-based firewall policies.
No mutation retries or live-controller qualification have been performed.

References:
- <https://help.ui.com/hc/en-us/articles/30076656117655-Getting-Started-with-the-Official-UniFi-API>
- Legacy compatibility reference: <https://github.com/ubiquiti-community/py-unifi>
