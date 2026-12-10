//! Stateful protocol qualification plus an explicitly reported live k3s capability test.
//! All credentials here are synthetic, owned by the disposable test cluster.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use vrealm_core::{InMemoryTelemetrySink, PlanAction};
use vrealm_js::{EngineConfig, EngineError, ExecutionMode, OnDrift, VrealmEngine};
use vrealm_state::AgeParty;

const TOKEN: &str = "disposable-k8s-e2e-bearer";
const PLAINTEXT: &str = "disposable-secret-plaintext";
const ENCODED: &str = "ZGlzcG9zYWJsZS1zZWNyZXQtcGxhaW50ZXh0";
const NS: &str = "vrealm-k8s-e2e";
const IMAGE: &str = "rancher/k3s:v1.32.3-k3s1";

struct Fixture {
    export: &'static str,
    kind: &'static str,
    collection: String,
    manifest: Value,
}

fn fixtures() -> Vec<Fixture> {
    let pod = json!({"metadata": {"labels": {"app": "vrealm"}}, "spec": {
        "containers": [{"name": "app", "image": "registry.k8s.io/pause:3.10"}]
    }});
    let entries = [
        (
            "namespace",
            "Namespace",
            "/api/v1",
            "namespaces",
            true,
            json!({}),
        ),
        (
            "configMap",
            "ConfigMap",
            "/api/v1",
            "configmaps",
            false,
            json!({"data": {"revision": "one"}}),
        ),
        (
            "secret",
            "Secret",
            "/api/v1",
            "secrets",
            false,
            json!({"type": "Opaque", "data": {"encoded": ENCODED}, "stringData": {"password": PLAINTEXT}}),
        ),
        (
            "deployment",
            "Deployment",
            "/apis/apps/v1",
            "deployments",
            false,
            json!({"spec": {"replicas": 0, "selector": {"matchLabels": {"app": "vrealm"}}, "template": pod}}),
        ),
        (
            "service",
            "Service",
            "/api/v1",
            "services",
            false,
            json!({"spec": {"selector": {"app": "vrealm"}, "ports": [{"port": 80, "targetPort": 8080}]}}),
        ),
        (
            "statefulSet",
            "StatefulSet",
            "/apis/apps/v1",
            "statefulsets",
            false,
            json!({"spec": {"serviceName": "service", "replicas": 0, "selector": {"matchLabels": {"app": "vrealm"}}, "template": pod}}),
        ),
        (
            "daemonSet",
            "DaemonSet",
            "/apis/apps/v1",
            "daemonsets",
            false,
            json!({"spec": {"selector": {"matchLabels": {"app": "vrealm"}}, "template": pod}}),
        ),
        (
            "job",
            "Job",
            "/apis/batch/v1",
            "jobs",
            false,
            json!({"spec": {"suspend": true, "template": {"spec": {"restartPolicy": "Never", "containers": [{"name": "app", "image": "registry.k8s.io/pause:3.10"}]}}}}),
        ),
        (
            "cronJob",
            "CronJob",
            "/apis/batch/v1",
            "cronjobs",
            false,
            json!({"spec": {"schedule": "0 * * * *", "suspend": true, "jobTemplate": {"spec": {"template": {"spec": {"restartPolicy": "Never", "containers": [{"name": "app", "image": "registry.k8s.io/pause:3.10"}]}}}}}}),
        ),
        (
            "ingress",
            "Ingress",
            "/apis/networking.k8s.io/v1",
            "ingresses",
            false,
            json!({"spec": {"defaultBackend": {"service": {"name": "service", "port": {"number": 80}}}}}),
        ),
        (
            "persistentVolumeClaim",
            "PersistentVolumeClaim",
            "/api/v1",
            "persistentvolumeclaims",
            false,
            json!({"spec": {"accessModes": ["ReadWriteOnce"], "resources": {"requests": {"storage": "1Gi"}}}}),
        ),
        (
            "serviceAccount",
            "ServiceAccount",
            "/api/v1",
            "serviceaccounts",
            false,
            json!({"automountServiceAccountToken": false}),
        ),
        (
            "role",
            "Role",
            "/apis/rbac.authorization.k8s.io/v1",
            "roles",
            false,
            json!({"rules": [{"apiGroups": [""], "resources": ["configmaps"], "verbs": ["get", "list"]}]}),
        ),
        (
            "roleBinding",
            "RoleBinding",
            "/apis/rbac.authorization.k8s.io/v1",
            "rolebindings",
            false,
            json!({"roleRef": {"apiGroup": "rbac.authorization.k8s.io", "kind": "Role", "name": "role"}, "subjects": [{"kind": "ServiceAccount", "name": "serviceaccount", "namespace": NS}]}),
        ),
        (
            "clusterRole",
            "ClusterRole",
            "/apis/rbac.authorization.k8s.io/v1",
            "clusterroles",
            true,
            json!({"rules": [{"apiGroups": [""], "resources": ["namespaces"], "verbs": ["get"]}]}),
        ),
        (
            "clusterRoleBinding",
            "ClusterRoleBinding",
            "/apis/rbac.authorization.k8s.io/v1",
            "clusterrolebindings",
            true,
            json!({"roleRef": {"apiGroup": "rbac.authorization.k8s.io", "kind": "ClusterRole", "name": "clusterrole"}, "subjects": [{"kind": "ServiceAccount", "name": "serviceaccount", "namespace": NS}]}),
        ),
        (
            "networkPolicy",
            "NetworkPolicy",
            "/apis/networking.k8s.io/v1",
            "networkpolicies",
            false,
            json!({"spec": {"podSelector": {}, "policyTypes": ["Ingress"]}}),
        ),
        (
            "horizontalPodAutoscaler",
            "HorizontalPodAutoscaler",
            "/apis/autoscaling/v2",
            "horizontalpodautoscalers",
            false,
            json!({"spec": {"scaleTargetRef": {"apiVersion": "apps/v1", "kind": "Deployment", "name": "deployment"}, "minReplicas": 1, "maxReplicas": 3, "metrics": [{"type": "Resource", "resource": {"name": "cpu", "target": {"type": "Utilization", "averageUtilization": 80}}}]}}),
        ),
        (
            "manifest",
            "Widget",
            "/apis/example.test/v1",
            "widgets",
            false,
            json!({"spec": {"value": "one"}}),
        ),
    ];
    entries
        .into_iter()
        .map(|(export, kind, api, plural, cluster, mut manifest)| {
            manifest["apiVersion"] = json!(api.strip_prefix("/apis/").unwrap_or("v1"));
            manifest["kind"] = json!(kind);
            let collection = if cluster {
                format!("{api}/{plural}")
            } else {
                format!("{api}/namespaces/{NS}/{plural}")
            };
            Fixture {
                export,
                kind,
                collection,
                manifest,
            }
        })
        .collect()
}

