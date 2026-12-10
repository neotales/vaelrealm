//! Stateful loopback wire contracts, not live-vendor qualification. Every fixture
//! runs the shipped TS module through load, plan, apply, strict no-op, drift and
//! destroy. Reads reflect the last accepted write rather than canned existence.

use std::{
    collections::BTreeMap,
    fs,
    path::Path,
    sync::{Arc, Mutex},
    time::Duration,
};

use serde_json::{Value, json};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
};
use vrealm_core::InMemoryTelemetrySink;
use vrealm_js::{EngineConfig, ExecutionMode, OnDrift, PlanAction, VrealmEngine};
use vrealm_state::{AgeParty, LocalFsBackend, StateBackend};

const TOKEN: &str = "contract-token-value";
const SECRET: &str = "contract-secret-value";
const ENCODED_SECRET: &str = "Y29udHJhY3Qtc2VjcmV0LXZhbHVl";
const WORKER: &str = "addEventListener('fetch', event => event.respondWith(new Response('ok')));";

#[derive(Clone, Debug, PartialEq)]
enum Body {
    Empty,
    Json(Value),
    Text(String),
}

#[derive(Clone, Debug)]
struct Request {
    method: String,
    target: String,
    headers: BTreeMap<String, String>,
    body: Body,
}

#[derive(Clone, Copy)]
enum Api {
    Object,
    Pagerduty,
    Unifi,
    Zitadel,
    Kubernetes,
    Worker,
    CoreDns,
    Clickhouse,
    Traefik,
    Cloudflare,
}

struct Contract {
    provider: &'static str,
    declaration: &'static str,
    create_method: &'static str,
    create_path: &'static str,
    read_path: &'static str,
    delete_path: &'static str,
    create_body: Body,
    delete_body: Body,
    headers: BTreeMap<String, String>,
    // Server-owned metadata is deliberately separate from the submitted document.
    identity: Value,
    api: Api,
    initial_read: bool,
}

impl Contract {
    fn new(
        provider: &'static str,
        declaration: &'static str,
        create_path: &'static str,
        read_path: &'static str,
        body: Value,
        identity: Value,
    ) -> Self {
        Self {
            provider,
            declaration,
            create_method: "POST",
            create_path,
            read_path,
            delete_path: read_path,
            create_body: Body::Json(body),
            delete_body: Body::Empty,
            headers: BTreeMap::from([("authorization".into(), format!("Bearer {TOKEN}"))]),
            identity,
            api: Api::Object,
            initial_read: false,
        }
    }
}

#[derive(Default)]
struct Remote {
    document: Option<Body>,
    live: bool,
    requests: Vec<Request>,
}

