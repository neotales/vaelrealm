//! Wave-two ARM qualification against a real, scoped Floci-AZ container.
//! No mocks, ignored tests, credential discovery, or missing-Docker skip path.
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use vrealm_core::{InMemoryTelemetrySink, PlanAction};
use vrealm_js::{EngineConfig, ExecutionMode, OnDrift, VrealmEngine};
use vrealm_state::AgeParty;

// latest was inspected as 0.18.0. Pin that exact digest instead of a moving tag.
// A separate 0.17.0 probe also confirmed identity PUT and custom-role PUT 501.
const IMAGE: &str =
    "floci/floci-az@sha256:2fd1b14fb921e5039c81cb4faa1ae6d8c2cb4610c32ac1defc5f3cee8a394cfe";
const SUB: &str = "/subscriptions/00000000-0000-0000-0000-000000000001";
const ROLE: &str = "acdd72a7-3385-48ef-bd42-f606fba81ae7"; // Azure's built-in Reader
const CUSTOM: &str = "00000000-0000-0000-0000-000000000003";
const ASSIGNMENT: &str = "00000000-0000-0000-0000-000000000004";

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
const sub = "00000000-0000-0000-0000-000000000001";
const conn = { accountName: "devstoreaccount1", endpointUrl: "__ENDPOINT__", subscriptionId: sub };
const arm = { ...conn, resourceGroup: "w2", location: "eastus", tags: { revision: "revision-one" }, dependsOn: ["w2/group"] };
azure.resourceGroup("w2/group", { ...conn, name: "w2", location: "eastus", tags: { revision: "revision-one" } });
const identity = azure.userAssignedIdentity("w2/identity", { ...arm, name: "identity" });
azure.roleAssignment("w2/assignment", { ...conn, name: "00000000-0000-0000-0000-000000000004",
  properties: { principalId: identity.output("principalId"), principalType: "ServicePrincipal",
    roleDefinitionId: `/subscriptions/${sub}/providers/Microsoft.Authorization/roleDefinitions/acdd72a7-3385-48ef-bd42-f606fba81ae7`,
    description: "revision-one" } });
azure.virtualMachine("w2/vm", { ...arm, name: "vm",
  properties: {
    hardwareProfile: { vmSize: "Standard_B1s" },
    storageProfile: { imageReference: { publisher: "Canonical", offer: "0001-com-ubuntu-server-jammy", sku: "22_04-lts", version: "latest" },
      osDisk: { createOption: "FromImage" } },
    osProfile: { adminUsername: "azureuser", computerName: "vm" },
    networkProfile: { networkInterfaces: [] }
  } });
const environment = azure.containerAppEnvironment("w2/environment", { ...arm, name: "environment", properties: { zoneRedundant: false } });
azure.containerApp("w2/app", { ...arm, name: "app", properties: {
  environmentId: environment.output("id"), configuration: { activeRevisionsMode: "Single" },
  template: { containers: [{ name: "web", image: "nginx:alpine" }], scale: { minReplicas: 0, maxReplicas: 1 } }
} });
azure.aksCluster("w2/aks", { ...arm, name: "aks", properties: {
  dnsPrefix: "w2-aks", kubernetesVersion: "1.29", enableRBAC: true,
  agentPoolProfiles: [{ name: "system", count: 1, vmSize: "Standard_DS2_v2", osType: "Linux", mode: "System" }]
} });
azure.dnsZone("w2/zone", { ...arm, name: "example.test", location: "global" });
azure.dnsRecordSet("w2/record", { ...conn, resourceGroup: "w2", zoneName: "example.test", name: "www",
  recordType: "A", dependsOn: ["w2/zone"], properties: {
    TTL: 60, ARecords: [{ ipv4Address: "192.0.2.10" }], metadata: { revision: "revision-one" }
  } });
"#;

fn paths() -> Vec<String> {
    [
        "/resourcegroups/w2?api-version=2021-04-01".to_owned(),
        "/resourceGroups/w2/providers/Microsoft.ManagedIdentity/userAssignedIdentities/identity?api-version=2023-01-31".to_owned(),
        format!("/providers/Microsoft.Authorization/roleAssignments/{ASSIGNMENT}?api-version=2022-04-01"),
        "/resourceGroups/w2/providers/Microsoft.Compute/virtualMachines/vm?api-version=2023-09-01".to_owned(),
        "/resourceGroups/w2/providers/Microsoft.App/managedEnvironments/environment?api-version=2025-07-01".to_owned(),
        "/resourceGroups/w2/providers/Microsoft.App/containerApps/app?api-version=2025-07-01".to_owned(),
        "/resourceGroups/w2/providers/Microsoft.ContainerService/managedClusters/aks?api-version=2024-04-01".to_owned(),
        "/resourceGroups/w2/providers/Microsoft.Network/dnsZones/example.test?api-version=2018-05-01".to_owned(),
        "/resourceGroups/w2/providers/Microsoft.Network/dnsZones/example.test/A/www?api-version=2018-05-01".to_owned(),
    ]
    .into_iter()
    .map(|path| format!("{SUB}{path}"))
    .collect()
}