fn object_name(fixture: &Fixture) -> String {
    if fixture.kind == "Namespace" {
        NS.to_owned()
    } else {
        fixture.export.to_ascii_lowercase()
    }
}

fn source(base: &str, revision: &str, live: bool) -> String {
    let mut source = format!(
        "import {{ realm }} from 'vael:realm';\nimport {{ k8s }} from './providers/k8s/mod.ts';\n\
         const token = realm.secret({});\n",
        json!(TOKEN)
    );
    for fixture in fixtures().iter().filter(|f| !live || live_kind(f.kind)) {
        let mut manifest = fixture.manifest.clone();
        manifest["metadata"] = json!({"labels": {"revision": revision}});
        let mut props = json!({
            "baseUrl": base, "name": object_name(fixture), "namespace": NS,
            "manifest": manifest, "insecureSkipVerify": live,
        });
        if fixture.export == "manifest" {
            props["apiPath"] = json!(fixture.collection);
        }
        if fixture.kind != "Namespace" {
            props["dependsOn"] = json!(["k8s/namespace"]);
        }
        let props = serde_json::to_string(&props).unwrap();
        source.push_str(&format!(
            "k8s.{}({}, {{...{}, token}});\n",
            fixture.export,
            json!(format!("k8s/{}", fixture.export)),
            props
        ));
    }
    source
}

fn live_kind(kind: &str) -> bool {
    matches!(
        kind,
        "Namespace"
            | "ConfigMap"
            | "Secret"
            | "ServiceAccount"
            | "Role"
            | "RoleBinding"
            | "Service"
            | "Deployment"
    )
}

fn copy_tree(source: &Path, target: &Path) {
    fs::create_dir_all(target).unwrap();
    for entry in fs::read_dir(source).unwrap() {
        let entry = entry.unwrap();
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target.join(entry.file_name()));
        } else {
            fs::copy(entry.path(), target.join(entry.file_name())).unwrap();
        }
    }
}

fn prepare(source: &str) -> tempfile::TempDir {
    let root = tempfile::tempdir().unwrap();
    copy_tree(
        &PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../providers/k8s"),
        &root.path().join("providers/k8s"),
    );
    fs::write(root.path().join("vrealm.ts"), source).unwrap();
    root
}

