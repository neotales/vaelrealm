//! Smoke test for the `vrealm` binary: init, plan, apply, drift, state, and
//! destroy against a local, host-free resource.

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

fn vrealm(directory: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_vrealm"))
        .current_dir(directory)
        .args(args)
        .output()
        .expect("run vrealm")
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn assert_success(output: &Output) {
    assert!(
        output.status.success(),
        "command failed: {}",
        stderr(output).trim()
    );
}

const ENTRY: &str = r#"import { realm } from "vael:realm";

realm.resource("demo/thing", {
    type: "demo.thing",
    inputs: { name: "thing" },
    async create({ inputs }) { return { outputs: { name: inputs.name } }; },
    async read() { return { exists: true, outputs: { name: "thing" } }; },
    async delete() {},
});
realm.export({ thing: { name: "thing" } });
"#;

#[test]
fn help_lists_the_command_surface() {
    let root = tempfile::tempdir().expect("temp dir");
    let output = vrealm(root.path(), &["--help"]);
    assert_success(&output);
    let text = stdout(&output);
    for command in ["init", "plan", "apply", "drift", "destroy", "state"] {
        assert!(text.contains(command), "help is missing `{command}`");
    }
}

#[test]
fn final_stderr_redacts_graph_errors_and_hook_resource_names() {
    let root = tempfile::tempdir().unwrap();
    assert_success(&vrealm(root.path(), &["init"]));
    for (command, definition, expected) in [
        (
            "plan",
            r#"dependsOn: ["stderr-test-secret-dependency"]"#,
            "unknown dependency",
        ),
        (
            "apply",
            r#"create() { throw new Error("synthetic failure"); }"#,
            "synthetic failure",
        ),
    ] {
        fs::write(
            root.path().join("vrealm.ts"),
            format!(
                r#"import {{ realm }} from "vael:realm";
            realm.secret("stderr-test-secret");
            realm.resource("stderr-test-secret-resource", {{
                type: "test", inputs: {{}}, {definition}
            }});"#
            ),
        )
        .unwrap();
        let output = vrealm(root.path(), &[command]);
        assert_eq!(output.status.code(), Some(1));
        let error = stderr(&output);
        assert!(error.contains(expected), "{error}");
        assert!(error.contains("[REDACTED]"), "{error}");
        assert!(!error.contains("stderr-test-secret"), "{error}");
    }
}

#[test]
fn full_local_lifecycle() {
    let root = tempfile::tempdir().expect("temp dir");
    let directory = root.path();

    let init = vrealm(
        directory,
        &["init", "--project", "demo", "--stage", "dev", "--dir", "."],
    );
    assert_success(&init);

    let identity = directory.join(".vrealm/identity.age");
    assert!(identity.exists(), "identity file was not created");
    let scope = directory.join("state/demo/dev/scope.key.age");
    assert!(scope.exists(), "scope key was not created");
    assert!(scope.with_file_name("scope.meta.json").exists());

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&identity)
            .expect("identity metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600, "identity file must be owner-only");
    }

    fs::write(directory.join("vrealm.ts"), ENTRY).expect("write entry");

    // Drift on a never-applied resource reports a missing resource.
    let drift = vrealm(
        directory,
        &[
            "drift",
            "--project",
            "demo",
            "--stage",
            "dev",
            "--exit-code",
        ],
    );
    assert_eq!(drift.status.code(), Some(2), "{}", stderr(&drift));

    let plan = vrealm(directory, &["plan", "--project", "demo", "--stage", "dev"]);
    assert_success(&plan);
    assert!(stdout(&plan).contains("create"), "{}", stdout(&plan));

    let plan_json = vrealm(
        directory,
        &["plan", "--project", "demo", "--stage", "dev", "--json"],
    );
    assert_success(&plan_json);
    let document: serde_json::Value = serde_json::from_str(&stdout(&plan_json)).expect("plan json");
    assert_eq!(document["actions"][0]["fqn"], "demo/thing");
    assert_eq!(document["actions"][0]["action"], "create");

    let apply = vrealm(directory, &["apply", "--project", "demo", "--stage", "dev"]);
    assert_success(&apply);
    assert!(stdout(&apply).contains("demo/thing"), "{}", stdout(&apply));

    let list = vrealm(
        directory,
        &["state", "--project", "demo", "--stage", "dev", "list"],
    );
    assert_success(&list);
    assert_eq!(stdout(&list).trim(), "demo/thing");

    let show = vrealm(
        directory,
        &[
            "state",
            "--project",
            "demo",
            "--stage",
            "dev",
            "show",
            "demo/thing",
        ],
    );
    assert_success(&show);
    assert!(stdout(&show).contains("\"fqn\": \"demo/thing\""));

    let index = vrealm(
        directory,
        &[
            "state",
            "--project",
            "demo",
            "--stage",
            "dev",
            "rebuild-index",
        ],
    );
    assert_success(&index);
    assert!(stdout(&index).contains("Indexed 1 resource"));

    let drift = vrealm(
        directory,
        &[
            "drift",
            "--project",
            "demo",
            "--stage",
            "dev",
            "--exit-code",
        ],
    );
    assert_success(&drift);
    assert!(stdout(&drift).contains("No changes."));

    let destroy = vrealm(
        directory,
        &["destroy", "--project", "demo", "--stage", "dev"],
    );
    assert_success(&destroy);
    assert!(stdout(&destroy).contains("demo/thing"));

    let list = vrealm(
        directory,
        &["state", "--project", "demo", "--stage", "dev", "list"],
    );
    assert_success(&list);
    assert!(stdout(&list).contains("No resources"));

    let unlock = vrealm(
        directory,
        &["force-unlock", "--project", "demo", "--stage", "dev"],
    );
    assert_success(&unlock);
}

