/// <reference path="../providers/types/vael-realm.d.ts" />
import { realm } from "vael:realm";
import { vault } from "vael:realm/vault";
import { dockerProvider } from "../providers/docker/mod.ts";
import { postgres } from "../providers/postgres/mod.ts";

// Explicit, disposable local configuration; no pre-existing state exports.
// Start the loopback PostgreSQL fixture in examples/README.md first.
const config = {
  network: "vrealm-demo",
  container: "vrealm-demo-app",
  image: "alpine:3.21",
  database: "vrealm_demo",
  postgres: { host: "127.0.0.1", port: 15432, user: "postgres", database: "postgres", allowLoopbackPlaintext: true },
};

const network = dockerProvider.network("demo/z-network", { name: config.network });
const app = dockerProvider.container("demo/app", {
  name: config.container,
  image: config.image,
  cmd: ["sleep", "86400"],
  network: config.network,
  dependsOn: [network.fqn],
});
const db = postgres.database("demo/database", {
  conn: { ...config.postgres, password: vault.fromEnv("PG_PASSWORD") },
  name: config.database,
});
realm.export({ network: network.output("id"), app: app.output("id"), database: db.output("name") });
