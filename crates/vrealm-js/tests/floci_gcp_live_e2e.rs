//! Live, non-skipping Floci-GCP qualification using the shipped TypeScript providers.
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};
use vrealm_core::{InMemoryTelemetrySink, PlanAction};
use vrealm_js::{EngineConfig, ExecutionMode, OnDrift, VrealmEngine};
use vrealm_state::AgeParty;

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

fn docker(args: &[&str]) -> Output {
    Command::new("docker")
        .args(args)
        .output()
        .expect("Docker is required for the live Floci-GCP test")
}

fn docker_ok(args: &[&str]) -> String {
    let output = docker(args);
    assert!(
        output.status.success(),
        "Docker command failed: {}",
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
    let response = client
        .request(method.parse().unwrap(), format!("{base}{path}"))
        .json(&body)
        .send()
        .await
        .unwrap();
    let status = response.status();
    let text = response.text().await.unwrap();
    assert!(
        status.is_success(),
        "Floci-GCP {method} {path}: {status}: {text}"
    );
    serde_json::from_str(&text).unwrap_or(Value::Null)
}

struct Case {
    name: &'static str,
    declaration: &'static str,
    path: &'static str,
    drift_method: &'static str,
    drift_body: Value,
    field: &'static str,
    expected: Value,
}

#[tokio::test]
async fn floci_gcp_live_full_lifecycle() {
    // Print the immutable digest rather than treating a mutable tag as identity.
    let pinned = "floci/floci-gcp:0.13.0";
    let pull = docker(&["pull", pinned]);
    let image = if pull.status.success() {
        pinned
    } else {
        eprintln!(
            "Pinned image pull failed: {}",
            String::from_utf8_lossy(&pull.stderr)
        );
        docker_ok(&["pull", "floci/floci-gcp:latest"]);
        "floci/floci-gcp:latest"
    };
    println!("image: {image}");
    let digest = docker_ok(&[
        "image",
        "inspect",
        image,
        "--format",
        "{{index .RepoDigests 0}}",
    ]);
    assert!(digest.starts_with("floci/floci-gcp@sha256:"));
    println!("digest: {digest}");
    let suffix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let fixture = Fixture {
        container: format!("vrealm-floci-gcp-{suffix}"),
        root: std::env::temp_dir().join(format!("vrealm-floci-gcp-{suffix}")),
    };
    docker_ok(&[
        "run",
        "-d",
        "--rm",
        "--name",
        &fixture.container,
        "-e",
        "FLOCI_GCP_PROJECTS_STRICT=true",
        "-p",
        "127.0.0.1::4588",
        &digest,
    ]);
    let binding = docker_ok(&["port", &fixture.container, "4588/tcp"]);
    let base = format!("http://{}", binding.trim());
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
        json!({"projectId":"live-test","name":"Live Fixture"}),
    )
    .await;
    println!(
        "QUIRK project GET auto-registers projects by default; strict project mode enabled with explicit fixture setup"
    );
    let v3 = client
        .get(format!("{base}/v3/projects/managed-live"))
        .send()
        .await
        .unwrap()
        .status();
    assert!(
        !v3.is_success(),
        "Review Floci-GCP v3 support and qualify it"
    );
    println!("QUIRK Resource Manager v3 GET: {v3}; qualifying explicit apiVersion=v1");
    // These routes exist in current upstream source, but not in the published
    // 0.13.0 image (also checked manually against latest/0.14.0). Fail if the
    // known limitation changes so the service must be fully qualified then.
    for (name, path, body, expected_status) in [
        (
            "tasksQueue",
            "/v2/projects/live-test/locations/us-central1/queues",
            json!({"name":"projects/live-test/locations/us-central1/queues/probe","rateLimits":{"maxDispatchesPerSecond":1}}),
            404,
        ),
        (
            "dnsZone",
            "/dns/v1/projects/live-test/managedZones",
            json!({"name":"probe","dnsName":"live.example.","description":"probe"}),
            400,
        ),
    ] {
        let response = client
            .post(format!("{base}{path}"))
            .json(&body)
            .send()
            .await
            .unwrap();
        assert_eq!(
            response.status(),
            expected_status,
            "Requalify {name}: published image behavior changed"
        );
        let text = response.text().await.unwrap();
        if name == "dnsZone" {
            assert!(
                text.contains("uploadId is required"),
                "Unexpected DNS routing failure"
            );
        }
        println!(
            "UNSUPPORTED {name}: POST {path} returns {expected_status}{}",
            if name == "dnsZone" {
                " (GCS XML upload catch-all)"
            } else {
                " (REST route absent; gRPC only)"
            }
        );
    }
    copy_tree(
        &PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../providers/gcp"),
        &fixture.root.join("providers/gcp"),
    );
    // Each adapter gets its own complete lifecycle, so failed service coverage cannot
    // hide behind a successful mutation to one other resource in a large topology.
    let cases = vec![
        Case {
            name: "kmsCryptoKey",
            declaration: r#"gcp.kmsKeyRing("test/parent", { ...local, name: "live-ring", location: "global", retainOnDelete: true });
gcp.kmsCryptoKey("test/main", { ...local, dependsOn: ["test/parent"], name: "live-key", keyRing: "live-ring", location: "global", retainOnDelete: true, labels: { revision: "one" } });"#,
            path: "/v1/projects/live-test/locations/global/keyRings/live-ring/cryptoKeys/live-key",
            drift_method: "PATCH",
            drift_body: json!({"labels":{"revision":"drift"}}),
            field: "labels",
            expected: json!({"revision":"two"}),
        },
        Case {
            name: "pubsubTopic",
            declaration: r#"gcp.pubsubTopic("test/main", { ...local, name: "live-topic", labels: { revision: "one" } });"#,
            path: "/v1/projects/live-test/topics/live-topic",
            drift_method: "PATCH",
            drift_body: json!({"topic":{"labels":{"revision":"drift"}}}),
            field: "labels",
            expected: json!({"revision":"two"}),
        },
        Case {
            name: "pubsubSubscription",
            declaration: r#"gcp.pubsubTopic("test/parent", { ...local, name: "subscription-topic" });
gcp.pubsubSubscription("test/main", { ...local, dependsOn: ["test/parent"], name: "live-subscription", topic: "subscription-topic", ackDeadlineSeconds: 20, labels: { revision: "one" } });"#,
            path: "/v1/projects/live-test/subscriptions/live-subscription",
            drift_method: "PATCH",
            drift_body: json!({"subscription":{"labels":{"revision":"drift"}}}),
            field: "labels",
            expected: json!({"revision":"two"}),
        },
        Case {
            name: "storageBucket",
            declaration: r#"gcp.storageBucket("test/main", { ...local, name: "live-bucket", labels: { revision: "one" } });"#,
            path: "/storage/v1/b/live-bucket",
            drift_method: "PATCH",
            drift_body: json!({"labels":{"revision":"drift","unmanaged":"rogue"}}),
            field: "labels",
            expected: json!({"revision":"two"}),
        },
        Case {
            name: "secret",
            declaration: r#"gcp.secret("test/main", { ...local, name: "live-secret-one" });"#,
            path: "/v1/projects/live-test/secrets/live-secret-one",
            drift_method: "DELETE",
            drift_body: Value::Null,
            field: "name",
            expected: json!("projects/live-test/secrets/live-secret-two"),
        },
        Case {
            name: "serviceAccount",
            declaration: r#"gcp.serviceAccount("test/main", { ...local, name: "live-account", displayName: "one" });"#,
            path: "/v1/projects/live-test/serviceAccounts/live-account@live-test.iam.gserviceaccount.com",
            drift_method: "PATCH",
            drift_body: json!({"serviceAccount":{"displayName":"drift"},"updateMask":"displayName"}),
            field: "displayName",
            expected: json!("two"),
        },
        Case {
            name: "bigQueryDataset",
            declaration: r#"gcp.bigQueryDataset("test/main", { ...local, name: "live_dataset", description: "one" });"#,
            path: "/bigquery/v2/projects/live-test/datasets/live_dataset",
            drift_method: "PATCH",
            drift_body: json!({"description":"drift"}),
            field: "description",
            expected: json!("two"),
        },
        Case {
            name: "bigQueryTable",
            declaration: r#"gcp.bigQueryDataset("test/parent", { ...local, name: "table_dataset" });
gcp.bigQueryTable("test/main", { ...local, dependsOn: ["test/parent"], dataset: "table_dataset", name: "live_table", description: "one", schema: { fields: [{name: "id", type: "STRING"}] } });"#,
            path: "/bigquery/v2/projects/live-test/datasets/table_dataset/tables/live_table",
            drift_method: "PATCH",
            drift_body: json!({"description":"drift"}),
            field: "description",
            expected: json!("two"),
        },
        Case {
            name: "schedulerJob",
            declaration: r#"gcp.schedulerJob("test/main", { ...local, name: "live-job", location: "us-central1", schedule: "0 0 1 1 *", description: "one", pubsubTarget: { topicName: "projects/live-test/topics/job-topic", data: "aGk=" } });"#,
            path: "/v1/projects/live-test/locations/us-central1/jobs/live-job",
            drift_method: "PATCH",
            drift_body: json!({"description":"drift"}),
            field: "description",
            expected: json!("two"),
        },
        Case {
            name: "project",
            declaration: r#"gcp.project("test/main", { ...local, name: "managed-live", apiVersion: "v1", displayName: "Live one", labels: { revision: "one" } });"#,
            path: "/v1/projects/managed-live",
            drift_method: "PUT",
            drift_body: json!({"name":"Live drift","labels":{"revision":"drift"}}),
            field: "labels",
            expected: json!({"revision":"two"}),
        },
    ];
    for case in cases {
        let root = fixture.root.join(case.name);
        fs::create_dir_all(&root).unwrap();
        let entry = fixture.root.join("entry.ts");
        let source = format!(
            "import {{ gcp, flociConfig }} from './providers/gcp/mod.ts';\nconst local = flociConfig('live-test', '{base}');\n{}",
            case.declaration
        );
        fs::write(&entry, &source).unwrap();
        let mut engine = VrealmEngine::new(EngineConfig {
            project: case.name.to_owned(),
            stage: "live".to_owned(),
            state_root: root,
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
                .all(|s| matches!(s.action, PlanAction::Create)),
            "{}: {plan:?}",
            case.name
        );
        if case.name == "project" {
            let listed = wire(
                &client,
                &base,
                "GET",
                "/v1/projects?filter=id%3Amanaged-live",
                Value::Null,
            )
            .await;
            assert_eq!(
                listed["projects"],
                json!([]),
                "plan must not create project"
            );
        } else {
            assert_eq!(
                client
                    .get(format!("{base}{}", case.path))
                    .send()
                    .await
                    .unwrap()
                    .status(),
                404,
                "plan must not create {}",
                case.name
            );
        }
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
        let changed = source
            .replace("\"one\"", "\"two\"")
            .replace("live-secret-one", "live-secret-two")
            .replace("Live one", "Live two");
        fs::write(&entry, changed).unwrap();
        engine.load(&entry).await.unwrap();
        let plan = engine
            .plan(ExecutionMode::Strict, OnDrift::Autofix)
            .await
            .unwrap();
        assert!(
            plan.actions.iter().any(|s| if case.name == "secret" {
                matches!(s.action, PlanAction::Replace { .. })
            } else {
                matches!(s.action, PlanAction::Update { .. })
            }),
            "{} update: {plan:?}",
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
        let remote_path = case.path.replace("live-secret-one", "live-secret-two");
        if case.name == "secret" {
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
        let remote = wire(&client, &base, "GET", &remote_path, Value::Null).await;
        let actual = &remote[case.field];
        assert_eq!(actual, &case.expected, "{} updated remote", case.name);
        let drift_path = format!("{}?updateMask={}", remote_path, case.field);
        wire(
            &client,
            &base,
            case.drift_method,
            &drift_path,
            case.drift_body,
        )
        .await;
        let drift = engine.drift().await.unwrap();
        assert!(drift.has_drift(), "{} drift missing: {drift:?}", case.name);
        assert_eq!(
            engine
                .apply(ExecutionMode::Strict, OnDrift::Autofix)
                .await
                .unwrap()
                .applied
                .len(),
            1,
            "{} autofix",
            case.name
        );
        let remote = wire(&client, &base, "GET", &remote_path, Value::Null).await;
        let actual = &remote[case.field];
        assert_eq!(actual, &case.expected, "{} autofixed remote", case.name);
        assert!(
            engine
                .apply(ExecutionMode::Strict, OnDrift::Autofix)
                .await
                .unwrap()
                .applied
                .is_empty()
        );
        // Missing remote objects also arrive at update hooks as drift. Qualify
        // recovery for every deletable adapter, not just Secret Manager.
        if case.name != "kmsCryptoKey" && case.name != "project" && case.name != "secret" {
            wire(&client, &base, "DELETE", &remote_path, Value::Null).await;
            assert!(engine.drift().await.unwrap().has_drift());
            assert_eq!(
                engine
                    .apply(ExecutionMode::Strict, OnDrift::Autofix)
                    .await
                    .unwrap()
                    .applied
                    .len(),
                1,
                "{} missing-object recovery",
                case.name
            );
            assert_eq!(
                wire(&client, &base, "GET", &remote_path, Value::Null).await[case.field],
                case.expected,
                "{} recreated remote",
                case.name
            );
        }
        assert_eq!(engine.destroy().await.unwrap().records_removed, count);
        if case.name == "kmsCryptoKey" {
            assert_eq!(
                wire(&client, &base, "GET", case.path, Value::Null).await["labels"],
                case.expected
            );
            assert!(
                wire(
                    &client,
                    &base,
                    "GET",
                    "/v1/projects/live-test/locations/global/keyRings/live-ring",
                    Value::Null
                )
                .await["name"]
                    .is_string()
            );
            println!(
                "PASS kmsKeyRing: plan/create/no-op/read/destroy-retain (no update or DELETE API)"
            );
            println!("PASS kmsCryptoKey: plan/create/no-op/update/drift/autofix/destroy-retain");
            continue;
        } else if case.name == "project" {
            assert_eq!(
                wire(&client, &base, "GET", case.path, Value::Null).await["lifecycleState"],
                "DELETE_REQUESTED"
            );
        } else {
            assert_eq!(
                client
                    .get(format!("{base}{remote_path}"))
                    .send()
                    .await
                    .unwrap()
                    .status(),
                404,
                "{} teardown",
                case.name
            );
        }
        if case.name == "secret" {
            println!(
                "QUIRK Secret Manager ignores labels in 0.13.0 and latest; qualified metadata existence via rename/replacement and out-of-band deletion"
            );
        }
        println!(
            "PASS {}: plan/create/no-op/update/drift/autofix/destroy",
            case.name
        );
    }
    // Mutation of this guard (accepting the discarded labels) must fail live:
    // the emulator returns success while omitting the requested metadata.
    let entry = fixture.root.join("entry.ts");
    fs::write(
        &entry,
        format!(
            r#"import {{ gcp, flociConfig }} from "./providers/gcp/mod.ts";
gcp.secret("test/unsupported-labels", {{ ...flociConfig("live-test", "{base}"), name: "discarded-labels", labels: {{ revision: "one" }} }});"#
        ),
    )
    .unwrap();
    let mut engine = VrealmEngine::new(EngineConfig {
        project: "secret-label-guard".to_owned(),
        stage: "live".to_owned(),
        state_root: fixture.root.join("label-guard"),
        age_party: AgeParty::generate().unwrap(),
        telemetry_sink: Arc::new(InMemoryTelemetrySink::new(256)),
    })
    .unwrap();
    engine.load(&entry).await.unwrap();
    let error = engine
        .apply(ExecutionMode::Strict, OnDrift::Autofix)
        .await
        .expect_err("discarded labels must not be reported as success");
    assert!(
        error
            .to_string()
            .contains("did not persist requested labels")
    );
    wire(
        &client,
        &base,
        "DELETE",
        "/v1/projects/live-test/secrets/discarded-labels",
        Value::Null,
    )
    .await;
    println!("PASS secret: rejects successful HTTP response that discarded requested labels");
}