struct Server {
    url: String,
    remote: Arc<Mutex<Remote>>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Server {
    async fn start(contract: Arc<Contract>) -> Self {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let remote = Arc::new(Mutex::new(Remote::default()));
        if matches!(contract.api, Api::Traefik) {
            // Shared config must survive both creation and removal of our router.
            remote.lock().unwrap().document = Some(Body::Json(traefik_remaining()));
        }
        let state = remote.clone();
        let task = tokio::spawn(async move {
            loop {
                let (mut stream, _) = listener.accept().await.unwrap();
                tokio::time::timeout(Duration::from_secs(5), async {
                    let request = read_request(&mut stream).await;
                    let (status, body, content_type) = {
                        let mut remote = state.lock().unwrap();
                        let response = dispatch(&contract, &request, &mut remote);
                        remote.requests.push(request);
                        response
                    };
                    let head = format!(
                        "HTTP/1.1 {status} Contract\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    stream.write_all(head.as_bytes()).await.unwrap();
                    stream.write_all(body.as_bytes()).await.unwrap();
                    stream.shutdown().await.unwrap();
                })
                .await
                .expect("bounded loopback connection");
            }
        });
        Self { url, remote, task }
    }

    fn assert_requests(&self, contract: &Contract, expected: &[(&str, &str, Body)]) {
        assert!(!self.task.is_finished(), "loopback server failed");
        let mut remote = self.remote.lock().unwrap();
        let actual = std::mem::take(&mut remote.requests);
        assert_eq!(actual.len(), expected.len(), "{actual:?}");
        for (actual, (method, target, body)) in actual.iter().zip(expected) {
            assert_eq!(&actual.method, method, "{actual:?}");
            assert_eq!(&actual.target, target, "{actual:?}");
            assert_eq!(&actual.body, body, "{actual:?}");
            for (key, value) in &contract.headers {
                assert_eq!(actual.headers.get(key), Some(value), "{actual:?}");
            }
            assert_eq!(
                actual.headers["host"],
                self.url.trim_start_matches("http://")
            );
            for key in ["authorization", "x-api-key", "x-clickhouse-key"] {
                if !contract.headers.contains_key(key) {
                    assert!(
                        !actual.headers.contains_key(key),
                        "unexpected authentication header"
                    );
                }
            }
            if matches!(body, Body::Json(_)) {
                assert_eq!(actual.headers["content-type"], "application/json");
            }
            if actual.method == contract.create_method && actual.target == contract.create_path {
                if matches!(contract.api, Api::CoreDns) {
                    assert_eq!(
                        actual.headers["content-type"],
                        "application/x-www-form-urlencoded"
                    );
                } else if matches!(contract.api, Api::Worker) {
                    assert_eq!(actual.headers["content-type"], "application/javascript");
                }
            }
            if contract.provider == "azure" {
                assert_eq!(actual.headers["x-ms-version"], "2021-12-02");
                assert!(actual.headers["x-ms-date"].ends_with(" GMT"));
            }
        }
    }
}

async fn read_request(stream: &mut TcpStream) -> Request {
    let mut bytes = Vec::new();
    let mut chunk = [0; 4096];
    let end = loop {
        let count = stream.read(&mut chunk).await.unwrap();
        assert_ne!(count, 0, "truncated request headers");
        bytes.extend_from_slice(&chunk[..count]);
        assert!(bytes.len() < 65536, "bounded fixture request");
        if let Some(end) = bytes.windows(4).position(|v| v == b"\r\n\r\n") {
            break end + 4;
        }
    };
    let head = String::from_utf8(bytes[..end].to_vec()).unwrap();
    let mut lines = head.lines();
    let mut first = lines.next().unwrap().split_whitespace();
    let method = first.next().unwrap().into();
    let target = first.next().unwrap().into();
    assert_eq!(first.next(), Some("HTTP/1.1"));
    let headers: BTreeMap<_, _> = lines
        .filter_map(|line| line.split_once(':'))
        .map(|(key, value)| (key.to_ascii_lowercase(), value.trim().into()))
        .collect();
    assert!(!headers.contains_key("transfer-encoding"));
    let length: usize = headers
        .get("content-length")
        .map_or(0, |v: &String| v.parse().unwrap());
    assert!(end + length < 65536);
    while bytes.len() < end + length {
        let count = stream.read(&mut chunk).await.unwrap();
        assert_ne!(count, 0, "truncated request body");
        bytes.extend_from_slice(&chunk[..count]);
    }
    let raw = &bytes[end..end + length];
    let body = if raw.is_empty() {
        Body::Empty
    } else if headers
        .get("content-type")
        .is_some_and(|v| v.starts_with("application/json"))
    {
        Body::Json(serde_json::from_slice(raw).unwrap())
    } else {
        Body::Text(String::from_utf8(raw.into()).unwrap())
    };
    Request {
        method,
        target,
        headers,
        body,
    }
}

fn json_reply(status: u16, body: Value) -> (u16, String, &'static str) {
    (status, body.to_string(), "application/json")
}

fn dispatch(
    contract: &Contract,
    request: &Request,
    remote: &mut Remote,
) -> (u16, String, &'static str) {
    if request.method == "GET" && request.target == contract.read_path {
        return match &remote.document {
            Some(body) => render(contract, body, true),
            None if matches!(contract.api, Api::Kubernetes) => {
                json_reply(200, json!({"items": [], "metadata": {}}))
            }
            None if matches!(contract.api, Api::Clickhouse) => json_reply(200, json!({"data": []})),
            None => json_reply(404, json!({})),
        };
    }
    if request.method == contract.create_method
        && request.target == contract.create_path
        && request.body == contract.create_body
    {
        assert!(!remote.live, "unexpected repeated creation");
        remote.document = Some(request.body.clone());
        remote.live = true;
        return render(contract, &request.body, false);
    }
    let delete_method = if matches!(contract.api, Api::Traefik) {
        "PUT"
    } else if matches!(contract.api, Api::Clickhouse) {
        "POST"
    } else {
        "DELETE"
    };
    if request.method == delete_method
        && request.target == contract.delete_path
        && request.body == contract.delete_body
    {
        assert!(remote.live, "deletion must address a created object");
        remote.live = false;
        remote.document = if matches!(contract.api, Api::Traefik) {
            Some(request.body.clone())
        } else {
            None
        };
        return json_reply(200, json!({"meta": {"rc": "ok"}, "data": []}));
    }
    json_reply(500, json!({"error": "unexpected contract request"}))
}

fn render(contract: &Contract, body: &Body, reading: bool) -> (u16, String, &'static str) {
    if matches!(contract.api, Api::Worker) {
        let Body::Text(source) = body else {
            panic!("worker source")
        };
        return (200, source.clone(), "application/javascript");
    }
    if matches!(contract.api, Api::Clickhouse) {
        let Body::Text(sql) = body else {
            panic!("SQL body")
        };
        let name = sql
            .strip_prefix("CREATE DATABASE `")
            .unwrap()
            .strip_suffix('`')
            .unwrap();
        return json_reply(200, json!({"data": [{"name": name}]}));
    }
    if matches!(contract.api, Api::CoreDns) {
        let Body::Text(form) = body else {
            panic!("etcd form body")
        };
        let url = reqwest::Url::parse(&format!("http://localhost/?{form}")).unwrap();
        let value = url
            .query_pairs()
            .find(|(key, _)| key == "value")
            .unwrap()
            .1
            .into_owned();
        return json_reply(200, json!({"node": {"value": value}}));
    }
    let mut document = match body {
        Body::Json(value) => value.clone(),
        Body::Empty => json!({}),
        Body::Text(_) => panic!("expected JSON document"),
    };
    if matches!(contract.api, Api::Pagerduty) {
        document = document["service"].clone();
    }
    document
        .as_object_mut()
        .unwrap()
        .extend(contract.identity.as_object().unwrap().clone());
    let value = match contract.api {
        Api::Pagerduty => json!({"service": document}),
        Api::Unifi => json!({"meta": {"rc": "ok"}, "data": [document]}),
        Api::Zitadel if reading => json!({"project": document}),
        Api::Cloudflare => json!({"success": true, "result": document}),
        Api::Kubernetes => {
            let metadata = document["metadata"].as_object_mut().unwrap();
            metadata.insert("uid".into(), json!("server-uid"));
            metadata.insert("resourceVersion".into(), json!("7"));
            if document["kind"] == "Secret" {
                // API replies can echo both secret data and kubectl's full manifest.
                document["metadata"]["annotations"] = json!({
                    "kubectl.kubernetes.io/last-applied-configuration": "server-annotation-secret"
                });
            }
            if reading {
                json!({"items": [document], "metadata": {}})
            } else {
                document
            }
        }
        _ => document,
    };
    json_reply(200, value)
}

fn copy_provider(source: &Path, target: &Path) {
    fs::create_dir(target).unwrap();
    for entry in fs::read_dir(source).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_file()
            && entry
                .path()
                .extension()
                .is_some_and(|extension| extension == "ts")
        {
            fs::copy(entry.path(), target.join(entry.file_name())).unwrap();
        }
    }
}

fn assert_no_plaintext(root: &Path) {
    for entry in fs::read_dir(root).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            assert_no_plaintext(&path);
        } else {
            let bytes = fs::read(path).unwrap();
            for forbidden in [
                TOKEN,
                SECRET,
                ENCODED_SECRET,
                "contract-db-password",
                "client-annotation-secret",
                "server-annotation-secret",
            ] {
                assert!(
                    !bytes
                        .windows(forbidden.len())
                        .any(|part| part == forbidden.as_bytes()),
                    "plaintext secret persisted"
                );
            }
        }
    }
}

