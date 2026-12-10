# Datadog

Experimental API v1 `monitor` and `dashboard` resources, exported individually
and on `datadog` from `mod.ts`. Not live-vendor qualified.

```ts
import type { SecretRef } from "vael:realm";
import { datadog } from "./mod.ts";

export function declareDashboard(apiKey: SecretRef, applicationKey: SecretRef) {
  return datadog.dashboard("overview", {
    apiKey, applicationKey, title: "Overview", layout_type: "ordered", widgets: [],
  });
}
```

Both keys require `SecretRef` and are passed as `DD-API-KEY` and
`DD-APPLICATION-KEY` headers. Optional `baseUrl` defaults to
`https://api.datadoghq.com/api/v1`; override it for other Datadog sites. Application
keys need monitor/dashboard read/write permissions.

Both resources use POST create, GET read, PUT update, DELETE destroy. Monitor
type and dashboard layout changes replace resources. Monitor drift observes
name/type/query/message/tags, not options; dashboard drift observes
title/layout/description, not widgets. Caller input changes still apply.

Only IDs enter outputs. Queries, messages, widget definitions, descriptions and
tags must contain no credentials. Arbitrary vendor response fields are not
persisted. Read 404 means absent; DELETE 404 is accepted; other failures raise
`DATADOG_HTTP` with status only. No automatic retries or rollback: a mutation
that errors may already have taken effect. Destroy removes monitoring or
dashboard configuration.

Reference: [monitors](https://docs.datadoghq.com/api/latest/monitors/) and
[dashboards](https://docs.datadoghq.com/api/latest/dashboards/).
