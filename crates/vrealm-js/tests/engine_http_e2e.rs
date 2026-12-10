//! End-to-end proof: a custom TypeScript resource drives a loopback CRUD API
//! through `vael:realm` and `vael:realm/http` across the full engine lifecycle.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::Value;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use vrealm_core::{InMemoryTelemetrySink, TelemetrySink};
use vrealm_js::{EngineConfig, EngineError, ExecutionMode, OnDrift, PlanAction, VrealmEngine};
use vrealm_state::AgeParty;

const SECRET: &str = "super-secret-token";

struct TempRoot(PathBuf);

impl TempRoot {
    fn new() -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let path =
            std::env::temp_dir().join(format!("vrealm-js-test-{nanos}-{}", std::process::id()));
        fs::create_dir_all(&path).expect("temp root");
        Self(path)
    }

    fn path(&self) -> &PathBuf {
        &self.0
    }
}

impl Drop for TempRoot {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[derive(Clone)]
struct Item {
    name: String,
    value: String,
    version: u64,
}

impl Item {
    fn etag(&self) -> String {
        format!("W/\"v{}\"", self.version)
    }

    fn json(&self) -> Value {
        serde_json::json!({
            "id": self.version,
            "name": self.name,
            "value": self.value,
            "etag": self.etag(),
        })
    }
}

#[derive(Default)]
struct ServerState {
    item: Option<Item>,
    version: u64,
    posts: usize,
    puts: usize,
    deletes: usize,
    gets: usize,
}

impl ServerState {
    fn mutations(&self) -> (usize, usize, usize) {
        (self.posts, self.puts, self.deletes)
    }
}

struct Request {
    method: String,
    path: String,
    headers: BTreeMap<String, String>,
    body: Vec<u8>,
}

struct Response {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Response {
    fn status(status: u16) -> Self {
        Self {
            status,
            headers: Vec::new(),
            body: Vec::new(),
        }
    }

