//! End-to-end proof that the real provider modules under `providers/` work
//! through [`vrealm_js::VrealmEngine`].
//!
//! Cloudflare and Proxmox run against loopback protocol mocks. Docker,
//! PostgreSQL, and Floci run live against the local Docker daemon, each with a
//! cleanup guard so a failed assertion cannot leak a container, volume, or
//! network.

use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use vrealm_core::{InMemoryTelemetrySink, PlanAction, TelemetrySink};
use vrealm_js::{EngineConfig, EngineError, ExecutionMode, OnDrift, VrealmEngine};
use vrealm_state::{AgeParty, LocalFsBackend, ResourceIndex, StateBackend};

// ---------------------------------------------------------------------------
// Shared fixtures
// ---------------------------------------------------------------------------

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
            "vrealm-milestone-{nanos}-{}-{sequence}",
            std::process::id()
        ));
        fs::create_dir(&path).expect("exclusive temp root");
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }

    fn entry(&self) -> PathBuf {
        self.0.join("vrealm.ts")
    }
}

impl Drop for TempRoot {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn providers_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("providers")
}

fn copy_dir_all(source: &Path, destination: &Path) {
    fs::create_dir_all(destination).expect("destination");
    for entry in fs::read_dir(source).expect("read source dir") {
        let entry = entry.expect("dir entry");
        let target = destination.join(entry.file_name());
        if entry.file_type().expect("file type").is_dir() {
            copy_dir_all(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).expect("copy file");
        }
    }
}

/// Creates a temp root with a copy of `providers/` and writes the entry module.
fn prepare_root(source: &str) -> TempRoot {
    let root = TempRoot::new();
    copy_dir_all(&providers_dir(), &root.path().join("providers"));
    fs::write(root.entry(), source).expect("write entry");
    root
}

fn engine_for(root: &Path, project: &str, stage: &str) -> VrealmEngine {
    let sink: Arc<dyn TelemetrySink> = Arc::new(InMemoryTelemetrySink::new(256));
    VrealmEngine::new(EngineConfig {
        project: project.to_owned(),
        stage: stage.to_owned(),
        state_root: root.to_path_buf(),
        age_party: AgeParty::generate().expect("age party"),
        telemetry_sink: sink,
    })
    .expect("engine")
}

fn resource_directory(root: &Path, project: &str, stage: &str) -> PathBuf {
    root.join("state")
        .join(project)
        .join(stage)
        .join("resources")
}

fn resource_files(root: &Path, project: &str, stage: &str) -> Vec<PathBuf> {
    let directory = resource_directory(root, project, stage);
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

/// Concatenates every state byte under the scope, for plaintext leak checks.
fn scope_bytes(root: &Path, project: &str, stage: &str) -> String {
    let root = root.join("state").join(project).join(stage);
    let mut output = String::new();
    let mut stack = vec![root];
    while let Some(directory) = stack.pop() {
        let Ok(entries) = fs::read_dir(&directory) else {
            continue;
        };
        for entry in entries.filter_map(Result::ok) {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            let mut file = fs::File::open(&path).expect("open state file");
            let mut text = String::new();
            let _ = file.read_to_string(&mut text);
            output.push_str(&text);
        }
    }
    output
}

fn unique_suffix() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    format!("{:x}{:x}", nanos, std::process::id())
}

fn action_of<'a>(plan: &'a vrealm_js::ExecutionPlan, fqn: &str) -> Option<&'a PlanAction> {
    plan.actions
        .iter()
        .find(|step| step.fqn == fqn)
        .map(|step| &step.action)
}

// ---------------------------------------------------------------------------
// Minimal loopback HTTP server
// ---------------------------------------------------------------------------

struct Request {
    method: String,
    path: String,
    query: String,
    headers: BTreeMap<String, String>,
    body: Vec<u8>,
}

impl Request {
    fn path_only(&self) -> &str {
        &self.path
    }

    fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).map(String::as_str)
    }

    fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap_or(Value::Null)
    }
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

    /// Proxmox `{ "data": ... }` envelope.
    fn data(value: Value) -> Self {
        Self::json(200, &json!({ "data": value }), None)
    }
}

type Handler = Arc<dyn Fn(&Request) -> Response + Send + Sync>;

#[tokio::test]
async fn cloudflare_dns_batch_read_rejects_excessive_pagination_and_records() {
    for oversized_records in [false, true] {
        let requests = Arc::new(AtomicU64::new(0));
        let calls = requests.clone();
        let (address, server) = spawn_server(Arc::new(move |_| {
            let call = calls.fetch_add(1, Ordering::Relaxed);
            Response::json(200, &json!({
                "success": true,
                "result": if oversized_records { vec![json!({"id": "unused"}); 10_001] } else { vec![] },
                "result_info": { "total_pages": if call == 0 { 101 } else { 1 } }
            }), None)
        })).await;
        let root = prepare_root(&format!(
            r#"
            import {{ cloudflare }} from "./providers/cloudflare/mod.ts";
            cloudflare.dnsRecord("cf/dns", {{
                token: "synthetic-token", baseUrl: "http://{address}",
                zoneId: "zone", name: "example", type: "TXT", content: "test"
            }});
        "#
        ));
        let mut engine = engine_for(root.path(), "dns-cap", "dev");
        engine.load(&root.entry()).await.unwrap();
        let result = engine
            .plan(ExecutionMode::Reconcile, OnDrift::Autofix)
            .await;
        server.abort();
        let error = result.unwrap_err().to_string();
        assert!(error.contains("DNS pagination limit"), "{error}");
        assert_eq!(requests.load(Ordering::Relaxed), 1);
    }
}

async fn spawn_server(handler: Handler) -> (std::net::SocketAddr, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind mock");
    let address = listener.local_addr().expect("mock address");
    let join = tokio::spawn(async move {
        loop {
            let Ok((socket, _)) = listener.accept().await else {
                return;
            };
            let handler = Arc::clone(&handler);
            tokio::spawn(async move {
                let _ = handle_connection(socket, handler).await;
            });
        }
    });
    (address, join)
}