fn engine(root: &Path) -> VrealmEngine {
    VrealmEngine::new(EngineConfig {
        project: "k8s-full".into(),
        stage: "test".into(),
        state_root: root.to_owned(),
        age_party: AgeParty::generate().unwrap(),
        telemetry_sink: Arc::new(InMemoryTelemetrySink::new(256)),
    })
    .unwrap()
}

fn assert_sealed(root: &Path) {
    let state = root.join("state");
    let mut stack = vec![state];
    let mut count = 0;
    while let Some(path) = stack.pop() {
        if path.is_dir() {
            stack.extend(fs::read_dir(path).unwrap().map(|e| e.unwrap().path()));
        } else {
            let bytes = fs::read(path).unwrap();
            let text = String::from_utf8_lossy(&bytes);
            for secret in [TOKEN, PLAINTEXT, ENCODED, "out-of-band-secret"] {
                assert!(!text.contains(secret), "plaintext secret in state");
            }
            count += 1;
        }
    }
    assert!(count > 0, "state assertion must not pass vacuously");
}

#[derive(Default)]
struct ApiState {
    objects: BTreeMap<String, Value>,
    collections: Vec<String>,
    version: u64,
    writes: usize,
    lists: usize,
    continuations: usize,
    conflicts: usize,
    denied: usize,
    repeat_continuation: bool,
}

impl ApiState {
    fn stamp(&mut self, object: &mut Value) {
        self.version += 1;
        object["metadata"]["resourceVersion"] = json!(self.version.to_string());
        object["metadata"]["uid"] = json!(format!(
            "test-{}",
            object["metadata"]["name"].as_str().unwrap()
        ));
        if object["kind"] == "Service" && object["spec"].get("clusterIP").is_none() {
            object["spec"]["clusterIP"] = json!("10.43.0.10");
            object["spec"]["clusterIPs"] = json!(["10.43.0.10"]);
            object["spec"]["ipFamilies"] = json!(["IPv4"]);
            object["spec"]["ipFamilyPolicy"] = json!("SingleStack");
        }
        // The API converts stringData and does not return it.
        if object["kind"] == "Secret" {
            if let Some(values) = object.as_object_mut().unwrap().remove("stringData") {
                if object.get("data").is_none() {
                    object["data"] = json!({});
                }
                for (key, _) in values.as_object().unwrap() {
                    object["data"][key] = json!(ENCODED);
                }
            }
            // Hostile annotations must not escape the Secret output allowlist.
            object["metadata"]["annotations"] = json!({"unexpected": PLAINTEXT});
        }
    }

    fn handle(&mut self, method: &str, target: &str, auth: &str, body: Value) -> (u16, Value) {
        if auth != format!("Bearer {TOKEN}") {
            self.denied += 1;
            return (401, json!({"kind": "Status", "reason": "Unauthorized"}));
        }
        let (path, query) = target.split_once('?').unwrap_or((target, ""));
        if self.collections.iter().any(|c| c == path) {
            if method == "GET" {
                self.lists += 1;
                if !query.contains("continue=") {
                    return (
                        200,
                        json!({"items": [{"metadata": {"name": "unmanaged"}}], "metadata": {"continue": "next/page"}}),
                    );
                }
                self.continuations += 1;
                if self.repeat_continuation {
                    return (
                        200,
                        json!({"items": [], "metadata": {"continue": "next/page"}}),
                    );
                }
                let objects: Vec<_> = self
                    .objects
                    .iter()
                    .filter(|(key, _)| {
                        key.rsplit_once('/')
                            .is_some_and(|(collection, _)| collection == path)
                    })
                    .map(|(_, object)| {
                        let mut object = object.clone();
                        object.as_object_mut().unwrap().remove("apiVersion");
                        object.as_object_mut().unwrap().remove("kind");
                        object
                    })
                    .collect();
                return (200, json!({"items": objects, "metadata": {}}));
            }
            if method == "POST" {
                let Some(name) = body["metadata"]["name"].as_str() else {
                    return (422, json!({"reason": "Invalid"}));
                };
                let key = format!("{path}/{name}");
                if self.objects.contains_key(&key) {
                    self.conflicts += 1;
                    return (409, json!({"reason": "AlreadyExists"}));
                }
                let mut object = body;
                self.stamp(&mut object);
                self.objects.insert(key, object.clone());
                self.writes += 1;
                return (201, object);
            }
        }
        let Some(existing) = self.objects.get(path).cloned() else {
            return (404, json!({"reason": "NotFound"}));
        };
        match method {
            "GET" => (200, existing),
            "PUT" | "DELETE" => {
                let version = if method == "PUT" {
                    &body["metadata"]["resourceVersion"]
                } else {
                    &body["preconditions"]["resourceVersion"]
                };
                if version != &existing["metadata"]["resourceVersion"] {
                    self.conflicts += 1;
                    return (409, json!({"reason": "Conflict"}));
                }
                if method == "PUT"
                    && existing["kind"] == "Service"
                    && body["spec"]["clusterIP"] != existing["spec"]["clusterIP"]
                {
                    return (
                        422,
                        json!({"reason": "Invalid", "message": "clusterIP is immutable"}),
                    );
                }
                self.writes += 1;
                if method == "DELETE" {
                    self.objects.remove(path);
                    (200, json!({"kind": "Status", "status": "Success"}))
                } else {
                    let mut object = body;
                    self.stamp(&mut object);
                    self.objects.insert(path.to_owned(), object.clone());
                    (200, object)
                }
            }
            _ => (405, json!({"reason": "MethodNotAllowed"})),
        }
    }
}