#[test]
fn init_ignores_identity_without_clobbering_existing_rules() {
    for existing in [None, Some("keep-me\n")] {
        let root = tempfile::tempdir().unwrap();
        assert!(
            Command::new("git")
                .args(["init", "-q"])
                .current_dir(root.path())
                .status()
                .unwrap()
                .success()
        );
        if let Some(existing) = existing {
            fs::write(root.path().join(".gitignore"), existing).unwrap();
        }
        for _ in 0..2 {
            assert_success(&vrealm(root.path(), &["init"]));
            let output = Command::new("git")
                .current_dir(root.path())
                .args([
                    "ls-files",
                    "--others",
                    "--exclude-standard",
                    "--",
                    ".vrealm/identity.age",
                ])
                .output()
                .unwrap();
            assert_success(&output);
            assert!(
                stdout(&output).is_empty(),
                "private identity is not ignored"
            );
        }
        let rules = fs::read_to_string(root.path().join(".gitignore")).unwrap();
        assert!(rules.starts_with(existing.unwrap_or("")));
        assert_eq!(rules.lines().filter(|line| *line == ".vrealm/").count(), 1);
    }
}

#[test]
fn drift_exit_code_tracks_observed_and_missing_remote_on_tracked_resource() {
    let root = tempfile::tempdir().unwrap();
    assert_success(&vrealm(root.path(), &["init"]));
    fs::write(root.path().join("vrealm.ts"), ENTRY).unwrap();
    assert_success(&vrealm(root.path(), &["apply"]));
    let clean = vrealm(root.path(), &["drift", "--exit-code", "--json"]);
    assert_success(&clean);
    let body: serde_json::Value = serde_json::from_str(&stdout(&clean)).unwrap();
    assert_eq!(body["drifted"], false);
    for (replacement, action) in [
        (
            "return { exists: true, outputs: { name: \"changed\" } };",
            "drift",
        ),
        ("return { exists: false };", "drift"),
    ] {
        fs::write(
            root.path().join("vrealm.ts"),
            ENTRY.replace(
                "return { exists: true, outputs: { name: \"thing\" } };",
                replacement,
            ),
        )
        .unwrap();
        let drift = vrealm(root.path(), &["drift", "--exit-code", "--json"]);
        assert_eq!(drift.status.code(), Some(2), "{}", stderr(&drift));
        let body: serde_json::Value = serde_json::from_str(&stdout(&drift)).unwrap();
        assert_eq!(body["drifted"], true);
        assert_eq!(body["actions"][0]["action"], action);
        let human = vrealm(root.path(), &["drift"]);
        assert_success(&human);
        assert!(!stdout(&human).contains("No changes."));
    }
}

