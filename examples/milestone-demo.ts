import { realm } from "vael:realm";
import { vault } from "vael:realm/vault";
import { cloudflare } from "../providers/cloudflare/mod.ts";
import { dockerProvider } from "../providers/docker/mod.ts";
import { postgres } from "../providers/postgres/mod.ts";
import { proxmox } from "../providers/proxmox/mod.ts";

// Values are supplied by the deployment configuration, not embedded here.
const config = realm.fromState("demo") as Record<string, string>;
const dns = cloudflare.dnsRecord("demo/dns", {
  token: vault.fromEnv("CLOUDFLARE_TOKEN"), zoneId: config.zoneId,
  name: config.domain, type: "A", content: config.address,
});
const network = dockerProvider.network("demo/network", { name: "demo" });
const app = dockerProvider.container("demo/app", {
  name: "demo-app", image: config.appImage, network: "demo",
});
const db = postgres.database("demo/database", {
  conn: { host: config.pgHost, user: config.pgUser, password: vault.fromEnv("PG_PASSWORD"), database: "postgres" },
  name: "demo",
});
const vm = proxmox.qemuVm("demo/vm", {
  baseUrl: config.pveUrl, tokenId: config.pveTokenId, secret: vault.fromEnv("PVE_TOKEN"),
  node: config.pveNode, vmid: Number(config.vmid), config: { name: "demo-vm" },
});
realm.export({ dns: dns.output("id"), network: network.output("id"), app: app.output("id"), database: db.output("name"), vm: vm.output("vmid") });