struct Server(tokio::task::JoinHandle<()>);

impl Drop for Server {
    fn drop(&mut self) {
        self.0.abort();
    }
}

async fn connection(mut socket: TcpStream, state: Arc<Mutex<ApiState>>) -> std::io::Result<()> {
    let mut bytes = Vec::new();
    let mut chunk = [0; 4096];
    let header_end = loop {
        let read = socket.read(&mut chunk).await?;
        if read == 0 || bytes.len() > 2 * 1024 * 1024 {
            return Ok(());
        }
        bytes.extend_from_slice(&chunk[..read]);
        if let Some(end) = bytes.windows(4).position(|w| w == b"\r\n\r\n") {
            break end + 4;
        }
    };
    let header = String::from_utf8_lossy(&bytes[..header_end]).into_owned();
    let mut lines = header.lines();
    let mut first = lines.next().unwrap().split_whitespace();
    let method = first.next().unwrap();
    let target = first.next().unwrap();
    let mut length = 0;
    let mut auth = "";
    for line in lines {
        if let Some((key, value)) = line.split_once(':') {
            if key.eq_ignore_ascii_case("content-length") {
                length = value.trim().parse().unwrap();
            }
            if key.eq_ignore_ascii_case("authorization") {
                auth = value.trim();
            }
        }
    }
    if length > 1024 * 1024 {
        return Ok(());
    }
    while bytes.len() < header_end + length {
        let read = socket.read(&mut chunk).await?;
        if read == 0 {
            return Ok(());
        }
        bytes.extend_from_slice(&chunk[..read]);
    }
    let body =
        serde_json::from_slice(&bytes[header_end..header_end + length]).unwrap_or(Value::Null);
    let (status, value) = state.lock().unwrap().handle(method, target, auth, body);
    let body = serde_json::to_vec(&value).unwrap();
    socket.write_all(format!(
        "HTTP/1.1 {status} Result\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()
    ).as_bytes()).await?;
    socket.write_all(&body).await?;
    socket.shutdown().await
}

async fn server(state: Arc<Mutex<ApiState>>) -> (String, Server) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let join = tokio::spawn(async move {
        loop {
            let (socket, _) = listener.accept().await.unwrap();
            let state = state.clone();
            tokio::spawn(async move {
                connection(socket, state).await.unwrap();
            });
        }
    });
    (base, Server(join))
}

async fn apply(engine: &mut VrealmEngine) -> usize {
    engine
        .apply(ExecutionMode::Strict, OnDrift::Autofix)
        .await
        .unwrap()
        .applied
        .len()
}