async fn lifecycle(contract: Contract) {
    let contract = Arc::new(contract);
    let server = Server::start(contract.clone()).await;
    let root = tempfile::tempdir().unwrap();
    copy_provider(
        &Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../providers")
            .join(contract.provider),
        &root.path().join(contract.provider),
    );
    let source = format!(
        "import {{ realm }} from 'vael:realm';\n\
         import {{ {} }} from './{}/mod.ts';\n\
         const base = {};\n\
         const token = realm.secret({});\n{}",
        contract.provider,
        contract.provider,
        serde_json::to_string(&server.url).unwrap(),
        serde_json::to_string(TOKEN).unwrap(),
        contract.declaration,
    );
    let entry = root.path().join("entry.ts");
    fs::write(&entry, source).unwrap();
    let mut engine = VrealmEngine::new(EngineConfig {
        project: "contract".into(),
        stage: "test".into(),
        state_root: root.path().into(),
        age_party: AgeParty::generate().unwrap(),
        telemetry_sink: Arc::new(InMemoryTelemetrySink::new(32)),
    })
    .unwrap();
    engine.load(&entry).await.unwrap();
    server.assert_requests(&contract, &[]);
    let read = ("GET", contract.read_path, Body::Empty);
    let initial = if contract.initial_read {
        vec![read.clone()]
    } else {
        vec![]
    };
    let plan = engine
        .plan(ExecutionMode::Strict, OnDrift::Error)
        .await
        .unwrap();
    assert_eq!(plan.actions.len(), 1);
    assert!(matches!(plan.actions[0].action, PlanAction::Create));
    server.assert_requests(&contract, &initial);
    assert!(!server.remote.lock().unwrap().live);
    assert!(
        !root.path().join("state").exists(),
        "plan must not persist state"
    );

    let applied = engine
        .apply(ExecutionMode::Strict, OnDrift::Error)
        .await
        .unwrap();
    assert_eq!(applied.applied.len(), 1);
    let mut writes = initial;
    if matches!(contract.api, Api::Traefik) {
        writes.push(read.clone());
    }
    writes.push((
        contract.create_method,
        contract.create_path,
        contract.create_body.clone(),
    ));
    server.assert_requests(&contract, &writes);
    assert!(server.remote.lock().unwrap().live);
    assert_no_plaintext(&root.path().join("state"));
    assert_no_plaintext(&root.path().join(".vrealm"));
    let backend = LocalFsBackend::new(root.path());
    let record = backend
        .read_resource("contract", "test", "thing")
        .unwrap()
        .unwrap();
    if matches!(&contract.create_body, Body::Json(value) if value["kind"] == "Secret") {
        assert_eq!(record["type"], "k8s.secret");
        assert_eq!(
            record["outputs"],
            json!({
                "name": "credentials", "namespace": "contract", "uid": "server-uid",
                "resourceVersion": "7", "keys": ["encoded", "password"]
            })
        );
        for field in [
            &record["inputs"]["manifest"]["stringData"]["password"],
            &record["inputs"]["manifest"]["data"]["encoded"],
            &record["resolvedInputs"]["manifest"]["stringData"]["password"],
            &record["resolvedInputs"]["manifest"]["data"]["encoded"],
        ] {
            assert_eq!(field["$secret"], "vael:enc:v2");
        }
    }
    let before = serde_json::to_vec(&record).unwrap();
    // This strict plan executes read hooks under ExecutionPhase::Plan. In
    // particular, changing ClickHouse's queryRead back to POST makes this fail.
    let noop = engine
        .plan(ExecutionMode::Strict, OnDrift::Error)
        .await
        .unwrap();
    assert!(
        matches!(noop.actions[0].action, PlanAction::Noop),
        "{noop:?}"
    );
    server.assert_requests(&contract, std::slice::from_ref(&read));
    let noop_apply = engine
        .apply(ExecutionMode::Strict, OnDrift::Error)
        .await
        .unwrap();
    assert!(noop_apply.applied.is_empty());
    server.assert_requests(&contract, std::slice::from_ref(&read));
    let drift = engine.drift().await.unwrap();
    assert!(!drift.has_drift(), "{drift:?}");
    server.assert_requests(&contract, std::slice::from_ref(&read));
    assert_eq!(
        serde_json::to_vec(
            &backend
                .read_resource("contract", "test", "thing")
                .unwrap()
                .unwrap()
        )
        .unwrap(),
        before
    );
    assert_no_plaintext(&root.path().join("state"));
    assert_no_plaintext(&root.path().join(".vrealm"));
    // An out-of-band deletion must be observed without a write or a state edit.
    let saved = {
        let mut remote = server.remote.lock().unwrap();
        let saved = remote.document.take();
        if matches!(contract.api, Api::Traefik) {
            remote.document = Some(Body::Json(traefik_remaining()));
        }
        saved
    };
    let missing = engine.drift().await.unwrap();
    assert!(missing.has_drift(), "missing remote object must be drift");
    server.assert_requests(&contract, std::slice::from_ref(&read));
    server.remote.lock().unwrap().document = saved;
    assert_eq!(
        serde_json::to_vec(
            &backend
                .read_resource("contract", "test", "thing")
                .unwrap()
                .unwrap()
        )
        .unwrap(),
        before
    );
    let destroyed = engine.destroy().await.unwrap();
    assert_eq!(destroyed.destroyed, ["thing"]);
    let mut deletes = Vec::new();
    let method = match contract.api {
        Api::Traefik => {
            deletes.push(read);
            "PUT"
        }
        Api::Clickhouse => "POST",
        _ => "DELETE",
    };
    deletes.push((method, contract.delete_path, contract.delete_body.clone()));
    server.assert_requests(&contract, &deletes);
    let remote = server.remote.lock().unwrap();
    assert!(!remote.live);
    if matches!(contract.api, Api::Traefik) {
        assert_eq!(remote.document, Some(Body::Json(traefik_remaining())));
    } else {
        assert_eq!(remote.document, None);
    }
    assert!(
        backend
            .list_resources("contract", "test")
            .unwrap()
            .is_empty()
    );
}

