//! End-to-end proof: a custom TypeScript resource drives a loopback CRUD API
//! through `vael:realm` and `vael:realm/http` across the full engine lifecycle.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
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
        static NEXT_ROOT: AtomicU64 = AtomicU64::new(0);
        let sequence = NEXT_ROOT.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "vrealm-js-test-{nanos}-{}-{sequence}",
            std::process::id()
        ));
        fs::create_dir(&path).expect("exclusive temp root");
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
        ("POST", "/aws-read") => {
            state.gets += 1;
            Response::json(200, &serde_json::json!({}), None)
        }
        (_, "/redirect302" | "/redirect307") => Response {
            status: if request.path == "/redirect302" {
                302
            } else {
                307
            },
            headers: vec![("Location".into(), "/widget".into())],
            body: Vec::new(),
        },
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

fn engine(root: &TempRoot) -> VrealmEngine {
    VrealmEngine::new(EngineConfig {
        project: "test".into(),
        stage: "stage".into(),
        state_root: root.path().clone(),
        age_party: AgeParty::generate().unwrap(),
        telemetry_sink: Arc::new(InMemoryTelemetrySink::new(512)),
    })
    .unwrap()
}

#[tokio::test]
async fn redirects_return_directly_without_replaying_headers_or_body() {
    let state = Arc::new(Mutex::new(ServerState::default()));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(serve(listener, state.clone()));
    for insecure in [false, true] {
        for status in [302, 307] {
            let root = TempRoot::new();
            let entry = root.path().join("redirect.ts");
            let mut engine = engine(&root);
            fs::write(
                &entry,
                format!(
                    r#"
                import {{ realm }} from "vael:realm";
                import {{ http }} from "vael:realm/http";
                realm.resource("test/redirect-{insecure}-{status}", {{
                  type: "test:redirect", inputs: {{}},
                  async create() {{
                    const response = await http.post("http://{address}/redirect{status}", {{
                      headers: {{ "x-api-key": realm.secret("redirect-header-secret") }},
                      body: realm.secret("redirect-body-secret"),
                      insecureSkipVerify: {insecure}
                    }});
                    if (response.status !== {status}) throw new Error("redirect followed");
                    return {{ status: response.status }};
                  }}
                }});
            "#
                ),
            )
            .unwrap();
            engine.load(&entry).await.unwrap();
            engine
                .apply(ExecutionMode::Reconcile, OnDrift::Autofix)
                .await
                .unwrap();
            let remote = state.lock().unwrap();
            assert_eq!(remote.mutations(), (0, 0, 0));
            assert_eq!(remote.gets, 0);
        }
    }
    server.abort();
}

#[tokio::test]
async fn load_plan_and_drift_block_mutations_before_transport() {
    let state = Arc::new(Mutex::new(ServerState::default()));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(serve(listener, state.clone()));
    let root = TempRoot::new();
    let entry = root.path().join("boundary.ts");
    let mut engine = engine(&root);
    let prelude = format!(
        r#"import {{ realm }} from "vael:realm";
        import {{ http }} from "vael:realm/http";
        const url = "http://{address}/widget";"#
    );
    fs::write(&entry, format!("{prelude}\nawait http.post(url);")).unwrap();
    let error = engine.load(&entry).await.expect_err("load must block");
    assert!(
        error.to_string().contains("forbidden during load"),
        "{error}"
    );
    assert_eq!(state.lock().unwrap().mutations(), (0, 0, 0));
    fs::write(
        &entry,
        format!(
            r#"{prelude}
        realm.resource("test/widget", {{
          type: "test:widget", inputs: {{}},
          async read() {{ await http.post(url); return null; }},
          async create() {{ return {{}}; }}
        }});"#
        ),
    )
    .unwrap();
    engine.load(&entry).await.unwrap();
    for mode in [ExecutionMode::Reconcile, ExecutionMode::Observe] {
        let error = engine
            .plan(mode, OnDrift::Observe)
            .await
            .expect_err("read mutation");
        assert!(
            error.to_string().contains("forbidden during plan"),
            "{error}"
        );
    }
    assert!(engine.drift().await.is_err());
    assert_eq!(state.lock().unwrap().mutations(), (0, 0, 0));
    server.abort();
}