#[tokio::test]
async fn all_nineteen_resource_types_stateful_full_lifecycle() {
    let state = Arc::new(Mutex::new(ApiState {
        collections: fixtures().iter().map(|f| f.collection.clone()).collect(),
        ..ApiState::default()
    }));
    let (base, _server) = server(state.clone()).await;
    let root = prepare(&source(&base, "one", false));
    let mut engine = engine(root.path());
    assert_eq!(
        engine
            .load(&root.path().join("vrealm.ts"))
            .await
            .unwrap()
            .resources
            .len(),
        19
    );
    let plan = engine
        .plan(ExecutionMode::Strict, OnDrift::Autofix)
        .await
        .unwrap();
    assert_eq!(plan.actions.len(), 19);
    assert!(
        plan.actions
            .iter()
            .all(|s| matches!(s.action, PlanAction::Create))
    );
    assert_eq!(state.lock().unwrap().writes, 0);
    assert_eq!(apply(&mut engine).await, 19);
    assert_sealed(root.path());
    {
        let mut state = state.lock().unwrap();
        let keys: Vec<_> = state.objects.keys().cloned().collect();
        for key in keys {
            let mut object = state.objects.remove(&key).unwrap();
            if object["kind"] != "Secret" {
                object["status"] = json!({"phase": "controller-updated"});
                object["metadata"]["generation"] = json!(2);
                object["metadata"]["managedFields"] = json!([]);
                state.stamp(&mut object);
            }
            state.objects.insert(key, object);
        }
    }
    assert_eq!(apply(&mut engine).await, 0);
    assert_eq!(state.lock().unwrap().writes, 19);

    fs::write(root.path().join("vrealm.ts"), source(&base, "two", false)).unwrap();
    engine.load(&root.path().join("vrealm.ts")).await.unwrap();
    let plan = engine
        .plan(ExecutionMode::Strict, OnDrift::Error)
        .await
        .unwrap();
    assert!(
        plan.actions
            .iter()
            .all(|s| matches!(s.action, PlanAction::Update { .. }))
    );
    assert_eq!(apply(&mut engine).await, 19);
    assert_eq!(apply(&mut engine).await, 0);
    {
        let mut state = state.lock().unwrap();
        let keys: Vec<_> = state.objects.keys().cloned().collect();
        for key in keys {
            let mut object = state.objects.remove(&key).unwrap();
            if object["kind"] == "Secret" {
                object["data"]["password"] = json!("out-of-band-secret");
            } else {
                object["metadata"]["labels"]["revision"] = json!("drift");
            }
            state.stamp(&mut object);
            state.objects.insert(key, object);
        }
    }
    let drift = engine.drift().await.unwrap();
    assert_eq!(
        drift
            .actions
            .iter()
            .filter(|s| matches!(s.action, PlanAction::DriftObserved { .. }))
            .count(),
        19
    );
    let before = state.lock().unwrap().writes;
    let error = engine
        .apply(ExecutionMode::Strict, OnDrift::Error)
        .await
        .unwrap_err();
    assert!(matches!(error, EngineError::DriftBlocked(_)), "{error:?}");
    assert_eq!(state.lock().unwrap().writes, before);
    assert_eq!(apply(&mut engine).await, 19);
    assert_sealed(root.path());
    assert_eq!(apply(&mut engine).await, 0);
    {
        let state = state.lock().unwrap();
        for object in state.objects.values() {
            assert_eq!(object["metadata"]["labels"]["revision"], "two");
            if object["kind"] == "Secret" {
                assert_eq!(object["data"]["password"], ENCODED);
            }
        }
        assert!(state.lists >= 19);
        assert_eq!(state.lists, state.continuations * 2);
        assert_eq!(state.conflicts, 0, "provider used stale resourceVersion");
        assert_eq!(state.denied, 0, "provider omitted bearer auth");
    }
    assert_eq!(engine.destroy().await.unwrap().records_removed, 19);
    assert!(state.lock().unwrap().objects.is_empty());
    println!(
        "Part A: 19 resource types: plan/create/no-op/update/drift/error/autofix/destroy; paginated batchRead; sealed Secret state: PASS"
    );
}

#[tokio::test]
async fn loopback_api_enforces_auth_not_found_and_conflicts() {
    let state = Arc::new(Mutex::new(ApiState {
        collections: vec!["/api/v1/namespaces".into()],
        ..ApiState::default()
    }));
    let (base, _server) = server(state).await;
    let client = reqwest::Client::new();
    let collection = format!("{base}/api/v1/namespaces");
    assert_eq!(client.get(&collection).send().await.unwrap().status(), 401);
    let item = format!("{collection}/test");
    assert_eq!(
        client
            .get(&item)
            .bearer_auth(TOKEN)
            .send()
            .await
            .unwrap()
            .status(),
        404
    );
    let body = json!({"apiVersion": "v1", "kind": "Namespace", "metadata": {"name": "test"}});
    let created = client
        .post(&collection)
        .bearer_auth(TOKEN)
        .json(&body)
        .send()
        .await
        .unwrap();
    assert_eq!(created.status(), 201);
    let mut created: Value = created.json().await.unwrap();
    assert_eq!(
        client
            .post(&collection)
            .bearer_auth(TOKEN)
            .json(&body)
            .send()
            .await
            .unwrap()
            .status(),
        409
    );
    assert_eq!(
        client
            .put(&item)
            .bearer_auth(TOKEN)
            .json(&body)
            .send()
            .await
            .unwrap()
            .status(),
        409
    );
    assert_eq!(
        client
            .delete(&item)
            .bearer_auth(TOKEN)
            .json(&json!({"preconditions": {"resourceVersion": "stale"}}))
            .send()
            .await
            .unwrap()
            .status(),
        409
    );
    let old = created["metadata"]["resourceVersion"].clone();
    created["metadata"]["labels"] = json!({"revision": "two"});
    let updated = client
        .put(&item)
        .bearer_auth(TOKEN)
        .json(&created)
        .send()
        .await
        .unwrap();
    assert_eq!(updated.status(), 200);
    let updated: Value = updated.json().await.unwrap();
    assert_ne!(old, updated["metadata"]["resourceVersion"]);
    assert_eq!(client.delete(&item).bearer_auth(TOKEN).json(&json!({"preconditions": {"resourceVersion": updated["metadata"]["resourceVersion"]}})).send().await.unwrap().status(), 200);
    assert_eq!(
        client
            .get(&item)
            .bearer_auth(TOKEN)
            .send()
            .await
            .unwrap()
            .status(),
        404
    );
}

