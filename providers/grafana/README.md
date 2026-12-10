# Grafana

Experimental `folder`, `dashboard`, and `datasource` declarations from `./mod.ts`.
Supply the deployment's `baseUrl` and `token: SecretRef`. This module targets
the legacy `/api/folders`, `/api/dashboards/db`, and `/api/datasources` APIs,
not Grafana's newer Kubernetes-style API. Verify legacy endpoint availability
on your version. Reads only GET; dashboard/folder updates use version checks.

```ts
import { realm } from "vael:realm";
import { grafana } from "./mod.ts";

grafana.folder("observability", {
  baseUrl: "https://grafana.example.com",
  token: realm.secret("grafana-token"),
  uid: "observability",
  title: "Observability",
});
```

UID changes replace resources. Dashboard `model` contains only non-secret JSON;
identity and version are managed separately. Omitted folderUid means root.
Data-source credentials must use `secureJsonData: Record<string, SecretRef>`;
never embed them in URLs or jsonData. Remote secret-value drift is not observable.
Outputs contain only explicit identity/version metadata, never dashboard models
or secure JSON. Folder deletion also deletes contained dashboards.
Mutation retries are disabled; failures may require remote reconciliation.
No live-service lifecycle qualification has been performed.

Reference: <https://grafana.com/docs/grafana/v11.6/developers/http_api/>.
