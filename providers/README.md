# Providers

Each provider imports host capabilities from `vael:realm` modules. Import
locally, for example `./providers/cloudflare/mod.ts`, or remotely with
`gh:neotales/vaelrealm@dev/providers/cloudflare/mod.ts`. Docker, Postgres,
Proxmox and Floci use the same pattern with their respective directory names.

See each provider's README and `examples/milestone-demo.ts`. The declarations
in `types/vael-realm.d.ts` describe host-provided interfaces for type checking.