async fn handle_connection(mut socket: TcpStream, handler: Handler) -> std::io::Result<()> {
    let Some(request) = read_request(&mut socket).await? else {
        return Ok(());
    };
    let response = handler(&request);
    write_response(&mut socket, response).await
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
        let target = parts.next().unwrap_or_default().to_owned();
        let (path, query) = match target.split_once('?') {
            Some((path, query)) => (path.to_owned(), query.to_owned()),
            None => (target, String::new()),
        };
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
            query,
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
        400 => "Bad Request",
        401 => "Unauthorized",
        404 => "Not Found",
        409 => "Conflict",
        500 => "Internal Server Error",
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

fn segments(request: &Request) -> Vec<&str> {
    request
        .path_only()
        .trim_matches('/')
        .split('/')
        .filter(|segment| !segment.is_empty())
        .collect()
}

// ---------------------------------------------------------------------------
// Cloudflare mock
// ---------------------------------------------------------------------------

struct DnsRecord {
    id: String,
    name: String,
    record_type: String,
    content: String,
    ttl: u64,
    proxied: bool,
    version: u64,
}

impl DnsRecord {
    fn etag(&self) -> String {
        format!("W/\"v{}\"", self.version)
    }

    fn json(&self) -> Value {
        json!({
            "id": self.id,
            "name": self.name,
            "type": self.record_type,
            "content": self.content,
            "ttl": self.ttl,
            "proxied": self.proxied,
        })
    }
}

struct KvNamespace {
    id: String,
    title: String,
}

struct R2Bucket {
    name: String,
    location: Option<String>,
}

#[derive(Default)]
struct CloudflareState {
    next_id: u64,
    dns: BTreeMap<String, DnsRecord>,
    kv: BTreeMap<String, KvNamespace>,
    r2: BTreeMap<String, R2Bucket>,
    writes: usize,
}

fn cloudflare_handler(state: Arc<Mutex<CloudflareState>>) -> Handler {
    Arc::new(move |request| {
        let mut state = state.lock().expect("cloudflare state");
        let parts = segments(request);
        match (request.method.as_str(), parts.as_slice()) {
            ("POST", ["zones", _zone, "dns_records"]) => {
                state.writes += 1;
                state.next_id += 1;
                let id = format!("dns{}", state.next_id);
                let body = request.json();
                let record = DnsRecord {
                    id: id.clone(),
                    name: string_field(&body, "name"),
                    record_type: string_field(&body, "type"),
                    content: string_field(&body, "content"),
                    ttl: body.get("ttl").and_then(Value::as_u64).unwrap_or(1),
                    proxied: body
                        .get("proxied")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                    version: 1,
                };
                let etag = record.etag();
                let rendered = record.json();
                state.dns.insert(id, record);
                Response::json(200, &cf_envelope(rendered), Some(&etag))
            }
            ("GET", ["zones", _zone, "dns_records"]) => {
                let records: Vec<Value> = state.dns.values().map(DnsRecord::json).collect();
                Response::json(
                    200,
                    &json!({
                        "success": true,
                        "result": records,
                        "result_info": { "page": 1, "total_pages": 1, "total_count": records.len() },
                    }),
                    None,
                )
            }
            ("GET", ["zones", _zone, "dns_records", id]) => {
                let Some(record) = state.dns.get(*id) else {
                    return Response::status(404);
                };
                let etag = record.etag();
                if request.header("if-none-match") == Some(etag.as_str()) {
                    return Response {
                        status: 304,
                        headers: vec![("ETag".to_owned(), etag)],
                        body: Vec::new(),
                    };
                }
                let rendered = record.json();
                Response::json(200, &cf_envelope(rendered), Some(&etag))
            }
            ("PUT", ["zones", _zone, "dns_records", id]) => {
                state.writes += 1;
                let body = request.json();
                let Some(record) = state.dns.get_mut(*id) else {
                    return Response::status(404);
                };
                record.name = string_field(&body, "name");
                record.record_type = string_field(&body, "type");
                record.content = string_field(&body, "content");
                record.version += 1;
                let etag = record.etag();
                let rendered = record.json();
                Response::json(200, &cf_envelope(rendered), Some(&etag))
            }
            ("DELETE", ["zones", _zone, "dns_records", id]) => {
                state.writes += 1;
                state.dns.remove(*id);
                Response::json(200, &cf_envelope(json!({ "id": id })), None)
            }
            ("POST", ["accounts", _account, "storage", "kv", "namespaces"]) => {
                state.writes += 1;
                state.next_id += 1;
                let id = format!("kv{}", state.next_id);
                let title = string_field(&request.json(), "title");
                state.kv.insert(
                    id.clone(),
                    KvNamespace {
                        id: id.clone(),
                        title,
                    },
                );
                let namespace = state.kv.get(&id).expect("kv inserted");
                Response::json(
                    200,
                    &cf_envelope(json!({ "id": namespace.id, "title": namespace.title })),
                    None,
                )
            }
            ("GET", ["accounts", _account, "storage", "kv", "namespaces", id]) => {
                let Some(namespace) = state.kv.get(*id) else {
                    return Response::status(404);
                };
                Response::json(
                    200,
                    &cf_envelope(json!({ "id": namespace.id, "title": namespace.title })),
                    None,
                )
            }
            ("PUT", ["accounts", _account, "storage", "kv", "namespaces", id]) => {
                state.writes += 1;
                let title = string_field(&request.json(), "title");
                let Some(namespace) = state.kv.get_mut(*id) else {
                    return Response::status(404);
                };
                namespace.title = title;
                Response::json(
                    200,
                    &cf_envelope(json!({ "id": namespace.id, "title": namespace.title })),
                    None,
                )
            }
            ("DELETE", ["accounts", _account, "storage", "kv", "namespaces", id]) => {
                state.writes += 1;
                state.kv.remove(*id);
                Response::json(200, &cf_envelope(json!({ "id": id })), None)
            }
            ("POST", ["accounts", _account, "r2", "buckets"]) => {
                state.writes += 1;
                let body = request.json();
                let name = string_field(&body, "name");
                let location = body
                    .get("location")
                    .and_then(Value::as_str)
                    .map(str::to_owned);
                state.r2.insert(
                    name.clone(),
                    R2Bucket {
                        name: name.clone(),
                        location: location.clone(),
                    },
                );
                Response::json(
                    200,
                    &cf_envelope(json!({ "name": name, "location": location })),
                    None,
                )
            }
            ("GET", ["accounts", _account, "r2", "buckets", name]) => {
                let Some(bucket) = state.r2.get(*name) else {
                    return Response::status(404);
                };
                Response::json(
                    200,
                    &cf_envelope(json!({ "name": bucket.name, "location": bucket.location })),
                    None,
                )
            }
            ("DELETE", ["accounts", _account, "r2", "buckets", name]) => {
                state.writes += 1;
                state.r2.remove(*name);
                Response::json(200, &cf_envelope(json!({ "name": name })), None)
            }
            _ => Response::status(404),
        }
    })
}

fn cf_envelope(result: Value) -> Value {
    json!({ "success": true, "result": result })
}

fn string_field(body: &Value, name: &str) -> String {
    body.get(name)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned()
}

const CLOUDFLARE_ENTRY: &str = r#"
import { realm } from "vael:realm";
import { cloudflare } from "./providers/cloudflare/mod.ts";

const baseUrl = "__BASE__";
const token = realm.secret("cf-secret-token");

cloudflare.dnsRecord("cf/dns", {
    token, baseUrl, zoneId: "zone1", name: "api.example.com", type: "A",
    content: "1.2.3.4", ttl: 60, proxied: false,
});
cloudflare.kvNamespace("cf/kv", { token, baseUrl, accountId: "acct1", title: "vrealm-kv" });
cloudflare.r2Bucket("cf/r2", { token, baseUrl, accountId: "acct1", name: "vrealm-bucket", location: "WEUR" });
"#;

#[tokio::test]
async fn cloudflare_provider_full_lifecycle() {
    let state = Arc::new(Mutex::new(CloudflareState::default()));
    let (address, server) = spawn_server(cloudflare_handler(Arc::clone(&state))).await;

    let root = prepare_root(&CLOUDFLARE_ENTRY.replace("__BASE__", &format!("http://{address}")));
    let mut engine = engine_for(root.path(), "cf", "stage");
    let topology = engine.load(&root.entry()).await.expect("load");
    assert_eq!(
        topology.resources,
        vec!["cf/dns".to_owned(), "cf/kv".to_owned(), "cf/r2".to_owned()]
    );

    // Plan never writes.
    let plan = engine
        .plan(ExecutionMode::Reconcile, OnDrift::Autofix)
        .await
        .expect("plan");
    assert!(
        plan.actions
            .iter()
            .all(|step| matches!(step.action, PlanAction::Create))
    );
    assert_eq!(state.lock().expect("state").writes, 0);

    // Apply creates all three and seals the token.
    let report = engine
        .apply(ExecutionMode::Reconcile, OnDrift::Autofix)
        .await
        .expect("apply");
    assert_eq!(report.applied.len(), 3);
    assert_eq!(state.lock().expect("state").writes, 3);
    let sealed = scope_bytes(root.path(), "cf", "stage");
    assert!(
        !sealed.contains("cf-secret-token"),
        "secret leaked into state"
    );

    // Re-apply is a no-op.
    let reapply = engine
        .apply(ExecutionMode::Reconcile, OnDrift::Autofix)
        .await
        .expect("re-apply");
    assert!(reapply.applied.is_empty());
    assert_eq!(state.lock().expect("state").writes, 3);
    assert_eq!(resource_files(root.path(), "cf", "stage").len(), 3);

    // Out-of-band DNS content change is visible to batchRead.
    {
        let mut state = state.lock().expect("state");
        let record = state.dns.values_mut().next().expect("dns record");
        record.content = "9.9.9.9".to_owned();
    }
    let drift = engine.drift().await.expect("drift");
    let action = action_of(&drift, "cf/dns").expect("dns action");
    assert!(
        matches!(action, PlanAction::DriftObserved { drifted_fields } if drifted_fields.iter().any(|field| field == "content")),
        "unexpected dns drift: {action:?}"
    );

    // Strict + Error fails closed with zero writes.
    let writes_before = state.lock().expect("state").writes;
    let error = engine
        .apply(ExecutionMode::Strict, OnDrift::Error)
        .await
        .expect_err("strict error must block");
    assert!(matches!(error, EngineError::DriftBlocked(_)), "{error:?}");
    assert_eq!(state.lock().expect("state").writes, writes_before);

    // Strict + Autofix restores the record.
    let reconcile = engine
        .apply(ExecutionMode::Strict, OnDrift::Autofix)
        .await
        .expect("autofix");
    assert!(!reconcile.applied.is_empty());
    {
        let state = state.lock().expect("state");
        let record = state.dns.values().next().expect("dns record");
        assert_eq!(record.content, "1.2.3.4");
        assert_eq!(state.writes, writes_before + 1);
    }

    // Destroy deletes all three remote objects and the local records.
    let destroyed = engine.destroy().await.expect("destroy");
    assert_eq!(destroyed.records_removed, 3);
    {
        let state = state.lock().expect("state");
        assert!(state.dns.is_empty());
        assert!(state.kv.is_empty());
        assert!(state.r2.is_empty());
    }
    assert!(resource_files(root.path(), "cf", "stage").is_empty());

    server.abort();
}

// ---------------------------------------------------------------------------
// Proxmox mock
// ---------------------------------------------------------------------------

const PVE_TOKEN_ID: &str = "root@pam!vrealm";
const PVE_SECRET: &str = "pve-secret-token";

struct Guest {
    vmid: u64,
    node: String,
    config: Value,
    running: bool,
}

#[derive(Default)]
struct ProxmoxState {
    qemu: Option<Guest>,
    lxc: Option<Guest>,
    pools: BTreeMap<String, Option<String>>,
    upids: BTreeMap<String, u32>,
    next_upid: u64,
    requests: usize,
    auth_failures: usize,
}

fn proxmox_handler(state: Arc<Mutex<ProxmoxState>>) -> Handler {
    let expected = format!("PVEAPIToken={PVE_TOKEN_ID}={PVE_SECRET}");
    Arc::new(move |request| {
        let mut state = state.lock().expect("proxmox state");
        state.requests += 1;
        if request.header("authorization") != Some(expected.as_str()) {
            state.auth_failures += 1;
            return Response::status(401);
        }
        let parts = segments(request);
        match (request.method.as_str(), parts.as_slice()) {
            ("POST", ["nodes", node, "qemu"]) => {
                let body = request.json();
                let vmid = body.get("vmid").and_then(Value::as_u64).unwrap_or(0);
                let config = without_key(&body, "vmid");
                state.qemu = Some(Guest {
                    vmid,
                    node: (*node).to_owned(),
                    config,
                    running: false,
                });
                Response::data(json!(next_upid(&mut state, node, "qmcreate", vmid)))
            }
            ("POST", ["nodes", node, "lxc"]) => {
                let body = request.json();
                let vmid = body.get("vmid").and_then(Value::as_u64).unwrap_or(0);
                let config = without_key(&body, "vmid");
                state.lxc = Some(Guest {
                    vmid,
                    node: (*node).to_owned(),
                    config,
                    running: false,
                });
                Response::data(json!(next_upid(&mut state, node, "vzcreate", vmid)))
            }
            ("POST", ["nodes", node, kind, vmid, "status", action]) => {
                let vmid: u64 = vmid.parse().unwrap_or(0);
                let running = *action == "start";
                if let Some(guest) = guest_mut(&mut state, kind, vmid) {
                    guest.running = running;
                }
                Response::data(json!(next_upid(&mut state, node, "qmstatus", vmid)))
            }
            ("GET", ["nodes", _node, kind, vmid, "config"]) => {
                let vmid: u64 = vmid.parse().unwrap_or(0);
                match guest(&state, kind, vmid) {
                    Some(guest) => Response::data(guest.config.clone()),
                    None => Response::status(404),
                }
            }
            ("PUT", ["nodes", _node, kind, vmid, "config"]) => {
                let vmid: u64 = vmid.parse().unwrap_or(0);
                let body = request.json();
                let Some(guest) = guest_mut(&mut state, kind, vmid) else {
                    return Response::status(404);
                };
                merge_config(&mut guest.config, &body);
                Response::data(Value::Null)
            }
            ("GET", ["nodes", _node, kind, vmid, "status", "current"]) => {
                let vmid: u64 = vmid.parse().unwrap_or(0);
                match guest(&state, kind, vmid) {
                    Some(guest) => Response::data(json!({
                        "status": if guest.running { "running" } else { "stopped" },
                    })),
                    None => Response::status(404),
                }
            }
            ("DELETE", ["nodes", node, kind, vmid]) => {
                let vmid: u64 = vmid.parse().unwrap_or(0);
                let removed = match *kind {
                    "qemu" => state.qemu.take(),
                    "lxc" => state.lxc.take(),
                    _ => None,
                };
                if removed.is_none() {
                    return Response::status(404);
                }
                Response::data(json!(next_upid(&mut state, node, "qmdestroy", vmid)))
            }
            ("GET", ["nodes", _node, "tasks", upid, "status"]) => {
                let count = state.upids.entry((*upid).to_owned()).or_insert(0);
                *count += 1;
                if *count < 2 {
                    Response::data(json!({ "status": "running" }))
                } else {
                    Response::data(json!({ "status": "stopped", "exitstatus": "OK" }))
                }
            }
            ("POST", ["pools"]) => {
                let body = request.json();
                let name = string_field(&body, "poolid");
                let comment = body
                    .get("comment")
                    .and_then(Value::as_str)
                    .map(str::to_owned);
                state.pools.insert(name, comment);
                Response::data(Value::Null)
            }
            ("GET", ["pools", name]) => match state.pools.get(*name) {
                Some(comment) => Response::data(json!({ "comment": comment })),
                None => Response::status(404),
            },
            ("PUT", ["pools", name]) => {
                let body = request.json();
                let comment = body
                    .get("comment")
                    .and_then(Value::as_str)
                    .map(str::to_owned);
                state.pools.insert((*name).to_owned(), comment);
                Response::data(Value::Null)
            }
            ("DELETE", ["pools", name]) => {
                state.pools.remove(*name);
                Response::data(Value::Null)
            }
            ("GET", ["cluster", "resources"]) => {
                if !request.query.contains("type=vm") {
                    return Response::status(400);
                }
                let mut resources = Vec::new();
                if let Some(guest) = &state.qemu {
                    resources.push(guest_resource(guest, "qemu"));
                }
                if let Some(guest) = &state.lxc {
                    resources.push(guest_resource(guest, "lxc"));
                }
                Response::data(Value::Array(resources))
            }
            _ => Response::status(404),
        }
    })
}

fn guest<'a>(state: &'a ProxmoxState, kind: &&str, vmid: u64) -> Option<&'a Guest> {
    match *kind {
        "qemu" => state.qemu.as_ref().filter(|guest| guest.vmid == vmid),
        "lxc" => state.lxc.as_ref().filter(|guest| guest.vmid == vmid),
        _ => None,
    }
}

