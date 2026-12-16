# Docker provider

Import `dockerProvider` from `./providers/docker/mod.ts` (or
`gh:vaelworks/vaelrealm@dev/providers/docker/mod.ts`). The Rust host supplies
`vael:realm/docker`; Docker must be available locally or through `host`.

```ts
import { realm } from "vael:realm";
import { dockerProvider } from "./providers/docker/mod.ts";

dockerProvider.stack("app", {
  name: "demo",
  network: { driver: "bridge", internal: true, labels: { app: "demo" } },
  volumes: { data: { driver: "local", labels: { app: "demo" } } },
  images: { base: { image: "alpine:3.21" } },
  services: {
    worker: {
      image: "base", cmd: ["sleep", "3600"],
      env: { TOKEN: realm.secret("synthetic-example") },
      mounts: [{ source: "data", target: "/data" }],
      restartPolicy: "unless-stopped",
    },
    sidecar: { image: "base", cmd: ["sleep", "3600"], dependsOn: ["worker"] },
  },
});
```

## Resources

- `image(fqn, { image, platform?, host?, dependsOn? })` pulls on create,
  inspects on read, and removes the **reference** on destroy without forcing
  removal of other tags. Outputs: `id`, `digest` (first repository digest,
  falling back to content ID), `repoTags`, `repoDigests`. This owns the local
  reference: do not share its lifecycle with unmanaged containers.
- `network(fqn, { name, driver?, internal?, labels?, options?, host?, dependsOn? })`
  outputs `id`. Name, driver, internal, labels, options and host changes replace.
- `volume(fqn, { name, driver?, labels?, driverOpts?, host?, dependsOn? })`
  outputs `name`. Name, driver, labels, driverOpts and host changes replace.
  **Replacement/destroy deletes volume data. Back up data first.**
- `container(fqn, props)` outputs `id` and `running`. Config accepts `name`,
  `image`, `cmd`, `entrypoint`, `workingDir`, `user`, `hostname`, `env`,
  `labels`, `ports`, `mounts`, `network`, `restartPolicy`, `host`, `dependsOn`
  and `driftPolicy`. Ports map `"80/tcp"` to host port (zero selects a free
  port), bound to loopback only. Mounts are `{ source, target, readOnly? }`
  with named volume or bind-path sources. Restart policy is `no`, `always`,
  `unless-stopped`, or `on-failure`. All create-only settings replace
  **delete-old then create-new**, including env, labels, mounts and command.
  Autofix restarts a stopped container; missing containers are recreated.
  Reads track existence, ID and running state, not arbitrary config tampering.

Every resource accepts explicit dependencies. Network and volume settings are
immutable in the Docker API, so labels/options also require replacement rather
than a no-op update.

## Stack wiring

`stack(fqn, props)` returns `{ network, volumes, images, services }` handles.
It creates one shared network, named volumes, optional managed images and
services. Default names are `${name}-network`, `${name}-${volumeKey}` and
`${name}-${serviceKey}`; each spec can override its name. Service `image`
matching an `images` key uses that image; mount `source` matching a `volumes`
key uses that named volume. Other values refer to external resources.
`dependsOn` service keys become service FQNs; other strings remain external FQNs.
Dependencies wire image/network/volume creation before consumers and reverse
teardown: services, volumes, network. Service dependencies enforce ordering,
not health/readiness. Cycles are rejected by the engine before mutation.
Partial failures remain visible for reconciliation; no transactional rollback
or Compose YAML parsing is promised.

## Safety and live verification

Plan/drift can inspect but cannot mutate Docker; load cannot call Docker.
Use `realm.secret(...)` in env for encrypted state. Raw `inspectContainer`
deliberately returns `Config.Env: null` for **all** env entries, even from a
different engine/secret arena; known secrets in other response strings are also
redacted. Docker administrators still see env through the daemon. Provider
outputs never persist raw inspection documents.

Run `cargo test -p vrealm-js --test docker_full_live_e2e -- --nocapture`.
The live lane requires Docker, uses unique names and panic-safe cleanup, and
checks lifecycle, no-op reapply, replacement, secret sealing, drift policies
and dependency-ordered teardown.