#[test]
fn orphan_requires_explicit_state_forget() {
    let root = tempfile::tempdir().unwrap();
    assert_success(&vrealm(root.path(), &["init"]));
    fs::write(root.path().join("vrealm.ts"), ENTRY).unwrap();
    assert_success(&vrealm(root.path(), &["apply"]));
    fs::write(
        root.path().join("vrealm.ts"),
        "import { realm } from 'vael:realm'; realm.export({});",
    )
    .unwrap();
    let apply = vrealm(root.path(), &["apply"]);
    assert_eq!(apply.status.code(), Some(1));
    assert!(stderr(&apply).contains("state forget"));
    assert!(stdout(&vrealm(root.path(), &["state", "list"])).contains("demo/thing"));
    let forget = vrealm(root.path(), &["state", "forget", "demo/thing", "--json"]);
    assert_success(&forget);
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&stdout(&forget)).unwrap()["forgotten"],
        "demo/thing"
    );
    assert_success(&vrealm(root.path(), &["apply"]));
    assert!(stdout(&vrealm(root.path(), &["state", "list"])).contains("No resources"));
}

#[test]
fn typed_consumer_runs_against_embedded_host_not_only_ambient_types() {
    let fixture =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../providers/types/host-contract.test.ts");
    for with_session in [false, true] {
        let root = tempfile::tempdir().unwrap();
        assert_success(&vrealm(root.path(), &["init"]));
        let mut command = Command::new(env!("CARGO_BIN_EXE_vrealm"));
        command
            .current_dir(root.path())
            .arg("apply")
            .arg(&fixture)
            .arg("--json")
            // Explicit synthetic values only; no process-global env mutation.
            .env("AWS_ACCESS_KEY_ID", "fixture-access-id")
            .env("AWS_SECRET_ACCESS_KEY", "fixture-only-not-a-credential")
            .env_remove("AWS_SESSION_TOKEN")
            .env("AZURE_TENANT_ID", "fixture-tenant")
            .env("AZURE_CLIENT_ID", "fixture-client")
            .env("AZURE_CLIENT_SECRET", "fixture-only-not-a-credential");
        if with_session {
            command.env("AWS_SESSION_TOKEN", "fixture-only-not-a-session");
        }
        let output = command.output().unwrap();
        assert_success(&output);
        let body: serde_json::Value = serde_json::from_str(&stdout(&output)).unwrap();
        assert_eq!(body["applied"].as_array().unwrap().len(), 1);
        assert_eq!(body["applied"][0]["fqn"], "contract/consumer");
        let stored = vrealm(
            root.path(),
            &["state", "show", "contract/consumer", "--json"],
        );
        assert_success(&stored);
        let body: serde_json::Value = serde_json::from_str(&stdout(&stored)).unwrap();
        assert_eq!(body["outputs"]["sessionPresent"], with_session);
    }
}

#[test]
fn init_refuses_missing_custom_identity_from_flag_and_environment() {
    for from_env in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let mut command = Command::new(env!("CARGO_BIN_EXE_vrealm"));
        command.current_dir(root.path());
        if from_env {
            command.env("VREALM_AGE_IDENTITY", "unprotected.age");
            command.arg("init");
        } else {
            command.env_remove("VREALM_AGE_IDENTITY");
            command.args(["--identity", "unprotected.age", "init"]);
        }
        let output = command.output().unwrap();
        assert_eq!(output.status.code(), Some(1), "{}", stdout(&output));
        assert!(stderr(&output).contains("custom identity file must already exist"));
        assert!(!root.path().join("unprotected.age").exists());
        assert!(!root.path().join("state").exists());
    }
}

#[test]
fn init_accepts_existing_custom_identity_from_flag_and_environment() {
    for from_env in [false, true] {
        let root = tempfile::tempdir().unwrap();
        assert_success(&vrealm(root.path(), &["init"]));
        // Use a disposable identity generated by the CLI; never inspect its contents.
        fs::copy(
            root.path().join(".vrealm/identity.age"),
            root.path().join("existing.age"),
        )
        .unwrap();
        let mut command = Command::new(env!("CARGO_BIN_EXE_vrealm"));
        command.current_dir(root.path());
        if from_env {
            command.env("VREALM_AGE_IDENTITY", "existing.age");
            command.arg("init");
        } else {
            command.env("VREALM_AGE_IDENTITY", "missing-but-overridden.age");
            command.args(["--identity", "existing.age", "init"]);
        }
        assert_success(&command.output().unwrap());
        assert!(!root.path().join("missing-but-overridden.age").exists());
    }
}