fn guest_mut<'a>(state: &'a mut ProxmoxState, kind: &&str, vmid: u64) -> Option<&'a mut Guest> {
    match *kind {
        "qemu" => state.qemu.as_mut().filter(|guest| guest.vmid == vmid),
        "lxc" => state.lxc.as_mut().filter(|guest| guest.vmid == vmid),
        _ => None,
    }
}

fn guest_resource(guest: &Guest, kind: &str) -> Value {
    json!({
        "vmid": guest.vmid,
        "node": guest.node,
        "type": kind,
        "status": if guest.running { "running" } else { "stopped" },
    })
}

fn next_upid(state: &mut ProxmoxState, node: &str, operation: &str, vmid: u64) -> String {
    state.next_upid += 1;
    format!(
        "UPID:{node}:{:08X}:{operation}:{vmid}:root@pam:",
        state.next_upid
    )
}

fn without_key(value: &Value, key: &str) -> Value {
    let mut object = value.as_object().cloned().unwrap_or_default();
    object.remove(key);
    Value::Object(object)
}

fn merge_config(existing: &mut Value, incoming: &Value) {
    if let (Some(base), Some(add)) = (existing.as_object_mut(), incoming.as_object()) {
        for (key, value) in add {
            base.insert(key.clone(), value.clone());
        }
    }
}

