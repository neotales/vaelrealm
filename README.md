# Vaelrealm

Vaelrealm (`vrealm`) is a stateful infrastructure engine. It plans a resource graph, then stores each resource as canonical JSON with per-field encryption so unchanged secrets do not churn a git diff.

## Workspace

- `crates/vrealm-core` — resource IR, deterministic DAG planner, secret handles, telemetry hooks
- `crates/vrealm-state` — multi-provider DEK keyrings (age, password, AES-GCM, AWS/Azure/GCP KMS), immutable UUIDv7 state IDs, field AEAD, local filesystem backend, rebuildable SQLite index
- `crates/vrealm-js` — embedded QuickJS host modules (`vael:realm*`) and the two-phase engine
- [CLI](apps/vrealm/README.md) — commands, identity and exit codes
- [Providers](providers/README.md) — local TypeScript imports and qualification limits
- [Examples](examples/README.md) — fresh-scope local demo, setup and cleanup

## Build and test

```bash
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all -- --check
```

The default branch is `dev`. `unsafe_code` is forbidden workspace-wide.