fn traefik_remaining() -> Value {
    json!({"http": {"routers": {"unrelated": {"rule": "Host(`keep.test`)"}}}})
}

#[tokio::test]
async fn github_repository_contract() {
    let mut c = Contract::new(
        "github",
        r#"github.repository("thing", { baseUrl: base, token, owner: "test org", name: "repo", description: "contract", private: true, has_issues: false });"#,
        "/orgs/test%20org/repos",
        "/repos/test%20org/repo",
        json!({"name": "repo", "description": "contract", "private": true, "has_issues": false}),
        json!({"id": 42}),
    );
    c.headers
        .insert("accept".into(), "application/vnd.github+json".into());
    c.headers
        .insert("x-github-api-version".into(), "2022-11-28".into());
    lifecycle(c).await;
}

#[tokio::test]
async fn azuredevops_repository_contract() {
    let mut c = Contract::new(
        "azuredevops",
        r#"azuredevops.repository("thing", { baseUrl: `${base}/org`, organization: "org", pat: token, projectId: "project id", name: "repo" });"#,
        "/org/project%20id/_apis/git/repositories?api-version=7.1",
        "/org/project%20id/_apis/git/repositories/repo-id?api-version=7.1",
        json!({"name": "repo", "project": {"id": "project id"}}),
        json!({"id": "repo-id"}),
    );
    c.headers.insert(
        "authorization".into(),
        "Basic OmNvbnRyYWN0LXRva2VuLXZhbHVl".into(),
    );
    lifecycle(c).await;
}