const PROXMOX_ENTRY: &str = r#"
import { realm } from "vael:realm";
import { proxmox } from "./providers/proxmox/mod.ts";

const auth = {
    baseUrl: "__BASE__",
    tokenId: "root@pam!vrealm",
    secret: realm.secret("pve-secret-token"),
};

proxmox.pool("px/pool", { ...auth, name: "vrealm-pool", comment: "test pool" });
proxmox.qemuVm("px/qemu", {
    ...auth, node: "pve", vmid: 900,
    config: { name: "vm", memory: 2048, cores: 2 }, started: true,
});
proxmox.lxcContainer("px/lxc", {
    ...auth, node: "pve", vmid: 901,
    config: { hostname: "ct", memory: 256 }, started: false,
});
"#;

#[tokio::test]
async fn proxmox_provider_full_lifecycle() {
    let state = Arc::new(Mutex::new(ProxmoxState::default()));
    let (address, server) = spawn_server(proxmox_handler(Arc::clone(&state))).await;

    let root = prepare_root(&PROXMOX_ENTRY.replace("__BASE__", &format!("http://{address}")));
    let mut engine = engine_for(root.path(), "px", "stage");
    engine.load(&root.entry()).await.expect("load");

    let plan = engine
        .plan(ExecutionMode::Reconcile, OnDrift::Autofix)
        .await
        .expect("plan");
    assert_eq!(plan.actions.len(), 3);
    assert!(
        plan.actions
            .iter()
            .all(|step| matches!(step.action, PlanAction::Create))
    );
    assert_eq!(state.lock().expect("state").auth_failures, 0);

    let report = engine
        .apply(ExecutionMode::Reconcile, OnDrift::Autofix)
        .await
        .expect("apply");
    assert_eq!(report.applied.len(), 3);
    {
        let state = state.lock().expect("state");
        assert_eq!(state.auth_failures, 0);
        assert!(state.qemu.as_ref().expect("qemu").running);
        assert!(!state.lxc.as_ref().expect("lxc").running);
        assert_eq!(state.qemu.as_ref().expect("qemu").config["memory"], 2048);
    }

    // Re-apply is a no-op.
    let reapply = engine
        .apply(ExecutionMode::Reconcile, OnDrift::Autofix)
        .await
        .expect("re-apply");
    assert!(reapply.applied.is_empty());

    // Out-of-band memory change is visible to batchRead.
    {
        let mut state = state.lock().expect("state");
        state.qemu.as_mut().expect("qemu").config["memory"] = json!(4096);
    }
    let drift = engine.drift().await.expect("drift");
    let action = action_of(&drift, "px/qemu").expect("qemu action");
    assert!(
        matches!(action, PlanAction::DriftObserved { drifted_fields } if drifted_fields.iter().any(|field| field.contains("memory"))),
        "unexpected qemu drift: {action:?}"
    );

    let reconcile = engine
        .apply(ExecutionMode::Strict, OnDrift::Autofix)
        .await
        .expect("autofix");
    assert!(!reconcile.applied.is_empty());
    assert_eq!(
        state
            .lock()
            .expect("state")
            .qemu
            .as_ref()
            .expect("qemu")
            .config["memory"],
        2048
    );

    let destroyed = engine.destroy().await.expect("destroy");
    assert_eq!(destroyed.records_removed, 3);
    {
        let state = state.lock().expect("state");
        assert!(state.qemu.is_none());
        assert!(state.lxc.is_none());
        assert!(state.pools.is_empty());
    }

    server.abort();
}