#[tokio::test]
async fn every_host_mutation_is_guarded_in_load_and_read_hooks() {
    let root = TempRoot::new();
    let entry = root.path().join("guard.ts");
    let mut engine = engine(&root);
    let imports = r#"import { realm } from "vael:realm";
        import { http } from "vael:realm/http";
        import { docker } from "vael:realm/docker";
        import { sql } from "vael:realm/sql";"#;
    let mut mutations = vec![
        "sql.pgExec()".to_owned(),
        "sql.pgSetRolePassword()".to_owned(),
        r#"http.request({method: realm.secret("POST"), url: "http://127.0.0.1:1"})"#.to_owned(),
    ];
    for operation in [
        "createContainer",
        "startContainer",
        "stopContainer",
        "removeContainer",
        "createNetwork",
        "removeNetwork",
        "createVolume",
        "removeVolume",
        "pullImage",
    ] {
        mutations.push(format!("docker.{operation}()"));
    }
    for method in ["POST", "PUT", "PATCH", "DELETE", "TRACE", "CUSTOM"] {
        mutations.push(format!(
            r#"http.request({{ method: "{method}", url: "http://127.0.0.1:1" }})"#
        ));
    }
    for target in [
        "DynamoDB_20120810.CreateTable",
        "AmazonSSM.PutParameter",
        "secretsmanager.DeleteSecret",
        "Service.UpdateThing",
        "Service.ScheduleKeyDeletion",
        "Service.TagResource",
        "Service.GetThing.DeleteThing",
        "GetThing",
        ".GetThing",
        "Service.",
        "Service.getThing",
        "Service.Get",
        "Service.Get Thing",
        "",
    ] {
        mutations.push(format!(
            r#"http.post("http://127.0.0.1:1", {{ awsReadOnly: true, headers: {{ "X-Amz-Target": "{target}" }} }})"#
        ));
    }
    mutations.extend([
        r#"http.post("http://127.0.0.1:1", { awsReadOnly: true })"#.into(),
        r#"http.post("http://127.0.0.1:1", { headers: { "X-Amz-Target": "Service.GetThing" } })"#.into(),
        r#"http.post("http://127.0.0.1:1", { awsReadOnly: "true", headers: { "X-Amz-Target": "Service.GetThing" } })"#.into(),
        r#"http.post("http://127.0.0.1:1", { awsReadOnly: false, headers: { "X-Amz-Target": "Service.GetThing" } })"#.into(),
        r#"http.post("http://127.0.0.1:1", { awsReadOnly: true, headers: { "X-Amz-Target": realm.secret("Service.CreateThing") } })"#.into(),
        r#"http.request({ method: "DELETE", url: "http://127.0.0.1:1", awsReadOnly: true, headers: { "X-Amz-Target": "Service.GetThing" } })"#.into(),
    ]);
    for method in ["GET", "HEAD", "OPTIONS"] {
        mutations.push(format!(
            r#"http.request({{ method: "{method}", url: "http://127.0.0.1:1", awsReadOnly: true, headers: {{ "X-Amz-Target": "Service.CreateThing" }} }})"#
        ));
    }
    let mut load_calls = mutations.clone();
    load_calls.extend([
        "sql.pgQuery()".into(),
        "docker.listContainers()".into(),
        "docker.inspectContainer()".into(),
        "docker.listNetworks()".into(),
        "docker.listVolumes()".into(),
        "docker.inspectVolume()".into(),
        r#"http.get("http://127.0.0.1:1")"#.into(),
    ]);
    for call in load_calls {
        fs::write(&entry, format!("{imports}\nawait {call};")).unwrap();
        let error = engine
            .load(&entry)
            .await
            .expect_err("load operation blocked");
        assert!(
            error.to_string().contains("forbidden during load"),
            "{call}: {error}"
        );
    }
    for hook in ["read", "batchRead"] {
        for call in &mutations {
            fs::write(
                &entry,
                format!(
                    r#"{imports}
                realm.resource("test/guard", {{
                  type: "test:guard", inputs: {{}},
                  async {hook}() {{ await {call}; return null; }},
                  async create() {{ return {{}}; }}
                }});
            "#
                ),
            )
            .unwrap();
            engine.load(&entry).await.unwrap();
            for mode in [ExecutionMode::Reconcile, ExecutionMode::Observe] {
                let error = engine
                    .plan(mode, OnDrift::Observe)
                    .await
                    .expect_err("mutation blocked");
                assert!(
                    error.to_string().contains("forbidden during plan"),
                    "{hook} {call}: {error}"
                );
            }
            // Apply's preliminary reads must not inherit apply-time authority.
            let error = engine
                .apply(ExecutionMode::Reconcile, OnDrift::Autofix)
                .await
                .expect_err("apply read blocked");
            assert!(
                error.to_string().contains("forbidden during plan"),
                "{hook} {call}: {error}"
            );
        }
    }
    assert!(resource_files(root.path()).is_empty());
    assert!(!root.path().join("state").exists(), "planning wrote state");
}