#[tokio::test]
async fn manifest_batch_groups_distinct_api_paths_and_seals_generic_secrets() {
    let first = "/apis/example.test/v1/namespaces/default/widgets";
    let second = "/apis/other.test/v1/clusterwidgets";
    let secrets = "/api/v1/namespaces/default/secrets";
    let state = Arc::new(Mutex::new(ApiState {
        collections: vec![first.into(), second.into(), secrets.into()],
        ..ApiState::default()
    }));
    let (base, _server) = server(state.clone()).await;
    let root = prepare(&format!(
        r#"
        import {{ realm }} from "vael:realm";
        import {{ k8s }} from "./providers/k8s/mod.ts";
        const token = realm.secret({token});
        const common = {{ baseUrl: {base}, token, name: "same-name" }};
        k8s.manifest("a/widget", {{...common, apiPath: {first},
            manifest: {{apiVersion: "example.test/v1", kind: "Widget", spec: {{value: "first"}}}} }});
        k8s.manifest("b/cluster", {{...common, apiPath: {second},
            manifest: {{apiVersion: "other.test/v1", kind: "ClusterWidget", spec: {{value: "second"}}}} }});
        k8s.manifest("c/secret", {{...common, apiPath: {secrets},
            manifest: {{apiVersion: "v1", kind: "Secret", data: {{encoded: {encoded}}},
                stringData: {{password: {plaintext}}}, metadata: {{annotations: {{
                    "kubectl.kubernetes.io/last-applied-configuration": {plaintext}
                }}}}
            }} }});
    "#,
        token = json!(TOKEN),
        base = json!(base),
        first = json!(first),
        second = json!(second),
        secrets = json!(secrets),
        encoded = json!(ENCODED),
        plaintext = json!(PLAINTEXT)
    ));
    let mut engine = engine(root.path());
    engine.load(&root.path().join("vrealm.ts")).await.unwrap();
    assert_eq!(apply(&mut engine).await, 3);
    assert_sealed(root.path());
    assert_eq!(apply(&mut engine).await, 0);
    {
        let state = state.lock().unwrap();
        assert_eq!(
            state.objects[&format!("{first}/same-name")]["metadata"]["namespace"],
            "default"
        );
        assert!(
            state.objects[&format!("{second}/same-name")]["metadata"]
                .get("namespace")
                .is_none()
        );
        assert_eq!(
            state.lists, 12,
            "plan + preflight each list every collection once"
        );
    }
    // Validate exact Secret output keys, not just absence of known canaries.
    let directory = root.path().join("state/k8s-full/test/resources");
    let mut checked = false;
    for entry in fs::read_dir(directory).unwrap() {
        let path = entry.unwrap().path();
        if path
            .extension()
            .is_some_and(|extension| extension == "json")
        {
            let record: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
            if record["fqn"] == "c/secret" {
                let keys: Vec<_> = record["outputs"]
                    .as_object()
                    .unwrap()
                    .keys()
                    .map(String::as_str)
                    .collect();
                assert_eq!(
                    keys,
                    ["keys", "name", "namespace", "resourceVersion", "uid"]
                );
                checked = true;
            }
        }
    }
    assert!(checked, "generic Secret state record not found");
    assert_eq!(engine.destroy().await.unwrap().records_removed, 3);
    assert!(state.lock().unwrap().objects.is_empty());
}