// ---------------------------------------------------------------------------
// Docker helpers
// ---------------------------------------------------------------------------

fn docker(args: &[&str]) -> std::process::Output {
    Command::new("docker")
        .args(args)
        .output()
        .expect("run docker")
}

fn docker_ok(args: &[&str]) -> String {
    let output = docker(args);
    assert!(
        output.status.success(),
        "docker {args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr).trim()
    );
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

fn docker_exists(args: &[&str]) -> bool {
    docker(args).status.success()
}

struct DockerCleanup {
    containers: Vec<String>,
    volumes: Vec<String>,
    networks: Vec<String>,
}

impl DockerCleanup {
    fn new() -> Self {
        Self {
            containers: Vec::new(),
            volumes: Vec::new(),
            networks: Vec::new(),
        }
    }
}

impl Drop for DockerCleanup {
    fn drop(&mut self) {
        for container in &self.containers {
            let _ = docker(&["rm", "-f", container]);
        }
        for volume in &self.volumes {
            let _ = docker(&["volume", "rm", "-f", volume]);
        }
        for network in &self.networks {
            let _ = docker(&["network", "rm", network]);
        }
    }
}

fn free_port() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind free port");
    listener.local_addr().expect("local addr").port()
}

const DOCKER_ENTRY: &str = r#"
import { realm } from "vael:realm";
import { dockerProvider } from "./providers/docker/mod.ts";

const network = "__NETWORK__";
const volume = "__VOLUME__";
const container = "__CONTAINER__";

dockerProvider.network("docker/znet", { name: network, labels: { vrealm: "test" } });
dockerProvider.volume("docker/zvol", { name: volume, labels: { vrealm: "test" } });
dockerProvider.container("docker/actr", {
    dependsOn: ["docker/znet", "docker/zvol"],
    name: container,
    image: "alpine:3.21",
    cmd: ["sleep", "60"],
    network,
    mounts: [{ source: volume, target: "/data" }],
    labels: { vrealm: "test" },
});
"#;

