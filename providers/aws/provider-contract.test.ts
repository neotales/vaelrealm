/// <reference path="../types/vael-realm.d.ts" />
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { Buffer } from "node:buffer";

type Context = { inputs: Record<string, unknown>; state: Record<string, unknown> | null; etag: string; fqn?: string };
type Result = { outputs?: Record<string, unknown>; etag?: string; exists?: boolean; observedInputs?: Record<string, unknown> };
interface Definition {
  inputs: Record<string, unknown>;
  create(ctx: Context): Promise<Result>;
  read(ctx: Context): Promise<Result>;
  update(ctx: Context): Promise<Result>;
  delete(ctx: Context): Promise<void>;
  batchRead(items: Context[]): Promise<Record<string, Result>>;
}
interface Response { status: number; ok: boolean; json: unknown; text: string; headers: Record<string, string>; notModified: boolean }
const response = (json: unknown = {}, status = 200, text = ""): Response => ({ status, ok: status >= 200 && status < 300, json, text, headers: {}, notModified: false });

test("AWS wave two: EC2 Describe reads are GET and mutations remain POST", async () => {
  const body = "<vpcId>vpc-test</vpcId><cidrBlock>10.0.0.0/16</cidrBlock><tagSet><item><key>Name</key><value>remote</value></item></tagSet>";
  const f = await fixture("./ec2.ts", async () => response(null, 200, body));
  try {
    const inputs = { region: "us-east-1", cidrBlock: "10.0.0.0/16", name: "desired" };
    f.loaded.vpc("fixture", inputs);
    const read = await f.def().read({ inputs, state: { id: "vpc-test" }, etag: "" });
    assert.equal(read.outputs?.name, "remote", "reads must not echo desired tags");
    assert.equal(f.calls[0].method, "GET");
    assert.match(String(f.calls[0].url), /Action=DescribeVpcs/);
    await f.def().create({ inputs, state: null, etag: "" });
    assert.equal(f.calls[1].method, "POST");
    assert.match(String(f.calls[1].body), /Action=CreateVpc/);
    assert.equal(f.calls[2].method, "POST");
    assert.match(String(f.calls[2].body), /Action=CreateTags/);
  } finally { f.close(); }
});

test("AWS wave two: ECS and Cognito JSON Describe reads opt into read-only authority", async () => {
  for (const [file, symbol, inputs, state, body, target] of [
    ["ecs.ts", "ecsCluster", { name: "worker" }, {}, { clusters: [{ clusterName: "worker", clusterArn: "arn:cluster", status: "ACTIVE" }], failures: [] }, "AmazonEC2ContainerServiceV20141113.DescribeClusters"],
    ["ecs.ts", "ecsTaskDefinition", { family: "worker", containerDefinitions: [] }, { arn: "arn:task" }, { taskDefinition: { family: "worker", taskDefinitionArn: "arn:task", status: "ACTIVE", containerDefinitions: [] } }, "AmazonEC2ContainerServiceV20141113.DescribeTaskDefinition"],
    ["ecs.ts", "ecsService", { name: "worker", cluster: "cluster", taskDefinition: "arn:task", desiredCount: 0 }, {}, { services: [{ serviceName: "worker", serviceArn: "arn:service", clusterArn: "arn:cluster", taskDefinition: "arn:task", desiredCount: 0, status: "ACTIVE" }], failures: [] }, "AmazonEC2ContainerServiceV20141113.DescribeServices"],
    ["cognito.ts", "cognitoUserPool", { name: "pool" }, { id: "pool-id" }, { UserPool: { Id: "pool-id", Arn: "arn:pool", Name: "pool", MfaConfiguration: "OFF" } }, "AWSCognitoIdentityProviderService.DescribeUserPool"],
    ["cognito.ts", "cognitoUserPoolClient", { userPoolId: "pool-id", name: "public" }, { id: "client-id" }, { UserPoolClient: { ClientId: "client-id", UserPoolId: "pool-id", ClientName: "public", ClientSecret: "must-not-escape" } }, "AWSCognitoIdentityProviderService.DescribeUserPoolClient"],
  ] as const) {
    const f = await fixture(`./${file}`, async () => response(body));
    try {
      const props = { ...inputs, region: "us-east-1" };
      f.loaded[symbol]("fixture", props);
      const read = await f.def().read({ inputs: props, state, etag: "" });
      assert.equal(read.exists, true);
      assert.equal(f.calls[0].method, "POST");
      assert.equal(f.calls[0].awsReadOnly, true);
      assert.equal((f.calls[0].headers as Record<string, string>)["x-amz-target"], target);
      assert.ok(!JSON.stringify(read).includes("must-not-escape"));
    } finally { f.close(); }
  }
});

