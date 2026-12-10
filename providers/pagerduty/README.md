# PagerDuty

Experimental `service` and `escalationPolicy` resources from `./mod.ts`.
`baseUrl` defaults to `https://api.pagerduty.com`; requests select REST API v2.
Provide `authorization: SecretRef` whose **stored secret value** is already
`Token token=<api-key>`. The handle is passed directly as the Authorization
header: JavaScript never resolves or concatenates the API key.

```ts
import { realm } from "vael:realm";
import { pagerduty } from "./mod.ts";

pagerduty.service("alerts", {
  authorization: realm.secret("pagerduty-authorization"),
  name: "Service alerts",
  escalationPolicyId: "POLICY_ID",
});
```

Reads only GET. Outputs contain only IDs and names, not integration keys or full
service responses. Escalation rules project user/schedule references without API
metadata. Destroy removes the remote resource; in-use policies may reject it.
Mutation retries are disabled. Failure can leave remote changes requiring
reconciliation. No live-service lifecycle qualification has been performed.

Reference: <https://developer.pagerduty.com/api-reference/>.