#[tokio::test]
async fn pagerduty_service_contract() {
    let mut c = Contract::new(
        "pagerduty",
        r#"pagerduty.service("thing", { baseUrl: base, authorization: realm.secret("Token token=contract-token-value"), name: "service", description: "contract", escalationPolicyId: "policy", auto_resolve_timeout: null, acknowledgement_timeout: 300 });"#,
        "/services",
        "/services/service-id",
        json!({"service": {"type": "service", "name": "service", "description": "contract", "escalation_policy": {"id": "policy", "type": "escalation_policy_reference"}, "auto_resolve_timeout": null, "acknowledgement_timeout": 300}}),
        json!({"id": "service-id"}),
    );
    c.headers
        .insert("authorization".into(), format!("Token token={TOKEN}"));
    c.headers.insert(
        "accept".into(),
        "application/vnd.pagerduty+json;version=2".into(),
    );
    c.api = Api::Pagerduty;
    lifecycle(c).await;
}

#[tokio::test]
async fn grafana_folder_contract() {
    lifecycle(Contract::new(
        "grafana",
        r#"grafana.folder("thing", { baseUrl: base, token, uid: "folder", title: "Contract" });"#,
        "/api/folders",
        "/api/folders/folder",
        json!({"uid": "folder", "title": "Contract"}),
        json!({"version": 1}),
    ))
    .await;
}

