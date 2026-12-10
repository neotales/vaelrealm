//! Public engine regressions for the M1 lifecycle contract.
use std::{fs, sync::Arc};

use serde_json::{Value, json};
use vrealm_core::{InMemoryTelemetrySink, TelemetryEvent};
use vrealm_js::{EngineConfig, EngineError, ExecutionMode, OnDrift, PlanAction, VrealmEngine};
use vrealm_state::{AgeParty, LocalFsBackend, ResourceIndex, StateBackend};

struct Fixture {
    root: tempfile::TempDir,
    engine: VrealmEngine,
    sink: Arc<InMemoryTelemetrySink>,
}

impl Fixture {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let sink = Arc::new(InMemoryTelemetrySink::new(256));
        let engine = VrealmEngine::new(EngineConfig {
            project: "test".into(),
            stage: "dev".into(),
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
            format!("import {{ realm }} from 'vael:realm';\n{source}"),
        )
        .unwrap();
        self.engine.load(&entry).await.unwrap();
    }

    async fn apply(&mut self) {
        self.engine
            .apply(ExecutionMode::Strict, OnDrift::Autofix)
            .await
            .unwrap();
    }

    fn backend(&self) -> LocalFsBackend {
        LocalFsBackend::new(self.root.path())
    }

    fn record(&self, fqn: &str) -> Option<Value> {
        self.backend().read_resource("test", "dev", fqn).unwrap()
    }

    fn logs(&self) -> Vec<String> {
        self.sink
            .snapshot()
            .into_iter()
            .filter_map(|event| match event {
                TelemetryEvent::Log { message, .. } => Some(message),
                _ => None,
            })
            .collect()
    }
}

#[tokio::test]
async fn secret_outputs_are_sealed_stable_and_restored_as_opaque_handles() {
    let mut f = Fixture::new();
    let source = |revision| {
        format!(
            r#"
        const secret = realm.secret("output-test-secret");
        realm.resource("secret-output", {{
            type: "test", inputs: {{ revision: {revision} }},
            create() {{ return {{ outputs: {{ password: secret }} }}; }},
            read({{ outputs }}) {{
                if (!outputs) return {{ exists: false }};
                if (!outputs.password.$vaelSecret || outputs.password.ct)
                    throw new Error("prior output was not restored as a handle");
                return {{ exists: true, outputs: {{ password: secret }} }};
            }},
            update({{ outputs }}) {{
                if (!outputs.password.$vaelSecret) throw new Error("missing handle");
                return {{ outputs: {{ password: secret }} }};
            }},
            delete({{ outputs }}) {{
                if (!outputs.password.$vaelSecret) throw new Error("missing delete handle");
            }}
        }});
    "#
        )
    };
    f.load(&source(1)).await;
    f.apply().await;
    let before = f.record("secret-output").unwrap();
    assert_eq!(before["outputs"]["password"]["$secret"], "vael:enc:v2");
    assert_eq!(
        before["outputs"]["password"]["alg"],
        vrealm_state::SECRET_ALG
    );
    assert!(!before.to_string().contains("output-test-secret"));
    assert!(!before.to_string().contains("$vaelSecret"));
    // Reload resets the arena; both a no-op and a real rewrite must retain ciphertext.
    f.load(&source(1)).await;
    assert!(
        f.engine
            .plan(ExecutionMode::Strict, OnDrift::Autofix)
            .await
            .unwrap()
            .is_noop()
    );
    f.apply().await;
    assert_eq!(
        f.record("secret-output").unwrap()["outputs"],
        before["outputs"]
    );
    f.load(&source(2)).await;
    f.apply().await;
    assert_eq!(
        f.record("secret-output").unwrap()["outputs"],
        before["outputs"]
    );
    f.engine.destroy().await.unwrap();
}

#[tokio::test]
async fn storage_only_markers_cannot_hide_nested_secret_handles() {
    for marker in ["$secret", "$seal", "$ephemeral", "$ephemeralHash"] {
        let mut f = Fixture::new();
        f.load(&format!(
            r#"realm.resource("forged-envelope", {{
            type: "test", inputs: {{}},
            create() {{ return {{ outputs: {{
                "{marker}": "vael:enc:v2", nested: realm.secret("top-secret")
            }} }}; }}
        }});"#
        ))
        .await;
        let result = f
            .engine
            .apply(ExecutionMode::Strict, OnDrift::Autofix)
            .await;
        assert!(result.is_err(), "accepted storage-only marker {marker}");
        assert!(f.record("forged-envelope").is_none());
    }
}