#[tokio::test]
async fn aws_json_reads_require_explicit_opt_in_and_remain_forbidden_during_load() {
    let state = Arc::new(Mutex::new(ServerState::default()));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(serve(listener, state.clone()));
    let root = TempRoot::new();
    let entry = root.path().join("aws-read.ts");
    let mut engine = engine(&root);
    for action in [
        "DescribeTable",
        "GetParameter",
        "ListKeys",
        "HeadThing",
        "CheckThing",
    ] {
        let prelude = format!(
            r#"import {{ realm }} from "vael:realm";
            import {{ http }} from "vael:realm/http";
            async function read() {{
                const r = await http.post("http://{address}/aws-read", {{
                    awsReadOnly: true, headers: {{ "X-aMz-TaRgEt": "Service.{action}" }}, json: {{}}
                }});
                if (r.status !== 200)
                    throw new Error("read failed");
                return {{ exists: false }};
            }}"#
        );
        fs::write(&entry, format!("{prelude}\nawait read();")).unwrap();
        let error = engine.load(&entry).await.unwrap_err();
        assert!(
            error.to_string().contains("forbidden during load"),
            "{error}"
        );
        fs::write(
            &entry,
            format!(
                r#"{prelude}
                realm.resource("aws/read", {{ type: "test", inputs: {{}}, read }});"#
            ),
        )
        .unwrap();
        engine.load(&entry).await.unwrap();
        let plan = engine
            .plan(ExecutionMode::Reconcile, OnDrift::Observe)
            .await
            .unwrap();
        assert!(matches!(plan.actions[0].action, PlanAction::Create));
    }
    assert_eq!(state.lock().unwrap().gets, 5);
    assert_eq!(state.lock().unwrap().mutations(), (0, 0, 0));
    server.abort();
}

#[tokio::test]
async fn http_bounds_declared_and_chunked_bodies_and_stalled_responses() {
    for kind in ["declared", "chunked", "stalled"] {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            read_request(&mut socket).await.unwrap();
            match kind {
                "declared" => {
                    socket
                        .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 16777217\r\n\r\n")
                        .await
                        .unwrap();
                }
                "chunked" => {
                    socket
                        .write_all(b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n")
                        .await
                        .unwrap();
                    let chunk = vec![b'x'; 1024 * 1024];
                    for _ in 0..17 {
                        if socket.write_all(b"100000\r\n").await.is_err()
                            || socket.write_all(&chunk).await.is_err()
                            || socket.write_all(b"\r\n").await.is_err()
                        {
                            break;
                        }
                    }
                    let _ = socket.write_all(b"0\r\n\r\n").await;
                }
                _ => {
                    // Send headers, then stall the body (not just connection setup).
                    socket
                        .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 1\r\n\r\n")
                        .await
                        .unwrap();
                    std::future::pending::<()>().await;
                }
            }
        });
        let root = TempRoot::new();
        let entry = root.path().join("budget.ts");
        let mut engine = engine(&root);
        fs::write(
            &entry,
            format!(
                r#"
            import {{ realm }} from "vael:realm";
            import {{ http }} from "vael:realm/http";
            realm.resource("test/budget", {{
              type: "test:budget", inputs: {{}},
              async create() {{
                return await http.get("http://{address}", {{
                  timeoutMs: {}, maxRetries: 0
                }});
              }}
            }});
        "#,
                if kind == "stalled" { 100 } else { 5000 }
            ),
        )
        .unwrap();
        engine.load(&entry).await.unwrap();
        let error = tokio::time::timeout(
            std::time::Duration::from_secs(8),
            engine.apply(ExecutionMode::Reconcile, OnDrift::Autofix),
        )
        .await
        .expect("finite deadline")
        .expect_err("body bound");
        let message = error.to_string();
        if kind == "stalled" {
            assert!(
                message.contains("deadline") || message.contains("timed out"),
                "{message}"
            );
        } else {
            assert!(message.contains("exceeds 16 MiB"), "{message}");
        }
        assert!(resource_files(root.path()).is_empty());
        server.abort();
    }
}

