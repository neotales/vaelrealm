//! Wave 2 live qualification. The baseline module also qualifies all wave 1 resources.
#[path = "floci_gcp_live_e2e.rs"]
mod baseline;

use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use vrealm_core::{InMemoryTelemetrySink, PlanAction};
use vrealm_js::{EngineConfig, ExecutionMode, OnDrift, VrealmEngine};
use vrealm_state::{AgeParty, LocalFsBackend, StateBackend};

struct Fixture {
    container: String,
    root: PathBuf,
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = Command::new("docker")
            .args(["rm", "-f", &self.container])
            .output();
        let _ = fs::remove_dir_all(&self.root);
    }
}
fn docker(args: &[&str]) -> String {
    let output = Command::new("docker")
        .args(args)
        .output()
        .expect("Docker required");
    assert!(
        output.status.success(),
        "Docker failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}
fn copy_tree(source: &Path, destination: &Path) {
    fs::create_dir_all(destination).unwrap();
    for entry in fs::read_dir(source).unwrap() {
        let entry = entry.unwrap();
        let target = destination.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).unwrap();
        }
    }
}
async fn wire(
    client: &reqwest::Client,
    base: &str,
    method: &str,
    path: &str,
    body: Value,
) -> Value {
    let r = client
        .request(method.parse().unwrap(), format!("{base}{path}"))
        .json(&body)
        .send()
        .await
        .unwrap();
    let status = r.status();
    let text = r.text().await.unwrap();
    assert!(status.is_success(), "REST {method} {path}: {status}");
    serde_json::from_str(&text).unwrap_or(Value::Null)
}
struct Case {
    name: &'static str,
    declaration: &'static str,
    path: &'static str,
    field: &'static str,
    expected: Value,
    drift_method: &'static str,
    drift_body: Value,
}
#[tokio::test]
async fn floci_gcp_w2_live_full_lifecycle() {
    docker(&["pull", "floci/floci-gcp:latest"]);
    let digest = docker(&[
        "image",
        "inspect",
        "floci/floci-gcp:latest",
        "--format",
        "{{index .RepoDigests 0}}",
    ]);
    let version = docker(&[
        "image",
        "inspect",
        "floci/floci-gcp:latest",
        "--format",
        "{{index .Config.Labels \"org.opencontainers.image.version\"}}",
    ]);
    println!("w2 image: floci/floci-gcp:latest ({version}); digest: {digest}");
    let suffix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let fixture = Fixture {
        container: format!("vrealm-floci-gcp-w2-{suffix}"),
        root: std::env::temp_dir().join(format!("vrealm-floci-gcp-w2-{suffix}")),
    };
    fs::create_dir_all(&fixture.root).unwrap();
    docker(&[
        "run",
        "-d",
        "--rm",
        "--name",
        &fixture.container,
        "-e",
        "FLOCI_GCP_PROJECTS_STRICT=true",
        "-e",
        "FLOCI_GCP_SERVICES_GKE_MOCK=true",
        "-e",
        "FLOCI_GCP_SERVICES_CLOUDRUN_MOCK=true",
        "-p",
        "127.0.0.1::4588",
        &digest,
    ]);
    let base = format!(
        "http://{}",
        docker(&["port", &fixture.container, "4588/tcp"])
    );
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(5))
        .build()
        .unwrap();
    let mut ready = false;
    for _ in 0..120 {
        if client.get(format!("{base}/")).send().await.is_ok() {
            ready = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    assert!(ready, "Floci-GCP did not listen");
    wire(
        &client,
        &base,
        "POST",
        "/v1/projects",
        json!({"projectId":"live-test","name":"Live"}),
    )
    .await;
    println!(
        "QUIRK Cloud Run/GKE use native emulator mock mode: metadata lifecycle only, no workload execution or nested Docker"
    );
    copy_tree(
        &PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../providers/gcp"),
        &fixture.root.join("providers/gcp"),
    );
    let cases = vec![
        Case {
            name: "dnsZone",
            declaration: r#"gcp.dnsZone("test/main", { ...local, name: "live-zone", dnsName: "live.example.", description: "one" });"#,
            path: "/dns/v1/projects/live-test/managedZones/live-zone",
            field: "description",
            expected: json!("two"),
            drift_method: "PATCH",
            drift_body: json!({"description":"drift"}),
        },
        Case {
            name: "dnsRecordSet",
            declaration: r#"gcp.dnsZone("test/parent", { ...local, name: "record-zone", dnsName: "live.example.", description: "records" });
gcp.dnsRecordSet("test/main", { ...local, dependsOn: ["test/parent"], managedZone: "record-zone", name: "www.live.example.", type: "A", ttl: 60, rrdatas: ["192.0.2.1"] });"#,
            path: "/dns/v1/projects/live-test/managedZones/record-zone/rrsets/www.live.example./A",
            field: "ttl",
            expected: json!(120),
            drift_method: "PATCH",
            drift_body: json!({"name":"www.live.example.","type":"A","ttl":30,"rrdatas":["192.0.2.3"]}),
        },
        Case {
            name: "iamRole",
            declaration: r#"gcp.iamRole("test/main", { ...local, name: "liveRole", title: "one", includedPermissions: ["storage.buckets.get"] });"#,
            path: "/v1/projects/live-test/roles/liveRole",
            field: "title",
            expected: json!("two"),
            drift_method: "PATCH",
            drift_body: json!({"title":"drift"}),
        },
        Case {
            name: "cloudRunService",
            declaration: r#"gcp.cloudRunService("test/main", { ...local, name: "live-run", location: "us-central1", description: "one", template: { containers: [{ image: "example.invalid/demo:v1" }] } });"#,
            path: "/v2/projects/live-test/locations/us-central1/services/live-run",
            field: "description",
            expected: json!("two"),
            drift_method: "PATCH",
            drift_body: json!({"description":"drift"}),
        },
        Case {
            name: "cloudFunction",
            declaration: r#"gcp.cloudFunction("test/main", { ...local, name: "live-function", location: "us-central1", description: "one", buildConfig: { runtime: "nodejs22", entryPoint: "hello", source: { storageSource: { bucket: "source", object: "src.zip" } } } });"#,
            path: "/v2/projects/live-test/locations/us-central1/functions/live-function",
            field: "description",
            expected: json!("two"),
            drift_method: "PATCH",
            drift_body: json!({"description":"drift"}),
        },
        Case {
            name: "gkeCluster",
            declaration: r#"gcp.gkeCluster("test/main", { ...local, name: "live-cluster", location: "us-central1", initialNodeCount: 1, resourceLabels: { revision: "one" } });"#,
            path: "/container/v1/projects/live-test/locations/us-central1/clusters/live-cluster",
            field: "resourceLabels",
            expected: json!({"revision":"two"}),
            drift_method: "POST",
            drift_body: json!({"resourceLabels":{"revision":"drift"}}),
        },
    ];
    for case in cases {
        let entry = fixture.root.join("entry.ts");
        let source = format!(
            "import {{gcp, flociConfig}} from './providers/gcp/mod.ts';\nconst local=flociConfig('live-test','{base}');\n{}",
            case.declaration
        );
        fs::write(&entry, &source).unwrap();
        let mut engine = VrealmEngine::new(EngineConfig {
            project: case.name.to_owned(),
            stage: "live".to_owned(),
            state_root: fixture.root.join(case.name),
            age_party: AgeParty::generate().unwrap(),
            telemetry_sink: Arc::new(InMemoryTelemetrySink::new(256)),
        })
        .unwrap();
        let count = engine.load(&entry).await.unwrap().resources.len();
        let plan = engine
            .plan(ExecutionMode::Strict, OnDrift::Autofix)
            .await
            .unwrap();
        assert_eq!(plan.actions.len(), count);
        assert!(
            plan.actions
                .iter()
                .all(|step| matches!(step.action, PlanAction::Create))
        );
        assert_eq!(
            client
                .get(format!("{base}{}", case.path))
                .send()
                .await
                .unwrap()
                .status(),
            404
        );
        assert_eq!(
            engine
                .apply(ExecutionMode::Strict, OnDrift::Autofix)
                .await
                .unwrap()
                .applied
                .len(),
            count
        );
        assert!(
            engine
                .apply(ExecutionMode::Strict, OnDrift::Autofix)
                .await
                .unwrap()
                .applied
                .is_empty(),
            "{} reapply",
            case.name
        );
        fs::write(
            &entry,
            source
                .replace("\"one\"", "\"two\"")
                .replace("ttl: 60", "ttl: 120")
                .replace("192.0.2.1", "192.0.2.2"),
        )
        .unwrap();
        engine.load(&entry).await.unwrap();
        assert!(
            engine
                .plan(ExecutionMode::Strict, OnDrift::Autofix)
                .await
                .unwrap()
                .actions
                .iter()
                .any(|s| matches!(s.action, PlanAction::Update { .. }))
        );
        assert_eq!(
            engine
                .apply(ExecutionMode::Strict, OnDrift::Autofix)
                .await
                .unwrap()
                .applied
                .len(),
            1
        );
        assert_eq!(
            wire(&client, &base, "GET", case.path, Value::Null).await[case.field],
            case.expected
        );
        let drift_path = if case.name == "gkeCluster" {
            format!("{}:setResourceLabels", case.path)
        } else {
            let mask = if case.name == "dnsRecordSet" {
                "ttl,rrdatas"
            } else {
                case.field
            };
            format!("{}?updateMask={mask}", case.path)
        };
        let mut drift_body = case.drift_body;
        if case.name == "gkeCluster" {
            drift_body["labelFingerprint"] = wire(&client, &base, "GET", case.path, Value::Null)
                .await["labelFingerprint"]
                .clone();
        }
        wire(&client, &base, case.drift_method, &drift_path, drift_body).await;
        assert!(
            engine.drift().await.unwrap().has_drift(),
            "{} drift missing",
            case.name
        );
        assert_eq!(
            engine
                .apply(ExecutionMode::Strict, OnDrift::Autofix)
                .await
                .unwrap()
                .applied
                .len(),
            1
        );
        assert_eq!(
            wire(&client, &base, "GET", case.path, Value::Null).await[case.field],
            case.expected
        );
        if case.name == "dnsRecordSet" {
            assert_eq!(
                wire(&client, &base, "GET", case.path, Value::Null).await["rrdatas"],
                json!(["192.0.2.2"])
            );
        }
        assert!(
            engine
                .apply(ExecutionMode::Strict, OnDrift::Autofix)
                .await
                .unwrap()
                .applied
                .is_empty()
        );
        if case.name != "iamRole" {
            wire(&client, &base, "DELETE", case.path, Value::Null).await;
            assert!(engine.drift().await.unwrap().has_drift());
            assert_eq!(
                engine
                    .apply(ExecutionMode::Strict, OnDrift::Autofix)
                    .await
                    .unwrap()
                    .applied
                    .len(),
                1
            );
            assert_eq!(
                wire(&client, &base, "GET", case.path, Value::Null).await[case.field],
                case.expected
            );
        }
        assert_eq!(engine.destroy().await.unwrap().records_removed, count);
        if case.name == "dnsRecordSet" {
            assert_eq!(
                client
                    .get(format!(
                        "{base}/dns/v1/projects/live-test/managedZones/record-zone"
                    ))
                    .send()
                    .await
                    .unwrap()
                    .status(),
                404,
                "destroy must delete the record before its parent zone"
            );
        }
        if case.name == "iamRole" {
            assert_eq!(
                wire(&client, &base, "GET", case.path, Value::Null).await["deleted"],
                true
            );
            println!(
                "QUIRK IAM roles use soft deletion; deleted IDs cannot immediately be recreated"
            );
        } else {
            assert_eq!(
                client
                    .get(format!("{base}{}", case.path))
                    .send()
                    .await
                    .unwrap()
                    .status(),
                404
            );
        }
        println!(
            "PASS {}: plan/create/no-op/update/drift/autofix/destroy",
            case.name
        );
    }
    // Keys have server-generated identities and no update API. Rotate by changing
    // the local name, then use out-of-band deletion to qualify autofix.
    wire(
        &client,
        &base,
        "POST",
        "/v1/projects/live-test/serviceAccounts",
        json!({"accountId":"key-account"}),
    )
    .await;
    let entry = fixture.root.join("entry.ts");
    let source = format!(
        r#"import {{gcp,flociConfig}} from "./providers/gcp/mod.ts";
gcp.serviceAccountKey("test/main",{{...flociConfig("live-test","{base}"),name:"one",serviceAccount:"key-account@live-test.iam.gserviceaccount.com"}});"#
    );
    fs::write(&entry, &source).unwrap();
    let mut engine = VrealmEngine::new(EngineConfig {
        project: "serviceAccountKey".to_owned(),
        stage: "live".to_owned(),
        state_root: fixture.root.join("keys"),
        age_party: AgeParty::generate().unwrap(),
        telemetry_sink: Arc::new(InMemoryTelemetrySink::new(256)),
    })
    .unwrap();
    engine.load(&entry).await.unwrap();
    assert!(matches!(
        engine
            .plan(ExecutionMode::Strict, OnDrift::Autofix)
            .await
            .unwrap()
            .actions[0]
            .action,
        PlanAction::Create
    ));
    let keys_path =
        "/v1/projects/live-test/serviceAccounts/key-account@live-test.iam.gserviceaccount.com/keys";
    assert_eq!(
        wire(&client, &base, "GET", keys_path, Value::Null).await["keys"],
        json!([])
    );
    assert_eq!(
        engine
            .apply(ExecutionMode::Strict, OnDrift::Autofix)
            .await
            .unwrap()
            .applied
            .len(),
        1
    );
    assert!(
        engine
            .apply(ExecutionMode::Strict, OnDrift::Autofix)
            .await
            .unwrap()
            .applied
            .is_empty()
    );
    let first = wire(&client, &base, "GET", keys_path, Value::Null).await["keys"][0]["name"]
        .as_str()
        .unwrap()
        .to_owned();
    let backend = LocalFsBackend::new(fixture.root.join("keys"));
    let record = backend
        .read_resource("serviceAccountKey", "live", "test/main")
        .unwrap()
        .unwrap();
    assert_eq!(
        record["outputs"],
        json!({"name":first}),
        "key outputs must be an identity-only allowlist"
    );
    fs::write(&entry, source.replace("name:\"one\"", "name:\"two\"")).unwrap();
    engine.load(&entry).await.unwrap();
    assert!(matches!(
        engine
            .plan(ExecutionMode::Strict, OnDrift::Autofix)
            .await
            .unwrap()
            .actions[0]
            .action,
        PlanAction::Replace { .. }
    ));
    assert_eq!(
        engine
            .apply(ExecutionMode::Strict, OnDrift::Autofix)
            .await
            .unwrap()
            .applied
            .len(),
        1
    );
    let listed = wire(&client, &base, "GET", keys_path, Value::Null).await;
    assert_eq!(listed["keys"].as_array().unwrap().len(), 1);
    let second = listed["keys"][0]["name"].as_str().unwrap();
    assert_ne!(first, second);
    assert_eq!(
        client
            .get(format!("{base}/v1/{first}"))
            .send()
            .await
            .unwrap()
            .status(),
        404
    );
    wire(
        &client,
        &base,
        "DELETE",
        &format!("/v1/{second}"),
        Value::Null,
    )
    .await;
    assert!(engine.drift().await.unwrap().has_drift());
    assert_eq!(
        engine
            .apply(ExecutionMode::Strict, OnDrift::Autofix)
            .await
            .unwrap()
            .applied
            .len(),
        1
    );
    assert!(
        engine
            .apply(ExecutionMode::Strict, OnDrift::Autofix)
            .await
            .unwrap()
            .applied
            .is_empty()
    );
    let record = backend
        .read_resource("serviceAccountKey", "live", "test/main")
        .unwrap()
        .unwrap();
    assert_eq!(
        record["outputs"]
            .as_object()
            .unwrap()
            .keys()
            .collect::<Vec<_>>(),
        vec!["name"]
    );
    assert_eq!(engine.destroy().await.unwrap().records_removed, 1);
    assert_eq!(
        wire(&client, &base, "GET", keys_path, Value::Null).await["keys"],
        json!([])
    );
    wire(
        &client,
        &base,
        "DELETE",
        "/v1/projects/live-test/serviceAccounts/key-account@live-test.iam.gserviceaccount.com",
        Value::Null,
    )
    .await;
    println!(
        "PASS serviceAccountKey: plan/create/no-op/rotate/drift/autofix/destroy (identity-only outputs)"
    );
}
