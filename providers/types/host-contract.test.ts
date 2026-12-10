/// <reference path="./vael-realm.d.ts" />
// Checked by Deno and executed by the CLI smoke suite with synthetic env values.
import { realm } from "vael:realm";
import type { EphemeralSecretRef, SecretRef } from "vael:realm";
import { vault } from "vael:realm/vault";

function assert(condition: boolean): asserts condition {
  if (!condition)
    throw new Error("embedded host contract mismatch");
}

const aws: { accessKeyId: string; secretAccessKey: SecretRef; sessionToken: EphemeralSecretRef | null } = vault.awsFromEnv();
assert(typeof aws.accessKeyId === "string");
assert(typeof aws.secretAccessKey.$vaelSecret === "string");
assert(aws.sessionToken === null || typeof aws.sessionToken.$vaelEphemeralSecret === "string");
assert(Object.keys(aws).sort().join(",") === "accessKeyId,secretAccessKey,sessionToken");

const azure: { tenantId: string; clientId: string; clientSecret: SecretRef } = vault.azureFromEnv();
assert(typeof azure.tenantId === "string" && typeof azure.clientId === "string");
assert(typeof azure.clientSecret.$vaelSecret === "string");
assert(Object.keys(azure).sort().join(",") === "clientId,clientSecret,tenantId");

const uriGetter: (uri: string) => SecretRef = vault.getUri;
let rejected = false;
try { uriGetter("nv://fixture/missing"); } catch { rejected = true; }
assert(rejected); // The CLI does not offer driver registration.

const sync: number = realm.telemetry.span("sync-contract", {}, () => 7);
const asyncValue: Promise<number> = realm.telemetry.span("async-contract", {}, async () => 9);
assert(sync === 7 && await asyncValue === 9);

const session = realm.ephemeral("contract/session", {
  open() { return { id: "in-memory" }; },
  close(outputs) { assert(outputs.id === "in-memory"); },
});
realm.resource("contract/consumer", {
  type: "test.contract",
  inputs: { session: session.output("id") },
  create({ inputs }) {
    assert(String(inputs.session) === "in-memory");
    return { outputs: { ok: true, sessionPresent: aws.sessionToken !== null } };
  },
  delete() {},
});