#[test]
fn local_only_edits_are_not_remote_drift_even_with_pending_replacement() {
    let root = tempfile::tempdir().unwrap();
    assert_success(&vrealm(root.path(), &["init"]));
    let source = ENTRY.replace(
        "inputs: { name: \"thing\" },",
        "inputs: { name: \"thing\" }, replaceOnChange: [\"name\"],",
    );
    fs::write(root.path().join("vrealm.ts"), &source).unwrap();
    assert_success(&vrealm(root.path(), &["apply"]));
    for remote_changed in [false, true] {
        let edited = source.replace("inputs: { name: \"thing\" }", "inputs: { name: \"new\" }");
        let edited = if remote_changed {
            edited.replace(
                "exists: true, outputs: { name: \"thing\" }",
                "exists: true, outputs: { name: \"changed\" }",
            )
        } else {
            edited
        };
        fs::write(root.path().join("vrealm.ts"), edited).unwrap();
        let drift = vrealm(root.path(), &["drift", "--exit-code", "--json"]);
        assert_eq!(
            drift.status.code(),
            Some(if remote_changed { 2 } else { 0 }),
            "{}",
            stderr(&drift)
        );
        let body: serde_json::Value = serde_json::from_str(&stdout(&drift)).unwrap();
        assert_eq!(body["drifted"], remote_changed);
        assert_eq!(body["actions"][0]["action"], "replace");
        let human = vrealm(root.path(), &["drift"]);
        assert_success(&human);
        assert_eq!(stdout(&human).contains("No changes."), !remote_changed);
    }
}

fn referenced_replacement(revision: &str, failure: &str) -> String {
    format!(
        r#"import {{ realm }} from "vael:realm";
        const parent = realm.resource("parent", {{
            type: "test.parent", inputs: {{ revision: "{revision}" }},
            replaceOnChange: ["revision"],
            create({{ inputs }}) {{ return {{ outputs: {{ id: inputs.revision }} }}; }},
            delete() {{}}
        }});
        realm.resource("child", {{
            type: "test.child",
            inputs: {{ parentId: parent.output("id"), revision: "{revision}" }},
            replaceOnChange: ["revision"],
            create({{ inputs }}) {{
                if ("{failure}" === "create") throw new Error("child create refused");
                if (inputs.parentId !== "{revision}") throw new Error("wrong new parent");
                return {{ outputs: {{ parentId: inputs.parentId }} }};
            }},
            delete({{ inputs, state }}) {{
                if (inputs.parentId !== state.parentId) throw new Error("wrong old parent");
                if ("{failure}" === "delete") throw new Error("child delete refused");
            }}
        }});"#
    )
}

#[test]
fn referenced_child_replacement_and_fresh_process_retries_keep_old_identity() {
    for (failure, retry) in [
        ("", "apply"),
        ("create", "apply"),
        ("delete", "apply"),
        ("delete", "destroy"),
    ] {
        let root = tempfile::tempdir().unwrap();
        assert_success(&vrealm(root.path(), &["init"]));
        let entry = root.path().join("vrealm.ts");
        fs::write(&entry, referenced_replacement("one", "")).unwrap();
        assert_success(&vrealm(root.path(), &["apply"]));
        let initial = vrealm(root.path(), &["state", "show", "child", "--json"]);
        assert_success(&initial);
        let initial: serde_json::Value = serde_json::from_str(&stdout(&initial)).unwrap();
        assert_eq!(initial["resolvedInputs"]["parentId"], "one");
        assert_eq!(initial["inputs"]["parentId"]["$vaelRef"], "parent");
        fs::write(&entry, referenced_replacement("two", failure)).unwrap();
        let replaced = vrealm(root.path(), &["apply"]);
        if failure.is_empty() {
            assert_success(&replaced);
        } else {
            assert_eq!(replaced.status.code(), Some(1));
            assert!(
                stderr(&replaced).contains(&format!("child {failure} refused")),
                "{}",
                stderr(&replaced)
            );
            let child = vrealm(root.path(), &["state", "show", "child", "--json"]);
            if failure == "delete" {
                assert_success(&child);
                let body: serde_json::Value = serde_json::from_str(&stdout(&child)).unwrap();
                assert_eq!(body["outputs"]["parentId"], "one");
            } else {
                assert_eq!(child.status.code(), Some(1));
            }
            fs::write(&entry, referenced_replacement("two", "")).unwrap();
            // Every CLI invocation is a fresh runtime and secret arena.
            assert_success(&vrealm(root.path(), &[retry]));
            if retry == "destroy" {
                assert!(stdout(&vrealm(root.path(), &["state", "list"])).contains("No resources"));
                continue;
            }
        }
        let child = vrealm(root.path(), &["state", "show", "child", "--json"]);
        assert_success(&child);
        let body: serde_json::Value = serde_json::from_str(&stdout(&child)).unwrap();
        assert_eq!(body["outputs"]["parentId"], "two");
        assert_success(&vrealm(root.path(), &["destroy"]));
    }
}

