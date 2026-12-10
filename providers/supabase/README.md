# Supabase

Experimental `project`, `secret`, and `edgeFunction` (`supabase.function` alias)
resources from `./mod.ts`. Provide `token: SecretRef`; `baseUrl` defaults to
`https://api.supabase.com/v1`. Read hooks strictly GET.

```ts
import { realm } from "vael:realm";
import { supabase } from "./mod.ts";

supabase.secret("upstream", {
  token: realm.secret("supabase-management-token"),
  projectRef: "project-reference",
  name: "UPSTREAM_TOKEN",
  value: realm.secret("upstream-token"),
});
```

Project DB passwords and secret values require SecretRef. Outputs contain only
identifiers/names; secret-list value fields and function source are never copied
to outputs. Secret reads detect existence only. Function reads observe metadata,
not remote source changes. Keep credentials out of function source.
Changing a project's region, organization, or initial DB password **replaces and
deletes the entire project**. Creation may complete before project readiness.
Names are mutable. Destroy deletes the corresponding remote resource/data.

Functions use Supabase's documented legacy JSON create/update endpoints.
**The create endpoint is deprecated**; modern multipart/ESZIP deployment is not
implemented by this module. Check endpoint availability before adopting it.
No mutation retries or live-service lifecycle qualification. Failed applies can
leave remote resources requiring reconciliation.

Reference: <https://supabase.com/docs/reference/api/introduction>.