#[tokio::test]
async fn storage_only_markers_in_nested_inputs_are_rejected_without_writes() {
    let mut f = Fixture::new();
    f.load(
        r#"realm.resource("forged-input", {
        type: "test", inputs: { values: [{
            "$secret": "vael:enc:v2", nested: realm.secret("top-secret")
        }] },
        create() { throw new Error("create must not run"); }
    });"#,
    )
    .await;
    let error = f
        .engine
        .apply(ExecutionMode::Strict, OnDrift::Autofix)
        .await
        .unwrap_err();
    assert!(error.to_string().contains("storage-only secret markers"));
    assert!(f.record("forged-input").is_none());
}

#[tokio::test]
async fn graph_errors_redact_registered_resource_and_dependency_names() {
    let mut f = Fixture::new();
    let entry = f.root.path().join("graph-error.ts");
    fs::write(
        &entry,
        r#"import { realm } from "vael:realm";
        realm.secret("graph-error-test-secret");
        realm.resource("graph-error-test-secret-resource", {
            type: "test", inputs: {},
            dependsOn: ["graph-error-test-secret-dependency"]
        });"#,
    )
    .unwrap();
    let error = f.engine.load(&entry).await.unwrap_err().to_string();
    assert!(error.contains("unknown dependency"), "{error}");
    assert!(!error.contains("graph-error-test-secret"), "{error}");
    assert!(error.contains("[REDACTED]"), "{error}");
}

#[tokio::test]
async fn ephemeral_secrets_cannot_be_persisted_in_outputs() {
    let mut f = Fixture::new();
    f.load(r#"realm.resource("ephemeral-output", {
        type: "test", inputs: {},
        create() { return { outputs: { nested: [realm.ephemeralSecret("transient-test-value")] } }; }
    });"#).await;
    assert!(
        f.engine
            .apply(ExecutionMode::Strict, OnDrift::Autofix)
            .await
            .is_err()
    );
    assert!(f.record("ephemeral-output").is_none());
}

#[tokio::test]
async fn telemetry_redacts_names_keys_values_structured_json_and_errors() {
    let mut f = Fixture::new();
    f.load(
        r#"
        const secret = 'telemetry-"test\nsecret';
        realm.secret(secret);
        const attrs = { [secret]: secret, nested: { [secret]: [secret] } };
        try {
            realm.telemetry.span(secret, attrs, () => { throw new Error(secret); });
        } catch (_) {}
        realm.telemetry.counter(secret, 1, attrs);
        realm.telemetry.histogram(secret, 1.5, attrs);
        realm.telemetry.log("info", secret, attrs);
    "#,
    )
    .await;
    let events = f.sink.snapshot();
    assert_eq!(events.len(), 5);
    let json = serde_json::to_string(&events).unwrap();
    assert!(!json.contains("telemetry-"));
    assert!(json.contains("[REDACTED]"));
}

#[tokio::test]
async fn load_errors_redact_registered_secrets() {
    let mut f = Fixture::new();
    let entry = f.root.path().join("error.ts");
    fs::write(
        &entry,
        r#"import { realm } from "vael:realm";
        realm.secret("load-error-test-secret");
        throw new Error("load-error-test-secret");
    "#,
    )
    .unwrap();
    let error = f.engine.load(&entry).await.unwrap_err().to_string();
    assert!(!error.contains("load-error-test-secret"));
}

#[tokio::test]
async fn json_conversion_omits_undefined_members_without_dropping_explicit_nulls() {
    let mut f = Fixture::new();
    f.load(r#"realm.resource("thing", { type: "test", inputs: {
        omitted: undefined, explicit: null,
        nested: { omitted: undefined, explicit: null }, values: [undefined, null]
    }, create({ inputs }) {
        if ("omitted" in inputs || "omitted" in inputs.nested) throw new Error("undefined became null");
        return { outputs: inputs };
    } });"#).await;
    f.apply().await;
    let expected = json!({
        "explicit": null, "nested": { "explicit": null }, "values": [null, null]
    });
    let record = f.record("thing").unwrap();
    assert_eq!(record["inputs"], expected);
    assert_eq!(record["outputs"], expected);
}

