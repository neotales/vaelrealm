# vrealm CLI

`vrealm` drives the two-phase Vaelrealm engine from a shell. It owns scope-key
provider resolution and the on-disk scope bootstrap; every planning and mutation decision
comes from `vrealm-js`.

## Commands

```text
vrealm init        [--project <name>] [--stage <stage>] [--dir <path>] [--key-provider <age|password|gcm|aws-kms|azure-kv|gcp-kms>]
vrealm key         <list|add <provider>> [--project <p>] [--stage <s>]
vrealm plan        [file] [--project <p>] [--stage <s>] [--mode reconcile|strict|observe] [--on-drift autofix|error|observe] [--json]
vrealm apply       [file] [--project <p>] [--stage <s>] [--mode reconcile|strict] [--on-drift autofix|error|observe] [--json]
vrealm drift       [file] [--project <p>] [--stage <s>] [--exit-code] [--json]
vrealm destroy     [file] [--project <p>] [--stage <s>] [--json]
vrealm state       <info|list|show <fqn>|forget <fqn>|rebuild-index|exports> [--project <p>] [--stage <s>] [--json]
vrealm force-unlock [--project <p>] [--stage <s>]
```

`file` defaults to `vrealm.ts` in the working directory. `--project` and
`--stage` default to `default`.

## Scope keys and identity

Init creates a UUIDv7 `stateId` once and prints it together with the selected
provider. Re-init authenticates the existing key, preserves the ID/DEK, and
never replaces a lost key with a new one. `state info` prints scope metadata.
Existing metadata or exports count as initialization even without resources;
restore the original keyring rather than rerunning init to replace it.
Exports store reserved `$stateId` metadata on disk, but `state exports` and
`realm.fromState("project@stage")` / `realm.fromState("id:<stateId>")` return
only user exports.
`realm.export` rejects the reserved `$stateId` name during module registration.
Rename any legacy user export with that name before init/key-add migration;
rejection leaves the scope files unchanged.

`scope.keys.json` can contain multiple envelopes for the **same** scope DEK.
`vrealm key list` shows their kinds/IDs without unlocking. `vrealm key add password`
(or another provider) unlocks with any currently available entry, then adds a
wrapped copy using the target provider's environment variables. No resource
files are changed. For example: initialize with age, supply `VREALM_KEY_PASSWORD`,
run `key add password`, then CI can plan/apply with just that password and no
age identity. Do not put passwords, symmetric keys, or tokens on command lines.

`VREALM_KEY_PROVIDER` selects explicitly. Otherwise matching entries are tried
in deterministic order: password, gcm, aws-kms, azure-kv, gcp-kms, age.
New scopes default to age if no provider variables are present. Partially
configured providers cause an explicit error instead of an age fallback.
See [state provider configuration](../../crates/vrealm-state/README.md#dek-providers)
for every variable, KDF parameters, cloud authentication/emulator behavior, and
timeout limits. Sealed `state` inspection commands do not need an unlock key.

When using age, identity resolution order is:

1. `--identity <path>` (global flag),
2. `VREALM_AGE_IDENTITY` (private-key text or a file),
3. `.vrealm/identity.age`.

New age scopes generate `.vrealm/identity.age` with mode `0600` on unix when it
is absent and no recipients/identity override was supplied. Non-age scopes
never generate an age identity. The file contains an age private key; never commit it.
`init` first creates or appends a `.vrealm/` rule in `.gitignore` without
replacing existing rules. An override (`--identity` or `VREALM_AGE_IDENTITY`)
must already exist: `init` never generates a private key at a custom path.

Removing a resource declaration does not delete or forget the remote object.
Restore its declaration to run `destroy`, or explicitly use `state forget <fqn>`
to remove only its state/index entry (and invalidate scope exports). Failed
delete hooks retain state for retry; destroy errors list completed deletions.
Changing a tracked resource's provider type at the same FQN is refused by
plan, apply, and destroy; restore its original type or explicitly forget its state.
Replacements delete using the prior inputs/identity, then create using desired
inputs. If creation fails, the deleted record is removed and the error identifies
that partial outcome; retry apply to create the missing resource.
Last-applied resolved inputs are persisted separately from the symbolic graph,
with the same secret sealing rules. Ephemeral output references stay symbolic,
never snapshot their values, and resolve against each operation's fresh session.
Older records without a resolved identity remain readable, but persistent
references block remote hooks rather than guessing their old identity from a
potentially replaced parent.

Drift reports observed remote differences or untracked resources, not pending
local input edits. A local-only edit can appear as an action in drift JSON while
`drifted` remains false and `--exit-code` returns 0.
Reads look up the last-applied identity, not a proposed local rename.
`--on-drift error` and `driftPolicy: "error"` refuse apply on observed drift even
when simultaneous local edits plan an update or replacement.

## Exit codes

Final errors scrub registered engine secrets, including graph names and resource
names in hook failures, before reaching stderr.

- `0` — success.
- `1` — a load, plan, apply, or state failure.
- `2` — `drift --exit-code` found drift or a missing resource.

## Test

```bash
cargo test -p vrealm
```