test("AWS wave two: ECS HTTP-200 authorization failures are not absence", async () => {
  const f = await fixture("./ecs.ts", async () => response({ clusters: [], failures: [{ reason: "ACCESS_DENIED" }] }));
  try {
    const inputs = { region: "us-east-1", name: "worker" };
    f.loaded.ecsCluster("fixture", inputs);
    await assert.rejects(f.def().read({ inputs, state: null, etag: "" }), /read failed/);
  } finally { f.close(); }
});

test("AWS wave two: Route 53 escapes XML and normalizes zone IDs/names", async () => {
  const f = await fixture("./route53.ts", async () => response(null, 200, "<HostedZone><Id>/hostedzone/ZTEST</Id><Name>example.test.</Name><Config><Comment>a &amp; b</Comment></Config></HostedZone>"));
  try {
    const inputs = { region: "us-east-1", name: "example.test", callerReference: "stable", comment: "a & b" };
    f.loaded.hostedZone("fixture", inputs);
    const created = await f.def().create({ inputs, state: null, etag: "" });
    assert.equal(created.outputs?.id, "ZTEST");
    assert.equal(created.outputs?.comment, "a & b");
    assert.match(String(f.calls[0].body), /a &amp; b/);
    await f.def().read({ inputs, state: created.outputs!, etag: "" });
    assert.equal(f.calls[1].method, "GET");
    assert.match(String(f.calls[1].url), /hostedzone\/ZTEST$/);
  } finally { f.close(); }
});

test("AWS wave two: Lambda reads are GET and outputs exclude code URLs/environment", async () => {
  const f = await fixture("./lambda.ts", async () => response({ Configuration: { FunctionName: "worker", FunctionArn: "arn:function", Role: "arn:role", Runtime: "python3.12", Handler: "index.handler", CodeSha256: "digest", Environment: { Variables: { token: "must-not-escape" } } }, Code: { Location: "must-not-escape" } }));
  try {
    const inputs = { region: "us-east-1", name: "worker", role: "arn:role", runtime: "python3.12", handler: "index.handler", zipFile: "non-secret-source" };
    f.loaded.lambdaFunction("fixture", inputs);
    const read = await f.def().read({ inputs, state: null, etag: "" });
    assert.equal(f.calls[0].method, "GET");
    assert.ok(!JSON.stringify(read).includes("must-not-escape"));
  } finally { f.close(); }
});

test("AWS wave two: Lambda autofix restores every observed configuration field and source", async () => {
  const config = { FunctionName: "worker", FunctionArn: "arn:function", Role: "arn:role", Runtime: "python3.12", Handler: "index.handler", CodeSha256: "digest", Description: "managed" };
  const f = await fixture("./lambda.ts", async () => response(config));
  try {
    const inputs = { region: "us-east-1", name: "worker", role: "arn:role", runtime: "python3.12", handler: "index.handler", zipFile: "non-secret-source", description: "managed" };
    f.loaded.lambdaFunction("fixture", inputs);
    await f.def().update({ inputs, state: { name: "worker" }, etag: "" });
    assert.deepEqual(f.calls[0].json, { Role: inputs.role, Runtime: inputs.runtime, Handler: inputs.handler, Description: inputs.description });
    assert.match(String(f.calls[1].url), /\/functions\/worker\/code$/);
    assert.deepEqual(f.calls[1].json, { ZipFile: inputs.zipFile });
  } finally { f.close(); }
});

