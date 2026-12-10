//! Real host/provider lifecycle and phase-boundary proofs. No SSH/SQL server is
//! needed for refusal paths; a refusal must happen before transport creation.

use std::{fs, path::Path, sync::Arc};

use serde_json::json;
use vrealm_core::{InMemoryTelemetrySink, TelemetryEvent};
use vrealm_js::{EngineConfig, ExecutionMode, OnDrift, PlanAction, VrealmEngine};
use vrealm_state::AgeParty;

struct Fixture {
    root: tempfile::TempDir,
    engine: VrealmEngine,
    sink: Arc<InMemoryTelemetrySink>,
}

impl Fixture {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let sink = Arc::new(InMemoryTelemetrySink::new(1024));
        let engine = VrealmEngine::new(EngineConfig {
            project: "runner-test".into(),
            stage: "test".into(),
            state_root: root.path().into(),
            age_party: AgeParty::generate().unwrap(),
            telemetry_sink: sink.clone(),
        })
        .unwrap();
        Self { root, engine, sink }
    }

    async fn load(&mut self, source: &str) {
        let entry = self.root.path().join("entry.ts");
        fs::write(
            &entry,
            format!(
                r#"
import {{ realm }} from "vael:realm";
import {{ runner }} from "vael:realm/runner";
import {{ sql }} from "vael:realm/sql";
{source}
"#
            ),
        )
        .unwrap();
        self.engine.load(&entry).await.unwrap();
    }

    async fn plan(&mut self) {
        self.engine
            .plan(ExecutionMode::Strict, OnDrift::Autofix)
            .await
            .unwrap();
    }

    fn copy_runner(&self) {
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../providers/runner");
        let dest = self.root.path().join("runner");
        fs::create_dir(&dest).unwrap();
        for name in ["mod.ts", "local.ts", "ssh.ts"] {
            fs::copy(source.join(name), dest.join(name)).unwrap();
        }
    }
}

#[tokio::test]
async fn local_provider_plan_apply_noop_drift_autofix_destroy() {
    let mut f = Fixture::new();
    f.copy_runner();
    let source = format!(
        r#"
import {{ runnerProvider }} from "./runner/mod.ts";
const cwd = {};
const token = realm.secret("runner-redaction-fixture");
runnerProvider.localExec("runner/file", {{
  createCmd: {{ cmd: "sh", args: ["-c", "printf desired > data; printf '%s' \"$TOKEN\""], cwd, env: {{ TOKEN: token }} }},
  readCmd: {{ cmd: "cat", args: ["data"], cwd }},
  deleteCmd: {{ cmd: "rm", args: ["-f", "data"], cwd }},
  triggers: {{ revision: "one" }}, driftPolicy: "autofix"
}});
realm.resource("runner/redaction", {{
  type: "test", inputs: {{ token }},
  async create() {{
    const output = await runner.local({{cmd: "sh", args: ["-c", "printf '%s' \"$TOKEN\"; printf '%s' \"$TOKEN\" >&2"], env: {{TOKEN: token}}}});
    if (output.exitCode !== 0 || output.stdout.includes("runner-redaction-fixture") || output.stderr.includes("runner-redaction-fixture") || !output.stdout || !output.stderr) throw new Error("secret leaked");
    return {{ outputs: output }};
  }},
  delete() {{}}
}});
"#,
        json!(f.root.path().to_str().unwrap())
    );
    f.load(&source).await;
    let file = f.root.path().join("data");
    f.plan().await;
    assert!(!file.exists(), "plan mutated the filesystem");
    let apply = f
        .engine
        .apply(ExecutionMode::Strict, OnDrift::Autofix)
        .await
        .unwrap();
    assert_eq!(apply.applied.len(), 2);
    assert_eq!(fs::read_to_string(&file).unwrap(), "desired");
    assert!(
        f.engine
            .apply(ExecutionMode::Strict, OnDrift::Autofix)
            .await
            .unwrap()
            .applied
            .is_empty()
    );
    fs::write(&file, "out-of-band").unwrap();
    let drift = f.engine.drift().await.unwrap();
    assert!(drift.actions.iter().any(|a| a.fqn == "runner/file" && matches!(a.action, PlanAction::DriftObserved { .. })));
    assert!(
        !f.engine
            .apply(ExecutionMode::Strict, OnDrift::Autofix)
            .await
            .unwrap()
            .applied
            .is_empty()
    );
    assert_eq!(fs::read_to_string(&file).unwrap(), "desired");
    assert_eq!(f.engine.destroy().await.unwrap().records_removed, 2);
    assert!(!file.exists());
    let events = f.sink.snapshot();
    assert!(events.iter().any(
        |e| matches!(e, TelemetryEvent::SpanEnd { name, ok: true, .. } if name == "runner.local")
    ));
    assert!(
        !serde_json::to_string(&events)
            .unwrap()
            .contains("runner-redaction-fixture")
    );
}

