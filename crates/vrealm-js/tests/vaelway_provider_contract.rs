//! Stateful contracts against the actual per-name Vaelway Admin wire shapes.
//! This is loopback qualification, not a live Vaelway server test.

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

const TOKEN: &str = "synthetic-vaelway-contract-token";
const RESPONSE_SECRET: &str = "synthetic-unexpected-response-secret";

#[derive(Debug)]
struct Request {
    method: String,
    path: String,
    headers: BTreeMap<String, String>,
    body: Option<Value>,
}

#[derive(Default)]
struct Remote {
    document: Option<Value>,
    revision: u64,
    requests: Vec<Request>,
    conflict: bool,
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
    async fn start(collection: &'static str) -> Self {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let remote = Arc::new(Mutex::new(Remote::default()));
        let state = remote.clone();
        let task = tokio::spawn(async move {
            loop {
                let (mut stream, _) = listener.accept().await.unwrap();
                tokio::time::timeout(Duration::from_secs(5), async {
                    let request = read_request(&mut stream).await;
                    assert_eq!(request.path, format!("/api/v1/{collection}/test%20name"));
                    assert_eq!(request.headers["authorization"], format!("Bearer {TOKEN}"));
                    let (status, body, tag) = {
                        let mut remote = state.lock().unwrap();
                        let response = dispatch(&request, &mut remote);
                        remote.requests.push(request);
                        response
                    };
                    let body = if status == 304 {
                        String::new()
                    } else {
                        body.to_string()
                    };
                    let response = format!(
                        "HTTP/1.1 {status} Contract\r\nContent-Type: application/json\r\nETag: {tag}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    stream.write_all(response.as_bytes()).await.unwrap();
                    stream.shutdown().await.unwrap();
                })
                .await
                .expect("bounded loopback connection");
            }
        });
        Self { url, remote, task }
    }

    fn requests(&self, methods: &[&str]) -> Vec<Request> {
        assert!(!self.task.is_finished(), "loopback task failed");
        let requests = std::mem::take(&mut self.remote.lock().unwrap().requests);
        assert_eq!(
            requests
                .iter()
                .map(|r| r.method.as_str())
                .collect::<Vec<_>>(),
            methods,
            "{requests:?}"
        );
        for request in &requests {
            if request.method == "GET" || request.method == "DELETE" {
                assert!(request.body.is_none());
            }
        }
        requests
    }
}

async fn read_request(stream: &mut TcpStream) -> Request {
    let mut bytes = Vec::new();
    let mut chunk = [0; 4096];
    let end = loop {
        let count = stream.read(&mut chunk).await.unwrap();
        assert_ne!(count, 0);
        bytes.extend_from_slice(&chunk[..count]);
        assert!(bytes.len() < 65536);
        if let Some(end) = bytes.windows(4).position(|v| v == b"\r\n\r\n") {
            break end + 4;
        }
    };
    let head = String::from_utf8(bytes[..end].to_vec()).unwrap();
    let mut lines = head.lines();
    let mut first = lines.next().unwrap().split_whitespace();
    let method = first.next().unwrap().into();
    let path = first.next().unwrap().into();
    let headers: BTreeMap<String, String> = lines
        .filter_map(|line| line.split_once(':'))
        .map(|(key, value)| (key.to_ascii_lowercase(), value.trim().into()))
        .collect();
    assert!(!headers.contains_key("transfer-encoding"));
    let length: usize = headers
        .get("content-length")
        .map_or(0, |v| v.parse().unwrap());
    assert!(end + length < 65536);
    while bytes.len() < end + length {
        let count = stream.read(&mut chunk).await.unwrap();
        assert_ne!(count, 0);
        bytes.extend_from_slice(&chunk[..count]);
    }
    let body = if length == 0 {
        None
    } else {
        assert_eq!(headers["content-type"], "application/json");
        Some(serde_json::from_slice(&bytes[end..end + length]).unwrap())
    };
    Request {
        method,
        path,
        headers,
        body,
    }
}

fn dispatch(request: &Request, remote: &mut Remote) -> (u16, Value, String) {
    let tag = format!("\"{}\"", remote.revision);
    let (status, body) = match request.method.as_str() {
        "GET" => match &remote.document {
            None => (404, json!({})),
            Some(_) if request.headers.get("if-none-match") == Some(&tag) => (304, Value::Null),
            Some(document) => {
                let mut document = document.clone();
                // Unexpected fields must never become persisted outputs.
                document["private_key_pem"] = json!(RESPONSE_SECRET);
                document["password"] = json!(RESPONSE_SECRET);
                (200, document)
            }
        },
        "PUT" => {
            if std::mem::take(&mut remote.conflict)
                || request
                    .headers
                    .get("if-match")
                    .is_some_and(|value| value != &tag)
            {
                (412, json!({"error": RESPONSE_SECRET}))
            } else {
                remote.document = request.body.clone();
                remote.revision += 1;
                return (
                    200,
                    json!({"resource": remote.document, "revision_id": "not-an-etag", "token": RESPONSE_SECRET}),
                    format!("\"{}\"", remote.revision),
                );
            }
        }
        "DELETE" => {
            if remote.document.take().is_some() {
                (200, json!({"deleted": true}))
            } else {
                (404, json!({}))
            }
        }
        _ => (500, json!({"error": "unexpected method"})),
    };
    (status, body, tag)
}

fn assert_no_plaintext(root: &Path) {
    if !root.exists() {
        return;
    }
    for entry in fs::read_dir(root).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            assert_no_plaintext(&path);
        } else {
            let bytes = fs::read(path).unwrap();
            for forbidden in [TOKEN, RESPONSE_SECRET] {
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

fn write_entry(path: &Path, server: &Server, kind: &str, config: &Value) {
    fs::write(
        path,
        format!(
            "import {{ realm }} from 'vael:realm';\n\
             import {{ vaelway }} from './vaelway/mod.ts';\n\
             vaelway.{kind}('thing', {{ baseUrl: {}, token: realm.secret({}), name: 'test name', config: {} }}, {{ driftPolicy: 'autofix' }});",
            serde_json::to_string(&server.url).unwrap(),
            serde_json::to_string(TOKEN).unwrap(),
            config,
        ),
    )
    .unwrap();
}

async fn lifecycle(kind: &str, collection: &'static str, config: Value, changed: Value) {
    let server = Server::start(collection).await;
    let root = tempfile::tempdir().unwrap();
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../providers/vaelway");
    let target = root.path().join("vaelway");
    fs::create_dir(&target).unwrap();
    for entry in fs::read_dir(source).unwrap() {
        let entry = entry.unwrap();
        if entry.path().extension().is_some_and(|ext| ext == "ts") {
            fs::copy(entry.path(), target.join(entry.file_name())).unwrap();
        }
    }
    let entry = root.path().join("entry.ts");
    let mut sparse = config.clone();
    for key in [
        "preserve_host",
        "protocol",
        "lb",
        "websocket",
        "priority",
        "sni",
        "require_tls",
        "methods",
    ] {
        sparse.as_object_mut().unwrap().remove(key);
    }
    if let Some(upstreams) = sparse.get_mut("upstreams").and_then(Value::as_array_mut) {
        for upstream in upstreams {
            upstream.as_object_mut().unwrap().remove("weight");
            upstream.as_object_mut().unwrap().remove("max_conns");
        }
    }
    write_entry(&entry, &server, kind, &sparse);
    let mut engine = VrealmEngine::new(EngineConfig {
        project: "contract".into(),
        stage: "test".into(),
        state_root: root.path().into(),
        age_party: AgeParty::generate().unwrap(),
        telemetry_sink: Arc::new(InMemoryTelemetrySink::new(32)),
    })
    .unwrap();
    engine.load(&entry).await.unwrap();
    server.requests(&[]);
    let plan = engine
        .plan(ExecutionMode::Strict, OnDrift::Error)
        .await
        .unwrap();
    assert!(matches!(plan.actions[0].action, PlanAction::Create));
    server.requests(&[]);
    assert!(!root.path().join("state").exists());
    let applied = engine
        .apply(ExecutionMode::Strict, OnDrift::Error)
        .await
        .unwrap();
    assert_eq!(applied.applied.len(), 1);
    let requests = server.requests(&["PUT"]);
    assert_eq!(
        requests[0].body,
        Some(config.clone()),
        "native normalized body"
    );
    assert!(!requests[0].headers.contains_key("if-match"));
    let plan = engine
        .plan(ExecutionMode::Strict, OnDrift::Error)
        .await
        .unwrap();
    assert!(matches!(plan.actions[0].action, PlanAction::Noop));
    let requests = server.requests(&["GET"]);
    assert_eq!(requests[0].headers["if-none-match"], "\"1\"");
    assert!(
        engine
            .apply(ExecutionMode::Strict, OnDrift::Error)
            .await
            .unwrap()
            .applied
            .is_empty()
    );
    server.requests(&["GET"]);
    assert!(!engine.drift().await.unwrap().has_drift());
    server.requests(&["GET"]);

    // A local edit must PUT, not delete/recreate, even for listener/mode changes.
    write_entry(&entry, &server, kind, &changed);
    engine.load(&entry).await.unwrap();
    let plan = engine
        .plan(ExecutionMode::Strict, OnDrift::Error)
        .await
        .unwrap();
    assert!(
        matches!(plan.actions[0].action, PlanAction::Update { .. }),
        "{plan:?}"
    );
    server.requests(&["GET"]);
    engine
        .apply(ExecutionMode::Strict, OnDrift::Error)
        .await
        .unwrap();
    let requests = server.requests(&["GET", "GET", "PUT"]);
    assert_eq!(requests[2].body, Some(changed.clone()));
    assert_eq!(requests[2].headers["if-match"], "\"1\"");

    // Drift must change outputs, not collapse into an existence-only observation.
    {
        let mut remote = server.remote.lock().unwrap();
        remote.document = Some(config.clone());
        remote.revision += 1;
    }
    // Resource default is fail-closed even when the run defers to resource policy.
    let explicit_policy = fs::read_to_string(&entry).unwrap();
    fs::write(
        &entry,
        explicit_policy.replace("{ driftPolicy: 'autofix' }", "{}"),
    )
    .unwrap();
    engine.load(&entry).await.unwrap();
    let blocked = engine
        .plan(ExecutionMode::Strict, OnDrift::Autofix)
        .await
        .unwrap();
    assert!(
        matches!(blocked.actions[0].action, PlanAction::DriftError { .. }),
        "{blocked:?}"
    );
    server.requests(&["GET"]);
    fs::write(&entry, explicit_policy).unwrap();
    engine.load(&entry).await.unwrap();
    assert!(engine.drift().await.unwrap().has_drift());
    server.requests(&["GET"]);
    let plan = engine
        .plan(ExecutionMode::Strict, OnDrift::Autofix)
        .await
        .unwrap();
    assert!(
        !matches!(plan.actions[0].action, PlanAction::Noop),
        "{plan:?}"
    );
    server.requests(&["GET"]);
    engine
        .apply(ExecutionMode::Strict, OnDrift::Autofix)
        .await
        .unwrap();
    let requests = server.requests(&["GET", "GET", "PUT"]);
    assert_eq!(requests[2].headers["if-match"], "\"3\"");
    assert_eq!(
        server.remote.lock().unwrap().document,
        Some(changed.clone())
    );
    assert!(!engine.drift().await.unwrap().has_drift());
    server.requests(&["GET"]);

    // Simulate a race after preflight: one conditional write, no retries or body leaks.
    {
        let mut remote = server.remote.lock().unwrap();
        remote.document = Some(config);
        remote.revision += 1;
        remote.conflict = true;
    }
    let error = engine
        .apply(ExecutionMode::Strict, OnDrift::Autofix)
        .await
        .unwrap_err();
    assert!(error.to_string().contains("VAELWAY_CONCURRENT"), "{error}");
    assert!(!error.to_string().contains(RESPONSE_SECRET));
    server.requests(&["GET", "GET", "PUT"]);
    engine
        .apply(ExecutionMode::Strict, OnDrift::Autofix)
        .await
        .unwrap();
    server.requests(&["GET", "GET", "PUT"]);

    // GET 404 is drift; repair recreates with PUT.
    server.remote.lock().unwrap().document = None;
    assert!(engine.drift().await.unwrap().has_drift());
    server.requests(&["GET"]);
    engine
        .apply(ExecutionMode::Strict, OnDrift::Autofix)
        .await
        .unwrap();
    let requests = server.requests(&["GET", "GET", "PUT"]);
    assert_eq!(requests[2].body, Some(changed));
    assert!(!requests[2].headers.contains_key("if-match"));
    assert_no_plaintext(&root.path().join("state"));
    assert_no_plaintext(&root.path().join(".vrealm"));
    let destroyed = engine.destroy().await.unwrap();
    assert_eq!(destroyed.destroyed, ["thing"]);
    server.requests(&["DELETE"]);
    assert!(server.remote.lock().unwrap().document.is_none());
    let backend = LocalFsBackend::new(root.path());
    assert!(
        backend
            .list_resources("contract", "test")
            .unwrap()
            .is_empty()
    );
    assert_no_plaintext(&root.path().join("state"));
    assert_no_plaintext(&root.path().join(".vrealm"));

    // DELETE 404 is also successful: lost remote state must not strand local state.
    engine
        .apply(ExecutionMode::Strict, OnDrift::Error)
        .await
        .unwrap();
    server.requests(&["PUT"]);
    server.remote.lock().unwrap().document = None;
    assert_eq!(engine.destroy().await.unwrap().destroyed, ["thing"]);
    server.requests(&["DELETE"]);
    assert!(
        backend
            .list_resources("contract", "test")
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn service_contract() {
    let config = json!({
        "preserve_host": true, "protocol": "http1", "lb": "round_robin",
        "upstreams": [{"address": "127.0.0.1:8080", "weight": 1, "max_conns": null}]
    });
    let mut changed = config.clone();
    changed["upstreams"][0]["address"] = json!("127.0.0.1:8081");
    lifecycle("service", "services", config, changed).await;
}

#[tokio::test]
async fn route_contract() {
    let config = json!({
        "service": "backend", "hosts": ["example.test"], "paths": ["/{*rest}"],
        "methods": [], "priority": 0, "websocket": true
    });
    let mut changed = config.clone();
    changed["priority"] = json!(10);
    lifecycle("route", "routes", config, changed).await;
}

#[tokio::test]
async fn tcp_service_contract() {
    let config = json!({
        "listener": "database", "mode": "tcp", "sni": [], "lb": "round_robin",
        "require_tls": true,
        "upstreams": [{"address": "127.0.0.1:5432", "weight": 1, "max_conns": null}]
    });
    let mut changed = config.clone();
    changed["listener"] = json!("database-next");
    changed["mode"] = json!("postgres");
    lifecycle("tcpService", "tcp-services", config, changed).await;
}
