# Runner provisioners

```ts
import { runnerProvider } from "./mod.ts";

runnerProvider.localExec("local/config", {
  createCmd: { cmd: "sh", args: ["-c", "printf desired > config.txt"] },
  readCmd: { cmd: "cat", args: ["config.txt"] },
  deleteCmd: { cmd: "rm", args: ["-f", "config.txt"] },
  triggers: { revision: "1" },
  driftPolicy: "autofix",
});
```

`localExec` commands are `LocalRunOptions`; the host adds no shell. `sshExec`
takes `host`, `username`, `auth` and the other SSH connection options alongside
string commands (interpreted by the remote shell). SSH credentials require
`realm.secret(...)` handles. `knownHosts` is document text, not a path; trust
verification is mandatory unless `insecureAcceptHostKey: true` is explicit.

Create/update/delete must exit zero. Reads run with `readOnly: true`: zero
returns a stdout/stderr fingerprint, one means absent, other statuses fail.
Create/update capture the read fingerprint after mutation, allowing no-op
reapplication and out-of-band drift repair. Missing `updateCmd` reruns
`createCmd`; make it idempotent. `triggers` changes cause updates. Without
`readCmd` the resource is stateful but cannot detect external drift.
Without `deleteCmd`, destroy forgets state without reversing effects.

Host calls always fail during load. Plan permits only explicitly read-only
calls; this flag is an assertion, not an OS sandbox. Use trusted provider code.
Both streams are capped at 4 MiB each, and registered secrets are redacted.
The total default deadline is 60 seconds (`timeoutMs`: 1–86,400,000).
A timeout/output failure can leave partial effects. Local cancellation kills
and reaps the direct child, not an entire process tree; avoid detached children.
SSH closes its socket on failure; it cannot guarantee remote process termination.
Telemetry records operation names, duration and status, never commands/hosts.
