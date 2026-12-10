//! Stateful loopback wire contracts, not live-vendor qualification.
//! Reads reflect accepted writes; plan/drift must never mutate the remote.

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
const RESPONSE_SECRET: &str = "contract-response-secret";

#[derive(Clone, Debug, PartialEq)]
enum Body {
    Empty,
    Json(Value),
}

#[derive(Clone, Debug)]
struct Request {
    method: String,
    target: String,
    headers: BTreeMap<String, String>,
    body: Body,
}

struct Contract {
    provider: &'static str,
    declaration: &'static str,
    create_path: &'static str,
    read_path: &'static str,
    create_body: Value,
    identity: Value,
    headers: BTreeMap<String, String>,
}

impl Contract {
    fn new(
        provider: &'static str,
        declaration: &'static str,
        create_path: &'static str,
        read_path: &'static str,
        create_body: Value,
        identity: Value,
    ) -> Self {
        Self {
            provider,
            declaration,
            create_path,
            read_path,
            create_body,
            identity,
            headers: BTreeMap::from([("authorization".into(), format!("Bearer {TOKEN}"))]),
        }
    }
}

#[derive(Default)]
struct Remote {
    document: Option<Value>,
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
        let state = remote.clone();
        let task = tokio::spawn(async move {
            loop {
                let (mut stream, _) = listener.accept().await.unwrap();
                tokio::time::timeout(Duration::from_secs(5), async {
                    let request = read_request(&mut stream).await;
                    let (status, body) = {
                        let mut remote = state.lock().unwrap();
                        let response = dispatch(&contract, &request, &mut remote);
                        remote.requests.push(request);
                        response
                    };
                    let body = body.to_string();
                    let head = format!(
                        "HTTP/1.1 {status} Contract\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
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
        let actual = std::mem::take(&mut self.remote.lock().unwrap().requests);
        assert_eq!(actual.len(), expected.len(), "{actual:?}");
        for (actual, (method, target, body)) in actual.iter().zip(expected) {
            assert_eq!(&actual.method, method, "{actual:?}");
            assert_eq!(&actual.target, target, "{actual:?}");
            assert_eq!(&actual.body, body, "{actual:?}");
            for key in [
                "authorization",
                "private-token",
                "dd-api-key",
                "dd-application-key",
            ] {
                assert_eq!(
                    actual.headers.get(key),
                    contract.headers.get(key),
                    "{actual:?}"
                );
            }
            assert_eq!(
                actual.headers["host"],
                self.url.trim_start_matches("http://")
            );
            if matches!(body, Body::Json(_)) {
                assert_eq!(actual.headers["content-type"], "application/json");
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
    let body = if length == 0 {
        Body::Empty
    } else {
        Body::Json(serde_json::from_slice(&bytes[end..end + length]).unwrap())
    };
    Request {
        method,
        target,
        headers,
        body,
    }
}

fn dispatch(contract: &Contract, request: &Request, remote: &mut Remote) -> (u16, Value) {
    if request.method == "GET" && request.target == contract.read_path {
        return match &remote.document {
            Some(document) => (200, render(contract, document)),
            None => (404, json!({})),
        };
    }
    if request.method == "POST"
        && request.target == contract.create_path
        && request.body == Body::Json(contract.create_body.clone())
    {
        assert!(!remote.live, "unexpected repeated creation");
        remote.document = Some(contract.create_body.clone());
        remote.live = true;
        return (200, render(contract, &contract.create_body));
    }
    let (method, body) = deletion(contract);
    if request.method == method && request.target == contract.read_path && request.body == body {
        assert!(remote.live, "deletion must address a created object");
        remote.live = false;
        // Tailscale owns shared configuration: destroy clears, not deletes it.
        remote.document = if contract.provider == "tailscale" {
            Some(json!({"dns": []}))
        } else {
            None
        };
        return (200, json!({}));
    }
    (500, json!({"error": "unexpected contract request"}))
}

fn deletion(contract: &Contract) -> (&'static str, Body) {
    if contract.provider == "tailscale" {
        ("POST", Body::Json(json!({"dns": []})))
    } else {
        ("DELETE", Body::Empty)
    }
}

fn render(contract: &Contract, body: &Value) -> Value {
    let mut document = if contract.provider == "neon" {
        body["project"].clone()
    } else {
        body.clone()
    };
    if contract.provider == "turso" {
        let name = document.as_object_mut().unwrap().remove("name").unwrap();
        document["Name"] = name;
    }
    if contract.provider == "planetscale" {
        document["region"] = json!({"slug": document["region"]});
    }
    document
        .as_object_mut()
        .unwrap()
        .extend(contract.identity.as_object().unwrap().clone());
    // Vendor responses may contain credentials: only allowlisted outputs survive.
    document["password"] = json!(RESPONSE_SECRET);
    document["client_secret"] = json!(RESPONSE_SECRET);
    match contract.provider {
        "neon" => json!({"project": document, "connection_uris": [RESPONSE_SECRET]}),
        "turso" => json!({"database": document}),
        _ => document,
    }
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
            for forbidden in [TOKEN, SECRET, RESPONSE_SECRET] {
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
    let plan = engine
        .plan(ExecutionMode::Strict, OnDrift::Error)
        .await
        .unwrap();
    assert_eq!(plan.actions.len(), 1);
    assert!(matches!(plan.actions[0].action, PlanAction::Create));
    // These providers cannot identify an uncreated object; the stateful plan
    // below exercises their GET read hook under plan's read-only authority.
    server.assert_requests(&contract, &[]);
    assert!(
        !root.path().join("state").exists(),
        "plan must not persist state"
    );
    let applied = engine
        .apply(ExecutionMode::Strict, OnDrift::Error)
        .await
        .unwrap();
    assert_eq!(applied.applied.len(), 1);
    server.assert_requests(
        &contract,
        &[(
            "POST",
            contract.create_path,
            Body::Json(contract.create_body.clone()),
        )],
    );
    assert!(server.remote.lock().unwrap().live);
    assert_no_plaintext(&root.path().join("state"));
    assert_no_plaintext(&root.path().join(".vrealm"));
    let backend = LocalFsBackend::new(root.path());
    let before = backend
        .read_resource("contract", "test", "thing")
        .unwrap()
        .unwrap();
    let read = ("GET", contract.read_path, Body::Empty);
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
        backend
            .read_resource("contract", "test", "thing")
            .unwrap()
            .unwrap(),
        before
    );
    let saved = server.remote.lock().unwrap().document.take();
    let missing = engine.drift().await.unwrap();
    assert!(missing.has_drift(), "missing remote object must be drift");
    server.assert_requests(&contract, std::slice::from_ref(&read));
    server.remote.lock().unwrap().document = saved;
    assert_eq!(
        backend
            .read_resource("contract", "test", "thing")
            .unwrap()
            .unwrap(),
        before
    );
    assert_no_plaintext(&root.path().join("state"));
    assert_no_plaintext(&root.path().join(".vrealm"));
    let destroyed = engine.destroy().await.unwrap();
    assert_eq!(destroyed.destroyed, ["thing"]);
    let (method, body) = deletion(&contract);
    server.assert_requests(&contract, &[(method, contract.read_path, body)]);
    let remote = server.remote.lock().unwrap();
    assert!(!remote.live);
    assert_eq!(
        remote.document,
        if contract.provider == "tailscale" {
            Some(json!({"dns": []}))
        } else {
            None
        }
    );
    assert!(
        backend
            .list_resources("contract", "test")
            .unwrap()
            .is_empty()
    );
    assert_no_plaintext(&root.path().join("state"));
    assert_no_plaintext(&root.path().join(".vrealm"));
}

#[tokio::test]
async fn gitlab_project_contract() {
    let mut c = Contract::new(
        "gitlab",
        r#"gitlab.project("thing", { baseUrl: `${base}/api/v4`, token, name: "contract", path: "contract", namespace_id: 7, description: "fixture", visibility: "private" });"#,
        "/api/v4/projects",
        "/api/v4/projects/42",
        json!({"name": "contract", "path": "contract", "namespace_id": 7, "description": "fixture", "visibility": "private"}),
        json!({"id": 42}),
    );
    c.headers = BTreeMap::from([("private-token".into(), TOKEN.into())]);
    lifecycle(c).await;
}

#[tokio::test]
async fn tailscale_dns_nameservers_contract() {
    lifecycle(Contract::new(
        "tailscale",
        r#"tailscale.dnsNameservers("thing", { baseUrl: `${base}/api/v2`, token, tailnet: "test org", dns: ["192.0.2.1"] });"#,
        "/api/v2/tailnet/test%20org/dns/nameservers", "/api/v2/tailnet/test%20org/dns/nameservers",
        json!({"dns": ["192.0.2.1"]}), json!({}),
    )).await;
}

#[tokio::test]
async fn sentry_project_contract() {
    lifecycle(Contract::new(
        "sentry",
        r#"sentry.project("thing", { baseUrl: `${base}/api/0`, token, organization: "test org", team: "test team", name: "Contract", slug: "contract", platform: "javascript" });"#,
        "/api/0/teams/test%20org/test%20team/projects/", "/api/0/projects/test%20org/contract/",
        json!({"name": "Contract", "slug": "contract", "platform": "javascript"}), json!({"id": "42"}),
    )).await;
}

#[tokio::test]
async fn datadog_monitor_contract() {
    let mut c = Contract::new(
        "datadog",
        r#"datadog.monitor("thing", { baseUrl: `${base}/api/v1`, apiKey: token, applicationKey: realm.secret("contract-secret-value"), name: "Contract", type: "metric alert", query: "avg(last_5m):avg:system.cpu.user{*} > 90", message: "fixture", tags: ["test:contract"], options: { notify_no_data: false } });"#,
        "/api/v1/monitor",
        "/api/v1/monitor/42",
        json!({"name": "Contract", "type": "metric alert", "query": "avg(last_5m):avg:system.cpu.user{*} > 90", "message": "fixture", "tags": ["test:contract"], "options": {"notify_no_data": false}}),
        json!({"id": 42}),
    );
    c.headers = BTreeMap::from([
        ("dd-api-key".into(), TOKEN.into()),
        ("dd-application-key".into(), SECRET.into()),
    ]);
    lifecycle(c).await;
}

#[tokio::test]
async fn influxdb_bucket_contract() {
    let mut c = Contract::new(
        "influxdb",
        r#"influxdb.bucket("thing", { baseUrl: `${base}/api/v2`, token: realm.secret("Token contract-token-value"), orgID: "org", name: "contract", description: "fixture", retentionSeconds: 3600 });"#,
        "/api/v2/buckets",
        "/api/v2/buckets/bucket%20id",
        json!({"orgID": "org", "name": "contract", "description": "fixture", "retentionRules": [{"type": "expire", "everySeconds": 3600}]}),
        json!({"id": "bucket id"}),
    );
    c.headers
        .insert("authorization".into(), format!("Token {TOKEN}"));
    lifecycle(c).await;
}

#[tokio::test]
async fn neon_project_contract() {
    lifecycle(Contract::new(
        "neon",
        r#"neon.project("thing", { baseUrl: `${base}/api/v2`, token, name: "contract", region_id: "aws-us-east-1", org_id: "org", pg_version: 17 });"#,
        "/api/v2/projects", "/api/v2/projects/project%20id",
        json!({"project": {"name": "contract", "region_id": "aws-us-east-1", "org_id": "org", "pg_version": 17}}),
        json!({"id": "project id"}),
    )).await;
}

#[tokio::test]
async fn turso_database_contract() {
    lifecycle(Contract::new(
        "turso",
        r#"turso.database("thing", { baseUrl: `${base}/v1`, token, organization: "test org", name: "contract", group: "group" });"#,
        "/v1/organizations/test%20org/databases", "/v1/organizations/test%20org/databases/contract",
        json!({"name": "contract", "group": "group"}), json!({"DbId": "database-id"}),
    )).await;
}

#[tokio::test]
async fn planetscale_database_contract() {
    lifecycle(Contract::new(
        "planetscale",
        r#"planetscale.database("thing", { baseUrl: `${base}/v1`, token: realm.secret("Bearer contract-token-value"), organization: "test org", name: "contract", region: "us-east", cluster_size: "PS-10", kind: "mysql", replicas: 1 });"#,
        "/v1/organizations/test%20org/databases", "/v1/organizations/test%20org/databases/contract",
        json!({"name": "contract", "region": "us-east", "cluster_size": "PS-10", "kind": "mysql", "replicas": 1}),
        json!({"id": "database-id"}),
    )).await;
}

#[tokio::test]
async fn azuread_group_contract() {
    lifecycle(Contract::new(
        "azuread",
        r#"azuread.group("thing", { baseUrl: `${base}/v1.0`, token, properties: { displayName: "Contract", mailEnabled: false, mailNickname: "contract", securityEnabled: true } });"#,
        "/v1.0/groups", "/v1.0/groups/object%20id",
        json!({"displayName": "Contract", "mailEnabled": false, "mailNickname": "contract", "securityEnabled": true}),
        json!({"id": "object id"}),
    )).await;
}

#[tokio::test]
async fn vaelspire_oidc_client_contract() {
    lifecycle(Contract::new(
        "vaelspire",
        r#"vaelspire.oidcClient("thing", { baseUrl: base, token, properties: { name: "contract", clientSecret: realm.secret("contract-secret-value") } });"#,
        "/api/v1/clients", "/api/v1/clients/client%20id",
        json!({"name": "contract", "clientSecret": SECRET}), json!({"id": "client id"}),
    )).await;
}

#[tokio::test]
async fn vaelguard_vault_contract() {
    lifecycle(Contract::new(
        "vaelguard",
        r#"vaelguard.vault("thing", { baseUrl: base, token, properties: { name: "contract" } });"#,
        "/api/v1/vaults",
        "/api/v1/vaults/vault%20id",
        json!({"name": "contract"}),
        json!({"id": "vault id"}),
    ))
    .await;
}

#[tokio::test]
async fn vaelflow_pipeline_contract() {
    lifecycle(Contract::new(
        "vaelflow",
        r#"vaelflow.pipeline("thing", { baseUrl: base, token, properties: { name: "contract" } });"#,
        "/api/v1/pipelines", "/api/v1/pipelines/pipeline%20id",
        json!({"name": "contract"}), json!({"id": "pipeline id"}),
    )).await;
}

#[tokio::test]
async fn vaelhoard_registry_contract() {
    lifecycle(Contract::new(
        "vaelhoard",
        r#"vaelhoard.registry("thing", { baseUrl: base, token, properties: { name: "contract", upstreamToken: realm.secret("contract-secret-value") } });"#,
        "/api/v1/registries", "/api/v1/registries/registry%20id",
        json!({"name": "contract", "upstreamToken": SECRET}), json!({"id": "registry id"}),
    )).await;
}
