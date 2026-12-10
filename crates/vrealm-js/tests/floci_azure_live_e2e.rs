//! Real Floci-AZ REST qualification; Docker is required (no mock/skip fallback).
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use vrealm_core::{InMemoryTelemetrySink, PlanAction};
use vrealm_js::{EngineConfig, ExecutionMode, OnDrift, VrealmEngine};
use vrealm_state::AgeParty;

struct Cleanup {
    container: String,
    root: PathBuf,
}

impl Drop for Cleanup {
    fn drop(&mut self) {
        let _ = Command::new("docker")
            .args(["rm", "-f", &self.container])
            .output();
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn docker(args: &[&str]) -> String {
    let output = Command::new("docker").args(args).output().expect("Docker");
    assert!(
        output.status.success(),
        "Docker failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

fn copy_dir(source: &Path, target: &Path) {
    fs::create_dir_all(target).unwrap();
    for entry in fs::read_dir(source).unwrap() {
        let entry = entry.unwrap();
        let destination = target.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &destination);
        } else {
            fs::copy(entry.path(), destination).unwrap();
        }
    }
}

const SOURCE: &str = r#"
import { realm } from "vael:realm";
import { azure } from "./providers/azure/mod.ts";
const conn = { accountName: "devstoreaccount1", endpointUrl: "__ENDPOINT__", token: realm.secret("__TOKEN__") };
const arm = { ...conn, subscriptionId: "00000000-0000-0000-0000-000000000001", location: "eastus" };
azure.blobContainer("az/blob", { ...conn, name: "assets" });
azure.storageQueue("az/queue", { ...conn, name: "jobs" });
azure.keyVaultSecret("az/secret", { ...conn, name: "demo", value: realm.secret("fixture-value"), contentType: "revision-one" });
azure.table("az/table", { ...conn, name: "People" });
azure.appConfigKeyValue("az/config", { ...conn, key: "setting", value: "revision-one", contentType: "text/plain", label: "dev" });
azure.resourceGroup("az/group", { ...arm, name: "demo", tags: { revision: "revision-one" } });
azure.virtualNetwork("az/network", { ...arm, dependsOn: ["az/group"], resourceGroup: "demo", name: "network", addressPrefixes: ["10.0.0.0/16"], tags: { revision: "revision-one" } });
azure.cosmosDatabase("az/cosmos", { ...conn, name: "database" });
azure.containerRegistry("az/registry", { ...arm, dependsOn: ["az/group"], resourceGroup: "demo", name: "registry", tags: { revision: "revision-one" } });
"#;

#[tokio::test]
async fn floci_azure_live_full_lifecycle() {
    let suffix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let cleanup = Cleanup {
        container: format!("vrealm-azure-{suffix}"),
        root: PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../.vrealm")
            .join(format!("floci-azure-{suffix}")),
    };
    let image = "floci/floci-az:0.17.0";
    docker(&["pull", image]);
    println!(
        "image: {}",
        docker(&[
            "image",
            "inspect",
            image,
            "--format",
            "{{index .RepoDigests 0}}"
        ])
    );
    docker(&[
        "run",
        "-d",
        "--rm",
        "--name",
        &cleanup.container,
        "-p",
        "127.0.0.1::4577",
        "-e",
        "FLOCI_AZ_SERVICES_ACR_MOCKED=true",
        image,
    ]);
    let binding = docker(&["port", &cleanup.container, "4577/tcp"]);
    let endpoint = format!("http://{binding}");
    // Key Vault requires a Bearer header, but accepts any emulator-only value.
    let fixture_auth = format!("emulator-{suffix}");
    let mut headers = reqwest::header::HeaderMap::new();
    headers.insert(
        reqwest::header::AUTHORIZATION,
        format!("Bearer {fixture_auth}").parse().unwrap(),
    );
    let client = reqwest::Client::builder()
        .default_headers(headers)
        .timeout(Duration::from_secs(5))
        .build()
        .unwrap();
    let mut ready = false;
    for _ in 0..120 {
        if let Ok(response) = client.get(format!("{endpoint}/")).send().await
            && response.status().is_success()
        {
            ready = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    assert!(ready, "Floci-AZ readiness timed out");
    let providers = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../providers/azure");
    copy_dir(&providers, &cleanup.root.join("providers/azure"));
    let entry = cleanup.root.join("vrealm.ts");
    let source = SOURCE
        .replace("__ENDPOINT__", &endpoint)
        .replace("__TOKEN__", &fixture_auth);
    fs::write(&entry, &source).unwrap();
    let mut engine = VrealmEngine::new(EngineConfig {
        project: "azure".into(),
        stage: "live".into(),
        state_root: cleanup.root.clone(),
        age_party: AgeParty::generate().unwrap(),
        telemetry_sink: Arc::new(InMemoryTelemetrySink::new(256)),
    })
    .unwrap();
    engine.load(&entry).await.unwrap();
    let plan = engine
        .plan(ExecutionMode::Strict, OnDrift::Autofix)
        .await
        .unwrap();
    assert_eq!(plan.actions.len(), 9);
    assert!(
        plan.actions
            .iter()
            .all(|a| matches!(a.action, PlanAction::Create))
    );
    println!("setup -> plan: 9 Create");
    let report = engine
        .apply(ExecutionMode::Strict, OnDrift::Autofix)
        .await
        .unwrap();
    assert_eq!(report.applied.len(), 9, "{report:?}");
    println!("apply create: 9");
    assert!(
        engine
            .apply(ExecutionMode::Strict, OnDrift::Autofix)
            .await
            .unwrap()
            .applied
            .is_empty()
    );
    println!("re-apply: 0 (no-op)");

    fs::write(&entry, source.replace("revision-one", "revision-two")).unwrap();
    engine.load(&entry).await.unwrap();
    let report = engine
        .apply(ExecutionMode::Strict, OnDrift::Autofix)
        .await
        .unwrap();
    assert_eq!(report.applied.len(), 5);
    println!(
        "update: 5 (keyVaultSecret, appConfigKeyValue, resourceGroup, virtualNetwork, containerRegistry)"
    );
    assert!(
        engine
            .apply(ExecutionMode::Strict, OnDrift::Autofix)
            .await
            .unwrap()
            .applied
            .is_empty()
    );

    // Drift every existence-only resource, including Cosmos. Secret drift uses
    // contentType, never a read/compare of the plaintext secret value.
    for path in [
        "/devstoreaccount1/assets?restype=container",
        "/devstoreaccount1-queue/jobs",
        "/devstoreaccount1-table/Tables('People')",
        "/devstoreaccount1-cosmos/dbs/database",
    ] {
        let r = client
            .delete(format!("{endpoint}{path}"))
            .send()
            .await
            .unwrap();
        assert!(
            r.status().is_success(),
            "out-of-band delete: {}",
            r.status()
        );
    }
    let sub = "/subscriptions/00000000-0000-0000-0000-000000000001";
    for (path, body) in [
        (
            "/devstoreaccount1-keyvault/secrets/demo?api-version=7.4".to_owned(),
            serde_json::json!({"value": "fixture-value", "contentType": "drift"}),
        ),
        (
            "/devstoreaccount1-appconfig/kv/setting?api-version=2023-11-01&label=dev".to_owned(),
            serde_json::json!({"value": "drift", "content_type": "text/plain"}),
        ),
        (
            format!("{sub}/resourcegroups/demo?api-version=2021-04-01"),
            serde_json::json!({"location": "eastus", "tags": {"revision": "drift"}}),
        ),
        (
            format!(
                "{sub}/resourceGroups/demo/providers/Microsoft.Network/virtualNetworks/network?api-version=2023-05-01"
            ),
            serde_json::json!({"location": "eastus", "tags": {"revision": "drift"}, "properties": {"addressSpace": {"addressPrefixes": ["10.1.0.0/16"]}}}),
        ),
        (
            format!(
                "{sub}/resourceGroups/demo/providers/Microsoft.ContainerRegistry/registries/registry?api-version=2023-07-01"
            ),
            serde_json::json!({"location": "eastus", "tags": {"revision": "drift"}, "sku": {"name": "Basic"}, "properties": {"adminUserEnabled": false}}),
        ),
    ] {
        let r = client
            .put(format!("{endpoint}{path}"))
            .json(&body)
            .send()
            .await
            .unwrap();
        assert!(
            r.status().is_success(),
            "out-of-band update: {}",
            r.status()
        );
    }
    let drift = engine.drift().await.unwrap();
    assert!(drift.has_drift());
    let report = engine
        .apply(ExecutionMode::Strict, OnDrift::Autofix)
        .await
        .unwrap();
    assert_eq!(report.applied.len(), 9, "{report:?}; drift: {drift:?}");
    assert!(!engine.drift().await.unwrap().has_drift());
    assert!(
        engine
            .apply(ExecutionMode::Strict, OnDrift::Autofix)
            .await
            .unwrap()
            .applied
            .is_empty()
    );
    println!("out-of-band drift + autofix: 9; post-fix drift: none; re-apply: 0");

    // Labels are identity: moving a label must remove the previous pair.
    let changed = source
        .replace("revision-one", "revision-two")
        .replace("label: \"dev\"", "label: \"prod\"");
    fs::write(&entry, changed).unwrap();
    engine.load(&entry).await.unwrap();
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
        client
            .get(format!(
                "{endpoint}/devstoreaccount1-appconfig/kv/setting?label=dev&api-version=2023-11-01"
            ))
            .send()
            .await
            .unwrap()
            .status(),
        404
    );
    println!("label change: 1 replacement; old label: 404");
    assert_eq!(engine.destroy().await.unwrap().records_removed, 9);
    for path in [
        "/devstoreaccount1-queue/jobs?comp=metadata",
        "/devstoreaccount1-keyvault/secrets/demo/?api-version=7.4",
        "/devstoreaccount1-cosmos/dbs/database",
        "/devstoreaccount1-appconfig/kv/setting?label=prod&api-version=2023-11-01",
    ] {
        assert_eq!(
            client
                .get(format!("{endpoint}{path}"))
                .send()
                .await
                .unwrap()
                .status(),
            404
        );
    }
    assert_eq!(
        client
            .head(format!(
                "{endpoint}/devstoreaccount1/assets?restype=container"
            ))
            .send()
            .await
            .unwrap()
            .status(),
        404
    );
    for path in [
        "/resourcegroups/demo?api-version=2021-04-01",
        "/resourceGroups/demo/providers/Microsoft.Network/virtualNetworks/network?api-version=2023-05-01",
        "/resourceGroups/demo/providers/Microsoft.ContainerRegistry/registries/registry?api-version=2023-07-01",
    ] {
        assert_eq!(
            client
                .get(format!("{endpoint}{sub}{path}"))
                .send()
                .await
                .unwrap()
                .status(),
            404
        );
    }
    let tables: serde_json::Value = client
        .get(format!("{endpoint}/devstoreaccount1-table/Tables"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(tables["value"], serde_json::json!([]));
    println!("destroy: 9; 8 remote reads: 404; Table collection: empty");
    println!(
        "PASS: blobContainer storageQueue keyVaultSecret table appConfigKeyValue resourceGroup virtualNetwork cosmosDatabase containerRegistry"
    );
}