fn isolated(directory: &Path, args: &[&str], env: &[(&str, &str)]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_vrealm"))
        .current_dir(directory)
        .env_clear()
        .args(args)
        .envs(env.iter().copied())
        .output()
        .unwrap()
}

fn resource_bytes(directory: &Path) -> Vec<Vec<u8>> {
    let mut paths: Vec<_> = fs::read_dir(directory.join("state/default/default/resources"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    paths.sort();
    paths
        .into_iter()
        .map(|path| fs::read(path).unwrap())
        .collect()
}

#[test]
fn multi_provider_password_only_unlock_preserves_resources_and_state_id() {
    let root = tempfile::tempdir().unwrap();
    let directory = root.path();
    assert_success(&isolated(
        directory,
        &["init", "--key-provider", "age"],
        &[],
    ));
    let meta_path = directory.join("state/default/default/scope.meta.json");
    let meta: serde_json::Value = serde_json::from_slice(&fs::read(&meta_path).unwrap()).unwrap();
    let id = meta["stateId"].as_str().unwrap();
    assert_eq!(uuid::Uuid::parse_str(id).unwrap().get_version_num(), 7);
    fs::write(
        directory.join("vrealm.ts"),
        ENTRY.replace(
            "inputs: { name: \"thing\" }",
            "inputs: { name: \"thing\", password: realm.secret(\"synthetic fixture secret\") }",
        ),
    )
    .unwrap();
    assert_success(&isolated(directory, &["apply"], &[]));
    let before = resource_bytes(directory);
    let password = [("VREALM_KEY_PASSWORD", "synthetic break-glass passphrase")];
    assert_success(&isolated(directory, &["key", "add", "password"], &password));
    assert_eq!(resource_bytes(directory), before);
    let list = isolated(directory, &["key", "list"], &[]);
    assert_success(&list);
    assert!(stdout(&list).contains("age "));
    assert!(stdout(&list).contains("password "));
    fs::remove_file(directory.join(".vrealm/identity.age")).unwrap();
    let unavailable = isolated(directory, &["plan"], &[]);
    assert_eq!(unavailable.status.code(), Some(1));
    assert!(stderr(&unavailable).contains("VREALM_KEY_PASSWORD"));
    assert_success(&isolated(directory, &["plan"], &password));
    assert_success(&isolated(directory, &["apply"], &password));
    assert_eq!(resource_bytes(directory), before);
    let wrong = isolated(
        directory,
        &["apply"],
        &[
            ("VREALM_KEY_PROVIDER", "password"),
            ("VREALM_KEY_PASSWORD", "wrong fixture passphrase"),
        ],
    );
    assert_eq!(wrong.status.code(), Some(1));
    assert_eq!(resource_bytes(directory), before);
    assert_success(&isolated(directory, &["init"], &password));
    assert!(
        !directory.join(".vrealm/identity.age").exists(),
        "re-init must not create an unrelated identity"
    );
    let again: serde_json::Value = serde_json::from_slice(&fs::read(meta_path).unwrap()).unwrap();
    assert_eq!(again, meta);
    let stored: serde_json::Value = serde_json::from_slice(
        &fs::read(directory.join("state/default/default/exports.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(stored["$stateId"], id);
    let info = isolated(directory, &["state", "info"], &[]);
    assert_success(&info);
    assert!(stdout(&info).contains(id));
    // The UUID lookup follows exported state after its directory has moved.
    // It does not decrypt or rewrite the source's resource documents.
    fs::rename(
        directory.join("state/default/default"),
        directory.join("state/default/renamed"),
    )
    .unwrap();
    assert_success(&isolated(
        directory,
        &[
            "init",
            "--project",
            "consumer",
            "--key-provider",
            "password",
        ],
        &password,
    ));
    fs::write(directory.join("vrealm.ts"), format!(
        "import {{ realm }} from 'vael:realm'; const source = realm.fromState('id:{id}'); if (!source || source.thing.name !== 'thing' || '$stateId' in source) throw new Error('bad ID lookup'); const named = realm.fromState('default@renamed'); if (named.thing.name !== source.thing.name) throw new Error('named lookup changed'); realm.export({{ name: source.thing.name }});"
    )).unwrap();
    assert_success(&isolated(
        directory,
        &["apply", "--project", "consumer"],
        &password,
    ));
    let exports = isolated(
        directory,
        &["state", "--project", "consumer", "exports"],
        &[],
    );
    assert_success(&exports);
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&stdout(&exports)).unwrap(),
        serde_json::json!({"name": "thing"})
    );
}

#[test]
fn password_and_gcm_init_without_age_and_legacy_age_read_compatibility() {
    let gcm_key = "0a".repeat(32);
    for (kind, env) in [
        (
            "password",
            vec![("VREALM_KEY_PASSWORD", "synthetic initialization passphrase")],
        ),
        ("gcm", vec![("VREALM_KEY_GCM", gcm_key.as_str())]),
    ] {
        let root = tempfile::tempdir().unwrap();
        let output = isolated(root.path(), &["init", "--key-provider", kind], &env);
        assert_success(&output);
        assert!(stdout(&output).contains(kind));
        assert!(!root.path().join(".vrealm/identity.age").exists());
        fs::write(root.path().join("vrealm.ts"), ENTRY).unwrap();
        assert_success(&isolated(root.path(), &["apply"], &env));
        assert_success(&isolated(root.path(), &["plan"], &env));
        assert_success(&isolated(root.path(), &["drift"], &env));
        assert_success(&isolated(root.path(), &["destroy"], &env));
    }
    let root = tempfile::tempdir().unwrap();
    assert_success(&isolated(root.path(), &["init"], &[]));
    fs::write(root.path().join("vrealm.ts"), ENTRY).unwrap();
    assert_success(&isolated(root.path(), &["apply"], &[]));
    let before = resource_bytes(root.path());
    // Synthesize the old on-disk format without opening the private identity.
    fs::remove_file(root.path().join("state/default/default/scope.keys.json")).unwrap();
    let meta_path = root.path().join("state/default/default/scope.meta.json");
    let mut meta: serde_json::Value =
        serde_json::from_slice(&fs::read(&meta_path).unwrap()).unwrap();
    meta.as_object_mut().unwrap().remove("stateId");
    fs::write(&meta_path, serde_json::to_vec(&meta).unwrap()).unwrap();
    assert_success(&isolated(root.path(), &["plan"], &[]));
    assert_success(&isolated(root.path(), &["apply"], &[]));
    let password = [(
        "VREALM_KEY_PASSWORD",
        "synthetic legacy migration passphrase",
    )];
    assert_success(&isolated(
        root.path(),
        &["key", "add", "password"],
        &password,
    ));
    fs::remove_file(root.path().join(".vrealm/identity.age")).unwrap();
    assert_success(&isolated(root.path(), &["init"], &password));
    assert_eq!(resource_bytes(root.path()), before);
    assert!(
        root.path()
            .join("state/default/default/scope.keys.json")
            .exists()
    );
}

#[test]
fn init_refuses_lost_keyring_with_metadata_or_exports_even_without_resources() {
    for evidence in ["scope.meta.json", "exports.json", "both"] {
        let root = tempfile::tempdir().unwrap();
        let password = [("VREALM_KEY_PASSWORD", "original synthetic passphrase")];
        assert_success(&isolated(root.path(), &["init"], &password));
        let scope = root.path().join("state/default/default");
        fs::remove_file(scope.join("scope.keys.json")).unwrap();
        if evidence != "both" {
            let remove = if evidence == "exports.json" {
                "scope.meta.json"
            } else {
                "exports.json"
            };
            fs::remove_file(scope.join(remove)).unwrap();
        }
        let before: Vec<_> = ["scope.meta.json", "exports.json"]
            .map(|name| fs::read(scope.join(name)).ok())
            .into();
        let output = isolated(
            root.path(),
            &["init"],
            &[("VREALM_KEY_PASSWORD", "different synthetic passphrase")],
        );
        assert_eq!(output.status.code(), Some(1), "{}", stdout(&output));
        assert!(
            stderr(&output).contains("restore the original keyring"),
            "{}",
            stderr(&output)
        );
        assert!(!scope.join("scope.keys.json").exists());
        assert!(!root.path().join(".vrealm/identity.age").exists());
        assert_eq!(
            ["scope.meta.json", "exports.json"]
                .map(|name| fs::read(scope.join(name)).ok())
                .to_vec(),
            before
        );
    }
}

#[test]
fn explicit_password_init_ignores_ambient_aws_and_unselected_provider_configuration() {
    for (args, extra) in [
        (vec!["init", "--key-provider", "password"], vec![]),
        (
            vec!["init", "--key-provider", "password"],
            vec![("VREALM_KEY_PROVIDER", "gcp-kms")],
        ),
        (
            vec!["init"],
            vec![
                ("VREALM_KEY_PROVIDER", "password"),
                ("VREALM_AWS_KMS_KEY_ID", "alias/unselected"),
                ("VREALM_GCP_KMS_KEY_NAME", "unselected"),
                ("VREALM_AZURE_KV_TOKEN", "unselected"),
                ("VREALM_AGE_IDENTITY", "unselected.age"),
            ],
        ),
    ] {
        let root = tempfile::tempdir().unwrap();
        let mut env = vec![
            ("VREALM_KEY_PASSWORD", "synthetic passphrase"),
            ("AWS_REGION", "us-east-1"),
        ];
        env.extend(extra);
        let output = isolated(root.path(), &args, &env);
        assert_success(&output);
        assert!(!root.path().join(".vrealm/identity.age").exists());
        let ring: serde_json::Value = serde_json::from_slice(
            &fs::read(root.path().join("state/default/default/scope.keys.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(ring["entries"].as_array().unwrap().len(), 1);
        assert_eq!(ring["entries"][0]["provider"], "password");
    }
}

#[test]
fn root_export_reference_refuses_registration_before_hooks_or_state_writes() {
    for command in ["plan", "apply"] {
        let root = tempfile::tempdir().unwrap();
        assert_success(&isolated(root.path(), &["init"], &[]));
        let scope = root.path().join("state/default/default");
        let names = ["scope.meta.json", "scope.keys.json", "exports.json"];
        let before = names.map(|name| fs::read(scope.join(name)).unwrap());
        fs::write(
            root.path().join("vrealm.ts"),
            r#"import { realm } from "vael:realm";
            realm.resource("thing", { type: "test", inputs: {},
                create() { throw new Error("create hook must not run"); },
                read() { throw new Error("read hook must not run"); } });
            realm.export(realm.ref("thing"));"#,
        )
        .unwrap();
        let output = isolated(root.path(), &[command], &[]);
        assert_eq!(output.status.code(), Some(1));
        assert!(
            stderr(&output).contains("realm.export({ thing: realm.ref(\"thing\") })"),
            "{}",
            stderr(&output)
        );
        assert!(!stderr(&output).contains("hook must not run"));
        assert!(!scope.join("resources").exists());
        assert_eq!(
            names.map(|name| fs::read(scope.join(name)).unwrap()),
            before
        );
    }
}

#[test]
fn password_reinit_ignores_unrelated_missing_age_identity() {
    let root = tempfile::tempdir().unwrap();
    let password = [("VREALM_KEY_PASSWORD", "synthetic passphrase")];
    assert_success(&isolated(root.path(), &["init"], &password));
    let meta = fs::read(root.path().join("state/default/default/scope.meta.json")).unwrap();
    for args in [vec!["init"], vec!["--identity", "unrelated.age", "init"]] {
        assert_success(&isolated(
            root.path(),
            &args,
            &[password[0], ("VREALM_AGE_IDENTITY", "also-unrelated.age")],
        ));
    }
    assert_eq!(
        fs::read(root.path().join("state/default/default/scope.meta.json")).unwrap(),
        meta
    );
    assert!(!root.path().join("unrelated.age").exists());
    assert!(!root.path().join("also-unrelated.age").exists());
}

#[test]
fn legacy_reserved_export_rejects_init_and_key_migration_without_writes() {
    for command in [vec!["init"], vec!["key", "add", "password"]] {
        let root = tempfile::tempdir().unwrap();
        assert_success(&isolated(root.path(), &["init"], &[]));
        let scope = root.path().join("state/default/default");
        fs::remove_file(scope.join("scope.keys.json")).unwrap();
        fs::write(scope.join("scope.meta.json"), r#"{"kid":"legacy"}"#).unwrap();
        fs::write(
            scope.join("exports.json"),
            r#"{"$stateId":"legacy-user-export"}"#,
        )
        .unwrap();
        let names = ["scope.meta.json", "exports.json", "scope.key.age"];
        let before = names.map(|name| fs::read(scope.join(name)).unwrap());
        let output = isolated(
            root.path(),
            &command,
            &[("VREALM_KEY_PASSWORD", "synthetic passphrase")],
        );
        assert_eq!(output.status.code(), Some(1));
        assert!(stderr(&output).contains("$stateId"), "{}", stderr(&output));
        assert_eq!(
            names.map(|name| fs::read(scope.join(name)).unwrap()),
            before
        );
        assert!(!scope.join("scope.keys.json").exists());
        assert_success(&isolated(root.path(), &["state", "exports"], &[]));
    }
}

#[test]
fn reserved_export_refuses_plan_and_apply_before_resource_creation() {
    for command in ["plan", "apply"] {
        let root = tempfile::tempdir().unwrap();
        assert_success(&isolated(root.path(), &["init"], &[]));
        fs::write(
            root.path().join("vrealm.ts"),
            ENTRY.replace(
                "realm.export({ thing: { name: \"thing\" } });",
                "realm.export({ '$stateId': 'user-value' });",
            ),
        )
        .unwrap();
        let output = isolated(root.path(), &[command], &[]);
        assert_eq!(output.status.code(), Some(1));
        assert!(stderr(&output).contains("$stateId"), "{}", stderr(&output));
        assert!(!root.path().join("state/default/default/resources").exists());
    }
}

#[tokio::test]
async fn speculative_age_key_is_resolved_before_hooks_after_external_password_init() {
    use std::sync::Arc;
    use vrealm_core::{InMemoryTelemetrySink, TelemetryEvent};
    use vrealm_js::{EngineConfig, ExecutionMode, OnDrift, VrealmEngine};
    use vrealm_state::AgeParty;

    for reload in [false, true] {
        let root = tempfile::tempdir().unwrap();
        let sink = Arc::new(InMemoryTelemetrySink::new(32));
        let mut engine = VrealmEngine::new(EngineConfig {
            project: "default".into(),
            stage: "default".into(),
            state_root: root.path().into(),
            age_party: AgeParty::generate().unwrap(),
            telemetry_sink: sink.clone(),
        })
        .unwrap();
        let entry = root.path().join("entry.ts");
        fs::write(&entry, r#"import { realm } from 'vael:realm';
            realm.ephemeral("session", { open() { realm.telemetry.log("info", "opened"); return {}; } });
            realm.resource("thing", { type: "test", inputs: {},
                create() { realm.telemetry.log("info", "created"); return { outputs: {} }; } });
        "#).unwrap();
        engine.load(&entry).await.unwrap();
        engine
            .plan(ExecutionMode::Strict, OnDrift::Autofix)
            .await
            .unwrap();
        let logs_before = sink
            .snapshot()
            .iter()
            .filter(|e| matches!(e, TelemetryEvent::Log { .. }))
            .count();
        assert_success(&isolated(
            root.path(),
            &["init"],
            &[("VREALM_KEY_PASSWORD", "synthetic passphrase")],
        ));
        let scope = root.path().join("state/default/default");
        let before = ["scope.meta.json", "scope.keys.json", "exports.json"]
            .map(|name| fs::read(scope.join(name)).unwrap());
        if reload {
            engine.load(&entry).await.unwrap();
        }
        assert!(
            engine
                .apply(ExecutionMode::Strict, OnDrift::Autofix)
                .await
                .is_err()
        );
        assert!(!scope.join("scope.key.age").exists());
        assert!(!scope.join("resources").exists());
        assert_eq!(
            ["scope.meta.json", "scope.keys.json", "exports.json"]
                .map(|name| fs::read(scope.join(name)).unwrap()),
            before
        );
        assert_eq!(
            sink.snapshot()
                .iter()
                .filter(|e| matches!(e, TelemetryEvent::Log { .. }))
                .count(),
            logs_before
        );
    }
}