#[tokio::test]
async fn repeated_list_continuation_fails_closed_without_writes() {
    let collection = format!("/api/v1/namespaces/{NS}/configmaps");
    let state = Arc::new(Mutex::new(ApiState {
        collections: vec![collection.clone()],
        repeat_continuation: true,
        ..ApiState::default()
    }));
    let (base, _server) = server(state.clone()).await;
    let root = prepare(&format!(
        r#"
        import {{ realm }} from "vael:realm";
        import {{ k8s }} from "./providers/k8s/mod.ts";
        k8s.configMap("config", {{
            baseUrl: {base}, token: realm.secret({token}), namespace: {namespace},
            name: "test", manifest: {{apiVersion: "v1", kind: "ConfigMap", data: {{}}}}
        }});
    "#,
        base = json!(base),
        token = json!(TOKEN),
        namespace = json!(NS)
    ));
    let mut engine = engine(root.path());
    engine.load(&root.path().join("vrealm.ts")).await.unwrap();
    let error = engine
        .plan(ExecutionMode::Strict, OnDrift::Autofix)
        .await
        .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("Kubernetes list pagination limit exceeded")
    );
    let state = state.lock().unwrap();
    assert_eq!(state.lists, 2, "repeated token must terminate promptly");
    assert_eq!(state.writes, 0);
}

fn docker(args: &[&str]) -> std::io::Result<Output> {
    Command::new("docker").args(args).output()
}

struct Container(String);

impl Drop for Container {
    fn drop(&mut self) {
        let _ = docker(&["rm", "-f", "-v", &self.0]);
    }
}

