//! Rivet 2.3.31 stateful wire contracts, not live-vendor qualification.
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

const TOKEN: &str = "rivet-contract-bearer";
const INPUT: &str = "cml2ZXQtY29udHJhY3QtaW5wdXQ=";
const RESPONSE_SECRET: &str = "rivet-contract-response-secret";
const ACTOR_ID: &str = "d97pbq1nyqxw1w5qdwz0iirbqiblh2";

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Namespace,
    Pool,
    Actor,
}

impl Kind {
    fn declaration(self, revision: u8) -> String {
        match self {
            Self::Namespace => {
                format!(r#"rivet.namespace("thing", {{ ...auth, name: "contract-{revision}" }});"#)
            }
            Self::Pool => format!(
                r#"rivet.pool("thing", {{ ...auth, namespace: "contract", name: "workers", actor_eviction_delay: {revision} }});"#
            ),
            Self::Actor => format!(
                r#"rivet.actor("thing", {{ ...auth, namespace: "contract", name: "counter-{revision}", key: "tenant/one", pool: "workers", input: realm.secret("{INPUT}") }});"#
            ),
        }
    }

    fn create(self, revision: u8) -> (&'static str, String, Value) {
        match self {
            Self::Namespace => (
                "POST",
                "/namespaces".into(),
                json!({"name": format!("contract-{revision}")}),
            ),
            Self::Pool => (
                "PUT",
                "/pools/workers?namespace=contract".into(),
                json!({
                    "drain_on_version_upgrade": false,
                    "actor_eviction_delay": revision,
                    "actor_eviction_period": 0,
                    "actor_eviction_rate": 1,
                }),
            ),
            Self::Actor => (
                "POST",
                "/actors?namespace=contract".into(),
                json!({"name": format!("counter-{revision}"), "key": "tenant/one", "pool": "workers", "input": INPUT}),
            ),
        }
    }

    fn read(self, revision: u8) -> String {
        match self {
            Self::Namespace => format!("/namespaces?name=contract-{revision}"),
            Self::Pool => "/pools/workers?namespace=contract".into(),
            Self::Actor => format!("/actors/{ACTOR_ID}?namespace=contract"),
        }
    }

    fn delete(self, revision: u8) -> (&'static str, String) {
        match self {
            Self::Namespace => ("POST", format!("/namespaces/contract-{revision}/archive")),
            _ => ("DELETE", self.read(revision)),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Request {
    method: String,
    target: String,
    body: Option<Value>,
}

#[derive(Default)]
struct Remote {
    document: Option<Value>,
    requests: Vec<Request>,
    archived: Vec<String>,
    revision: u8,
    failure: Option<u16>,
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
    async fn start(kind: Kind) -> Self {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let remote = Arc::new(Mutex::new(Remote {
            revision: 1,
            ..Remote::default()
        }));
        let shared = remote.clone();
        let task = tokio::spawn(async move {
            loop {
                let (mut stream, _) = listener.accept().await.unwrap();
                tokio::time::timeout(Duration::from_secs(5), async {
                    let request = read_request(&mut stream).await;
                    let (status, body) = {
                        let mut remote = shared.lock().unwrap();
                        let result = dispatch(kind, &request, &mut remote);
                        remote.requests.push(request);
                        result
                    };
                    let body = body.to_string();
                    let header = format!(
                        "HTTP/1.1 {status} Contract\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    stream.write_all(header.as_bytes()).await.unwrap();
                    stream.write_all(body.as_bytes()).await.unwrap();
                    stream.shutdown().await.unwrap();
                })
                .await
                .expect("bounded loopback connection");
            }
        });
        Self { url, remote, task }
    }

    fn assert_requests(&self, expected: &[Request]) {
        assert!(!self.task.is_finished(), "loopback server failed");
        let actual = std::mem::take(&mut self.remote.lock().unwrap().requests);
        assert_eq!(actual, expected);
    }
}

async fn read_request(stream: &mut TcpStream) -> Request {
    let mut bytes = Vec::new();
    let mut chunk = [0; 4096];
    let end = loop {
        let count = stream.read(&mut chunk).await.unwrap();
        assert_ne!(count, 0, "truncated headers");
        bytes.extend_from_slice(&chunk[..count]);
        assert!(bytes.len() < 65536);
        if let Some(end) = bytes.windows(4).position(|part| part == b"\r\n\r\n") {
            break end + 4;
        }
    };
    let head = String::from_utf8(bytes[..end].to_vec()).unwrap();
    let mut lines = head.lines();
    let mut first = lines.next().unwrap().split_whitespace();
    let method = first.next().unwrap().to_owned();
    let target = first.next().unwrap().to_owned();
    assert_eq!(first.next(), Some("HTTP/1.1"));
    let headers: BTreeMap<_, _> = lines
        .filter_map(|line| line.split_once(':'))
        .map(|(key, value)| (key.to_ascii_lowercase(), value.trim().to_owned()))
        .collect();
    assert_eq!(headers["authorization"], format!("Bearer {TOKEN}"));
    assert!(!headers.contains_key("transfer-encoding"));
    let length = headers
        .get("content-length")
        .map_or(0, |value| value.parse::<usize>().unwrap());
    assert!(end + length < 65536);
    while bytes.len() < end + length {
        let count = stream.read(&mut chunk).await.unwrap();
        assert_ne!(count, 0, "truncated body");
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
        target,
        body,
    }
}

fn render(kind: Kind, document: &Value) -> Value {
    // Deliberately include untrusted response fields: providers must project outputs.
    let mut data = document.clone();
    data["credential"] = json!(RESPONSE_SECRET);
    match kind {
        Kind::Namespace => json!({"namespace": data}),
        Kind::Pool => json!({"pool": data}),
        Kind::Actor => json!({"actor": data, "created": true}),
    }
}

fn dispatch(kind: Kind, request: &Request, remote: &mut Remote) -> (u16, Value) {
    if let Some(status) = remote.failure {
        return (status, json!({"message": RESPONSE_SECRET}));
    }
    let revision = remote.revision;
    if request == &read(kind, revision) {
        if kind == Kind::Namespace {
            let namespaces: Vec<_> = remote.document.iter().cloned().collect();
            return (
                200,
                json!({"namespaces": namespaces, "pagination": {"cursor": null}}),
            );
        }
        return remote
            .document
            .as_ref()
            .map_or((404, json!({})), |data| (200, render(kind, data)));
    }
    if request == &write(kind, revision) {
        assert!(kind == Kind::Pool || remote.document.is_none());
        let mut data = request.body.clone().unwrap();
        match kind {
            Kind::Namespace => {
                let name = data["name"].as_str().unwrap();
                assert!(!remote.archived.iter().any(|retired| retired == name));
                data["status"] = json!("live");
                data["create_ts"] = json!(1);
            }
            Kind::Pool => data["name"] = json!("workers"),
            Kind::Actor => {
                data.as_object_mut().unwrap().remove("input");
                data["actor_id"] = json!(ACTOR_ID);
                data["namespace"] = json!("contract");
                data["destroy_ts"] = Value::Null;
            }
        }
        remote.document = Some(data.clone());
        return (200, render(kind, &data));
    }
    // A rename's preliminary GET and deletion still address the previous identity.
    if revision == 2 && request == &read(kind, 1) && kind == Kind::Namespace {
        return (
            200,
            json!({"namespaces": remote.document.iter().cloned().collect::<Vec<_>>(), "pagination": {"cursor": null}}),
        );
    }
    if request == &delete(kind, 1) || request == &delete(kind, 2) {
        if kind == Kind::Namespace {
            let data = remote.document.take().expect("namespace exists");
            remote.archived.push(data["name"].as_str().unwrap().into());
            return (
                200,
                json!({"namespace": {"name": data["name"], "status": "archiving", "create_ts": 1}}),
            );
        }
        remote.document = None;
        return (200, json!({}));
    }
    (500, json!({"error": "unexpected request"}))
}

fn read(kind: Kind, revision: u8) -> Request {
    Request {
        method: "GET".into(),
        target: kind.read(revision),
        body: None,
    }
}

fn write(kind: Kind, revision: u8) -> Request {
    let (method, target, body) = kind.create(revision);
    Request {
        method: method.into(),
        target,
        body: Some(body),
    }
}

fn delete(kind: Kind, revision: u8) -> Request {
    let (method, target) = kind.delete(revision);
    Request {
        method: method.into(),
        target,
        body: None,
    }
}

fn assert_no_plaintext(root: &Path) {
    for entry in fs::read_dir(root).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            assert_no_plaintext(&path);
        } else {
            let bytes = fs::read(path).unwrap();
            for forbidden in [TOKEN, INPUT, RESPONSE_SECRET] {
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

async fn lifecycle(kind: Kind) {
    let server = Server::start(kind).await;
    let root = tempfile::tempdir().unwrap();
    let provider = root.path().join("rivet");
    fs::create_dir(&provider).unwrap();
    for entry in
        fs::read_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../providers/rivet")).unwrap()
    {
        let entry = entry.unwrap();
        if entry
            .path()
            .extension()
            .is_some_and(|extension| extension == "ts")
        {
            fs::copy(entry.path(), provider.join(entry.file_name())).unwrap();
        }
    }
    let entry = root.path().join("entry.ts");
    let source = |revision| {
        format!(
            "import {{ realm }} from 'vael:realm';\nimport {{ rivet }} from './rivet/mod.ts';\n\
         const auth = {{ baseUrl: {}, token: realm.secret({}) }};\n{}",
            json!(server.url),
            json!(TOKEN),
            kind.declaration(revision)
        )
    };
    fs::write(&entry, source(1)).unwrap();
    let mut engine = VrealmEngine::new(EngineConfig {
        project: "rivet-contract".into(),
        stage: "test".into(),
        state_root: root.path().into(),
        age_party: AgeParty::generate().unwrap(),
        telemetry_sink: Arc::new(InMemoryTelemetrySink::new(64)),
    })
    .unwrap();
    engine.load(&entry).await.unwrap();
    server.assert_requests(&[]);
    let plan = engine
        .plan(ExecutionMode::Strict, OnDrift::Error)
        .await
        .unwrap();
    assert!(matches!(plan.actions[0].action, PlanAction::Create));
    server.assert_requests(&[]);
    assert!(!root.path().join("state").exists());
    assert_eq!(
        engine
            .apply(ExecutionMode::Strict, OnDrift::Error)
            .await
            .unwrap()
            .applied
            .len(),
        1
    );
    server.assert_requests(&[write(kind, 1)]);
    let backend = LocalFsBackend::new(root.path());
    let before = backend
        .read_resource("rivet-contract", "test", "thing")
        .unwrap()
        .unwrap();
    let plan = engine
        .plan(ExecutionMode::Strict, OnDrift::Error)
        .await
        .unwrap();
    assert!(
        matches!(plan.actions[0].action, PlanAction::Noop),
        "{plan:?}"
    );
    server.assert_requests(&[read(kind, 1)]);
    assert!(
        engine
            .apply(ExecutionMode::Strict, OnDrift::Error)
            .await
            .unwrap()
            .applied
            .is_empty()
    );
    server.assert_requests(&[read(kind, 1)]);
    assert_eq!(
        backend
            .read_resource("rivet-contract", "test", "thing")
            .unwrap()
            .unwrap(),
        before
    );
    assert_no_plaintext(&root.path().join("state"));
    assert_no_plaintext(&root.path().join(".vrealm"));

    // Authentication/API errors must not look like absence, mutate, or echo bodies.
    server.remote.lock().unwrap().failure = Some(401);
    let error = engine
        .plan(ExecutionMode::Strict, OnDrift::Autofix)
        .await
        .unwrap_err()
        .to_string();
    assert!(error.contains("RIVET_HTTP"), "{error}");
    for forbidden in [TOKEN, INPUT, RESPONSE_SECRET] {
        assert!(!error.contains(forbidden));
    }
    server.assert_requests(&[read(kind, 1)]);
    server.remote.lock().unwrap().failure = None;
    assert_eq!(
        backend
            .read_resource("rivet-contract", "test", "thing")
            .unwrap()
            .unwrap(),
        before
    );

    fs::write(&entry, source(2)).unwrap();
    engine.load(&entry).await.unwrap();
    let plan = engine
        .plan(ExecutionMode::Strict, OnDrift::Error)
        .await
        .unwrap();
    assert!(!matches!(plan.actions[0].action, PlanAction::Noop));
    server.assert_requests(&[read(kind, 1)]);
    server.remote.lock().unwrap().revision = 2;
    assert!(
        !engine
            .apply(ExecutionMode::Strict, OnDrift::Error)
            .await
            .unwrap()
            .applied
            .is_empty()
    );
    let mut expected = vec![read(kind, 1)];
    if kind != Kind::Pool {
        expected.push(delete(kind, 1));
    }
    expected.push(write(kind, 2));
    server.assert_requests(&expected);
    assert!(!engine.drift().await.unwrap().has_drift());
    server.assert_requests(&[read(kind, 2)]);

    // Namespace deletion is not an upstream operation: archived/failed names
    // cannot be reused. Its real out-of-band archive must fail closed.
    if kind == Kind::Namespace {
        for status in ["archiving", "archived", "failed"] {
            server.remote.lock().unwrap().document.as_mut().unwrap()["status"] = json!(status);
            let error = engine
                .apply(ExecutionMode::Strict, OnDrift::Autofix)
                .await
                .unwrap_err()
                .to_string();
            assert!(error.contains("RIVET_NAMESPACE_RETIRED"), "{error}");
            server.assert_requests(&[read(kind, 2), read(kind, 2)]);
        }
        // Restore fixture visibility only to exercise the destroy hook.
        server.remote.lock().unwrap().document.as_mut().unwrap()["status"] = json!("live");
    } else {
        {
            let mut remote = server.remote.lock().unwrap();
            if kind == Kind::Pool {
                remote.document.as_mut().unwrap()["actor_eviction_delay"] = json!(99);
            } else {
                // Destroyed actors are immutable; autofix recreates missing actors.
                remote.document = None;
            }
        }
        assert!(engine.drift().await.unwrap().has_drift());
        server.assert_requests(&[read(kind, 2)]);
        let plan = engine
            .plan(ExecutionMode::Strict, OnDrift::Autofix)
            .await
            .unwrap();
        assert!(!matches!(plan.actions[0].action, PlanAction::Noop));
        server.assert_requests(&[read(kind, 2)]);
        assert!(
            !engine
                .apply(ExecutionMode::Strict, OnDrift::Autofix)
                .await
                .unwrap()
                .applied
                .is_empty()
        );
        let mut expected = vec![read(kind, 2)];
        if kind == Kind::Actor {
            expected.push(read(kind, 2));
        }
        expected.push(write(kind, 2));
        server.assert_requests(&expected);
        assert!(!engine.drift().await.unwrap().has_drift());
        server.assert_requests(&[read(kind, 2)]);
    }
    assert!(
        engine
            .apply(ExecutionMode::Strict, OnDrift::Error)
            .await
            .unwrap()
            .applied
            .is_empty()
    );
    server.assert_requests(&[read(kind, 2)]);
    // Metadata-only changes (including the same update path used by token
    // rotation) must never archive a namespace or destroy a healthy actor.
    fs::write(
        &entry,
        source(2).replace("...auth,", "...auth, dependsOn: [],"),
    )
    .unwrap();
    engine.load(&entry).await.unwrap();
    assert_eq!(
        engine
            .apply(ExecutionMode::Strict, OnDrift::Error)
            .await
            .unwrap()
            .applied
            .len(),
        1
    );
    server.assert_requests(&[
        read(kind, 2),
        if kind == Kind::Pool {
            write(kind, 2)
        } else {
            read(kind, 2)
        },
    ]);
    assert!(server.remote.lock().unwrap().document.is_some());
    if kind == Kind::Pool {
        // API refuses deleting a pool with connected nodes; keep local state.
        server.remote.lock().unwrap().failure = Some(409);
        let error = engine.destroy().await.unwrap_err().to_string();
        assert!(error.contains("RIVET_HTTP"), "{error}");
        assert!(!error.contains(RESPONSE_SECRET));
        server.assert_requests(&[delete(kind, 2)]);
        assert!(
            backend
                .read_resource("rivet-contract", "test", "thing")
                .unwrap()
                .is_some()
        );
        server.remote.lock().unwrap().failure = None;
    }
    assert_eq!(engine.destroy().await.unwrap().destroyed, ["thing"]);
    server.assert_requests(&[delete(kind, 2)]);
    assert!(server.remote.lock().unwrap().document.is_none());
    assert!(
        backend
            .list_resources("rivet-contract", "test")
            .unwrap()
            .is_empty()
    );
    assert_no_plaintext(&root.path().join("state"));
    assert_no_plaintext(&root.path().join(".vrealm"));
    println!(
        "PASS {kind:?}: GET-only plan, create, no-op, change, drift, autofix/fail-closed, destroy"
    );
}

#[tokio::test]
async fn namespace_contract() {
    lifecycle(Kind::Namespace).await;
}

#[tokio::test]
async fn pool_contract() {
    lifecycle(Kind::Pool).await;
}

#[tokio::test]
async fn actor_contract() {
    lifecycle(Kind::Actor).await;
}
