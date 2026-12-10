# CoreDNS / SkyDNS

Experimental; requires an **etcd v2-compatible HTTP JSON API**. This is an
explicit alternative to etcd v3's POST-only range gateway, which cannot run in
Vaelrealm's read-only plan phase. It does NOT send GET to `/v3/kv/range`: stock
etcd does not support that.

**Modern CoreDNS uses the etcd v3 keyspace. Native etcd v2 and v3 stores are
separate.** For modern CoreDNS, provision a v2-protocol bridge that reads/writes
the same v3 keys used by CoreDNS. Merely enabling legacy etcd v2 is
insufficient. No bridge is shipped here; this provider is not usable against
stock v3 alone.

```ts
import { coredns } from "./mod.ts";
coredns.record("dns/portal", {
  baseUrl: "https://dns-bridge.example.test",
  name: "portal.example.test",
  member: "primary",
  value: { host: "192.0.2.10", ttl: 60 },
});
```

Contract: GET `/v2/keys/skydns/test/example/portal/primary` returns
`{"node":{"value":"{\"host\":\"192.0.2.10\",\"ttl\":60}"}}`; missing keys
return 404. PUT the same URL with form-encoded `value=<JSON>` upserts; DELETE
removes it. Optional `token: SecretRef` provides bearer authentication at the
bridge. Writes/deletes are idempotent. GET-only reads detect value drift. Each
resource owns one key; deleting it does not delete sibling records.

SkyDNS is not a general DNS zone API. Use `host` for address/target, `text` for
TXT, and native SkyDNS fields for SRV/MX. `member` allows record sets; no member
uses the owner key directly. DNS TTL is not etcd key expiration. Outputs contain
the key and value; do not put credentials in DNS records.

References: https://coredns.io/plugins/etcd/ and https://etcd.io/docs/v2.3/api/