#[tokio::test]
async fn named_export_reference_allows_nested_state_id_from_resource_outputs() {
    let mut f = Fixture::new();
    f.load(
        r#"realm.resource("thing", { type: "test", inputs: {},
        create() { return { outputs: { "$stateId": "resource-value" } }; }
    }); realm.export({ thing: realm.ref("thing") });"#,
    )
    .await;
    f.apply().await;
    assert_eq!(
        f.backend().read_exports("test", "dev").unwrap(),
        Some(json!({"thing": {"$stateId": "resource-value"}}))
    );
}

#[tokio::test]
async fn empty_age_apply_persists_key_before_exports_and_remains_reloadable() {
    let mut f = Fixture::new();
    f.load("realm.export({ name: 'empty' });").await;
    f.apply().await;
    assert!(f.backend().read_scope_key("test", "dev").unwrap().is_some());
    f.load("realm.export({ name: 'empty' });").await;
    f.apply().await;
    assert_eq!(
        f.backend().read_exports("test", "dev").unwrap(),
        Some(json!({"name": "empty"}))
    );
}

#[tokio::test]
async fn explicitly_injected_non_age_key_survives_module_reload() {
    use vrealm_js::UnlockedEngineConfig;
    use vrealm_state::{
        KeyProvider, KeyProviderKind, ProviderEnvironment, ScopeDek, ScopeKeyContext, ScopeKeyring,
    };
    let root = tempfile::tempdir().unwrap();
    let backend = LocalFsBackend::new(root.path());
    let dek = ScopeDek::generate().unwrap();
    let env = ProviderEnvironment::from_pairs([("VREALM_KEY_GCM".into(), "03".repeat(32))]);
    let provider = KeyProvider::new(KeyProviderKind::Gcm, &env, root.path(), None).unwrap();
    let entry = provider
        .wrap(
            &ScopeKeyContext {
                project: "test",
                stage: "dev",
                state_id: None,
            },
            &dek,
        )
        .await
        .unwrap();
    backend
        .write_scope_keyring(
            "test",
            "dev",
            &ScopeKeyring {
                entries: vec![entry],
                ..ScopeKeyring::default()
            },
        )
        .unwrap();
    backend
        .write_scope_meta("test", "dev", &json!({"kid": "injected"}))
        .unwrap();
    let mut engine = VrealmEngine::with_scope_key(UnlockedEngineConfig {
        project: "test".into(),
        stage: "dev".into(),
        state_root: root.path().into(),
        dek,
        kid: "injected".into(),
        telemetry_sink: Arc::new(InMemoryTelemetrySink::new(32)),
    })
    .unwrap();
    let entry = root.path().join("entry.ts");
    fs::write(&entry, r#"import { realm } from 'vael:realm';
        realm.resource("thing", { type: "test", inputs: { secret: realm.secret("synthetic secret") },
            create() { return { outputs: { id: "stable" } }; } });"#).unwrap();
    for _ in 0..2 {
        engine.load(&entry).await.unwrap();
        engine
            .apply(ExecutionMode::Strict, OnDrift::Autofix)
            .await
            .unwrap();
    }
    assert!(!root.path().join("state/test/dev/scope.key.age").exists());
}

#[tokio::test]
async fn failed_delete_retains_record_and_reports_error() {
    let mut f = Fixture::new();
    f.load(
        r#"realm.resource("thing", {
        type: "test.thing", inputs: {},
        create() { return { outputs: { id: "old" } }; },
        delete() { throw new Error("still in use"); },
    });"#,
    )
    .await;
    f.apply().await;
    let before = f.record("thing");
    let error = f.engine.destroy().await.unwrap_err();
    assert!(error.to_string().contains("still in use"));
    assert_eq!(f.record("thing"), before);
}

#[tokio::test]
async fn partial_destroy_reports_only_completed_deletions_and_keeps_retry_state() {
    let mut f = Fixture::new();
    f.load(
        r#"
        realm.resource("z-parent", { type: "test", inputs: {},
            create() { return { outputs: {} }; },
            delete() { throw new Error("parent refused"); } });
        realm.resource("a-child", { type: "test", inputs: {}, dependsOn: ["z-parent"],
            create() { return { outputs: {} }; }, delete() {} });
    "#,
    )
    .await;
    f.apply().await;
    let error = f.engine.destroy().await.unwrap_err();
    assert!(
        matches!(error, EngineError::DestroyFailed { completed, .. } if completed == ["a-child"])
    );
    assert!(f.record("a-child").is_none());
    assert!(f.record("z-parent").is_some());
    let index = ResourceIndex::open(&f.root.path().join(".vrealm/index.sqlite")).unwrap();
    assert!(index.get("a-child").unwrap().is_none());
    assert!(index.get("z-parent").unwrap().is_some());
}

