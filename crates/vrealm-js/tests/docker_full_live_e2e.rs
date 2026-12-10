//! Requires a real local Docker daemon; never skips unavailable capabilities.
//! Resource names and cleanup are owned before the first mutation.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::Arc;

use serde_json::Value;
use tempfile::TempDir;
use vrealm_core::{InMemoryTelemetrySink, PlanAction, TelemetryEvent};
use vrealm_js::{EngineConfig, EngineError, ExecutionMode, OnDrift, VrealmEngine};
use vrealm_state::AgeParty;

const IMAGE: &str = "busybox:1.37.0";
const SECRET: &str = "synthetic-dfull-env-secret";

fn docker(args: &[&str]) -> Output {
    Command::new("docker")
        .args(args)
        .output()
        .expect("Docker CLI")
}

fn docker_ok(args: &[&str]) -> String {
    let output = docker(args);
    assert!(
        output.status.success(),
        "Docker fixture command failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout)
        .expect("UTF-8")
        .trim()
        .into()
}

fn inspect(name: &str) -> Value {
    let values: Vec<Value> =
        serde_json::from_str(&docker_ok(&["container", "inspect", name])).unwrap();
    values.into_iter().next().expect("container")
}

struct Fixture {
    root: TempDir,
    name: String,
    containers: Vec<String>,
    volumes: Vec<String>,
    networks: Vec<String>,
    remove_image: bool,
}

impl Fixture {
    fn new() -> Self {
        docker_ok(&["info", "--format", "{{.ServerVersion}}"]);
        let root = tempfile::Builder::new()
            .prefix("vrealm-dfull-")
            .tempdir()
            .unwrap();
        let name = root
            .path()
            .file_name()
            .unwrap()
            .to_str()
            .unwrap()
            .to_lowercase();
        let fixture = Self {
            root,
            containers: vec![format!("{name}-worker"), format!("{name}-sidecar")],
            volumes: vec![format!("{name}-data")],
            networks: vec![format!("{name}-network")],
            name,
            remove_image: false,
        };
        let source = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../providers/docker");
        let destination = fixture.root.path().join("providers/docker");
        fs::create_dir_all(&destination).unwrap();
        for entry in fs::read_dir(source).unwrap() {
            let entry = entry.unwrap();
            if entry.path().is_file() {
                fs::copy(entry.path(), destination.join(entry.file_name())).unwrap();
            }
        }
        fixture
    }

    fn entry(&self) -> PathBuf {
        self.root.path().join("entry.ts")
    }

    fn engine(&self, stage: &str, sink: Arc<InMemoryTelemetrySink>) -> VrealmEngine {
        VrealmEngine::new(EngineConfig {
            project: "docker-full".into(),
            stage: stage.into(),
            state_root: self.root.path().to_owned(),
            age_party: AgeParty::generate().unwrap(),
            telemetry_sink: sink,
        })
        .unwrap()
    }

    fn absent(&self) {
        for name in &self.containers {
            assert!(!docker(&["container", "inspect", name]).status.success());
        }
        for name in &self.volumes {
            assert!(!docker(&["volume", "inspect", name]).status.success());
        }
        for name in &self.networks {
            assert!(!docker(&["network", "inspect", name]).status.success());
        }
    }

    fn write_stack(&self, revision: &str, label: &str, seconds: &str) {
        fs::write(
            self.entry(),
            format!(
                r#"
import {{ realm }} from "vael:realm";
import {{ dockerProvider }} from "./providers/docker/mod.ts";
dockerProvider.stack("stack", {{
  name: "{name}",
  network: {{
    driver: "bridge", internal: true, labels: {{ suite: "{name}" }},
    options: {{ "com.docker.network.bridge.enable_icc": "true" }},
  }},
  volumes: {{ data: {{ driver: "local", labels: {{ suite: "{name}" }}, driverOpts: {{}} }} }},
  images: {{ base: {{ image: "{IMAGE}" }} }},
  services: {{
    worker: {{
      image: "base", entrypoint: ["/bin/sh"], cmd: ["-c", "exec sleep {seconds}"],
      workingDir: "/data", user: "0:0", hostname: "dfull-worker",
      restartPolicy: "unless-stopped",
      env: {{ TOKEN: realm.secret("{SECRET}"), REVISION: "{revision}" }},
      labels: {{ revision: "{label}" }},
      ports: {{ "8080/tcp": 0 }},
      mounts: [{{ source: "data", target: "/data" }}],
    }},
    sidecar: {{
      image: "base", cmd: ["sleep", "3600"], dependsOn: ["worker"],
      mounts: [{{ source: "data", target: "/shared", readOnly: true }}],
    }},
  }},
}});
"#,
                name = self.name
            ),
        )
        .unwrap();
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        // No assertions/panics during unwind; only resources in this fixture.
        for name in &self.containers {
            let _ = docker(&["container", "rm", "-f", name]);
        }
        for name in &self.volumes {
            let _ = docker(&["volume", "rm", "-f", name]);
        }
        for name in &self.networks {
            let _ = docker(&["network", "rm", name]);
        }
        if self.remove_image {
            let _ = docker(&["image", "rm", IMAGE]);
        }
    }
}

fn state_bytes(path: &Path) -> Vec<u8> {
    let mut bytes = Vec::new();
    for entry in fs::read_dir(path).unwrap() {
        let entry = entry.unwrap();
        if entry.path().is_dir() {
            bytes.extend(state_bytes(&entry.path()));
        } else if entry.path().extension().is_some_and(|ext| ext == "json") {
            bytes.extend(fs::read(entry.path()).unwrap());
        }
    }
    bytes
}

fn docker_operations(sink: &InMemoryTelemetrySink) -> Vec<String> {
    sink.snapshot()
        .into_iter()
        .filter_map(|event| match event {
            TelemetryEvent::SpanStart { name, .. } if name.starts_with("docker.") => Some(name),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn full_stack_live_lifecycle_replacement_secrets_drift_and_teardown() {
    let mut fixture = Fixture::new();
    // Refuse to take ownership of a reference already used by another lane.
    assert!(
        docker_ok(&["ps", "-a", "-q", "--filter", &format!("ancestor={IMAGE}")]).is_empty(),
        "The live image reference is in use; run this lane on an idle daemon"
    );
    fixture.remove_image = !docker(&["image", "inspect", IMAGE]).status.success();
    fixture.write_stack("one", "one", "3600");
    let sink = Arc::new(InMemoryTelemetrySink::new(8192));
    let mut engine = fixture.engine("lifecycle", sink.clone());
    let topology = engine.load(&fixture.entry()).await.unwrap();
    assert_eq!(topology.resources.len(), 5);
    let before = docker_operations(&sink).len();
    let plan = engine
        .plan(ExecutionMode::Strict, OnDrift::Error)
        .await
        .unwrap();
    assert_eq!(plan.actions.len(), 5);
    assert!(
        plan.actions
            .iter()
            .all(|step| matches!(step.action, PlanAction::Create))
    );
    assert!(docker_operations(&sink)[before..].iter().all(|name| {
        matches!(
            name.as_str(),
            "docker.inspectContainer"
                | "docker.inspectNetwork"
                | "docker.inspectVolume"
                | "docker.inspectImage"
        )
    }));
    fixture.absent();

    let applied = engine
        .apply(ExecutionMode::Strict, OnDrift::Error)
        .await
        .unwrap();
    assert_eq!(applied.applied.len(), 5);
    let worker = &fixture.containers[0];
    let initial = inspect(worker);
    let old_id = initial["Id"].as_str().unwrap().to_owned();
    assert_eq!(initial["State"]["Running"], true);
    assert_eq!(initial["Config"]["Entrypoint"][0], "/bin/sh");
    assert_eq!(initial["Config"]["WorkingDir"], "/data");
    assert_eq!(initial["Config"]["User"], "0:0");
    assert_eq!(initial["Config"]["Hostname"], "dfull-worker");
    assert_eq!(
        initial["HostConfig"]["RestartPolicy"]["Name"],
        "unless-stopped"
    );
    assert_eq!(
        initial["HostConfig"]["PortBindings"]["8080/tcp"][0]["HostIp"],
        "127.0.0.1"
    );
    assert!(
        initial["Mounts"]
            .as_array()
            .unwrap()
            .iter()
            .any(|mount| mount["Name"] == fixture.volumes[0])
    );
    assert!(
        initial["Config"]["Env"]
            .as_array()
            .unwrap()
            .iter()
            .any(|env| env == &format!("TOKEN={SECRET}"))
    );
    assert_eq!(inspect(&fixture.containers[1])["State"]["Running"], true);
    let network: Vec<Value> =
        serde_json::from_str(&docker_ok(&["network", "inspect", &fixture.networks[0]])).unwrap();
    assert_eq!(network[0]["Internal"], true);
    assert_eq!(network[0]["Labels"]["suite"], fixture.name);
    assert_eq!(
        network[0]["Options"]["com.docker.network.bridge.enable_icc"],
        "true"
    );
    let volume: Vec<Value> =
        serde_json::from_str(&docker_ok(&["volume", "inspect", &fixture.volumes[0]])).unwrap();
    assert_eq!(volume[0]["Driver"], "local");
    assert_eq!(volume[0]["Labels"]["suite"], fixture.name);
    let state = String::from_utf8(state_bytes(&fixture.root.path().join("state"))).unwrap();
    assert!(!state.contains(SECRET), "plaintext secret in state JSON");
    assert!(
        state.contains("$secret"),
        "secret must be sealed, not merely omitted"
    );
    assert!(state.contains("repoTags"));
    assert!(state.contains("digest"));

    let before = docker_operations(&sink).len();
    let reapplied = engine
        .apply(ExecutionMode::Strict, OnDrift::Error)
        .await
        .unwrap();
    assert!(reapplied.applied.is_empty(), "{reapplied:?}");
    assert_eq!(inspect(worker)["Id"], old_id);
    assert!(
        docker_operations(&sink)[before..]
            .iter()
            .all(|name| name.starts_with("docker.inspect"))
    );

    // A fresh arena has never registered this secret. Inspect must still hide env.
    let probe = fixture.root.path().join("probe.ts");
    fs::write(
        &probe,
        format!(
            r#"
import {{ realm }} from "vael:realm";
import {{ docker }} from "vael:realm/docker";
realm.resource("probe", {{
  type: "test.inspect", inputs: {{}},
  async read() {{
    const found = await docker.inspectContainer("{worker}");
    if (!found || found.Config.Env !== null)
      throw new Error("Raw container environment was exposed");
    return {{ exists: false }};
  }},
  create() {{ return {{ outputs: {{}} }}; }},
}});
"#
        ),
    )
    .unwrap();
    let mut fresh = fixture.engine("probe", Arc::new(InMemoryTelemetrySink::new(64)));
    fresh.load(&probe).await.unwrap();
    fresh
        .plan(ExecutionMode::Strict, OnDrift::Error)
        .await
        .unwrap();

    // Exercise each create-only change independently: no update masquerading as replacement.
    for (revision, label, seconds) in [
        ("two", "one", "3600"),
        ("two", "two", "3600"),
        ("two", "two", "3601"),
    ] {
        let previous_id = inspect(worker)["Id"].as_str().unwrap().to_owned();
        fixture.write_stack(revision, label, seconds);
        engine.load(&fixture.entry()).await.unwrap();
        let plan = engine
            .plan(ExecutionMode::Strict, OnDrift::Error)
            .await
            .unwrap();
        let action = &plan
            .actions
            .iter()
            .find(|step| step.fqn == "stack/services/worker")
            .unwrap()
            .action;
        assert!(matches!(action, PlanAction::Replace { .. }), "{action:?}");
        engine
            .apply(ExecutionMode::Strict, OnDrift::Error)
            .await
            .unwrap();
        let changed = inspect(worker);
        assert_ne!(changed["Id"], previous_id);
        assert!(
            !docker(&["container", "inspect", &previous_id])
                .status
                .success(),
            "old container survived replacement"
        );
        assert_eq!(changed["Config"]["Labels"]["revision"], label);
        assert_eq!(changed["Config"]["Cmd"][1], format!("exec sleep {seconds}"));
        assert!(
            changed["Config"]["Env"]
                .as_array()
                .unwrap()
                .iter()
                .any(|env| env == &format!("REVISION={revision}"))
        );
        assert!(
            engine
                .apply(ExecutionMode::Strict, OnDrift::Error)
                .await
                .unwrap()
                .applied
                .is_empty()
        );
    }

    docker_ok(&["stop", "--time", "1", worker]);
    let drift = engine.drift().await.unwrap();
    assert!(drift.actions.iter().any(|step| {
        step.fqn == "stack/services/worker"
            && matches!(&step.action, PlanAction::DriftObserved { drifted_fields } if drifted_fields.iter().any(|field| field == "running"))
    }), "{drift:?}");
    let before = docker_operations(&sink).len();
    let error = engine
        .apply(ExecutionMode::Strict, OnDrift::Error)
        .await
        .unwrap_err();
    assert!(matches!(error, EngineError::DriftBlocked(_)), "{error:?}");
    assert_eq!(inspect(worker)["State"]["Running"], false);
    assert!(
        docker_operations(&sink)[before..]
            .iter()
            .all(|name| name.starts_with("docker.inspect"))
    );
    let stopped_id = inspect(worker)["Id"].clone();
    assert_eq!(
        engine
            .apply(ExecutionMode::Strict, OnDrift::Autofix)
            .await
            .unwrap()
            .applied
            .len(),
        1
    );
    assert_eq!(inspect(worker)["State"]["Running"], true);
    assert_eq!(
        inspect(worker)["Id"],
        stopped_id,
        "autofix should restart, not replace"
    );
    assert!(
        engine
            .apply(ExecutionMode::Strict, OnDrift::Error)
            .await
            .unwrap()
            .applied
            .is_empty()
    );
    let state = String::from_utf8(state_bytes(&fixture.root.path().join("state"))).unwrap();
    assert!(!state.contains(SECRET));

    let destroyed = engine.destroy().await.unwrap();
    assert_eq!(destroyed.records_removed, 5);
    let position = |fqn: &str| {
        destroyed
            .destroyed
            .iter()
            .position(|name| name == fqn)
            .unwrap()
    };
    assert!(position("stack/services/sidecar") < position("stack/services/worker"));
    assert!(position("stack/services/worker") < position("stack/volumes/data"));
    assert!(position("stack/volumes/data") < position("stack/network"));
    assert!(position("stack/services/worker") < position("stack/images/base"));
    fixture.absent();
    assert!(!docker(&["image", "inspect", IMAGE]).status.success());
    println!(
        "live lifecycle: 5 resources; read-only plan; strict no-op; 3 replacements; sealed env; drift Error/Autofix; reverse teardown; 0 leftovers"
    );
}

#[tokio::test]
async fn docker_host_load_and_plan_guards_live() {
    let fixture = Fixture::new();
    let sink = Arc::new(InMemoryTelemetrySink::new(256));
    let mut engine = fixture.engine("guards", sink);
    for call in ["inspectNetwork", "removeImage", "inspectImage"] {
        fs::write(
            fixture.entry(),
            format!(
                r#"
import {{ docker }} from "vael:realm/docker";
await docker.{call}("vrealm-dfull-nonexistent");
"#
            ),
        )
        .unwrap();
        let error = engine.load(&fixture.entry()).await.unwrap_err();
        assert!(
            error.to_string().contains("forbidden during load"),
            "{error:?}"
        );
    }
    fs::write(
        fixture.entry(),
        format!(
            r#"
import {{ realm }} from "vael:realm";
import {{ docker }} from "vael:realm/docker";
realm.resource("guard", {{
  type: "test.guard", inputs: {{}},
  async read() {{
    await docker.inspectNetwork("{network}");
    await docker.inspectImage("{IMAGE}");
    const calls = [
      () => docker.createNetwork({{ name: "{network}" }}),
      () => docker.createVolume({{ name: "{volume}" }}),
      () => docker.createContainer({{ name: "{container}", image: "{IMAGE}" }}),
      () => docker.startContainer("{container}"),
      () => docker.stopContainer("{container}"),
      () => docker.removeContainer("{container}"),
      () => docker.removeNetwork("{network}"),
      () => docker.removeVolume("{volume}"),
      () => docker.pullImage("{IMAGE}"),
      () => docker.removeImage("{IMAGE}"),
    ];
    for (const call of calls) {{
      let blocked = false;
      try {{ await call(); }} catch (error) {{
        blocked = String(error).includes("forbidden during plan");
      }}
      if (!blocked)
        throw new Error("Plan mutation guard failed");
    }}
    return {{ exists: false }};
  }},
  create() {{ return {{ outputs: {{}} }}; }},
}});
"#,
            network = fixture.networks[0],
            volume = fixture.volumes[0],
            container = fixture.containers[0]
        ),
    )
    .unwrap();
    engine.load(&fixture.entry()).await.unwrap();
    engine
        .plan(ExecutionMode::Strict, OnDrift::Error)
        .await
        .unwrap();
    fixture.absent();
    println!(
        "phase guards: Load denies reads/writes; Plan allows inspectNetwork/inspectImage and blocks all 10 mutations"
    );
}

#[test]
fn docker_fixture_cleans_resources_during_panic() {
    let fixture = Fixture::new();
    let network = fixture.networks[0].clone();
    let volume = fixture.volumes[0].clone();
    let container = fixture.containers[0].clone();
    // Verify actual unwind cleanup, not just a guard present in source.
    let result = std::panic::catch_unwind(move || {
        docker_ok(&["network", "create", &fixture.networks[0]]);
        docker_ok(&["volume", "create", &fixture.volumes[0]]);
        docker_ok(&[
            "create",
            "--name",
            &fixture.containers[0],
            "--network",
            &fixture.networks[0],
            "--mount",
            &format!("source={},target=/data", fixture.volumes[0]),
            "alpine:3.21",
            "true",
        ]);
        panic!("intentional cleanup probe");
    });
    assert!(result.is_err());
    assert!(
        !docker(&["container", "inspect", &container])
            .status
            .success()
    );
    assert!(!docker(&["network", "inspect", &network]).status.success());
    assert!(!docker(&["volume", "inspect", &volume]).status.success());
}