#[tokio::test]
async fn docker_provider_live_lifecycle() {
    let suffix = unique_suffix();
    let network = format!("vrealm-net-{suffix}");
    let volume = format!("vrealm-vol-{suffix}");
    let container = format!("vrealm-ctr-{suffix}");

    let mut cleanup = DockerCleanup::new();
    cleanup.networks.push(network.clone());
    cleanup.volumes.push(volume.clone());
    cleanup.containers.push(container.clone());

    let source = DOCKER_ENTRY
        .replace("__NETWORK__", &network)
        .replace("__VOLUME__", &volume)
        .replace("__CONTAINER__", &container);
    let root = prepare_root(&source);
    let mut engine = engine_for(root.path(), "docker", "stage");
    engine.load(&root.entry()).await.expect("load");

    let plan = engine
        .plan(ExecutionMode::Reconcile, OnDrift::Autofix)
        .await
        .expect("plan");
    assert!(
        plan.actions
            .iter()
            .all(|step| matches!(step.action, PlanAction::Create))
    );
    assert!(!docker_exists(&["inspect", &container]));

    let report = engine
        .apply(ExecutionMode::Reconcile, OnDrift::Autofix)
        .await
        .expect("apply");
    assert_eq!(report.applied.len(), 3);
    assert_eq!(
        docker_ok(&["inspect", "-f", "{{.State.Running}}", &container]),
        "true"
    );
    assert!(docker_exists(&["volume", "inspect", &volume]));
    assert!(docker_exists(&["network", "inspect", &network]));

    let reapply = engine
        .apply(ExecutionMode::Reconcile, OnDrift::Autofix)
        .await
        .expect("re-apply");
    assert!(reapply.applied.is_empty(), "re-apply mutated Docker");

    let old_id = docker_ok(&["inspect", "-f", "{{.Id}}", &container]);
    let changed = source.replace(
        "labels: { vrealm: \"test\" },",
        "labels: { vrealm: \"changed\" },\n    env: { DEMO_REVISION: \"two\" },",
    );
    fs::write(root.entry(), changed).unwrap();
    engine.load(&root.entry()).await.unwrap();
    let changed_plan = engine
        .plan(ExecutionMode::Strict, OnDrift::Autofix)
        .await
        .unwrap();
    assert!(matches!(
        action_of(&changed_plan, "docker/actr"),
        Some(PlanAction::Replace { .. })
    ));
    engine
        .apply(ExecutionMode::Strict, OnDrift::Autofix)
        .await
        .unwrap();
    assert_ne!(docker_ok(&["inspect", "-f", "{{.Id}}", &container]), old_id);
    assert_eq!(
        docker_ok(&[
            "inspect",
            "-f",
            "{{index .Config.Labels \"vrealm\"}}",
            &container
        ]),
        "changed"
    );
    assert!(
        docker_ok(&["inspect", "-f", "{{json .Config.Env}}", &container])
            .contains("DEMO_REVISION=two")
    );
    assert!(
        engine
            .apply(ExecutionMode::Strict, OnDrift::Autofix)
            .await
            .unwrap()
            .applied
            .is_empty()
    );

    // Out-of-band stop is detected as drift.
    docker_ok(&["stop", &container]);
    let drift = engine.drift().await.expect("drift");
    let action = action_of(&drift, "docker/actr").expect("container action");
    assert!(
        matches!(action, PlanAction::DriftObserved { drifted_fields } if drifted_fields.iter().any(|field| field == "running")),
        "unexpected container drift: {action:?}"
    );

    let reconcile = engine
        .apply(ExecutionMode::Strict, OnDrift::Autofix)
        .await
        .expect("autofix");
    assert!(!reconcile.applied.is_empty());
    assert_eq!(
        docker_ok(&["inspect", "-f", "{{.State.Running}}", &container]),
        "true"
    );

    let destroyed = engine.destroy().await.expect("destroy");
    assert_eq!(destroyed.records_removed, 3);
    assert!(!docker_exists(&["inspect", &container]));
    assert!(!docker_exists(&["volume", "inspect", &volume]));
    assert!(!docker_exists(&["network", "inspect", &network]));
}

// ---------------------------------------------------------------------------
// Live PostgreSQL
// ---------------------------------------------------------------------------

struct ContainerGuard {
    name: String,
}

impl Drop for ContainerGuard {
    fn drop(&mut self) {
        let _ = docker(&["rm", "-f", &self.name]);
    }
}