#[tokio::test]
async fn missing_delete_hook_refuses_destroy_and_replace_without_losing_state() {
    let mut f = Fixture::new();
    f.load(
        r#"realm.resource("thing", { type: "test", inputs: { name: "old" },
        replaceOnChange: ["name"], create() { return { outputs: { id: "old" } }; } });"#,
    )
    .await;
    f.apply().await;
    let before = f.record("thing");
    assert!(
        f.engine
            .destroy()
            .await
            .unwrap_err()
            .to_string()
            .contains("delete")
    );
    assert_eq!(f.record("thing"), before);
    f.load(
        r#"realm.resource("thing", { type: "test", inputs: { name: "new" },
        replaceOnChange: ["name"], create() { throw new Error("must not create"); } });"#,
    )
    .await;
    let error = f
        .engine
        .apply(ExecutionMode::Strict, OnDrift::Autofix)
        .await
        .unwrap_err();
    assert!(error.to_string().contains("delete"));
    assert!(!error.to_string().contains("must not create"));
    assert_eq!(f.record("thing"), before);
}

#[tokio::test]
async fn destroy_uses_reverse_dependency_order_not_names() {
    let mut f = Fixture::new();
    f.load(
        r#"
    realm.resource("z-parent", { type: "test", inputs: {},
        create() { return { outputs: {} }; },
        delete() { realm.telemetry.log("info", "parent"); } });
    realm.resource("a-child", { type: "test", inputs: {}, dependsOn: ["z-parent"],
        create() { return { outputs: {} }; },
        delete() { realm.telemetry.log("info", "child"); } });
    "#,
    )
    .await;
    f.apply().await;
    let report = f.engine.destroy().await.unwrap();
    assert_eq!(report.destroyed, ["a-child", "z-parent"]);
    assert_eq!(f.logs(), ["child", "parent"]);
}

#[tokio::test]
async fn orphan_has_stored_type_and_cannot_be_implicitly_forgotten() {
    let mut f = Fixture::new();
    f.load(
        r#"realm.resource("orphan", { type: "test.orphan", inputs: {},
        create() { return { outputs: {} }; }, delete() {} });"#,
    )
    .await;
    f.apply().await;
    f.load("").await;
    let plan = f
        .engine
        .plan(ExecutionMode::Strict, OnDrift::Autofix)
        .await
        .unwrap();
    assert_eq!(plan.actions[0].resource_type, "test.orphan");
    let error = f
        .engine
        .apply(ExecutionMode::Strict, OnDrift::Autofix)
        .await
        .unwrap_err();
    assert!(error.to_string().contains("vrealm state forget"));
    assert!(f.engine.destroy().await.is_err());
    assert!(f.record("orphan").is_some());
}

fn replacement(name: &str, fail_create: bool) -> String {
    format!(
        r#"
    realm.resource("thing", {{ type: "test.thing", inputs: {{ name: "{name}" }},
        replaceOnChange: ["name"],
        create({{ inputs }}) {{
            if ({fail_create}) throw new Error("create refused");
            realm.telemetry.log("info", "create:" + inputs.name);
            return {{ outputs: {{ id: inputs.name }} }};
        }},
        update() {{ throw new Error("replacement must never update"); }},
        delete({{ inputs, state, outputs }}) {{
            if (inputs.name !== state.id || outputs.id !== state.id) throw new Error("wrong old identity");
            realm.telemetry.log("info", "delete:" + inputs.name);
        }}
    }});
    "#
    )
}