/** Load real provider sources with only host imports replaced, so tests need no live credentials/daemon. */
async function fixture(file: string, handler: (request: Record<string, unknown>) => Promise<Response> = async () => response(), docker: Record<string, unknown> = {}) {
  let definition: Definition;
  const calls: Record<string, unknown>[] = [];
  const host = {
    realm: {
      resource(_fqn: string, def: Definition) { definition = def; return { fqn: _fqn }; },
      secret(_value: string) { return { $vaelSecret: "sealed-fixture" }; },
    },
    http: {
      async request(options: Record<string, unknown>) { calls.push(options); return await handler(options); },
      async get(url: string, options: Record<string, unknown> = {}) { const request = { ...options, url, method: "GET" }; calls.push(request); return await handler(request); },
    },
    docker,
  };
  const id = `providerTest${Math.random().toString(16).slice(2)}`;
  (globalThis as unknown as Record<string, unknown>)[id] = host;
  const cache = new Map<string, string>();
  async function moduleUrl(url: URL): Promise<string> {
    const cached = cache.get(url.href); if (cached)
      return cached;
    let source = await readFile(url, "utf8");
    const paths = [...source.matchAll(/from "([^"]+)"/g)].map((match) => match[1]);
    for (const path of new Set(paths)) {
      let replacement: string;
      if (path.startsWith("vael:realm")) {
        const name = path === "vael:realm" ? "realm" : path.split("/").pop();
        replacement = `data:text/javascript;base64,${Buffer.from(`export const ${name} = globalThis[${JSON.stringify(id)}].${name};`).toString("base64")}`;
      } else if (path.startsWith("."))
        replacement = await moduleUrl(new URL(path, url));
      else continue;
      source = source.split(`from "${path}"`).join(`from "${replacement}"`);
    }
    // Bun treats TypeScript data URLs as text; Deno transpiles them natively.
    const runtime = globalThis as unknown as { Bun?: { Transpiler: new (options: { loader: "ts" }) => { transformSync(source: string): string } } };
    const result = runtime.Bun
      ? `data:text/javascript;base64,${Buffer.from(new runtime.Bun.Transpiler({ loader: "ts" }).transformSync(source)).toString("base64")}`
      : `data:application/typescript;base64,${Buffer.from(source).toString("base64")}`;
    cache.set(url.href, result);
    return result;
  }
  const loaded = await import(await moduleUrl(new URL(file, import.meta.url)));
  assert.ok(!("default" in loaded && typeof loaded.default === "string"), "Provider fixture was loaded as text, not executable code");
  return { loaded, calls, def: () => definition!, close: () => { delete (globalThis as unknown as Record<string, unknown>)[id]; } };
}

test("Kubernetes secrets: allowlisted outputs on every lifecycle path, fresh versions retained", async () => {
  const raw = { metadata: { name: "fixture", namespace: "default", uid: "uid", resourceVersion: "fresh", annotations: { lastApplied: "do-not-persist" } }, data: { token: "do-not-persist" }, stringData: { password: "do-not-persist" } };
  const f = await fixture("../k8s/client.ts", async (request) => response(String(request.url).endsWith("/secrets") && !request.method ? { items: [raw] } : raw));
  try {
    const inputs = { baseUrl: "https://cluster.invalid", token: { $vaelSecret: "token" }, name: "fixture", manifest: {} };
    f.loaded.declare("fixture", inputs, "secret", "/api/v1", "secrets");
    const ctx = { inputs, state: null, etag: "" };
    const expected = { name: "fixture", namespace: "default", uid: "uid", resourceVersion: "fresh", keys: ["password", "token"] };
    for (const operation of [() => f.def().create(ctx), () => f.def().read(ctx), () => f.def().update({ ...ctx, state: expected })]) {
      const result = await operation();
      assert.deepEqual(result.outputs, expected);
      assert.equal(result.etag, "fresh");
      assert.ok(!JSON.stringify(result).includes("do-not-persist"));
    }
    const batch = await f.def().batchRead([{ ...ctx, fqn: "fixture" }]);
    assert.deepEqual(batch.fixture.outputs, expected);
    await f.def().delete({ ...ctx, state: expected });
    const update = f.calls.find((call) => call.method === "PUT")!;
    assert.equal(((update.json as { metadata: { resourceVersion: string } }).metadata).resourceVersion, "fresh");
    assert.deepEqual(f.calls.at(-1)?.json, { preconditions: { resourceVersion: "fresh" } });
  } finally { f.close(); }
});