#[tokio::test]
async fn secret_and_ephemeral_rotations_update_remote_without_plaintext_state() {
    let state = Arc::new(Mutex::new(ServerState::default()));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(serve(listener, state.clone()));
    let root = TempRoot::new();
    let entry = root.path().join("rotation.ts");
    let mut engine = engine(&root);
    let topology = |persistent: &str, ephemeral: &str| {
        format!(
            r#"
        import {{ realm }} from "vael:realm";
        import {{ http }} from "vael:realm/http";
        async function send(ctx) {{
          await http.put("http://{address}/widget", {{
            json: {{ name: ctx.inputs.bootstrap, value: ctx.inputs.password }}
          }});
          return {{ id: "widget" }};
        }}
        realm.resource("test/widget", {{
          type: "test:widget",
          inputs: {{ password: realm.secret("{persistent}"),
                     bootstrap: realm.ephemeralSecret("{ephemeral}"), revision: 1 }},
          create: send, update: send, async read() {{ return null; }},
          async delete() {{ await http.del("http://{address}/widget"); }}
        }});
    "#
        )
    };
    let mut previous_hash = String::new();
    for (index, (persistent, ephemeral)) in [
        ("persistent-one", "ephemeral-one"),
        ("persistent-two", "ephemeral-one"),
        ("persistent-two", "ephemeral-two"),
        ("persistent-three", "ephemeral-two"),
    ]
    .into_iter()
    .enumerate()
    {
        let mut source = topology(persistent, ephemeral);
        if index == 3 {
            source = source.replace(
                "create: send",
                r#"replaceOnChange: ["password"], create: send"#,
            );
        }
        fs::write(&entry, &source).unwrap();
        engine.load(&entry).await.unwrap();
        let plan = engine
            .plan(ExecutionMode::Reconcile, OnDrift::Autofix)
            .await
            .unwrap();
        if index == 0 {
            assert!(matches!(plan.actions[0].action, PlanAction::Create));
        } else if index == 3 {
            assert!(
                matches!(plan.actions[0].action, PlanAction::Replace { .. }),
                "{plan:?}"
            );
        } else {
            assert!(
                matches!(plan.actions[0].action, PlanAction::Update { .. }),
                "{plan:?}"
            );
        }
        let display = format!("{plan:?}");
        assert!(!display.contains(persistent));
        assert!(!display.contains(ephemeral));
        engine
            .apply(ExecutionMode::Reconcile, OnDrift::Autofix)
            .await
            .unwrap();
        {
            let remote = state.lock().unwrap();
            let item = remote.item.as_ref().unwrap();
            assert_eq!(item.value, persistent);
            assert_eq!(item.name, ephemeral);
        }
        let file = &resource_files(root.path())[0];
        let bytes = fs::read(file).unwrap();
        let record: Value = serde_json::from_slice(&bytes).unwrap();
        let hash = record["inputHash"].as_str().unwrap().to_owned();
        assert_ne!(hash, previous_hash);
        previous_hash = hash;
        let text = String::from_utf8(bytes.clone()).unwrap();
        assert!(!text.contains(persistent));
        assert!(!text.contains(ephemeral));
        assert!(
            record["inputs"]["bootstrap"]
                .get("$ephemeralHash")
                .is_some()
        );
        assert!(
            record["resolvedInputs"]["bootstrap"]
                .get("$ephemeralHash")
                .is_some()
        );
        assert!(
            record["resolvedInputs"]["password"]
                .get("$secret")
                .is_some()
        );
        // Reload mints fresh handles; identity must still depend on secret value.
        engine.load(&entry).await.unwrap();
        assert!(
            engine
                .plan(ExecutionMode::Reconcile, OnDrift::Autofix)
                .await
                .unwrap()
                .is_noop()
        );
        assert!(
            engine
                .apply(ExecutionMode::Reconcile, OnDrift::Autofix)
                .await
                .unwrap()
                .applied
                .is_empty()
        );
        assert_eq!(fs::read(file).unwrap(), bytes);
        if index == 3 {
            let original_secret = record["inputs"]["password"].clone();
            let original_resolved_secret = record["resolvedInputs"]["password"].clone();
            fs::write(&entry, source.replace("revision: 1", "revision: 2")).unwrap();
            engine.load(&entry).await.unwrap();
            engine
                .apply(ExecutionMode::Reconcile, OnDrift::Autofix)
                .await
                .unwrap();
            let updated: Value = serde_json::from_slice(&fs::read(file).unwrap()).unwrap();
            assert_eq!(
                updated["inputs"]["password"], original_secret,
                "unrelated update churned ciphertext"
            );
            assert_eq!(
                updated["resolvedInputs"]["password"], original_resolved_secret,
                "unrelated update churned resolved-input ciphertext"
            );
        }
    }
    assert_eq!(state.lock().unwrap().puts, 5);
    server.abort();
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

#[tokio::test]
async fn refused_apply_keeps_ephemeral_open_read_and_cleanup_read_only() {
    for refusal in ["drift", "orphan", "type"] {
        let state = Arc::new(Mutex::new(ServerState::default()));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(serve(listener, state.clone()));
        let root = TempRoot::new();
        let entry = root.path().join("preflight.ts");
        let sink = Arc::new(InMemoryTelemetrySink::new(256));
        let mut engine = VrealmEngine::new(EngineConfig {
            project: "test".into(),
            stage: "stage".into(),
            state_root: root.path().clone(),
            age_party: AgeParty::generate().unwrap(),
            telemetry_sink: sink.clone(),
        })
        .unwrap();
        fs::write(
            &entry,
            r#"import { realm } from "vael:realm";
            realm.resource("thing", { type: "test", inputs: {},
                create() { return { outputs: { id: "old" } }; }, delete() {} });"#,
        )
        .unwrap();
        engine.load(&entry).await.unwrap();
        engine
            .apply(ExecutionMode::Strict, OnDrift::Autofix)
            .await
            .unwrap();
        let resource = match refusal {
            "orphan" => String::new(),
            _ => format!(
                r#"realm.resource("thing", {{ type: "{}", inputs: {{}},
                    async read() {{
                        await probe("read");
                        return {{ exists: true, outputs: {{ id: "changed" }} }};
                    }},
                    async create() {{ await probe("create"); return {{ outputs: {{}} }}; }},
                    async delete() {{ await probe("delete"); }}
                }});"#,
                if refusal == "type" { "other" } else { "test" }
            ),
        };
        fs::write(
            &entry,
            format!(
                r#"import {{ realm }} from "vael:realm";
                import {{ http }} from "vael:realm/http";
                async function probe(stage) {{
                    try {{
                        await http.put("http://{address}/widget", {{ json: {{ name: stage }} }});
                        realm.telemetry.log("info", "allowed:" + stage);
                    }} catch (_) {{
                        realm.telemetry.log("info", "denied:" + stage);
                    }}
                }}
                realm.ephemeral("session", {{
                    async open() {{ await probe("open"); return {{ id: "session" }}; }},
                    async close(outputs) {{
                        if (outputs.id !== "session") throw new Error("wrong close");
                        await probe("close");
                    }}
                }});
                {resource}"#
            ),
        )
        .unwrap();
        engine.load(&entry).await.unwrap();
        let error = engine
            .apply(ExecutionMode::Strict, OnDrift::Error)
            .await
            .unwrap_err();
        if refusal == "drift" {
            assert!(matches!(error, EngineError::DriftBlocked(_)));
        }
        assert_eq!(state.lock().unwrap().mutations(), (0, 0, 0), "{refusal}");
        let logs: Vec<_> = sink
            .snapshot()
            .into_iter()
            .filter_map(|event| match event {
                vrealm_core::TelemetryEvent::Log { message, .. } => Some(message),
                _ => None,
            })
            .collect();
        if refusal != "type" {
            assert!(logs.contains(&"denied:open".to_owned()));
            assert!(logs.contains(&"denied:close".to_owned()));
        }
        if refusal == "drift" {
            assert!(logs.contains(&"denied:read".to_owned()));
        }
        assert!(logs.iter().all(|message| message.starts_with("denied:")));
        server.abort();
    }
}