#[tokio::test]
async fn provider_type_change_refuses_plan_apply_and_destroy_and_retains_record() {
    let mut f = Fixture::new();
    let source = r#"realm.resource("thing", { type: "test.original", inputs: {},
        create() { return { outputs: { id: "original" } }; },
        read() { throw new Error("must not read changed type"); },
        delete() { realm.telemetry.log("info", "deleted"); } });"#;
    f.load(&source.replace(
        "read() { throw new Error(\"must not read changed type\"); },",
        "",
    ))
    .await;
    f.apply().await;
    let before = f.record("thing");
    f.load(&source.replace("test.original", "test.other")).await;
    let results = [
        f.engine
            .plan(ExecutionMode::Strict, OnDrift::Autofix)
            .await
            .map(|_| ()),
        f.engine
            .apply(ExecutionMode::Strict, OnDrift::Autofix)
            .await
            .map(|_| ()),
        f.engine.destroy().await.map(|_| ()),
    ];
    for result in results {
        let message = result.unwrap_err().to_string();
        assert!(message.contains("type mismatch"), "{message}");
        assert!(message.contains("restore the original type"), "{message}");
        assert!(message.contains("vrealm state forget"), "{message}");
    }
    assert_eq!(f.record("thing"), before);
    assert!(f.logs().is_empty());
}

#[tokio::test]
async fn drift_distinguishes_local_input_edits_from_remote_observations() {
    let mut f = Fixture::new();
    let source = r#"realm.resource("thing", {
        type: "test", inputs: { name: "old", token: realm.secret("fixture-secret") },
        replaceOnChange: ["name"],
        create() { return { outputs: { id: "remote" } }; },
        read() { return { exists: true, outputs: { id: "remote" } }; },
        delete() {} });"#;
    f.load(source).await;
    f.apply().await;
    let before = f.record("thing");
    for remote_changed in [false, true] {
        let edited = source.replace("name: \"old\"", "name: \"new\"");
        let edited = if remote_changed {
            edited.replace(
                "exists: true, outputs: { id: \"remote\" }",
                "exists: true, outputs: { id: \"changed\" }",
            )
        } else {
            edited
        };
        f.load(&edited).await;
        let plan = f.engine.drift().await.unwrap();
        assert!(matches!(plan.actions[0].action, PlanAction::Replace { .. }));
        assert_eq!(plan.has_drift(), remote_changed);
        assert_eq!(f.record("thing"), before);
    }
}

#[tokio::test]
async fn legacy_symbolic_identity_refuses_before_replacing_any_parent() {
    let mut f = Fixture::new();
    let source = r#"
        const parent = realm.resource("parent", {
            type: "test.parent", inputs: { revision: "one" },
            replaceOnChange: ["revision"],
            create({ inputs }) { return { outputs: { id: inputs.revision } }; },
            delete() { realm.telemetry.log("info", "parent deleted"); }
        });
        realm.resource("child", {
            type: "test.child", inputs: { parentId: parent.output("id"), revision: "one" },
            replaceOnChange: ["revision"],
            create({ inputs }) { return { outputs: { parentId: inputs.parentId } }; },
            delete() { realm.telemetry.log("info", "child deleted"); }
        });"#;
    f.load(source).await;
    f.apply().await;
    // Simulate a document written before durable resolved inputs were introduced.
    let mut legacy = f.record("child").unwrap();
    legacy.as_object_mut().unwrap().remove("resolvedInputs");
    f.backend()
        .write_resource("test", "dev", "child", &legacy)
        .unwrap();
    let parent = f.record("parent");
    f.load(&source.replace("\"one\"", "\"two\"")).await;
    let error = f
        .engine
        .apply(ExecutionMode::Strict, OnDrift::Autofix)
        .await
        .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("safe last-applied resolved identity")
    );
    assert_eq!(f.record("parent"), parent);
    assert_eq!(f.record("child"), Some(legacy.clone()));
    assert!(f.logs().is_empty());
    assert!(f.engine.destroy().await.is_err());
    assert_eq!(f.record("parent"), parent);
    assert_eq!(f.record("child"), Some(legacy));
    assert!(f.logs().is_empty());
}

#[tokio::test]
async fn replacement_deletes_old_identity_then_creates_new_identity() {
    let mut f = Fixture::new();
    f.load(&replacement("old", false)).await;
    f.apply().await;
    f.load(&replacement("new", false)).await;
    let report = f
        .engine
        .apply(ExecutionMode::Strict, OnDrift::Autofix)
        .await
        .unwrap();
    assert_eq!(report.applied[0].action, "replace");
    assert_eq!(f.logs(), ["create:old", "delete:old", "create:new"]);
    assert_eq!(f.record("thing").unwrap()["outputs"]["id"], "new");
}