const REFUSAL_HELPER: &str = r#"
async function rejects(fn, message) {
  try { await fn(); } catch (error) {
    if (!String(error).includes(message)) throw new Error("wrong refusal: " + String(error));
    return;
  }
  throw new Error("expected refusal");
}
"#;

#[tokio::test]
async fn runner_and_mssql_load_guards_precede_validation_and_secret_resolution() {
    let mut f = Fixture::new();
    f.load(&format!(r#"
{REFUSAL_HELPER}
for (const readOnly of [false, true]) {{
  await rejects(() => runner.local({{cmd:"not-a-program", readOnly}}), "forbidden during load");
  await rejects(() => runner.ssh({{readOnly, auth:{{type:"password",password:{{$vaelSecret:"missing"}}}}}}), "forbidden during load");
}}
await rejects(() => sql.mssqlExec({{}}, "CREATE DATABASE x"), "forbidden during load");
await rejects(() => sql.mssqlQuery({{}}, "SELECT 1"), "forbidden during load");
realm.export({{ guarded: true }});
"#)).await;
    // Refused loads must never open transport spans.
    assert!(!f.sink.snapshot().iter().any(|e| matches!(e, TelemetryEvent::SpanStart { name, .. } if name.starts_with("runner.") || name.starts_with("sql."))));
}

#[tokio::test]
async fn runner_and_mssql_plan_guards_and_readonly_query_validation() {
    let mut f = Fixture::new();
    let file = f.root.path().join("must-not-exist");
    f.load(&format!(r#"
{REFUSAL_HELPER}
realm.resource("phase/probe", {{
  type:"test", inputs:{{}},
  async read() {{
    await rejects(() => runner.local({{cmd:"touch",args:[{}]}}), "forbidden during plan");
    await rejects(() => runner.ssh({{auth:{{type:"password",password:{{$vaelSecret:"missing"}}}}}}), "forbidden during plan");
    await rejects(() => sql.mssqlExec({{}}, "DELETE FROM t"), "forbidden during plan");
    await rejects(() => sql.mssqlLogin({{}}, "x", {{$vaelSecret:"missing"}}, true), "forbidden during plan");
    await rejects(() => sql.mssqlQuery({{}}, "SELECT 1 INTO stolen"), "simple SELECT");
    await rejects(() => sql.mssqlQuery({{}}, "DELETE FROM t"), "simple SELECT");
    // Read-only mssqlQuery is legal in Plan: reaches argument validation,
    // not an execution-phase rejection.
    await rejects(() => sql.mssqlQuery({{}}, "SELECT 1"), "invalid SQL Server arguments");
    const read = await runner.local({{cmd:"printf",args:["read-ok"],readOnly:true}});
    if (read.stdout !== "read-ok") throw new Error("read-only local rejected");
    realm.telemetry.counter("plan-guard-exercised", 1);
    return {{exists:false}};
  }},
  create() {{ return {{outputs:{{}}}}; }}
}});
"#, json!(file.to_str().unwrap()))).await;
    f.plan().await;
    assert!(!file.exists());
    assert!(f.sink.snapshot().iter().any(
        |e| matches!(e, TelemetryEvent::Counter { name, .. } if name == "plan-guard-exercised")
    ));
}

#[tokio::test]
async fn ssh_rejects_invalid_options_and_non_handle_credentials_without_transport() {
    let mut f = Fixture::new();
    f.load(&format!(r#"
{REFUSAL_HELPER}
realm.resource("ssh/validation", {{
  type:"test", inputs:{{}},
  async read() {{
    const auth = {{type:"password",password:realm.secret("ssh-validation-fixture")}};
    const base = {{host:"127.0.0.1",username:"test",auth,cmd:"true",insecureAcceptHostKey:true,readOnly:true}};
    for (const patch of [
      {{host:""}}, {{username:""}}, {{port:0}}, {{port:65536}},
      {{timeoutMs:0}}, {{timeoutMs:-1}}, {{timeoutMs:1.5}},
      {{cmd:""}}, {{cmd:"x\0y"}}, {{cwd:"."}}, {{args:["x"]}},
      {{env:{{"BAD=NAME":"x"}}}}, {{env:{{TOKEN:1}}}},
      {{insecureAcceptHostKey:false}}, {{readOnly:"true"}}
    ]) {{
      // A nonboolean readOnly has no authority, independently of decoding.
      await rejects(() => runner.ssh({{...base,...patch}}), patch.readOnly ? "forbidden during plan" : "invalid runner options");
    }}
    await rejects(() => runner.ssh({{...base,auth:{{type:"password",password:"plaintext"}}}}), "require secret handles");
    await rejects(() => runner.ssh({{...base,auth:{{type:"key",privateKey:"plaintext"}}}}), "require secret handles");
    await rejects(() => runner.ssh({{...base,auth:{{type:"password",password:{{$vaelSecret:"absent"}}}}}}), "could not resolve");
    return {{exists:false}};
  }},
  create() {{return {{outputs:{{}}}};}}
}});
"#)).await;
    f.plan().await;
}

#[tokio::test]
async fn local_timeout_output_limits_exit_status_and_errors_are_bounded() {
    let mut f = Fixture::new();
    f.load(&format!(r#"
{REFUSAL_HELPER}
realm.resource("local/bounds", {{
  type:"test", inputs:{{}},
  async create() {{
    for (const opts of [{{cmd:"",readOnly:true}},{{cmd:"printf",timeoutMs:0}},{{cmd:"printf",env:{{"X=Y":"z"}}}}])
      await rejects(() => runner.local(opts), "invalid runner options");
    await rejects(() => runner.local({{cmd:"sleep",args:["5"],timeoutMs:20}}), "deadline exceeded");
    await rejects(() => runner.local({{cmd:"head",args:["-c","4194305","/dev/zero"]}}), "exceeded 4 MiB");
    await rejects(() => runner.local({{cmd:"sh",args:["-c","head -c 4194305 /dev/zero >&2"]}}), "exceeded 4 MiB");
    await rejects(() => runner.local({{cmd:"not-a-program-with-sensitive-name"}}), "process failed");
    const out = await runner.local({{cmd:"sh",args:["-c","printf out; printf err >&2; exit 7"]}});
    if (out.exitCode !== 7 || out.stdout !== "out" || out.stderr !== "err") throw new Error("exit/stream mismatch");
    return {{outputs:{{bounded:true}}}};
  }}
}});
"#)).await;
    let started = std::time::Instant::now();
    f.engine
        .apply(ExecutionMode::Strict, OnDrift::Autofix)
        .await
        .unwrap();
    assert!(started.elapsed() < std::time::Duration::from_secs(5));
    let events = serde_json::to_string(&f.sink.snapshot()).unwrap();
    assert!(!events.contains("not-a-program-with-sensitive-name"));
}

#[tokio::test]
async fn mssql_identifier_quoting_and_provider_registration() {
    let mut f = Fixture::new();
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../providers/mssql");
    let dest = f.root.path().join("mssql");
    fs::create_dir(&dest).unwrap();
    for name in [
        "mod.ts",
        "common.ts",
        "database.ts",
        "login.ts",
        "schema.ts",
    ] {
        fs::copy(source.join(name), dest.join(name)).unwrap();
    }
    f.load(r#"
import { mssql, quoteBracketIdent } from "./mssql/mod.ts";
if (quoteBracketIdent("a]b") !== "[a]]b]") throw new Error("bad quoting");
for (const name of ["", "\0", "a\nb", "a\u007fb", "a\u0085b"]) {
  let rejected = false;
  try { quoteBracketIdent(name); } catch (_) { rejected = true; }
  if (!rejected) throw new Error("unsafe identifier accepted");
}
const conn = {host:"127.0.0.1",user:"test",password:realm.secret("mssql-fixture"),database:"master"};
mssql.database("sql/db", {conn,name:"test"});
mssql.schema("sql/schema", {conn,name:"test"});
mssql.login("sql/login", {conn,name:"test",password:realm.secret("login-fixture")});
"#).await;
    // Load captures all definitions without touching SQL Server.
    assert!(
        !f.sink.snapshot().iter().any(
            |e| matches!(e, TelemetryEvent::SpanStart { name, .. } if name.starts_with("sql."))
        )
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ssh_verified_loopback_session_materializes_env_and_redacts_both_streams() {
    use neotales_ssh::auth::{ServerAuthPolicy, authenticate_server};
    use neotales_ssh::hostkey::Ed25519Signer;
    use neotales_ssh::session::{ServerSessions, SessionDecision, SessionEvent, SessionRequest};

    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let port = listener.local_addr().unwrap().port();
    let signer = Ed25519Signer::from_seed(&mut [47; 32]);
    let hosts = format!(
        "[127.0.0.1]:{port} ssh-ed25519 {}",
        neotales_ssh::known_hosts::encode_base64(&signer.public_key_blob().unwrap())
    );
    let server = tokio::spawn(async move {
        let (stream, _) =
            tokio::time::timeout(std::time::Duration::from_secs(5), listener.accept())
                .await
                .unwrap()
                .unwrap();
        let stream = stream.into_std().unwrap();
        stream.set_nonblocking(false).unwrap();
        tokio::task::spawn_blocking(move || {
        stream
            .set_read_timeout(Some(std::time::Duration::from_secs(5)))
            .unwrap();
        stream
            .set_write_timeout(Some(std::time::Duration::from_secs(5)))
            .unwrap();
        let mut transport = neotales_ssh::ServerConfig::new(signer)
            .accept(stream)
            .unwrap();
        let auth = ServerAuthPolicy::new(2)
            .unwrap()
            .with_password_callback(|password| password == "ssh-loopback-password");
        authenticate_server(&mut transport, &auth).unwrap();
        let mut policy = neotales_ssh::ServerPolicy::new();
        policy.accept_env("TOKEN").unwrap();
        let mut sessions = ServerSessions::with_policies(
            transport,
            |request| {
                assert!(
                    matches!(request, SessionRequest::Exec { command } if command == b"fixture-command")
                );
                SessionDecision::accept(7)
            },
            policy,
        );
        let mut saw_env = false;
        let id = loop {
            match sessions.dispatch_one().unwrap() {
                SessionEvent::Opened { .. } => {}
                SessionEvent::EnvironmentRequested {
                    value, accepted, ..
                } => {
                    assert!(accepted);
                    assert_eq!(value, b"ssh-loopback-env");
                    saw_env = true;
                }
                SessionEvent::Request {
                    session,
                    accepted: true,
                    ..
                } => break session,
                event => panic!("unexpected event {event:?}"),
            }
        };
        assert!(saw_env);
        sessions.send_data(id, b"stdout:ssh-loopback-env").unwrap();
        sessions
            .send_extended_data(id, 1, b"stderr:ssh-loopback-password")
            .unwrap();
        sessions.send_exit_status(id).unwrap();
        sessions.send_eof(id).unwrap();
        sessions.send_close(id).unwrap();
        while !matches!(sessions.dispatch_one().unwrap(), SessionEvent::Close { .. }) {}
        }).await.unwrap();
    });
    let mut f = Fixture::new();
    f.load(&format!(r#"
realm.resource("ssh/session", {{
  type:"test", inputs:{{}},
  async read() {{
    const out = await runner.ssh({{
      host:"127.0.0.1", port:{port}, username:"fixture",
      auth:{{type:"password",password:realm.secret("ssh-loopback-password")}},
      knownHosts:{}, cmd:"fixture-command",
      env:{{TOKEN:realm.secret("ssh-loopback-env")}}, readOnly:true,timeoutMs:5000
    }});
    if (out.exitCode !== 7 || !out.stdout.startsWith("stdout:") || !out.stderr.startsWith("stderr:") || out.stdout.includes("ssh-loopback-env") || out.stderr.includes("ssh-loopback-password"))
      throw new Error("SSH stream/status/redaction mismatch");
    return {{exists:false}};
  }},
  create() {{return {{outputs:{{}}}};}}
}});
"#, json!(hosts))).await;
    f.plan().await;
    server.await.unwrap();
    assert!(f.sink.snapshot().iter().any(
        |e| matches!(e, TelemetryEvent::SpanEnd { name, ok:true, .. } if name == "runner.ssh")
    ));
}

#[tokio::test]
async fn ssh_handshake_timeout_closes_the_socket_and_worker() {
    use tokio::io::AsyncReadExt;

    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = tokio::spawn(async move {
        let (mut stream, _) =
            tokio::time::timeout(std::time::Duration::from_secs(5), listener.accept())
                .await
                .unwrap()
                .unwrap();
        let mut bytes = Vec::new();
        // Never send an SSH greeting: EOF proves the timed-out worker released
        // its socket rather than merely detaching from the async caller.
        tokio::time::timeout(
            std::time::Duration::from_secs(5),
            stream.read_to_end(&mut bytes),
        )
        .await
        .unwrap()
        .unwrap();
        assert!(!bytes.is_empty());
    });
    let mut f = Fixture::new();
    f.load(&format!(
        r#"
{REFUSAL_HELPER}
realm.resource("ssh/timeout", {{
  type:"test", inputs:{{}},
  async read() {{
    await rejects(() => runner.ssh({{
      host:"127.0.0.1",port:{port},username:"test",cmd:"true",
      auth:{{type:"password",password:realm.secret("timeout-fixture")}},
      insecureAcceptHostKey:true,readOnly:true,timeoutMs:30
    }}), "deadline exceeded");
    return {{exists:false}};
  }},
  create() {{return {{outputs:{{}}}};}}
}});
"#
    ))
    .await;
    f.plan().await;
    server.await.unwrap();
}
