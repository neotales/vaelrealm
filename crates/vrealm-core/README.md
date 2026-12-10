# vrealm-core

Planning types and pure functions for Vaelrealm: the resource IR, a deterministic dependency graph, in-memory secret handles, and a small telemetry sink.

## What it owns

- `ResourceSpec`, `ResourceRecord`, and the drift / execution enums the planner matches on.
- `ResourceGraph` builds a DAG from explicit `depends_on` edges and `$vaelRef` markers, rejects cycles by name, and returns apply and destroy order.
- `compute_input_hash` is a blake3 digest over canonical JSON, so key order does not change the hash.
- `diff_resource` turns a spec, prior state, and an optional remote observation into one `PlanAction`.
- `SecretVaultArena` keeps plaintext in `Zeroizing` strings and round-trips handles as `{"$vaelSecret":"<id>"}`.
- Handles contain OS-random arena and capability nonces; arena entries own their persistent/ephemeral class.
- `TelemetrySink` is an in-process hook. It does not pull an OpenTelemetry SDK.
- `RedactingTelemetrySink` scrubs every textual event field before forwarding.
  Structured JSON must be scrubbed before serialization with `SecretRedactor::scrub_json`.
  Registered redactor entries are zeroizing strings, borrowed during scrubbing.

## Test

```bash
cargo test -p vrealm-core
```
