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
replacing existing rules.

Removing a resource declaration does not delete or forget the remote object.
Restore its declaration to run `destroy`, or explicitly use `state forget <fqn>`
to remove only its state/index entry (and invalidate scope exports). Failed
delete hooks retain state for retry; destroy errors list completed deletions.
Replacements delete using the prior inputs/identity, then create using desired
inputs. If creation fails, the deleted record is removed and the error identifies
that partial outcome; retry apply to create the missing resource.

## Exit codes

- `0` — success.
- `1` — a load, plan, apply, or state failure.
- `2` — `drift --exit-code` found drift or a missing resource.

## Test

```bash
cargo test -p vrealm
```
