# Vaelrealm

Default branch is `dev`. Do not create `main` or `master`.

## TypeScript style

Do not write single-line `if (...) <statement>` in TypeScript; place the body on the next line.

## Gates

Run these before committing:

- `cargo test --workspace`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo fmt --all -- --check`

`unsafe_code` is `forbid` in `[workspace.lints.rust]`. Do not weaken it.

## Layout

Library crates live in `crates/`. Shipped binaries belong in `apps/` when they exist. Local cache and lock files stay under `.vrealm/` and are gitignored.