fn startup_reason(name: &str) -> String {
    // Print only startup diagnostics, never kubeconfigs or generated credentials.
    let output = docker(&["logs", "--tail", "80", name]).unwrap();
    let text = format!(
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let lines: Vec<_> = text
        .lines()
        .filter(|line| {
            line.contains("level=fatal")
                || line.contains("cgroup")
                || line.contains("operation not permitted")
                || line.contains("permission denied")
                || line.contains("failed to mount")
        })
        .map(|line| line.replace(TOKEN, "[test-token]"))
        .collect();
    if lines.is_empty() {
        "API readiness deadline exceeded (90 seconds); no kernel/fatal diagnostic emitted".into()
    } else {
        lines.join("\n")
    }
}

fn unavailable(reason: &str) {
    println!("Part B UNAVAILABLE: {reason}");
    assert_ne!(
        std::env::var("VREALM_K8S_REQUIRE_LIVE").as_deref(),
        Ok("1"),
        "required live Kubernetes lane unavailable"
    );
}

#[tokio::test]
async fn live_k3s_real_api_full_lifecycle_or_explicit_host_limitation() {
    match docker(&["info", "--format", "{{.ServerVersion}}"]) {
        Ok(output) if output.status.success() => {}
        Ok(output) => {
            unavailable(&format!(
                "Docker daemon: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ));
            return;
        }
        Err(error) => {
            unavailable(&format!("Docker executable: {error}"));
            return;
        }
    }
    let root = prepare("");
    let name = format!(
        "vrealm-k3s-e2e-{}-{}",
        std::process::id(),
        root.path()
            .file_name()
            .unwrap()
            .to_string_lossy()
            .replace('.', "")
    );
    let _guard = Container(name.clone());
    let create = docker(&[
        "create",
        "--privileged",
        "--cgroupns=host",
        "--name",
        &name,
        "-p",
        "127.0.0.1::6443",
        "-e",
        &format!("K3S_TOKEN={TOKEN}"),
        IMAGE,
        "server",
        "--disable=traefik,servicelb,metrics-server",
        "--tls-san=127.0.0.1",
        "--kube-apiserver-arg=token-auth-file=/test-tokens.csv",
    ])
    .unwrap();
    if !create.status.success() {
        unavailable(&format!(
            "Docker cannot create privileged k3s container: {}",
            String::from_utf8_lossy(&create.stderr).trim()
        ));
        return;
    }
    let token_file = root.path().join("test-tokens.csv");
    fs::write(
        &token_file,
        format!("{TOKEN},vrealm-test,vrealm-test,\"system:masters\"\n"),
    )
    .unwrap();
    let copy = docker(&[
        "cp",
        token_file.to_str().unwrap(),
        &format!("{name}:/test-tokens.csv"),
    ])
    .unwrap();
    assert!(copy.status.success(), "copy disposable static auth fixture");
    let start = docker(&["start", &name]).unwrap();
    if !start.status.success() {
        unavailable(&format!(
            "Docker cannot start privileged k3s container: {}",
            String::from_utf8_lossy(&start.stderr).trim()
        ));
        return;
    }
    let port = docker(&["port", &name, "6443/tcp"]).unwrap();
    if !port.status.success() || port.stdout.is_empty() {
        unavailable(&format!(
            "k3s exited before publishing its API port:\n{}",
            startup_reason(&name)
        ));
        return;
    }
    let port = String::from_utf8(port.stdout).unwrap();
    let base = format!("https://{}", port.trim());
    let client = reqwest::Client::builder()
        .danger_accept_invalid_certs(true)
        .timeout(Duration::from_secs(2))
        .build()
        .unwrap();
    let mut ready = false;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(90);
    while tokio::time::Instant::now() < deadline {
        if let Ok(response) = client
            .get(format!("{base}/readyz"))
            .bearer_auth(TOKEN)
            .send()
            .await
            && response.status().is_success()
        {
            ready = true;
            break;
        }
        let running = docker(&["inspect", "-f", "{{.State.Running}}", &name]).unwrap();
        if String::from_utf8_lossy(&running.stdout).trim() != "true" {
            break;
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    if !ready {
        unavailable(&format!(
            "privileged/nested k3s startup failed:\n{}",
            startup_reason(&name)
        ));
        return;
    }

    // From here onward no capability skips: any provider/API mismatch fails the test.
    assert!(
        reqwest::Client::new()
            .get(format!("{base}/readyz"))
            .send()
            .await
            .is_err(),
        "self-signed k3s fixture unexpectedly passed normal TLS verification"
    );
    fs::write(root.path().join("vrealm.ts"), source(&base, "one", true)).unwrap();
    let mut engine = engine(root.path());
    assert_eq!(
        engine
            .load(&root.path().join("vrealm.ts"))
            .await
            .unwrap()
            .resources
            .len(),
        8
    );
    let plan = engine
        .plan(ExecutionMode::Strict, OnDrift::Autofix)
        .await
        .unwrap();
    assert!(
        plan.actions
            .iter()
            .all(|step| matches!(step.action, PlanAction::Create))
    );
    assert_eq!(apply(&mut engine).await, 8);
    assert_sealed(root.path());
    assert_eq!(apply(&mut engine).await, 0);
    fs::write(root.path().join("vrealm.ts"), source(&base, "two", true)).unwrap();
    engine.load(&root.path().join("vrealm.ts")).await.unwrap();
    assert_eq!(apply(&mut engine).await, 8);
    assert_eq!(apply(&mut engine).await, 0);

    // Real independent API PUTs, not a mutation of the provider's local model.
    for fixture in fixtures().iter().filter(|f| live_kind(f.kind)) {
        let url = format!(
            "{base}/{}/{}",
            fixture.collection.trim_start_matches('/'),
            object_name(fixture)
        );
        let response = client.get(&url).bearer_auth(TOKEN).send().await.unwrap();
        assert!(response.status().is_success());
        let mut object: Value = response.json().await.unwrap();
        if fixture.kind == "Secret" {
            object["data"]["drift"] = json!(ENCODED);
        } else {
            object["metadata"]["labels"]["revision"] = json!("drift");
        }
        let response = client
            .put(&url)
            .bearer_auth(TOKEN)
            .json(&object)
            .send()
            .await
            .unwrap();
        assert!(
            response.status().is_success(),
            "live out-of-band PUT failed"
        );
    }
    let drift = engine.drift().await.unwrap();
    assert_eq!(
        drift
            .actions
            .iter()
            .filter(|s| matches!(s.action, PlanAction::DriftObserved { .. }))
            .count(),
        8
    );
    assert!(matches!(
        engine
            .apply(ExecutionMode::Strict, OnDrift::Error)
            .await
            .unwrap_err(),
        EngineError::DriftBlocked(_)
    ));
    assert_eq!(apply(&mut engine).await, 8);
    for fixture in fixtures().iter().filter(|f| live_kind(f.kind)) {
        let url = format!(
            "{base}/{}/{}",
            fixture.collection.trim_start_matches('/'),
            object_name(fixture)
        );
        let response = client.get(url).bearer_auth(TOKEN).send().await.unwrap();
        let object: Value = response.json().await.unwrap();
        assert_eq!(object["metadata"]["labels"]["revision"], "two");
        if fixture.kind == "Secret" {
            assert!(object["data"].get("drift").is_none());
        }
    }
    assert_sealed(root.path());
    assert_eq!(engine.destroy().await.unwrap().records_removed, 8);
    // Kubernetes DELETE is asynchronous. Wait for namespace finalization too.
    let namespace_url = format!("{base}/api/v1/namespaces/{NS}");
    let mut gone = false;
    for _ in 0..60 {
        if client
            .get(&namespace_url)
            .bearer_auth(TOKEN)
            .send()
            .await
            .unwrap()
            .status()
            == 404
        {
            gone = true;
            break;
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    assert!(gone, "live namespace was not finalized after destroy");
    println!(
        "Part B: real k3s HTTPS/Bearer API: 8 resource types: plan/create/no-op/update/drift/error/autofix/destroy: PASS"
    );
}