#[tokio::test]
async fn failed_replacement_create_removes_deleted_state_and_index_row() {
    let mut f = Fixture::new();
    f.load(&replacement("old", false)).await;
    f.apply().await;
    f.load(&replacement("new", true)).await;
    let error = f
        .engine
        .apply(ExecutionMode::Strict, OnDrift::Autofix)
        .await
        .unwrap_err();
    assert!(error.to_string().contains("create refused"));
    assert_eq!(f.logs(), ["create:old", "delete:old"]);
    assert!(f.record("thing").is_none());
    let index = ResourceIndex::open(&f.root.path().join(".vrealm/index.sqlite")).unwrap();
    assert!(index.get("thing").unwrap().is_none());
}

#[tokio::test]
async fn fresh_output_reference_plans_applies_exports_and_then_is_noop() {
    let mut f = Fixture::new();
    f.load(r#"
    const parent = realm.resource("z-parent", { type: "test.parent", inputs: {},
        create() { return { outputs: { id: "parent-id" } }; }, delete() {} });
    const child = realm.resource("a-child", { type: "test.child", inputs: { id: parent.output("id") },
        read({ inputs, state }) {
            if (inputs.id !== "parent-id") throw new Error("unresolved read");
            return { exists: !!state, outputs: state };
        },
        create({ inputs }) {
            if (inputs.id !== "parent-id") throw new Error("unresolved create");
            return { outputs: { parent: inputs.id } };
        }, delete() {} });
    realm.export({ child: child.output("parent") });
    "#).await;
    let plan = f
        .engine
        .plan(ExecutionMode::Strict, OnDrift::Autofix)
        .await
        .unwrap();
    assert!(
        plan.actions
            .iter()
            .all(|step| matches!(step.action, PlanAction::Create))
    );
    f.apply().await;
    assert_eq!(
        f.backend().read_exports("test", "dev").unwrap(),
        Some(json!({"child": "parent-id"}))
    );
    let report = f
        .engine
        .apply(ExecutionMode::Strict, OnDrift::Autofix)
        .await
        .unwrap();
    assert!(report.applied.is_empty());
}

#[tokio::test]
async fn ephemeral_outputs_are_memory_only_and_close_on_success_and_failure() {
    for fail in [false, true] {
        let mut f = Fixture::new();
        f.load(&format!(
            r#"
        const session = realm.ephemeral("session", {{
            open() {{ realm.telemetry.log("info", "open"); return {{ id: "session-id" }}; }},
            close(outputs) {{
                if (outputs.id !== "session-id") throw new Error("wrong close argument");
                realm.telemetry.log("info", "close");
            }}
        }});
        realm.resource("thing", {{ type: "test", inputs: {{ session: session.output("id") }},
            read({{ inputs }}) {{
                if (inputs.session !== "session-id") throw new Error("unresolved ephemeral");
                return {{ exists: false }};
            }},
            create({{ inputs }}) {{
                if ({fail}) throw new Error("mutation refused");
                if (inputs.session !== "session-id") throw new Error("unresolved ephemeral");
                return {{ outputs: {{ ok: true }} }};
            }}, delete() {{}}
        }});
        "#
        ))
        .await;
        f.engine
            .plan(ExecutionMode::Strict, OnDrift::Autofix)
            .await
            .unwrap();
        assert_eq!(f.logs(), ["open", "close"]);
        let outcome = f
            .engine
            .apply(ExecutionMode::Strict, OnDrift::Autofix)
            .await;
        assert_eq!(outcome.is_err(), fail);
        assert_eq!(f.logs(), ["open", "close", "open", "close"]);
        assert!(f.record("session").is_none());
        assert!(
            !f.root
                .path()
                .join(
                    f.backend()
                        .resource_rel_path("test", "dev", "session")
                        .unwrap()
                )
                .exists()
        );
        let index = ResourceIndex::open(&f.root.path().join(".vrealm/index.sqlite")).unwrap();
        assert!(index.get("session").unwrap().is_none());
    }
}

#[tokio::test]
async fn from_state_reads_requested_scope_and_rejects_malformed_scope() {
    let mut f = Fixture::new();
    f.backend()
        .write_exports("other", "stage", &json!({"id": "other-id"}))
        .unwrap();
    f.backend()
        .write_exports("test", "dev", &json!({"id": "wrong-id"}))
        .unwrap();
    f.load(
        r#"const value = realm.fromState("other@stage");
        if (value.id !== "other-id") throw new Error("wrong scope");"#,
    )
    .await;
    let entry = f.root.path().join("bad.ts");
    for scope in [
        "other",
        "@stage",
        "other@",
        "other@stage@extra",
        "../other@stage",
    ] {
        fs::write(
            &entry,
            format!("import {{ realm }} from 'vael:realm'; realm.fromState('{scope}');"),
        )
        .unwrap();
        assert!(f.engine.load(&entry).await.is_err(), "accepted {scope}");
    }
}

#[tokio::test]
async fn docker_negotiates_older_and_newer_daemons_before_versioned_calls() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;
    for (advertised, expected) in [("1.48", "1.48"), ("1.55", "1.55"), ("1.99", "1.55")] {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let expected_path = format!("/v{expected}/networks");
        let server = tokio::spawn(async move {
            let mut paths = Vec::new();
            for _ in 0..2 {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut request = Vec::new();
                loop {
                    let mut buf = [0; 4096];
                    let count = stream.read(&mut buf).await.unwrap();
                    assert!(count > 0);
                    request.extend_from_slice(&buf[..count]);
                    if request.windows(4).any(|window| window == b"\r\n\r\n") {
                        break;
                    }
                }
                let request = String::from_utf8(request).unwrap();
                let path = request.split_whitespace().nth(1).unwrap().to_owned();
                let (status, body) = if path == "/version" {
                    (200, json!({"ApiVersion": advertised}).to_string())
                } else if path == expected_path {
                    (200, "[]".to_owned())
                } else {
                    (
                        400,
                        json!({"message": "client version too new"}).to_string(),
                    )
                };
                paths.push(path);
                stream.write_all(format!("HTTP/1.1 {status} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).await.unwrap();
            }
            paths
        });
        let mut f = Fixture::new();
        f.load(&format!(
            r#"
            import {{ docker }} from "vael:realm/docker";
            realm.resource("probe", {{ type: "test", inputs: {{}},
                async read() {{
                    const networks = await docker.listNetworks({{ host: "http://{address}" }});
                    if (networks.length !== 0) throw new Error("unexpected networks");
                    return {{ exists: false }};
                }}
            }});
        "#
        ))
        .await;
        let plan = tokio::time::timeout(
            std::time::Duration::from_secs(10),
            f.engine.plan(ExecutionMode::Strict, OnDrift::Autofix),
        )
        .await
        .unwrap()
        .unwrap();
        assert!(matches!(plan.actions[0].action, PlanAction::Create));
        assert_eq!(
            server.await.unwrap(),
            ["/version", &format!("/v{expected}/networks")]
        );
    }
}

#[tokio::test]
async fn ephemeral_cleanup_unwinds_partial_open_and_preserves_original_failure() {
    let mut f = Fixture::new();
    f.load(
        r#"
        realm.ephemeral("a", {
            open() { return { id: "opened" }; },
            close(outputs) {
                realm.telemetry.log("info", outputs.id);
                throw new Error("cleanup failed");
            }
        });
        realm.ephemeral("b", { open() { throw new Error("open failed"); } });
    "#,
    )
    .await;
    let error = f
        .engine
        .plan(ExecutionMode::Strict, OnDrift::Autofix)
        .await
        .unwrap_err();
    assert!(error.to_string().contains("open failed"));
    assert!(!error.to_string().contains("cleanup failed"));
    assert_eq!(f.logs(), ["opened"]);
    assert!(
        f.backend()
            .list_resources("test", "dev")
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn transient_outputs_and_secret_handles_cannot_enter_exports() {
    for source in [
        r#"const transient = realm.ephemeral("session", {
            open() { return { id: "transient-value" }; },
            close() { realm.telemetry.log("info", "closed"); }
        }); realm.export({ session: transient.output("id") });"#,
        r#"realm.export({ secret: realm.secret("fixture-sensitive-value") });"#,
    ] {
        let mut f = Fixture::new();
        f.load(source).await;
        assert!(
            f.engine
                .apply(ExecutionMode::Strict, OnDrift::Autofix)
                .await
                .is_err()
        );
        assert!(f.backend().read_exports("test", "dev").unwrap().is_none());
        assert!(
            f.backend()
                .list_resources("test", "dev")
                .unwrap()
                .is_empty()
        );
    }
}