test("Kubernetes namespace: cluster-scoped collection and no namespace in metadata", async () => {
  const f = await fixture("../k8s/client.ts", async () => response({ metadata: { name: "team", resourceVersion: "2" } }));
  try {
    const inputs = { baseUrl: "https://cluster.invalid", name: "team", namespace: "ignored", manifest: { metadata: { namespace: "must-strip" } } };
    f.loaded.declare("fixture", inputs, "namespace", "/api/v1", "namespaces", true);
    await f.def().create({ inputs, state: null, etag: "" });
    assert.equal(f.calls[0].url, "https://cluster.invalid/api/v1/namespaces");
    assert.equal((f.calls[0].json as { metadata: { namespace?: string } }).metadata.namespace, undefined);
  } finally { f.close(); }
});

test("Kubernetes Secret registration seals literal inputs without mutating the caller", async () => {
  const f = await fixture("../k8s/secret.ts");
  try {
    const manifest = { data: { encoded: "sensitive-base64" }, stringData: { token: "sensitive-value" }, metadata: { annotations: { "kubectl.kubernetes.io/last-applied-configuration": "sensitive-copy", safe: "retained" } } };
    f.loaded.secret("fixture", { baseUrl: "https://cluster.invalid", name: "fixture", manifest });
    const serialized = JSON.stringify(f.def().inputs);
    assert.ok(!serialized.includes("sensitive"));
    assert.ok(serialized.includes("$vaelSecret"));
    assert.ok(serialized.includes("retained"));
    assert.equal(manifest.stringData.token, "sensitive-value");
    assert.ok("kubectl.kubernetes.io/last-applied-configuration" in manifest.metadata.annotations);
  } finally { f.close(); }
});

test("AWS Query: SQS/SNS/IAM reads use GET; writes remain POST; production unsigned endpoint fails closed", async () => {
  const f = await fixture("./client.ts");
  try {
    for (const [service, action] of [["sqs", "GetQueueUrl"], ["sns", "GetTopicAttributes"], ["iam", "GetRole"]]) {
      await f.loaded.queryRequest({ region: "us-east-1" }, service, action, { Name: "with & symbols" }, true);
      assert.equal(f.calls.at(-1)?.method, "GET");
      assert.ok(String(f.calls.at(-1)?.url).includes(`Action=${action}`));
      assert.ok(String(f.calls.at(-1)?.url).includes("with%20%26%20symbols"));
    }
    await f.loaded.queryRequest({ region: "us-east-1" }, "sns", "CreateTopic", { Name: "fixture" });
    assert.equal(f.calls.at(-1)?.method, "POST");
    await assert.rejects(() => f.loaded.queryRequest({ region: "us-east-1" }, "sns", "CreateTopic", { Name: "fixture" }, true), /read operation/);
    await assert.rejects(() => f.loaded.request({ region: "us-east-1", endpointUrl: "https://sns.us-east-1.amazonaws.com" }, "sns", "/"), /loopback/);
    assert.equal(f.loaded.xmlValue("<QueueUrl>http://local/?a=1&amp;b=2</QueueUrl>", "QueueUrl"), "http://local/?a=1&b=2");
  } finally { f.close(); }
});