#[tokio::test]
async fn unifi_network_contract() {
    let mut c = Contract::new(
        "unifi",
        r#"unifi.network("thing", { baseUrl: base, apiKey: token, site: "test site", name: "contract", purpose: "vlan-only", vlan_enabled: true, vlan: 123 });"#,
        "/proxy/network/api/s/test%20site/rest/networkconf",
        "/proxy/network/api/s/test%20site/rest/networkconf/network-id",
        json!({"name": "contract", "purpose": "vlan-only", "vlan_enabled": true, "vlan": 123}),
        json!({"_id": "network-id"}),
    );
    c.headers = BTreeMap::from([("x-api-key".into(), TOKEN.into())]);
    c.api = Api::Unifi;
    lifecycle(c).await;
}

#[tokio::test]
async fn supabase_project_contract() {
    lifecycle(Contract::new("supabase",
        r#"supabase.project("thing", { baseUrl: `${base}/v1`, token, name: "contract", organization_slug: "org", region: "us-east-1", db_pass: realm.secret("contract-db-password") });"#,
        "/v1/projects", "/v1/projects/project-ref",
        json!({"name": "contract", "organization_slug": "org", "region": "us-east-1", "db_pass": "contract-db-password"}),
        json!({"ref": "project-ref"}))).await;
}

#[tokio::test]
async fn authentik_group_contract() {
    lifecycle(Contract::new("authentik",
        r#"authentik.group("thing", { baseUrl: base, token, properties: { name: "contract", is_superuser: false } });"#,
        "/api/v3/core/groups/", "/api/v3/core/groups/group-id/",
        json!({"name": "contract", "is_superuser": false}), json!({"pk": "group-id"}))).await;
}

