//! Fresh-process regressions for the final M1 sign-off findings.
use std::fs;
use std::path::Path;
use std::process::{Command, Output};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use vrealm_state::{LocalFsBackend, StateBackend};

fn cli(root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_vrealm"))
        .current_dir(root)
        .env_remove("VREALM_AGE_IDENTITY")
        .args(args)
        .output()
        .unwrap()
}

fn success(output: &Output) {
    assert!(
        output.status.success(),
        "status: {}; stdout: {}; stderr: {}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
}

fn document(output: &Output) -> Value {
    success(output);
    serde_json::from_slice(&output.stdout).unwrap()
}

#[derive(Default)]
struct ApiState {
    requests: Vec<String>,
    drifted: bool,
}

struct Api {
    base: String,
    state: Arc<Mutex<ApiState>>,
    task: tokio::task::JoinHandle<()>,
}

impl Api {
    async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let state = Arc::new(Mutex::new(ApiState::default()));
        let shared = state.clone();
        let task = tokio::spawn(async move {
            loop {
                let (mut socket, _) = listener.accept().await.unwrap();
                tokio::time::timeout(Duration::from_secs(5), async {
                    let mut request = Vec::new();
                    while !request.windows(4).any(|w| w == b"\r\n\r\n") {
                        let mut buf = [0; 4096];
                        let n = socket.read(&mut buf).await.unwrap();
                        assert!(n > 0);
                        request.extend_from_slice(&buf[..n]);
                    }
                    let request = String::from_utf8(request).unwrap();
                    let mut words = request.split_whitespace();
                    let method = words.next().unwrap();
                    let path = words.next().unwrap();
                    let (status, body) = {
                        let mut state = shared.lock().unwrap();
                        state.requests.push(format!("{method} {path}"));
                        // A real name-keyed lookup: only the tracked name exists.
                        if method == "GET" && path != "/old" {
                            (404, json!({}))
                        } else {
                            (
                                200,
                                json!({"id": if state.drifted { "changed" } else { "tracked" }}),
                            )
                        }
                    };
                    let body = body.to_string();
                    socket.write_all(format!(
                        "HTTP/1.1 {status} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    ).as_bytes()).await.unwrap();
                })
                .await
                .unwrap();
            }
        });
        Self { base, state, task }
    }

    fn reset(&self, drifted: bool) {
        *self.state.lock().unwrap() = ApiState {
            requests: Vec::new(),
            drifted,
        };
    }

    fn requests(&self) -> Vec<String> {
        self.state.lock().unwrap().requests.clone()
    }
}

impl Drop for Api {
    fn drop(&mut self) {
        self.task.abort();
    }
}

fn resource(
    api: &Api,
    name: &str,
    revision: u8,
    policy: &str,
    replace: bool,
    batch: bool,
) -> String {
    let read = r#"async function read({ inputs }) {
        const response = await http.get(BASE + "/" + inputs.name);
        return { exists: response.status === 200, outputs: response.json };
    }"#;
    let hook = if batch {
        "async batchRead(items) { const result = []; for (const item of items) result.push(await read(item)); return result; },"
    } else {
        "read,"
    };
    format!(
        r#"import {{ realm }} from "vael:realm";
        import {{ http }} from "vael:realm/http";
        const BASE = "{}";
        {read}
        realm.resource("thing", {{
            type: "test.thing", inputs: {{ name: "{name}", revision: {revision} }},
            driftPolicy: "{policy}", replaceOnChange: {},
            {hook}
            async create({{ inputs }}) {{ await http.post(BASE + "/" + inputs.name); return {{ outputs: {{ id: "tracked" }} }}; }},
            async update({{ inputs }}) {{ await http.put(BASE + "/" + inputs.name); return {{ outputs: {{ id: "tracked" }} }}; }},
            async delete({{ inputs }}) {{ await http.del(BASE + "/" + inputs.name); }}
        }});"#,
        api.base,
        if replace { r#"["revision"]"# } else { "[]" },
    )
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn concurrent_local_and_remote_edits_refuse_error_policy_before_any_write() {
    let api = Api::start().await;
    for (policy, on_drift) in [("autofix", "error"), ("error", "autofix")] {
        for replace in [false, true] {
            let root = tempfile::tempdir().unwrap();
            success(&cli(root.path(), &["init"]));
            let entry = root.path().join("vrealm.ts");
            fs::write(&entry, resource(&api, "old", 1, policy, replace, false)).unwrap();
            api.reset(false);
            success(&cli(root.path(), &["apply"]));
            let before = document(&cli(root.path(), &["state", "show", "thing", "--json"]));
            assert_eq!(before["serial"], 1);
            fs::write(&entry, resource(&api, "old", 2, policy, replace, false)).unwrap();
            api.reset(true);
            let plan = document(&cli(
                root.path(),
                &["plan", "--mode", "strict", "--on-drift", on_drift, "--json"],
            ));
            assert_eq!(plan["actions"][0]["remoteDrifted"], true);
            assert_eq!(
                plan["actions"][0]["action"],
                if replace { "replace" } else { "update" }
            );
            let applied = cli(
                root.path(),
                &["apply", "--mode", "strict", "--on-drift", on_drift],
            );
            assert_eq!(applied.status.code(), Some(1), "{applied:?}");
            assert!(String::from_utf8_lossy(&applied.stderr).contains("thing"));
            assert_eq!(
                api.requests(),
                ["GET /old", "GET /old"],
                "zero server writes"
            );
            assert_eq!(
                document(&cli(root.path(), &["state", "show", "thing", "--json"])),
                before,
                "refusal must preserve the entire record, including serial"
            );
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn local_rename_reads_only_tracked_name_for_single_and_batch_hooks() {
    let api = Api::start().await;
    for batch in [false, true] {
        let root = tempfile::tempdir().unwrap();
        success(&cli(root.path(), &["init"]));
        let entry = root.path().join("vrealm.ts");
        fs::write(&entry, resource(&api, "old", 1, "autofix", false, batch)).unwrap();
        success(&cli(root.path(), &["apply"]));
        fs::write(&entry, resource(&api, "new", 1, "autofix", false, batch)).unwrap();
        api.reset(false);
        let drift = document(&cli(root.path(), &["drift", "--exit-code", "--json"]));
        assert_eq!(drift["drifted"], false);
        assert_eq!(drift["actions"][0]["remoteDrifted"], false);
        assert_eq!(drift["actions"][0]["action"], "update");
        assert_eq!(api.requests(), ["GET /old"]);
        api.reset(false);
        success(&cli(
            root.path(),
            &["apply", "--mode", "strict", "--on-drift", "error"],
        ));
        assert_eq!(api.requests(), ["GET /old", "PUT /new"]);
        let stored = document(&cli(root.path(), &["state", "show", "thing", "--json"]));
        assert_eq!(stored["resolvedInputs"]["name"], "new");
    }
}

#[test]
fn ephemeral_consumer_snapshot_stays_symbolic_and_fresh_process_uses_current_output() {
    let root = tempfile::tempdir().unwrap();
    success(&cli(root.path(), &["init"]));
    let source = r#"import { realm } from "vael:realm";
        const parent = realm.resource("parent", {
            type: "test.parent", inputs: {},
            create() { return { outputs: { id: "durable-id" } }; },
            delete() {}
        });
        const session = realm.ephemeral("session", {
            open() { return { color: "green" }; }
        });
        realm.resource("consumer", {
            type: "test.consumer",
            inputs: { paint: session.output("color"), nested: [session.output("color")], parentId: parent.output("id") },
            create({ inputs }) {
                if (inputs.paint !== "green") throw new Error("wrong apply session");
                return { outputs: { id: "fixed" } };
            },
            read({ inputs }) {
                if (inputs.paint !== "red" || inputs.nested[0] !== "red") throw new Error("stale read session");
                if (inputs.parentId !== "durable-id") throw new Error("wrong read identity");
                return { exists: true, outputs: { id: "fixed" } };
            },
            delete({ inputs }) {
                if (inputs.paint !== "red" || inputs.nested[0] !== "red") throw new Error("stale delete session");
                if (inputs.parentId !== "durable-id") throw new Error("wrong delete identity");
            }
        });"#;
    let entry = root.path().join("vrealm.ts");
    // The first operation uses green; subsequent processes must read/delete with red.
    fs::write(
        &entry,
        source.replace(
            r#"if (inputs.paint !== "red" || inputs.nested[0] !== "red") throw new Error("stale read session");"#,
            r#"if (inputs.paint !== "green" || inputs.nested[0] !== "green") throw new Error("wrong apply read session");"#,
        ),
    )
    .unwrap();
    success(&cli(root.path(), &["apply"]));
    let shown = cli(root.path(), &["state", "show", "consumer", "--json"]);
    let shown_body = document(&shown);
    assert!(!String::from_utf8_lossy(&shown.stdout).contains("green"));
    let stored = LocalFsBackend::new(root.path())
        .read_resource("default", "default", "consumer")
        .unwrap()
        .unwrap();
    assert!(!stored.to_string().contains("green"));
    assert_eq!(stored, shown_body);
    assert_eq!(stored["resolvedInputs"]["parentId"], "durable-id");
    assert_eq!(stored["inputs"]["parentId"]["$vaelRef"], "parent");
    assert_eq!(
        stored["resolvedInputs"]["paint"],
        json!({"$vaelRef": "session", "path": ["color"]})
    );
    assert_eq!(
        stored["resolvedInputs"]["nested"][0],
        stored["resolvedInputs"]["paint"]
    );
    fs::write(
        &entry,
        source.replace(r#"color: "green""#, r#"color: "red""#),
    )
    .unwrap();
    success(&cli(root.path(), &["drift", "--exit-code"]));
    success(&cli(root.path(), &["destroy"]));
    assert!(
        LocalFsBackend::new(root.path())
            .read_resource("default", "default", "consumer")
            .unwrap()
            .is_none()
    );
}