test("AWS JSON protocols: versioned targets and POST-only reads are not disguised as GET", async () => {
  const f = await fixture("./client.ts");
  try {
    for (const [service, operation, target, contentType] of [
      ["dynamodb", "DescribeTable", "DynamoDB_20120810.DescribeTable", "application/x-amz-json-1.0"],
      ["ssm", "GetParameter", "AmazonSSM.GetParameter", "application/x-amz-json-1.1"],
      ["kms", "DescribeKey", "TrentService.DescribeKey", "application/x-amz-json-1.1"],
      ["secretsmanager", "DescribeSecret", "secretsmanager.DescribeSecret", "application/x-amz-json-1.1"],
      ["logs", "DescribeLogGroups", "Logs_20140328.DescribeLogGroups", "application/x-amz-json-1.1"],
      ["events", "DescribeRule", "AWSEvents.DescribeRule", "application/x-amz-json-1.1"],
      ["ecr", "DescribeRepositories", "AmazonEC2ContainerRegistry_V20150921.DescribeRepositories", "application/x-amz-json-1.1"],
      ["kinesis", "DescribeStreamSummary", "Kinesis_20131202.DescribeStreamSummary", "application/x-amz-json-1.1"],
    ]) {
      await f.loaded.jsonRequest({ region: "us-east-1" }, service, operation, {}, { awsReadOnly: true });
      const call = f.calls.at(-1)!;
      assert.equal(call.method, "POST");
      assert.equal(call.awsReadOnly, true);
      assert.equal((call.headers as Record<string, string>)["x-amz-target"], target);
      assert.equal((call.headers as Record<string, string>)["content-type"], contentType);
    }
    await f.loaded.jsonRequest({ region: "us-east-1" }, "dynamodb", "CreateTable", {});
    assert.equal(f.calls.at(-1)?.awsReadOnly, undefined);
  } finally { f.close(); }
});

test("Azure routing: only exact loopback origins normalize; production requires token and preserves HTTPS", async () => {
  const f = await fixture("../azure/client.ts");
  try {
    assert.equal(f.loaded.endpoint({ accountName: "demo" }, "blob"), "http://127.0.0.1:4577/demo");
    assert.equal(f.loaded.endpoint({ accountName: "demo", endpointUrl: "http://localhost:4577/" }, "queue"), "http://localhost:4577/demo-queue");
    assert.equal(f.loaded.endpoint({ accountName: "demo", endpointUrl: "http://localhost:4577/demo-keyvault/" }, "keyvault"), "http://localhost:4577/demo-keyvault");
    assert.throws(() => f.loaded.endpoint({ accountName: "demo", endpointUrl: "http://localhost.attacker.invalid:4577" }, "blob"), /HTTPS/);
    assert.throws(() => f.loaded.endpoint({ accountName: "demo", endpointUrl: "http://localhost:4577/wrong" }, "blob"), /incompatible/);
    assert.equal(f.loaded.endpoint({ accountName: "demo", endpointUrl: "https://demo.blob.core.windows.net", token: { $vaelSecret: "fixture" } }, "blob"), "https://demo.blob.core.windows.net");
  } finally { f.close(); }
});

test("Key Vault: secret values never enter outputs", async () => {
  const f = await fixture("../azure/keyvault.ts", async () => response({ id: "https://vault.invalid/secrets/fixture/version", value: "must-not-persist", contentType: "text/plain" }));
  try {
    const inputs = { accountName: "demo", name: "fixture", value: { $vaelSecret: "fixture" } };
    f.loaded.keyVaultSecret("fixture", inputs);
    for (const result of [await f.def().create({ inputs, state: null, etag: "" }), await f.def().read({ inputs, state: null, etag: "" })]) {
      assert.ok(!JSON.stringify(result).includes("must-not-persist"));
      assert.deepEqual(Object.keys(result.outputs!).sort(), ["contentType", "id", "name"]);
    }
  } finally { f.close(); }
});

test("GCP: explicit Floci config and production auth boundary", async () => {
  const f = await fixture("../gcp/client.ts");
  try {
    assert.deepEqual(f.loaded.flociConfig("demo"), { project: "demo", endpointUrl: "http://127.0.0.1:4588" });
    await f.loaded.request(f.loaded.flociConfig("demo"), "pubsub", "/v1/projects/demo/topics/jobs");
    assert.equal(f.calls[0].url, "http://127.0.0.1:4588/v1/projects/demo/topics/jobs");
    await assert.rejects(() => f.loaded.request({ project: "demo" }, "storage", "/storage/v1/b"), /token/);
    await assert.rejects(() => f.loaded.request({ project: "demo", endpointUrl: "http://localhost.attacker.invalid" }, "storage", "/storage/v1/b"), /HTTPS/);
  } finally { f.close(); }
});