async fn get(client: &reqwest::Client, endpoint: &str, path: &str) -> serde_json::Value {
    let response = client
        .get(format!("{endpoint}{path}"))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    response.json().await.unwrap()
}

async fn assert_revision(client: &reqwest::Client, endpoint: &str, revision: &str) {
    for (index, path) in paths().iter().enumerate() {
        let doc = get(client, endpoint, path).await;
        match index {
            2 => assert_eq!(doc["properties"]["description"], revision),
            8 => {
                assert_eq!(doc["properties"]["metadata"]["revision"], revision);
                assert_eq!(doc["properties"]["TTL"], 60);
                assert_eq!(
                    doc["properties"]["ARecords"][0]["ipv4Address"],
                    "192.0.2.10"
                );
            }
            _ => assert_eq!(doc["tags"]["revision"], revision),
        }
    }
}

#[tokio::test]
async fn floci_azure_w2_live_full_lifecycle() {
    let suffix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let cleanup = Cleanup {
        container: format!("vrealm-azure-w2-{suffix}"),
        root: PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../.vrealm")
            .join(format!("floci-azure-w2-{suffix}")),
    };
    docker(&["pull", IMAGE]);
    println!("image: {IMAGE} (latest inspected: 0.18.0)");
    docker(&[
        "run",
        "-d",
        "--rm",
        "--name",
        &cleanup.container,
        "-p",
        "127.0.0.1::4577",
        "-e",
        "FLOCI_AZ_SERVICES_VM_MOCKED=true",
        "-e",
        "FLOCI_AZ_SERVICES_CONTAINER_APPS_MOCKED=true",
        "-e",
        "FLOCI_AZ_SERVICES_AKS_MOCKED=true",
        IMAGE,
    ]);
    let endpoint = format!(
        "http://{}",
        docker(&["port", &cleanup.container, "4577/tcp"])
    );
    let client = reqwest::Client::builder()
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
    copy_dir(
        &PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../providers/azure"),
        &cleanup.root.join("providers/azure"),
    );
    let entry = cleanup.root.join("vrealm.ts");
    let source = SOURCE.replace("__ENDPOINT__", &endpoint);
    fs::write(&entry, &source).unwrap();
    let mut engine = VrealmEngine::new(EngineConfig {
        project: "azure-w2".into(),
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
            .all(|action| matches!(action.action, PlanAction::Create))
    );
    println!("setup -> plan: 9 Create");
    let report = engine
        .apply(ExecutionMode::Strict, OnDrift::Autofix)
        .await
        .unwrap();
    assert_eq!(report.applied.len(), 9, "{report:?}");
    assert_revision(&client, &endpoint, "revision-one").await;
    let identity = get(&client, &endpoint, &paths()[1]).await;
    let assignment = get(&client, &endpoint, &paths()[2]).await;
    assert_eq!(
        assignment["properties"]["principalId"],
        identity["properties"]["principalId"]
    );
    println!("apply create: 9; RBAC deferred identity principal: confirmed");
    assert!(
        engine
            .apply(ExecutionMode::Strict, OnDrift::Autofix)
            .await
            .unwrap()
            .applied
            .is_empty()
    );
    println!("re-apply: 0 (no-op)");
    // This image accepts but drops the VM's top-level identity. Exercise the
    // deferred identity-ID path and require the provider to fail closed.
    fs::write(
        &entry,
        source.replace(
            "name: \"vm\",",
            "name: \"vm\", userAssignedIdentityIds: [identity.output(\"id\")],",
        ),
    )
    .unwrap();
    engine.load(&entry).await.unwrap();
    let error = engine
        .apply(ExecutionMode::Strict, OnDrift::Autofix)
        .await
        .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("ARM response did not retain the requested configuration")
    );
    let vm = get(&client, &endpoint, &paths()[3]).await;
    assert!(vm.get("identity").is_none());
    println!(
        "unsupported: VM identity attachment: PUT accepted but GET omits identity; provider fails closed"
    );
    fs::write(&entry, &source).unwrap();
    engine.load(&entry).await.unwrap();
    assert!(
        engine
            .apply(ExecutionMode::Strict, OnDrift::Autofix)
            .await
            .unwrap()
            .applied
            .is_empty()
    );
    fs::write(&entry, source.replace("revision-one", "revision-two")).unwrap();
    engine.load(&entry).await.unwrap();
    let report = engine
        .apply(ExecutionMode::Strict, OnDrift::Autofix)
        .await
        .unwrap();
    assert_eq!(report.applied.len(), 9, "{report:?}");
    assert_revision(&client, &endpoint, "revision-two").await;
    let updated = get(&client, &endpoint, &paths()[1]).await;
    assert_eq!(identity["properties"], updated["properties"]);
    println!("update: 9; identity principalId/clientId: stable");
    assert!(
        engine
            .apply(ExecutionMode::Strict, OnDrift::Autofix)
            .await
            .unwrap()
            .applied
            .is_empty()
    );

    for (index, path) in paths().iter().enumerate() {
        let mut doc = get(&client, &endpoint, path).await;
        match index {
            2 => doc["properties"]["description"] = "drift".into(),
            // Property-only drift: catches providers that observe only tags.
            3 => doc["properties"]["hardwareProfile"]["vmSize"] = "Standard_B2s".into(),
            8 => doc["properties"]["TTL"] = 120.into(),
            _ => doc["tags"]["revision"] = "drift".into(),
        }
        let response = client
            .request(
                if index == 1 {
                    reqwest::Method::PATCH
                } else {
                    reqwest::Method::PUT
                },
                format!("{endpoint}{path}"),
            )
            .json(&doc)
            .send()
            .await
            .unwrap();
        assert!(response.status().is_success(), "drift write {index}");
    }
    let drift = engine.drift().await.unwrap();
    assert_eq!(
        drift
            .actions
            .iter()
            .filter(|step| step.remote_drifted)
            .count(),
        9,
        "{drift:?}"
    );
    let report = engine
        .apply(ExecutionMode::Strict, OnDrift::Autofix)
        .await
        .unwrap();
    assert_eq!(report.applied.len(), 9, "{report:?}");
    assert!(!engine.drift().await.unwrap().has_drift());
    assert_revision(&client, &endpoint, "revision-two").await;
    let vm = get(&client, &endpoint, &paths()[3]).await;
    assert_eq!(
        vm["properties"]["hardwareProfile"]["vmSize"],
        "Standard_B1s"
    );
    let fixed = get(&client, &endpoint, &paths()[1]).await;
    assert_eq!(identity["properties"], fixed["properties"]);
    assert!(
        engine
            .apply(ExecutionMode::Strict, OnDrift::Autofix)
            .await
            .unwrap()
            .applied
            .is_empty()
    );
    println!(
        "out-of-band drift + autofix: 9; property-only VM/DNS drift fixed; post-fix drift: none; re-apply: 0"
    );
    assert_eq!(engine.destroy().await.unwrap().records_removed, 9);
    for path in paths() {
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
    println!("destroy: 9; independent remote reads: 9 x 404");

    // Known unsupported mutations are asserted, not converted to successful skips.
    let role_path = format!("{SUB}/providers/Microsoft.Authorization/roleDefinitions");
    let builtin = get(
        &client,
        &endpoint,
        &format!("{role_path}/{ROLE}?api-version=2022-04-01"),
    )
    .await;
    assert_eq!(builtin["properties"]["roleName"], "Reader");
    for method in [reqwest::Method::PUT, reqwest::Method::DELETE] {
        let response = client
            .request(
                method.clone(),
                format!("{endpoint}{role_path}/{CUSTOM}?api-version=2022-04-01"),
            )
            .json(&serde_json::json!({"properties": {
                "roleName": "custom", "type": "CustomRole",
                "permissions": [{"actions": ["*/read"]}], "assignableScopes": [SUB]
            }}))
            .send()
            .await
            .unwrap();
        assert_eq!(response.status(), 501);
        let body: serde_json::Value = response.json().await.unwrap();
        assert_eq!(body["error"]["code"], "NotImplemented");
        println!("unsupported: custom roleDefinition {method}: 501 NotImplemented");
    }
    let unsupported = format!(
        r#"import {{ azure }} from "./providers/azure/mod.ts";
azure.roleDefinition("w2/custom", {{ accountName: "devstoreaccount1", endpointUrl: "{endpoint}",
subscriptionId: "00000000-0000-0000-0000-000000000001", name: "{CUSTOM}",
properties: {{ roleName: "custom", type: "CustomRole", permissions: [{{ actions: ["*/read"] }}], assignableScopes: ["{SUB}"] }} }});"#
    );
    fs::write(&entry, unsupported).unwrap();
    engine.load(&entry).await.unwrap();
    let error = engine
        .apply(ExecutionMode::Strict, OnDrift::Autofix)
        .await
        .unwrap_err();
    assert!(error.to_string().contains("Azure API request failed (501)"));
    assert_eq!(
        client
            .get(format!(
                "{endpoint}{role_path}/{CUSTOM}?api-version=2022-04-01"
            ))
            .send()
            .await
            .unwrap()
            .status(),
        404
    );
    println!(
        "roleDefinition provider: fails closed on unsupported create; custom role GET: 404; built-in Reader GET: 200"
    );
    println!(
        "PASS: userAssignedIdentity roleAssignment virtualMachine containerAppEnvironment containerApp aksCluster dnsZone dnsRecordSet (+ resourceGroup)"
    );
}