    fn json(status: u16, value: &Value, etag: Option<&str>) -> Self {
        let mut headers = vec![("Content-Type".to_owned(), "application/json".to_owned())];
        if let Some(etag) = etag {
            headers.push(("ETag".to_owned(), etag.to_owned()));
        }
        Self {
            status,
            headers,
            body: serde_json::to_vec(value).unwrap_or_default(),
        }
    }
}

async fn serve(listener: TcpListener, state: Arc<Mutex<ServerState>>) {
    loop {
        let Ok((socket, _)) = listener.accept().await else {
            return;
        };
        let state = Arc::clone(&state);
        tokio::spawn(async move {
            let _ = handle_connection(socket, state).await;
        });
    }
}

async fn handle_connection(
    mut socket: TcpStream,
    state: Arc<Mutex<ServerState>>,
) -> std::io::Result<()> {
    let Some(request) = read_request(&mut socket).await? else {
        return Ok(());
    };
    let response = dispatch(&request, &state);
    write_response(&mut socket, response).await?;
    Ok(())
}

fn dispatch(request: &Request, state: &Arc<Mutex<ServerState>>) -> Response {
    let mut state = state.lock().expect("server state poisoned");
    match (request.method.as_str(), request.path.as_str()) {
        ("GET", "/widget") => {
            state.gets += 1;
            let Some(item) = state.item.clone() else {
                return Response::status(404);
            };
            let etag = item.etag();
            if request.headers.get("if-none-match") == Some(&etag) {
                return Response {
                    status: 304,
                    headers: vec![("ETag".to_owned(), etag)],
                    body: Vec::new(),
                };
            }
            Response::json(200, &item.json(), Some(&etag))
        }
        ("POST", "/widget") => {
            state.posts += 1;
            state.version += 1;
            let version = state.version;
            let body: Value = serde_json::from_slice(&request.body).unwrap_or(Value::Null);
            let item = Item {
                name: string_field(&body, "name"),
                value: string_field(&body, "value"),
                version,
            };
            let etag = item.etag();
            let json = item.json();
            state.item = Some(item);
            Response::json(201, &json, Some(&etag))
        }
        ("PUT", "/widget") => {
            state.puts += 1;
            state.version += 1;
            let version = state.version;
            let body: Value = serde_json::from_slice(&request.body).unwrap_or(Value::Null);
            let item = Item {
                name: string_field(&body, "name"),
                value: string_field(&body, "value"),
                version,
            };
            let etag = item.etag();
            let json = item.json();
            state.item = Some(item);
            Response::json(200, &json, Some(&etag))
        }
        ("DELETE", "/widget") => {
            state.deletes += 1;
            state.version += 1;
            state.item = None;
            Response::status(204)
        }
        _ => Response::status(404),
    }
}

fn string_field(body: &Value, name: &str) -> String {
    body.get(name)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

async fn read_request(stream: &mut TcpStream) -> std::io::Result<Option<Request>> {
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        let read = stream.read(&mut chunk).await?;
        if read == 0 {
            return Ok(None);
        }
        buffer.extend_from_slice(&chunk[..read]);
        let Some(header_end) = find_subsequence(&buffer, b"\r\n\r\n") else {
            continue;
        };
        let head = String::from_utf8_lossy(&buffer[..header_end]).into_owned();
        let mut lines = head.split("\r\n");
        let request_line = lines.next().unwrap_or_default();
        let mut parts = request_line.split_whitespace();
        let method = parts.next().unwrap_or_default().to_owned();
        let path = parts.next().unwrap_or_default().to_owned();
        let mut headers = BTreeMap::new();
        let mut content_length = 0usize;
        for line in lines {
            let Some((name, value)) = line.split_once(':') else {
                continue;
            };
            let name = name.trim().to_ascii_lowercase();
            let value = value.trim().to_owned();
            if name == "content-length" {
                content_length = value.parse().unwrap_or(0);
            }
            headers.insert(name, value);
        }
        let body_start = header_end + 4;
        while buffer.len() < body_start + content_length {
            let read = stream.read(&mut chunk).await?;
            if read == 0 {
                break;
            }
            buffer.extend_from_slice(&chunk[..read]);
        }
        let end = (body_start + content_length).min(buffer.len());
        let body = buffer[body_start..end].to_vec();
        return Ok(Some(Request {
            method,
            path,
            headers,
            body,
        }));
    }
}

async fn write_response(stream: &mut TcpStream, response: Response) -> std::io::Result<()> {
    let reason = match response.status {
        200 => "OK",
        201 => "Created",
        204 => "No Content",
        304 => "Not Modified",
        404 => "Not Found",
        _ => "Error",
    };
    let mut head = format!(
        "HTTP/1.1 {} {reason}\r\nContent-Length: {}\r\nConnection: close\r\n",
        response.status,
        response.body.len()
    );
    for (name, value) in response.headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes()).await?;
    stream.write_all(&response.body).await?;
    stream.shutdown().await
}

fn find_subsequence(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

fn source(base: &str) -> String {
    TS_SOURCE.replace("__BASE__", base)
}

const TS_SOURCE: &str = r#"
import { realm } from "vael:realm";
import { http } from "vael:realm/http";

const BASE = "__BASE__";

realm.resource("test/widget", {
    type: "test:widget",
    inputs: {
        name: "widget",
        value: "desired",
        apiToken: realm.secret("super-secret-token"),
    },
    driftPolicy: "autofix",
    async create(ctx) {
        const res = await http.post(`${BASE}/widget`, {
            json: { name: ctx.inputs.name, value: ctx.inputs.value },
            headers: { "x-token": ctx.inputs.apiToken },
        });
        return res.json;
    },
    async read(ctx) {
        const res = await http.get(`${BASE}/widget`);
        if (res.notModified) {
            return ctx.outputs;
        }
        if (res.status === 404) {
            return null;
        }
        return res.json;
    },
    async update(ctx) {
        const res = await http.put(`${BASE}/widget`, {
            json: { name: ctx.inputs.name, value: ctx.inputs.value },
            headers: { "x-token": ctx.inputs.apiToken },
        });
        return res.json;
    },
    async delete() {
        await http.del(`${BASE}/widget`);
    },
});
"#;

fn resource_files(root: &Path) -> Vec<PathBuf> {
    let directory = root.join("state/test/stage/resources");
    let Ok(entries) = fs::read_dir(&directory) else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().and_then(|ext| ext.to_str()) == Some("json"))
        .collect();
    paths.sort();
    paths
}

#[tokio::test]
async fn realm_http_custom_resource_full_lifecycle() {
    let state = Arc::new(Mutex::new(ServerState::default()));
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let address = listener.local_addr().expect("addr");
    let serve_state = Arc::clone(&state);
    let server = tokio::spawn(serve(listener, serve_state));

    let root = TempRoot::new();
    let entry = root.path().join("vrealm.ts");
    fs::write(&entry, source(&format!("http://{address}"))).expect("write entry");

    let sink: Arc<dyn TelemetrySink> = Arc::new(InMemoryTelemetrySink::new(512));
    let config = EngineConfig {
        project: "test".to_owned(),
        stage: "stage".to_owned(),
        state_root: root.path().clone(),
        age_party: AgeParty::generate().expect("age party"),
        telemetry_sink: sink,
    };
    let mut engine = VrealmEngine::new(config).expect("engine");
    let topology = engine.load(&entry).await.expect("load");
    assert_eq!(topology.resources, vec!["test/widget".to_owned()]);
    assert_eq!(topology.apply_order, vec!["test/widget".to_owned()]);

    // 1. Planning never mutates the server.
    let plan = engine
        .plan(ExecutionMode::Reconcile, OnDrift::Autofix)
        .await
        .expect("plan");
    assert_eq!(plan.actions.len(), 1);
    assert!(matches!(plan.actions[0].action, PlanAction::Create));
    {
        let state = state.lock().expect("state");
        assert_eq!(state.mutations(), (0, 0, 0));
        assert!(state.gets >= 1);
    }

    // 2. Apply creates the resource and encrypts the secret on disk.
    let report = engine
        .apply(ExecutionMode::Reconcile, OnDrift::Autofix)
        .await
        .expect("apply");
    assert_eq!(report.applied.len(), 1);
    assert_eq!(report.applied[0].action, "create");
    assert_eq!(report.resources_written, 1);
    {
        let state = state.lock().expect("state");
        let item = state.item.as_ref().expect("item created");
        assert_eq!(item.value, "desired");
        assert_eq!(state.posts, 1);
    }

    let scope_dir = root.path().join("state/test/stage");
    assert!(scope_dir.join("scope.key.age").exists());
    let files = resource_files(root.path());
    assert_eq!(files.len(), 1);
    let rendered = fs::read_to_string(&files[0]).expect("read resource");
    assert!(!rendered.contains(SECRET), "secret leaked into state");
    assert!(rendered.contains("$secret"), "secret was not sealed");
    let ciphertext_before = fs::read(&files[0]).expect("ciphertext");

    // 3. Re-apply is a no-op and preserves the ciphertext byte for byte.
    let counters_before = state.lock().expect("state").mutations();
    let reapply = engine
        .apply(ExecutionMode::Reconcile, OnDrift::Autofix)
        .await
        .expect("re-apply");
    assert!(reapply.applied.is_empty(), "re-apply mutated state");
    assert_eq!(state.lock().expect("state").mutations(), counters_before);
    let ciphertext_after = fs::read(&files[0]).expect("ciphertext");
    assert_eq!(ciphertext_before, ciphertext_after);

    // 4. Out-of-band mutation is detected by drift.
    {
        let mut state = state.lock().expect("state");
        state.version += 1;
        let version = state.version;
        if let Some(item) = state.item.as_mut() {
            item.value = "mutated-out-of-band".to_owned();
            item.version = version;
        }
    }
    let drift = engine.drift().await.expect("drift");
    assert!(
        drift
            .actions
            .iter()
            .any(|action| matches!(action.action, PlanAction::DriftObserved { .. })),
        "drift was not observed: {drift:?}"
    );

    // 5. Strict + Error fails closed with zero mutation.
    let mutations_before_error = state.lock().expect("state").mutations();
    let error = engine
        .apply(ExecutionMode::Strict, OnDrift::Error)
        .await
        .expect_err("strict error should block");
    assert!(matches!(error, EngineError::DriftBlocked(_)), "{error:?}");
    assert_eq!(
        state.lock().expect("state").mutations(),
        mutations_before_error
    );

    // 6. Strict + Autofix reconciles the server.
    let reconcile = engine
        .apply(ExecutionMode::Strict, OnDrift::Autofix)
        .await
        .expect("autofix");
    assert!(!reconcile.applied.is_empty());
    {
        let state = state.lock().expect("state");
        assert_eq!(state.item.as_ref().expect("item").value, "desired");
        assert_eq!(state.puts, 1);
    }

    // 7. Destroy removes the remote item and the local state.
    let destroyed = engine.destroy().await.expect("destroy");
    assert_eq!(destroyed.destroyed, vec!["test/widget".to_owned()]);
    assert_eq!(destroyed.records_removed, 1);
    assert!(state.lock().expect("state").item.is_none());
    assert!(resource_files(root.path()).is_empty());

    server.abort();
}