test("GCP Pub/Sub subscription: fully qualified topic on the wire and short input observed without false drift", async () => {
  const f = await fixture("../gcp/pubsub.ts", async () => response({ name: "projects/demo/subscriptions/consumer", topic: "projects/demo/topics/jobs", ackDeadlineSeconds: 10 }));
  try {
    const inputs = { project: "demo", endpointUrl: "http://127.0.0.1:4588", name: "consumer", topic: "jobs" };
    f.loaded.pubsubSubscription("fixture", inputs);
    await f.def().create({ inputs, state: null, etag: "" });
    assert.equal(f.calls[0].url, "http://127.0.0.1:4588/v1/projects/demo/subscriptions/consumer");
    assert.deepEqual(f.calls[0].json, { topic: "projects/demo/topics/jobs", ackDeadlineSeconds: 10 });
    const read = await f.def().read({ inputs, state: null, etag: "" });
    assert.deepEqual(read.observedInputs, { topic: "jobs" });
    assert.equal(f.calls.at(-1)?.method, undefined); // host defaults to GET
  } finally { f.close(); }
});

test("Cloudflare Worker: JavaScript upload and raw-source drift read, not JSON envelope parsing", async () => {
  const script = 'addEventListener("fetch", event => event.respondWith(new Response("ok")));';
  const f = await fixture("../cloudflare/worker.ts", async (request) => response(request.method === "PUT" ? { success: true, result: {} } : null, 200, script));
  try {
    const inputs = { token: { $vaelSecret: "fixture" }, accountId: "account", scriptName: "fixture", script };
    f.loaded.workerScript("fixture", inputs);
    const created = await f.def().create({ inputs, state: null, etag: "" });
    assert.deepEqual(created.outputs, { scriptName: "fixture" });
    assert.equal(f.calls[0].body, script);
    assert.equal((f.calls[0].headers as Record<string, string>)["content-type"], "application/javascript");
    const read = await f.def().read({ inputs, state: created.outputs!, etag: "" });
    assert.deepEqual(read.observedInputs, { script });
    assert.ok(!JSON.stringify(read.outputs).includes(script));
  } finally { f.close(); }
});

test("workerd: mount/port/probe lifecycle and failure cleanup", async () => {
  const calls: string[] = [];
  let healthy = true;
  let spec: Record<string, unknown> = {};
  const f = await fixture("../cloudflare/workerd.ts", async () => response({}, healthy ? 200 : 503), {
    async pullImage() { calls.push("pull"); },
    async createContainer(value: Record<string, unknown>) { spec = value; calls.push("create"); return { id: "owned" }; },
    async startContainer() { calls.push("start"); },
    async inspectContainer() { return { State: { Running: true } }; },
    async stopContainer() { calls.push("stop"); },
    async removeContainer() { calls.push("remove"); },
  });
  try {
    const inputs = { name: "fixture", image: `fixture/workerd@sha256:${"a".repeat(64)}`, configPath: "./fixture.capnp", readinessAttempts: 1 };
    f.loaded.workerdEmulator("fixture", inputs);
    const result = await f.def().create({ inputs, state: null, etag: "" });
    assert.equal(result.outputs?.ready, true);
    assert.deepEqual(spec.ports, { "8080/tcp": 8787 });
    assert.deepEqual(spec.mounts, [{ source: "./fixture.capnp", target: "/config/config.capnp", readOnly: true }]);
    assert.deepEqual(spec.cmd, ["serve", "/config/config.capnp"]);
    assert.equal(f.calls[0].method, "GET");
    const read = await f.def().read({ inputs, state: result.outputs!, etag: "" });
    assert.equal(read.outputs?.running, true);
    await f.def().delete({ inputs, state: result.outputs!, etag: "" });
    assert.deepEqual(calls, ["pull", "create", "start", "stop", "remove"]);
    healthy = false;
    await assert.rejects(() => f.def().create({ inputs, state: null, etag: "" }), /readiness/);
    assert.equal(calls.at(-1), "remove");
  } finally { f.close(); }
});
