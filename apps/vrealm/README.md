# vrealm CLI

`vrealm` drives the two-phase Vaelrealm engine from a shell. It owns the age
identity and the on-disk scope bootstrap; every planning and mutation decision
comes from `vrealm-js`.

## Commands

```text
vrealm init        [--project <name>] [--stage <stage>] [--dir <path>]
vrealm plan        [file] [--project <p>] [--stage <s>] [--mode reconcile|strict|observe] [--on-drift autofix|error|observe] [--json]
vrealm apply       [file] [--project <p>] [--stage <s>] [--mode reconcile|strict] [--on-drift autofix|error|observe] [--json]
vrealm drift       [file] [--project <p>] [--stage <s>] [--exit-code] [--json]
vrealm destroy     [file] [--project <p>] [--stage <s>] [--json]
vrealm state       <list|show <fqn>|forget <fqn>|rebuild-index|exports> [--project <p>] [--stage <s>] [--json]
vrealm force-unlock [--project <p>] [--stage <s>]
```

`file` defaults to `vrealm.ts` in the working directory. `--project` and
`--stage` default to `default`.

## Identity

The scope key is wrapped to one age identity. Resolution order:

1. `--identity <path>` (global flag),
2. `VREALM_AGE_IDENTITY`,
3. `.vrealm/identity.age`.

`vrealm init` generates `.vrealm/identity.age` with mode `0600` on unix when it
is absent. The file contains an age private key; never commit it.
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

- `0` — success.
- `1` — a load, plan, apply, or state failure.
- `2` — `drift --exit-code` found drift or a missing resource.

## Test

```bash
cargo test -p vrealm
```
