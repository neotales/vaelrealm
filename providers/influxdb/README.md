# InfluxDB

Experimental OSS v2 `bucket` and `org` resources, exported individually and on
`influxdb` from `mod.ts`. Not live-vendor qualified; organization lifecycle is
not supported by every hosted InfluxDB offering.

```ts
import type { SecretRef } from "vael:realm";
import { influxdb } from "./mod.ts";

export function declareOrg(baseUrl: string, token: SecretRef) {
  return influxdb.org("organization", { baseUrl, token, name: "metrics" });
}
```

`baseUrl` is required and includes `/api/v2`. `token` must seal the **complete
preformatted Authorization header**, `Token <tok>`; do not concatenate a
`SecretRef` in TypeScript. Use an operator token for organization administration
and bucket permissions for bucket lifecycle.

POST create, GET read, PATCH update, DELETE destroy. Bucket `orgID` changes
replace the bucket. `retentionSeconds` is required, a nonnegative safe integer;
zero means infinite retention. The server enforces its minimum retention.
Reducing retention can delete old data. Membership/authorizations are unmanaged.

Outputs contain only ID/name. Descriptions and names must be non-secret.
API tokens and arbitrary response properties never enter outputs. GET 404 means
absent; DELETE 404 is accepted; other failures raise `INFLUXDB_HTTP` with status
only. No automatic retries or rollback; failed creates can already exist.
Destroy permanently deletes the bucket/organization and associated data.

Reference: [InfluxDB v2 API](https://docs.influxdata.com/influxdb/v2/api/).