fn psql(name: &str, sql: &str) -> String {
    let output = docker(&[
        "exec", name, "psql", "-U", "postgres", "-d", "postgres", "-tAc", sql,
    ]);
    assert!(
        output.status.success(),
        "psql {sql:?} failed: {}",
        String::from_utf8_lossy(&output.stderr).trim()
    );
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

async fn wait_for_postgres(name: &str) {
    for _ in 0..120 {
        // The image's bootstrap server accepts Unix sockets before the final
        // TCP server starts. Socket readiness is not readiness for host SQL.
        let ready = docker(&[
            "exec",
            name,
            "pg_isready",
            "-h",
            "127.0.0.1",
            "-U",
            "postgres",
        ]);
        if ready.status.success() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    panic!("postgres container did not become ready");
}

const POSTGRES_ENTRY: &str = r#"
import { realm } from "vael:realm";
import { postgres } from "./providers/postgres/mod.ts";

const conn = {
    host: "127.0.0.1",
    port: __PORT__,
    user: "postgres",
    password: realm.secret("vrealm_admin_pass"),
    database: "postgres",
    allowLoopbackPlaintext: true,
};

postgres.role("pg/arole", {
    conn, name: "vrealm_app", password: realm.secret("vrealm_app_pass"), login: true,
});
postgres.database("pg/bdatabase", { conn, name: "vrealm_db", owner: "vrealm_app" });
postgres.schema("pg/cschema", { conn, name: "vrealm_schema", owner: "vrealm_app" });
"#;

#[tokio::test]
async fn postgres_provider_live_lifecycle() {
    let suffix = unique_suffix();
    let name = format!("vrealm-pg-{suffix}");
    let port = free_port();

    let run = docker(&[
        "run",
        "-d",
        "--rm",
        "--name",
        &name,
        "-e",
        "POSTGRES_PASSWORD=vrealm_admin_pass",
        "-p",
        &format!("127.0.0.1:{port}:5432"),
        "postgres:17-alpine",
    ]);
    assert!(
        run.status.success(),
        "could not start postgres: {}",
        String::from_utf8_lossy(&run.stderr).trim()
    );
    let _guard = ContainerGuard { name: name.clone() };
    wait_for_postgres(&name).await;

    let root = prepare_root(&POSTGRES_ENTRY.replace("__PORT__", &port.to_string()));
    let mut engine = engine_for(root.path(), "pg", "stage");
    engine.load(&root.entry()).await.expect("load");

    let plan = engine
        .plan(ExecutionMode::Reconcile, OnDrift::Autofix)
        .await
        .expect("plan");
    assert!(
        plan.actions
            .iter()
            .all(|step| matches!(step.action, PlanAction::Create))
    );

    let report = engine
        .apply(ExecutionMode::Reconcile, OnDrift::Autofix)
        .await
        .expect("apply");
    assert_eq!(report.applied.len(), 3);

    assert_eq!(
        psql(&name, "SELECT 1 FROM pg_roles WHERE rolname = 'vrealm_app'"),
        "1"
    );
    assert_eq!(
        psql(
            &name,
            "SELECT 1 FROM pg_database WHERE datname = 'vrealm_db'"
        ),
        "1"
    );
    assert_eq!(
        psql(
            &name,
            "SELECT 1 FROM pg_namespace WHERE nspname = 'vrealm_schema'"
        ),
        "1"
    );
    let hash = psql(
        &name,
        "SELECT rolpassword FROM pg_authid WHERE rolname = 'vrealm_app'",
    );
    assert!(
        hash.starts_with("SCRAM-SHA-256$"),
        "password not hashed: {hash}"
    );
    assert!(!hash.contains("vrealm_app_pass"));

    // The role password works over a real connection.
    let login = docker(&[
        "exec",
        "-e",
        "PGPASSWORD=vrealm_app_pass",
        &name,
        "psql",
        "-h",
        "127.0.0.1",
        "-U",
        "vrealm_app",
        "-d",
        "postgres",
        "-tAc",
        "select 1",
    ]);
    assert!(
        login.status.success(),
        "role password was rejected: {}",
        String::from_utf8_lossy(&login.stderr).trim()
    );

    // No plaintext password reaches the encrypted state.
    let sealed = scope_bytes(root.path(), "pg", "stage");
    assert!(
        !sealed.contains("vrealm_app_pass"),
        "role password leaked into state"
    );
    assert!(
        !sealed.contains("vrealm_admin_pass"),
        "connection password leaked into state"
    );

    let reapply = engine
        .apply(ExecutionMode::Reconcile, OnDrift::Autofix)
        .await
        .expect("re-apply");
    assert!(reapply.applied.is_empty(), "re-apply mutated Postgres");

    // Out-of-band owner change is detected. The database owns the drift.
    psql(&name, "ALTER DATABASE vrealm_db OWNER TO postgres");
    let drift = engine.drift().await.expect("drift");
    let action = action_of(&drift, "pg/bdatabase").expect("database action");
    assert!(
        matches!(action, PlanAction::DriftObserved { drifted_fields } if drifted_fields.iter().any(|field| field == "owner")),
        "unexpected database drift: {action:?}"
    );

    let reconcile = engine
        .apply(ExecutionMode::Strict, OnDrift::Autofix)
        .await
        .expect("autofix");
    assert!(!reconcile.applied.is_empty());
    assert_eq!(
        psql(
            &name,
            "SELECT r.rolname FROM pg_database d JOIN pg_roles r ON r.oid = d.datdba WHERE d.datname = 'vrealm_db'",
        ),
        "vrealm_app"
    );

    let destroyed = engine.destroy().await.expect("destroy");
    assert_eq!(destroyed.records_removed, 3);
    assert_eq!(
        psql(
            &name,
            "SELECT 1 FROM pg_namespace WHERE nspname = 'vrealm_schema'"
        ),
        ""
    );
    assert_eq!(
        psql(
            &name,
            "SELECT 1 FROM pg_database WHERE datname = 'vrealm_db'"
        ),
        ""
    );
    assert_eq!(
        psql(&name, "SELECT 1 FROM pg_roles WHERE rolname = 'vrealm_app'"),
        ""
    );

    // pgQuery is an observation capability, not arbitrary SQL execution:
    // PostgreSQL itself must reject writes, including statements with RETURNING.
    let probe = format!(
        r#"
        import {{ realm }} from "vael:realm";
        import {{ sql }} from "vael:realm/sql";
        const conn = {{
          host: "127.0.0.1", port: {port}, user: "postgres",
          password: realm.secret("vrealm_admin_pass"), database: "postgres",
          allowLoopbackPlaintext: true
        }};
        realm.resource("pg/readonly", {{
          type: "test:readonly", inputs: {{}},
          async read() {{
            const mode = await sql.pgQuery(conn, "SELECT current_setting('transaction_read_only') AS mode");
            if (mode.rows[0].mode !== "on") throw new Error("query transaction is writable");
            for (const statement of [
              "CREATE TABLE vrealm_readonly_probe(id integer)",
              "INSERT INTO vrealm_readonly_target VALUES (1) RETURNING id"
            ]) {{
              let rejected = false;
              try {{ await sql.pgQuery(conn, statement); }} catch (_) {{ rejected = true; }}
              if (!rejected) throw new Error("query accepted a mutation");
            }}
            return null;
          }}
        }});
    "#
    );
    psql(&name, "CREATE TABLE vrealm_readonly_target(id integer)");
    fs::write(root.entry(), probe).expect("readonly topology");
    engine
        .load(&root.entry())
        .await
        .expect("load readonly probe");
    engine
        .plan(ExecutionMode::Reconcile, OnDrift::Autofix)
        .await
        .expect("readonly plan");
    assert_eq!(
        psql(&name, "SELECT to_regclass('vrealm_readonly_probe') IS NULL"),
        "t"
    );
    assert_eq!(
        psql(&name, "SELECT count(*) FROM vrealm_readonly_target"),
        "0"
    );

    // Exercise the shipped example itself, not a hand-maintained imitation.
    // Only fixture connection/password and collision-free names are substituted.
    let network = format!("vrealm-demo-net-{suffix}");
    let container = format!("vrealm-demo-app-{suffix}");
    let mut cleanup = DockerCleanup::new();
    cleanup.networks.push(network.clone());
    cleanup.containers.push(container.clone());
    let demo = include_str!("../../../examples/milestone-demo.ts")
        .replace("port: 15432", &format!("port: {port}"))
        .replace(
            "vault.fromEnv(\"PG_PASSWORD\")",
            "realm.secret(\"vrealm_admin_pass\")",
        )
        .replace("\"vrealm-demo\"", &format!("\"{network}\""))
        .replace("\"vrealm-demo-app\"", &format!("\"{container}\""));
    let demo_root = prepare_root("");
    let demo_entry = demo_root.path().join("examples/milestone-demo.ts");
    fs::create_dir(demo_entry.parent().unwrap()).unwrap();
    fs::write(&demo_entry, demo).unwrap();
    let mut demo_engine = engine_for(demo_root.path(), "demo", "fresh");
    demo_engine.load(&demo_entry).await.unwrap();
    let plan = demo_engine
        .plan(ExecutionMode::Strict, OnDrift::Autofix)
        .await
        .unwrap();
    assert_eq!(plan.actions.len(), 3);
    assert!(
        plan.actions
            .iter()
            .all(|step| matches!(step.action, PlanAction::Create))
    );
    assert_eq!(
        demo_engine
            .apply(ExecutionMode::Strict, OnDrift::Autofix)
            .await
            .unwrap()
            .applied
            .len(),
        3
    );
    assert!(
        demo_engine
            .apply(ExecutionMode::Strict, OnDrift::Autofix)
            .await
            .unwrap()
            .applied
            .is_empty()
    );
    assert!(!demo_engine.drift().await.unwrap().has_drift());
    let exports = LocalFsBackend::new(demo_root.path())
        .read_exports("demo", "fresh")
        .unwrap()
        .unwrap();
    assert_eq!(exports["database"], "vrealm_demo");
    assert_eq!(
        exports["app"],
        docker_ok(&["inspect", "-f", "{{.Id}}", &container])
    );
    assert!(!exports.to_string().contains("$vaelRef"));
    assert_eq!(demo_engine.destroy().await.unwrap().records_removed, 3);
    assert!(!docker_exists(&["inspect", &container]));
    assert!(!docker_exists(&["network", "inspect", &network]));
}

// ---------------------------------------------------------------------------
// Live Floci
// ---------------------------------------------------------------------------

fn pinned_image(reference: &str) -> String {
    let inspect = docker(&[
        "image",
        "inspect",
        reference,
        "--format",
        "{{index .RepoDigests 0}}",
    ]);
    if !inspect.status.success() {
        let pull = docker(&["pull", reference]);
        assert!(
            pull.status.success(),
            "could not pull {reference}: {}",
            String::from_utf8_lossy(&pull.stderr).trim()
        );
    }
    let digest = docker_ok(&[
        "image",
        "inspect",
        reference,
        "--format",
        "{{index .RepoDigests 0}}",
    ]);
    assert!(!digest.is_empty(), "{reference} has no repository digest");
    digest
}

const FLOCI_ENTRY: &str = r#"
import { realm } from "vael:realm";
import { floci } from "./providers/floci/mod.ts";

const endpoint = "__ENDPOINT__";

floci.aws("floci/aws", {
    name: "__NAME__",
    image: "__IMAGE__",
    endpoint,
    readinessAttempts: 200,
    readinessIntervalMs: 250,
});

realm.ephemeral("floci/probe", {
    open() {
        return { endpoint };
    },
    close(outputs) {
        if (outputs.endpoint !== endpoint) throw new Error("wrong close outputs");
    },
});
"#;

#[tokio::test]
async fn floci_provider_live_lifecycle() {
    let image = pinned_image("floci/floci:latest");
    assert!(
        image.starts_with("floci/floci@sha256:"),
        "unexpected floci digest: {image}"
    );

    let suffix = unique_suffix();
    let name = format!("vrealm-floci-{suffix}");
    let port = free_port();
    let endpoint = format!("http://127.0.0.1:{port}");

    let _guard = ContainerGuard { name: name.clone() };

    let source = FLOCI_ENTRY
        .replace("__ENDPOINT__", &endpoint)
        .replace("__NAME__", &name)
        .replace("__IMAGE__", &image);
    let root = prepare_root(&source);
    let mut engine = engine_for(root.path(), "floci", "stage");
    engine.load(&root.entry()).await.expect("load");

    let plan = engine
        .plan(ExecutionMode::Reconcile, OnDrift::Autofix)
        .await
        .expect("plan");
    assert!(
        plan.actions
            .iter()
            .all(|step| matches!(step.action, PlanAction::Create))
    );

    let report = engine
        .apply(ExecutionMode::Reconcile, OnDrift::Autofix)
        .await
        .expect("apply");
    assert_eq!(report.applied.len(), 1);
    assert_eq!(
        docker_ok(&["inspect", "-f", "{{.State.Running}}", &name]),
        "true"
    );

    // Ephemeral operations open before persistent mutations, so the fresh
    // endpoint's readiness is asserted after the Floci create hook completes.
    assert_eq!(
        reqwest::get(format!("{endpoint}/")).await.unwrap().status(),
        200
    );
    let backend = LocalFsBackend::new(root.path());
    assert!(
        backend
            .read_resource("floci", "stage", "floci/probe")
            .unwrap()
            .is_none()
    );
    assert!(
        !root
            .path()
            .join(
                backend
                    .resource_rel_path("floci", "stage", "floci/probe")
                    .unwrap()
            )
            .exists()
    );
    let index = ResourceIndex::open(&root.path().join(".vrealm/index.sqlite")).unwrap();
    assert!(index.get("floci/probe").unwrap().is_none());
    drop(index);

    let destroyed = engine.destroy().await.expect("destroy");
    assert_eq!(destroyed.records_removed, 1);
    assert!(!docker_exists(&["inspect", &name]));
}
