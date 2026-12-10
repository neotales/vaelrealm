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
