/// <reference path="../../types/vael-realm.d.ts" />
import { clickhouse } from "../mod.ts";
import { authentik } from "../../authentik/mod.ts";
import { zitadel } from "../../zitadel/mod.ts";
import { caddy } from "../../caddy/mod.ts";
import { coredns } from "../../coredns/mod.ts";
import { traefik } from "../../traefik/mod.ts";
import { declaration, requests, responses } from "./mock.ts";
import type { ResourceContext } from "vael:realm";

function assert(value: unknown, message: string): asserts value {
  if (!value)
    throw new Error(message);
}
function context<I, S>(
  inputs: I,
  state: S | null = null,
): ResourceContext<I, S> {
  return { inputs, state, outputs: state, fqn: "test", type: "test", etag: "" };
}
const token = { $vaelSecret: "test/token" };
const auth = { baseUrl: "https://api.example.test", token };

Deno.test("provider lifecycle HTTP contracts: GET-only refresh and correct mutations", async () => {
  const cases = [
    {
      name: "authentik",
      props: { ...auth, properties: { name: "team" } },
      declare: authentik.group,
      state: { id: "group-id" },
      json: { pk: "group-id" },
      path: "/api/v3/core/groups/group-id/",
    },
    {
      name: "zitadel",
      props: { ...auth, projectId: "project-id", properties: { name: "app" } },
      declare: zitadel.application,
      state: { id: "app-id" },
      json: { appId: "app-id" },
      path: "/management/v1/projects/project-id/apps/app-id",
    },
  ];
  // Exercise each differently typed declaration without broadening the provider APIs.
  for (const item of cases) {
    if (item.name === "authentik") {
      authentik.group(item.name, { ...auth, properties: { name: "team" } });
    } else {zitadel.application(item.name, {
        ...auth,
        projectId: "project-id",
        properties: { name: "app" },
      });}
    const def = declaration<typeof item.props, typeof item.state>(item.name);
    responses.push({ json: item.json });
    const created = await def.create(context(item.props)) as {
      outputs: { id: string };
    };
    assert(created.outputs.id === item.state.id, "created ID");
    assert(requests.at(-1)?.method === "POST", "creation uses POST");
    responses.push({ json: {} });
    await def.read!(context(item.props, item.state));
    assert(requests.at(-1)?.method === "GET", "refresh must use GET");
    assert(
      requests.at(-1)?.url?.endsWith(item.path),
      "refresh addresses stored ID",
    );
    responses.push({ status: 404 });
    const absent = await def.read!(context(item.props, item.state)) as {
      exists: boolean;
    };
    assert(!absent.exists, "404 is absent");
    responses.push({ status: 404 });
    await def.delete!(context(item.props, item.state));
    assert(requests.at(-1)?.method === "DELETE", "delete uses DELETE");
  }

  const chProps = {
    baseUrl: auth.baseUrl,
    username: "admin",
    password: token,
    name: "local-user",
  };
  clickhouse.user("clickhouse", chProps);
  const ch = declaration<typeof chProps, { name: string }>("clickhouse");
  responses.push({});
  await ch.create(context(chProps));
  assert(
    requests.at(-1)?.method === "POST" &&
      requests.at(-1)?.body?.includes("HOST LOCAL"),
    "DDL stays POST and local-only",
  );
  responses.push({ json: { data: [{ name: chProps.name }] } });
  await ch.read!(context(chProps));
  const read = requests.at(-1)!;
  assert(
    read.method === "GET" && read.url?.endsWith("&default_format=JSON"),
    "SELECT uses GET JSON",
  );
  assert(
    decodeURIComponent(read.url!).includes("SELECT name FROM system.users"),
    "encoded SQL",
  );

  const caddyProps = {
    id: "route-id",
    server: "portal",
    config: { handle: [] },
  };
  caddy.route("caddy", caddyProps);
  const cd = declaration<typeof caddyProps, { id: string }>("caddy");
  responses.push({});
  await cd.create(context(caddyProps));
  assert(
    requests.at(-1)?.url?.endsWith("/config/apps/http/servers/portal/routes"),
    "append at route array",
  );
  assert(
    (requests.at(-1)?.json as Record<string, unknown>)["@id"] === "route-id",
    "inject @id",
  );
  responses.push({ json: { "@id": "route-id", handle: [] } });
  await cd.read!(context(caddyProps));
  assert(
    requests.at(-1)?.method === "GET" &&
      requests.at(-1)?.url?.endsWith("/id/route-id"),
    "stable ID refresh",
  );

  const dnsProps = {
    ...auth,
    name: "portal.example.test",
    member: "one",
    value: { host: "192.0.2.1" },
  };
  coredns.record("dns", dnsProps);
  const dns = declaration<typeof dnsProps, { key: string }>("dns");
  responses.push({ json: { node: { value: JSON.stringify(dnsProps.value) } } });
  await dns.read!(context(dnsProps));
  assert(
    requests.at(-1)?.method === "GET" &&
      requests.at(-1)?.url?.endsWith("/v2/keys/skydns/test/example/portal/one"),
    "reverse-label GET read",
  );

  const proxyProps = {
    name: "portal",
    backend: {
      type: "http" as const,
      url: "https://config.example.test/dynamic",
    },
    config: { rule: "PathPrefix(`/`)" },
  };
  traefik.router("proxy", proxyProps);
  const proxy = declaration<typeof proxyProps, { name: string }>("proxy");
  responses.push({ json: { http: { services: { retained: {} } } } }, {});
  await proxy.create(context(proxyProps));
  const written = requests.at(-1)?.json as {
    http: { services: unknown; routers: unknown };
  };
  assert(
    requests.at(-1)?.method === "PUT" && written.http.services &&
      written.http.routers,
    "HTTP store preserves unrelated objects",
  );
  responses.push({
    json: { http: { routers: { portal: proxyProps.config } } },
  });
  await proxy.read!(context(proxyProps));
  assert(requests.at(-1)?.method === "GET", "Traefik refresh is GET");
  assert(responses.length === 0, "all protocol responses consumed");
});