#[tokio::test]
async fn zitadel_project_contract() {
    let mut c = Contract::new(
        "zitadel",
        r#"zitadel.project("thing", { baseUrl: base, token, organizationId: "org-id", name: "contract" });"#,
        "/management/v1/projects",
        "/management/v1/projects/project-id",
        json!({"name": "contract"}),
        json!({"id": "project-id"}),
    );
    c.api = Api::Zitadel;
    c.headers.insert("x-zitadel-orgid".into(), "org-id".into());
    lifecycle(c).await;
}

#[tokio::test]
async fn traefik_http_router_preserves_shared_config() {
    let mut c = Contract::new(
        "traefik",
        r#"traefik.router("thing", { backend: { type: "http", url: `${base}/dynamic` }, token, name: "contract", config: { rule: "Host(`app.test`)", service: "backend" } });"#,
        "/dynamic",
        "/dynamic",
        json!({"http": {"routers": {"unrelated": {"rule": "Host(`keep.test`)"}, "contract": {"rule": "Host(`app.test`)", "service": "backend"}}}}),
        json!({}),
    );
    c.api = Api::Traefik;
    c.initial_read = true;
    c.create_method = "PUT";
    c.delete_body = Body::Json(traefik_remaining());
    lifecycle(c).await;
}

#[tokio::test]
async fn caddy_server_contract() {
    let mut c = Contract::new(
        "caddy",
        r#"caddy.server("thing", { baseUrl: base, token, name: "contract", id: "server id", config: { listen: [":8080"] } });"#,
        "/config/apps/http/servers/contract",
        "/id/server%20id",
        json!({"@id": "server id", "listen": [":8080"]}),
        json!({}),
    );
    c.initial_read = true;
    c.create_method = "PUT";
    lifecycle(c).await;
}

#[tokio::test]
async fn coredns_skydns_record_contract() {
    let mut c = Contract::new(
        "coredns",
        r#"coredns.record("thing", { baseUrl: base, token, name: "app.example.test.", member: "one", value: { host: "192.0.2.1", ttl: 60 } });"#,
        "/v2/keys/skydns/test/example/app/one",
        "/v2/keys/skydns/test/example/app/one",
        json!({}),
        json!({}),
    );
    c.api = Api::CoreDns;
    c.initial_read = true;
    c.create_method = "PUT";
    c.create_body = Body::Text("value=%7B%22host%22%3A%22192.0.2.1%22%2C%22ttl%22%3A60%7D".into());
    lifecycle(c).await;
}

#[tokio::test]
async fn azure_blob_container_contract() {
    let mut c = Contract::new(
        "azure",
        r#"azure.blobContainer("thing", { endpointUrl: base, token, accountName: "account", name: "container" });"#,
        "/account/container?restype=container",
        "/account/container?restype=container&comp=metadata",
        json!({}),
        json!({}),
    );
    c.create_body = Body::Empty;
    c.create_method = "PUT";
    c.delete_path = c.create_path;
    c.initial_read = true;
    lifecycle(c).await;
}

#[tokio::test]
async fn gcp_storage_bucket_contract() {
    let mut c = Contract::new(
        "gcp",
        r#"gcp.storageBucket("thing", { endpointUrl: base, token, project: "project id", name: "bucket", location: "US", labels: { purpose: "contract" } });"#,
        "/storage/v1/b?project=project%20id",
        "/storage/v1/b/bucket",
        json!({"name": "bucket", "location": "US", "labels": {"purpose": "contract"}}),
        json!({}),
    );
    c.initial_read = true;
    lifecycle(c).await;
}

#[tokio::test]
async fn k8s_cluster_scoped_namespace_contract() {
    let mut c = Contract::new(
        "k8s",
        r#"k8s.namespace("thing", { baseUrl: base, token, name: "contract", namespace: "must-not-appear", manifest: { apiVersion: "v1", kind: "Namespace", metadata: { namespace: "also-must-not-appear", labels: { purpose: "contract" } } } });"#,
        "/api/v1/namespaces",
        "/api/v1/namespaces",
        json!({"apiVersion": "v1", "kind": "Namespace", "metadata": {"name": "contract", "labels": {"purpose": "contract"}}}),
        json!({}),
    );
    c.api = Api::Kubernetes;
    c.initial_read = true;
    c.delete_path = "/api/v1/namespaces/contract";
    c.delete_body = Body::Json(json!({"preconditions": {"resourceVersion": "7"}}));
    lifecycle(c).await;
}

#[tokio::test]
async fn k8s_secret_wire_values_never_persist_in_plaintext() {
    let mut c = Contract::new(
        "k8s",
        r#"k8s.secret("thing", { baseUrl: base, token, name: "credentials", namespace: "contract", manifest: { apiVersion: "v1", kind: "Secret", type: "Opaque", metadata: { annotations: { "kubectl.kubernetes.io/last-applied-configuration": "client-annotation-secret" } }, stringData: { password: "contract-secret-value" }, data: { encoded: "Y29udHJhY3Qtc2VjcmV0LXZhbHVl" } } });"#,
        "/api/v1/namespaces/contract/secrets",
        "/api/v1/namespaces/contract/secrets",
        json!({"apiVersion": "v1", "kind": "Secret", "type": "Opaque", "metadata": {"name": "credentials", "namespace": "contract", "annotations": {}}, "stringData": {"password": SECRET}, "data": {"encoded": ENCODED_SECRET}}),
        json!({}),
    );
    c.api = Api::Kubernetes;
    c.initial_read = true;
    c.delete_path = "/api/v1/namespaces/contract/secrets/credentials";
    c.delete_body = Body::Json(json!({"preconditions": {"resourceVersion": "7"}}));
    lifecycle(c).await;
}

#[tokio::test]
async fn clickhouse_get_read_is_permitted_in_plan() {
    let mut c = Contract::new(
        "clickhouse",
        r#"clickhouse.database("thing", { baseUrl: base, username: "contract-user", password: token, name: "contract" });"#,
        "/",
        "/?query=SELECT%20name%20FROM%20system.databases%20WHERE%20name%20%3D%20%27contract%27&default_format=JSON",
        json!({}),
        json!({}),
    );
    c.api = Api::Clickhouse;
    c.initial_read = true;
    c.create_body = Body::Text("CREATE DATABASE `contract`".into());
    c.delete_path = "/";
    c.delete_body = Body::Text("DROP DATABASE IF EXISTS `contract`".into());
    c.headers = BTreeMap::from([
        ("x-clickhouse-user".into(), "contract-user".into()),
        ("x-clickhouse-key".into(), TOKEN.into()),
    ]);
    lifecycle(c).await;
}

#[tokio::test]
async fn cloudflare_legacy_worker_script_contract() {
    let mut c = Contract::new(
        "cloudflare",
        r#"cloudflare.workerScript("thing", { baseUrl: `${base}/client/v4`, token, accountId: "account id", scriptName: "worker", script: "addEventListener('fetch', event => event.respondWith(new Response('ok')));" });"#,
        "/client/v4/accounts/account%20id/workers/scripts/worker",
        "/client/v4/accounts/account%20id/workers/scripts/worker",
        json!({}),
        json!({}),
    );
    c.api = Api::Worker;
    c.initial_read = true;
    c.create_method = "PUT";
    c.create_body = Body::Text(WORKER.into());
    lifecycle(c).await;
}

#[tokio::test]
async fn cloudflare_d1_database_contract() {
    // Cloudflare envelopes put identity under result, unlike most JSON APIs.
    let mut c = Contract::new(
        "cloudflare",
        r#"cloudflare.d1Database("thing", { baseUrl: `${base}/client/v4`, token, accountId: "account id", name: "contract" });"#,
        "/client/v4/accounts/account%20id/d1/database",
        "/client/v4/accounts/account%20id/d1/database/database-uuid",
        json!({"name": "contract"}),
        json!({"uuid": "database-uuid"}),
    );
    c.api = Api::Cloudflare;
    lifecycle(c).await;
}
