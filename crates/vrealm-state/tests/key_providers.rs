//! Local cryptographic and loopback REST contract tests; no cloud accounts.

use std::{
    collections::BTreeMap,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};

use base64::{
    Engine as _,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use chacha20poly1305::{
    XChaCha20Poly1305, XNonce,
    aead::{Aead, KeyInit, Payload},
};
use serde_json::{Value, json};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};
use vrealm_state::{
    AgeParty, KeyProvider, KeyProviderKind, LocalFsBackend, ProviderEnvironment, ScopeDek,
    ScopeKeyContext, ScopeKeyring, StateBackend, key_provider::resolve,
};
use zeroize::Zeroizing;

fn environment(pairs: &[(&str, &str)]) -> ProviderEnvironment {
    ProviderEnvironment::from_pairs(pairs.iter().map(|(k, v)| ((*k).into(), (*v).into())))
}

fn context() -> ScopeKeyContext<'static> {
    ScopeKeyContext {
        project: "demo",
        stage: "test",
        state_id: Some("019b0700-0000-7000-8000-000000000001"),
    }
}

#[test]
fn creation_rejects_partial_provider_configuration_instead_of_age_fallback() {
    for (pairs, provider) in [
        (vec![("VREALM_GCP_KMS_KEY_NAME", "fixture")], "gcp-kms"),
        (vec![("VREALM_GCP_KMS_TOKEN", "fixture")], "gcp-kms"),
        (vec![("VREALM_GCP_KMS_ENDPOINT", "")], "gcp-kms"),
        (vec![("VREALM_AZURE_KV_KEY_URL", "fixture")], "azure-kv"),
        (vec![("VREALM_AZURE_KV_TOKEN", "fixture")], "azure-kv"),
        (vec![("VREALM_AZURE_KV_ALG", "A256KW")], "azure-kv"),
        (vec![("VREALM_AWS_KMS_KEY_ID", "alias/fixture")], "aws-kms"),
        (
            vec![
                ("VREALM_AWS_KMS_KEY_ID", "alias/fixture"),
                ("AWS_ENDPOINT_URL", "http://127.0.0.1:1"),
                ("AWS_SECRET_ACCESS_KEY", "partial"),
            ],
            "aws-kms",
        ),
        (vec![("VREALM_KEY_PASSWORD", "")], "password"),
        (vec![("VREALM_KEY_GCM_FILE", "")], "gcm"),
        (vec![("VREALM_AGE_RECIPIENTS", "")], "age"),
    ] {
        for explicit in [None, Some(provider.parse().unwrap())] {
            let mut env = environment(&pairs);
            if let Some(kind) = explicit {
                env = env.with_provider(kind);
            }
            let error = env.creation_provider().unwrap_err().to_string();
            assert!(
                error.contains("incomplete") && error.contains(provider),
                "{error}"
            );
        }
    }
    assert_eq!(
        ProviderEnvironment::default().creation_provider().unwrap(),
        KeyProviderKind::Age
    );
    assert_eq!(
        environment(&[
            ("VREALM_AWS_KMS_KEY_ID", "alias/fixture"),
            ("AWS_ENDPOINT_URL", "http://127.0.0.1:1")
        ])
        .creation_provider()
        .unwrap(),
        KeyProviderKind::AwsKms
    );
}

#[test]
fn creation_discovery_ignores_generic_aws_configuration_and_explicit_choices_win() {
    for pairs in [
        vec![("AWS_REGION", "us-east-1")],
        vec![("AWS_ACCESS_KEY_ID", "fixture")],
        vec![
            ("AWS_ENDPOINT_URL", "not-a-url"),
            ("AWS_SECRET_ACCESS_KEY", "fixture"),
            ("AWS_SESSION_TOKEN", "fixture"),
        ],
    ] {
        assert_eq!(
            environment(&pairs).creation_provider().unwrap(),
            KeyProviderKind::Age
        );
    }
    let unrelated = environment(&[
        ("VREALM_AWS_KMS_KEY_ID", "alias/incomplete"),
        ("VREALM_AZURE_KV_TOKEN", "incomplete"),
        ("VREALM_GCP_KMS_KEY_NAME", "incomplete"),
        ("VREALM_KEY_PASSWORD", "synthetic passphrase"),
    ]);
    assert!(unrelated.creation_provider().is_err());
    assert_eq!(
        unrelated
            .clone()
            .with_provider(KeyProviderKind::Password)
            .creation_provider()
            .unwrap(),
        KeyProviderKind::Password
    );
    assert_eq!(
        unrelated
            .with_provider(KeyProviderKind::Age)
            .creation_provider()
            .unwrap(),
        KeyProviderKind::Age
    );
}

#[test]
fn state_id_rejects_non_rfc4122_variants_on_read_write_and_lookup() {
    for id in [
        "00000000-0000-7000-0000-000000000000",
        "00000000-0000-7000-c000-000000000000",
        "00000000-0000-7000-e000-000000000000",
    ] {
        let root = tempfile::tempdir().unwrap();
        let backend = LocalFsBackend::new(root.path());
        assert!(
            backend
                .write_scope_meta("demo", "test", &json!({"stateId": id}))
                .is_err()
        );
        let scope = root.path().join("state/demo/test");
        std::fs::create_dir_all(&scope).unwrap();
        std::fs::write(
            scope.join("scope.meta.json"),
            json!({"stateId": id}).to_string(),
        )
        .unwrap();
        assert!(backend.read_scope_meta("demo", "test").is_err());
        assert!(backend.find_scope_by_id(id).is_err());
    }
}

#[tokio::test]
async fn keyring_rejects_removing_last_mirrored_age_entry_without_writes() {
    let root = tempfile::tempdir().unwrap();
    let backend = LocalFsBackend::new(root.path());
    let (party, private) = AgeParty::generate_with_private_key().unwrap();
    let private = Zeroizing::new(private);
    let dek = ScopeDek::generate().unwrap();
    let env = environment(&[
        ("VREALM_AGE_IDENTITY", &private),
        ("VREALM_KEY_PASSWORD", "synthetic passphrase"),
    ]);
    let mut ring = ScopeKeyring::default();
    for kind in [KeyProviderKind::Age, KeyProviderKind::Password] {
        ring.entries.push(
            KeyProvider::new(kind, &env, root.path(), None)
                .unwrap()
                .wrap(&context(), &dek)
                .await
                .unwrap(),
        );
    }
    backend.write_scope_keyring("demo", "test", &ring).unwrap();
    let before = std::fs::read(root.path().join("state/demo/test/scope.keys.json")).unwrap();
    let mirror = backend.read_scope_key("demo", "test").unwrap().unwrap();
    ring.entries.retain(|e| e.provider != KeyProviderKind::Age);
    let error = backend
        .write_scope_keyring("demo", "test", &ring)
        .unwrap_err()
        .to_string();
    assert!(error.contains("age"), "{error}");
    assert_eq!(
        std::fs::read(root.path().join("state/demo/test/scope.keys.json")).unwrap(),
        before
    );
    assert_eq!(
        backend.read_scope_key("demo", "test").unwrap().unwrap(),
        mirror
    );
    assert_eq!(
        ScopeDek::open_for(&mirror, &party).unwrap().as_bytes(),
        dek.as_bytes()
    );
}

#[tokio::test]
async fn age_password_gcm_roundtrips_reject_wrong_credentials_and_aad() {
    let root = tempfile::tempdir().unwrap();
    let dek = ScopeDek::generate().unwrap();
    let (party, private) = AgeParty::generate_with_private_key().unwrap();
    let private = Zeroizing::new(private);
    let public = party.public_key().unwrap();
    for (kind, good, wrong) in [
        (
            KeyProviderKind::Age,
            environment(&[
                ("VREALM_AGE_IDENTITY", &private),
                ("VREALM_AGE_RECIPIENTS", &public),
            ]),
            environment(&[("VREALM_AGE_IDENTITY", "AGE-SECRET-KEY-invalid")]),
        ),
        (
            KeyProviderKind::Password,
            environment(&[("VREALM_KEY_PASSWORD", "synthetic test passphrase")]),
            environment(&[("VREALM_KEY_PASSWORD", "wrong synthetic passphrase")]),
        ),
        (
            KeyProviderKind::Gcm,
            environment(&[("VREALM_KEY_GCM", &STANDARD.encode([7; 32]))]),
            environment(&[("VREALM_KEY_GCM", &STANDARD.encode([8; 32]))]),
        ),
    ] {
        let provider = KeyProvider::new(kind, &good, root.path(), None).unwrap();
        let entry = provider.wrap(&context(), &dek).await.unwrap();
        let opened = provider.unwrap(&context(), &entry).await.unwrap();
        assert_eq!(opened.as_bytes(), dek.as_bytes());
        let wrong = KeyProvider::new(kind, &wrong, root.path(), None).unwrap();
        assert!(wrong.unwrap(&context(), &entry).await.is_err());
        if kind != KeyProviderKind::Age {
            for other in [
                ScopeKeyContext {
                    project: "other",
                    ..context()
                },
                ScopeKeyContext {
                    stage: "other",
                    ..context()
                },
                ScopeKeyContext {
                    state_id: None,
                    ..context()
                },
                ScopeKeyContext {
                    state_id: Some("019b0700-0000-7000-8000-000000000002"),
                    ..context()
                },
            ] {
                assert!(provider.unwrap(&other, &entry).await.is_err());
            }
            let mut corrupt = entry.clone();
            corrupt.wrapped = STANDARD.encode([0; 48]);
            assert!(provider.unwrap(&context(), &corrupt).await.is_err());
        }
        if kind == KeyProviderKind::Password {
            assert_eq!(entry.metadata["kdf"], "argon2id");
            assert_eq!(STANDARD.decode(&entry.metadata["salt"]).unwrap().len(), 16);
            let mut invalid = entry.clone();
            invalid
                .metadata
                .insert("memory".into(), u32::MAX.to_string());
            assert!(provider.unwrap(&context(), &invalid).await.is_err());
        }
    }
}

#[tokio::test]
async fn file_credentials_hex_key_legacy_and_deterministic_discovery() {
    let root = tempfile::tempdir().unwrap();
    let backend = LocalFsBackend::new(root.path());
    let (party, private) = AgeParty::generate_with_private_key().unwrap();
    let private = Zeroizing::new(private);
    std::fs::create_dir(root.path().join(".vrealm")).unwrap();
    std::fs::write(root.path().join(".vrealm/identity.age"), private.as_bytes()).unwrap();
    let dek = ScopeDek::generate().unwrap();
    backend
        .write_scope_key("demo", "test", &dek.wrap_for(&[&party]).unwrap())
        .unwrap();
    let (opened, kind) = resolve(
        &backend,
        "demo",
        "test",
        None,
        &ProviderEnvironment::default(),
    )
    .await
    .unwrap();
    assert_eq!(kind, KeyProviderKind::Age);
    assert_eq!(opened.as_bytes(), dek.as_bytes());
    let mut ring = ScopeKeyring::read(&backend, "demo", "test")
        .unwrap()
        .unwrap();
    std::fs::write(
        root.path().join("password.fixture"),
        "synthetic file passphrase\n",
    )
    .unwrap();
    std::fs::write(
        root.path().join("gcm.fixture"),
        format!("{}\n", "09".repeat(32)),
    )
    .unwrap();
    let env = environment(&[
        ("VREALM_KEY_PASSWORD_FILE", "password.fixture"),
        ("VREALM_KEY_GCM_FILE", "gcm.fixture"),
    ]);
    let scope = ScopeKeyContext {
        state_id: None,
        ..context()
    };
    for kind in [KeyProviderKind::Password, KeyProviderKind::Gcm] {
        ring.entries.push(
            KeyProvider::new(kind, &env, root.path(), None)
                .unwrap()
                .wrap(&scope, &dek)
                .await
                .unwrap(),
        );
    }
    backend.write_scope_keyring("demo", "test", &ring).unwrap();
    std::fs::remove_file(root.path().join(".vrealm/identity.age")).unwrap();
    let (opened, kind) = resolve(&backend, "demo", "test", None, &env).await.unwrap();
    assert_eq!(kind, KeyProviderKind::Password);
    assert_eq!(opened.as_bytes(), dek.as_bytes());
    // Wrong password does not block another configured entry during discovery.
    let env = environment(&[
        ("VREALM_KEY_PASSWORD", "incorrect"),
        ("VREALM_KEY_GCM", &"09".repeat(32)),
    ]);
    assert_eq!(
        resolve(&backend, "demo", "test", None, &env)
            .await
            .unwrap()
            .1,
        KeyProviderKind::Gcm
    );
    assert!(
        resolve(
            &backend,
            "demo",
            "test",
            None,
            &env.clone().with_provider(KeyProviderKind::Password)
        )
        .await
        .is_err()
    );
    let error = resolve(
        &backend,
        "demo",
        "test",
        None,
        &ProviderEnvironment::default(),
    )
    .await
    .unwrap_err()
    .to_string();
    for help in [
        "age:",
        "password:",
        "gcm:",
        "VREALM_KEY_PASSWORD",
        "VREALM_KEY_GCM",
    ] {
        assert!(error.contains(help));
    }
    // A malformed authoritative keyring cannot downgrade to the legacy file.
    std::fs::write(root.path().join("state/demo/test/scope.keys.json"), "{}").unwrap();
    assert!(resolve(&backend, "demo", "test", None, &env).await.is_err());
}

#[test]
fn immutable_state_id_exports_discovery_and_duplicates() {
    let root = tempfile::tempdir().unwrap();
    let backend = LocalFsBackend::new(root.path());
    let id = uuid::Uuid::now_v7().to_string();
    backend
        .write_scope_meta("demo", "test", &json!({"stateId": id}))
        .unwrap();
    backend
        .write_scope_meta("demo", "test", &json!({"stateId": id, "kid": "dek"}))
        .unwrap();
    assert!(
        backend
            .write_scope_meta("demo", "test", &json!({}))
            .is_err()
    );
    assert!(
        backend
            .write_scope_meta(
                "demo",
                "test",
                &json!({"stateId": uuid::Uuid::now_v7().to_string()})
            )
            .is_err()
    );
    backend
        .write_exports("demo", "test", &json!({"name": "value"}))
        .unwrap();
    assert_eq!(
        backend.read_exports("demo", "test").unwrap(),
        Some(json!({"name": "value"}))
    );
    let stored: Value = serde_json::from_slice(
        &std::fs::read(root.path().join("state/demo/test/exports.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(stored["$stateId"], id);
    assert_eq!(
        backend.find_scope_by_id(&id).unwrap(),
        Some(("demo".into(), "test".into()))
    );
    std::fs::rename(
        root.path().join("state/demo/test"),
        root.path().join("state/demo/renamed"),
    )
    .unwrap();
    assert_eq!(
        backend.find_scope_by_id(&id).unwrap(),
        Some(("demo".into(), "renamed".into()))
    );
    backend
        .write_scope_meta("other", "test", &json!({"stateId": id}))
        .unwrap();
    assert!(backend.find_scope_by_id(&id).is_err());
    assert!(backend.find_scope_by_id("../../invalid").is_err());
}

struct Mock {
    endpoint: String,
    count: Arc<AtomicUsize>,
    alias_moved: Arc<AtomicBool>,
    key_response: Arc<AtomicUsize>,
    status: Arc<AtomicUsize>,
    task: tokio::task::JoinHandle<()>,
}
impl Drop for Mock {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn mock(kind: KeyProviderKind, redirect: bool) -> Mock {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let endpoint = format!("http://{}", listener.local_addr().unwrap());
    let count = Arc::new(AtomicUsize::new(0));
    let seen = count.clone();
    let alias_moved = Arc::new(AtomicBool::new(false));
    let moved = alias_moved.clone();
    let key_response = Arc::new(AtomicUsize::new(0));
    let response_mode = key_response.clone();
    let status = Arc::new(AtomicUsize::new(0));
    let forced_status = status.clone();
    let task = tokio::spawn(async move {
        loop {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = Vec::new();
            let header_end = loop {
                let mut buffer = [0; 2048];
                let read = socket.read(&mut buffer).await.unwrap();
                assert_ne!(read, 0);
                request.extend_from_slice(&buffer[..read]);
                if let Some(index) = request.windows(4).position(|w| w == b"\r\n\r\n") {
                    break index + 4;
                }
                assert!(request.len() < 65536);
            };
            let header = String::from_utf8(request[..header_end].to_vec()).unwrap();
            let lines: Vec<_> = header.lines().collect();
            let headers: BTreeMap<_, _> = lines
                .iter()
                .skip(1)
                .filter_map(|line| line.split_once(':'))
                .map(|(k, v)| (k.to_ascii_lowercase(), v.trim().to_string()))
                .collect();
            let len: usize = headers["content-length"].parse().unwrap();
            while request.len() < header_end + len {
                let mut buffer = [0; 2048];
                let read = socket.read(&mut buffer).await.unwrap();
                assert_ne!(read, 0);
                request.extend_from_slice(&buffer[..read]);
            }
            let body: Value =
                serde_json::from_slice(&request[header_end..header_end + len]).unwrap();
            seen.fetch_add(1, Ordering::SeqCst);
            let (mut status, mut reply) = if redirect {
                (307, json!({}))
            } else {
                mock_reply(
                    kind,
                    lines[0],
                    &headers,
                    &body,
                    moved.load(Ordering::SeqCst),
                )
            };
            match response_mode.load(Ordering::SeqCst) {
                1 => {
                    reply["KeyId"] = json!("alias/fixture");
                }
                2 => {
                    reply.as_object_mut().unwrap().remove("KeyId");
                }
                _ => {}
            }
            let forced = forced_status.load(Ordering::SeqCst);
            if forced != 0 {
                status = forced as u16;
            }
            let reply = serde_json::to_vec(&reply).unwrap();
            socket.write_all(format!("HTTP/1.1 {status} Mock\r\nContent-Length: {}\r\nConnection: close\r\nLocation: /redirected\r\n\r\n", reply.len()).as_bytes()).await.unwrap();
            socket.write_all(&reply).await.unwrap();
        }
    });
    Mock {
        endpoint,
        count,
        alias_moved,
        key_response,
        status,
        task,
    }
}

fn mock_reply(
    kind: KeyProviderKind,
    path: &str,
    headers: &BTreeMap<String, String>,
    body: &Value,
    alias_moved: bool,
) -> (u16, Value) {
    let (encrypt, input, output, aad, urlsafe) = match kind {
        KeyProviderKind::AwsKms => {
            assert!(path.starts_with("POST / HTTP/1.1"));
            assert_eq!(headers["content-type"], "application/x-amz-json-1.1");
            if let Some(auth) = headers.get("authorization") {
                assert!(auth.starts_with("AWS4-HMAC-SHA256 Credential=fixture-access/"));
                assert!(auth.contains("/us-east-1/kms/aws4_request"));
                assert!(auth.contains("x-amz-security-token"));
                assert_eq!(headers["x-amz-security-token"], "fixture-session");
                assert_eq!(headers["x-amz-date"].len(), 16);
            }
            assert!(
                [
                    AWS_KEY_ARN,
                    "alias/fixture",
                    "arn:aws:kms:us-east-1:000000000000:alias/fixture"
                ]
                .contains(&body["KeyId"].as_str().unwrap())
            );
            let enc = headers["x-amz-target"] == "TrentService.Encrypt";
            assert!(enc || headers["x-amz-target"] == "TrentService.Decrypt");
            (
                enc,
                if enc { "Plaintext" } else { "CiphertextBlob" },
                if enc { "CiphertextBlob" } else { "Plaintext" },
                serde_json::to_vec(&body["EncryptionContext"]).unwrap(),
                false,
            )
        }
        KeyProviderKind::AzureKv => {
            assert_eq!(headers["authorization"], "Bearer fixture-token");
            assert!(["RSA-OAEP-256", "A256KW"].contains(&body["alg"].as_str().unwrap()));
            let enc = path.contains("/wrapkey?");
            assert!(path.contains("/keys/fixture/version/"));
            assert!(path.contains("?api-version=7.4 "));
            (enc, "value", "value", Vec::new(), true)
        }
        KeyProviderKind::GcpKms => {
            assert_eq!(headers["authorization"], "Bearer fixture-token");
            assert!(path.starts_with(
                "POST /v1/projects/fixture/locations/global/keyRings/fixture/cryptoKeys/fixture:"
            ));
            let enc = path.contains(":encrypt ");
            assert!(enc || path.contains(":decrypt "));
            (
                enc,
                if enc { "plaintext" } else { "ciphertext" },
                if enc { "ciphertext" } else { "plaintext" },
                STANDARD
                    .decode(body["additionalAuthenticatedData"].as_str().unwrap())
                    .unwrap(),
                false,
            )
        }
        _ => panic!("not a cloud provider"),
    };
    let input = body[input].as_str().unwrap();
    let bytes = if urlsafe {
        URL_SAFE_NO_PAD.decode(input).unwrap()
    } else {
        STANDARD.decode(input).unwrap()
    };
    // Repointing an alias changes the selected key, but the old ARN stays enabled.
    let repointed = kind == KeyProviderKind::AwsKms
        && alias_moved
        && body["KeyId"]
            .as_str()
            .is_some_and(|key| key.starts_with("alias/") || key.contains(":alias/"));
    let cipher = XChaCha20Poly1305::new_from_slice(&[if repointed { 5 } else { 3 }; 32]).unwrap();
    let payload = Payload {
        msg: &bytes,
        aad: &aad,
    };
    let result = if encrypt {
        cipher.encrypt(&XNonce::from([4; 24]), payload)
    } else {
        cipher.decrypt(&XNonce::from([4; 24]), payload)
    };
    let (status, mut reply) = match result {
        Ok(bytes) => (
            200,
            json!({output: if urlsafe { URL_SAFE_NO_PAD.encode(bytes) } else { STANDARD.encode(bytes) }}),
        ),
        Err(_) => (400, json!({"error": "authentication rejected"})),
    };
    if kind == KeyProviderKind::AwsKms {
        reply["KeyId"] = json!(if repointed {
            "arn:aws:kms:us-east-1:000000000000:key/repointed-fixture"
        } else {
            AWS_KEY_ARN
        });
    }
    (status, reply)
}

const AWS_KEY_ARN: &str = "arn:aws:kms:us-east-1:000000000000:key/original-fixture";

#[tokio::test]
async fn aws_legacy_alias_entries_recover_with_explicit_concrete_arn() {
    let root = tempfile::tempdir().unwrap();
    let mock = mock(KeyProviderKind::AwsKms, false).await;
    let env = cloud_env(KeyProviderKind::AwsKms, &mock.endpoint, false, "");
    let provider = KeyProvider::new(KeyProviderKind::AwsKms, &env, root.path(), None).unwrap();
    let dek = ScopeDek::generate().unwrap();
    let pinned = provider.wrap(&context(), &dek).await.unwrap();
    for alias in [
        "alias/fixture",
        "arn:aws:kms:us-east-1:000000000000:alias/fixture",
    ] {
        mock.alias_moved.store(false, Ordering::SeqCst);
        // The previous v1 writer saved the requested alias rather than Encrypt's ARN.
        let mut legacy = pinned.clone();
        legacy.metadata.insert("key_id".into(), alias.into());
        assert_eq!(
            provider
                .unwrap(&context(), &legacy)
                .await
                .unwrap()
                .as_bytes(),
            dek.as_bytes()
        );
        mock.alias_moved.store(true, Ordering::SeqCst);
        assert!(provider.unwrap(&context(), &legacy).await.is_err());
        let recovery = environment(&[
            ("VREALM_AWS_KMS_KEY_ID", AWS_KEY_ARN),
            ("AWS_ENDPOINT_URL", &mock.endpoint),
        ]);
        let recovery =
            KeyProvider::new(KeyProviderKind::AwsKms, &recovery, root.path(), None).unwrap();
        let recovered = recovery.unwrap(&context(), &legacy).await.unwrap();
        assert_eq!(recovered.as_bytes(), dek.as_bytes());
        // Rewrapping the same DEK persists the pin without rotating field keys.
        let repaired = recovery.wrap(&context(), &recovered).await.unwrap();
        assert_eq!(repaired.metadata["key_id"], AWS_KEY_ARN);
        assert_eq!(
            provider
                .unwrap(&context(), &repaired)
                .await
                .unwrap()
                .as_bytes(),
            dek.as_bytes()
        );
    }
}

#[tokio::test]
async fn aws_pins_concrete_arn_and_decrypts_after_alias_moves() {
    let root = tempfile::tempdir().unwrap();
    let mock = mock(KeyProviderKind::AwsKms, false).await;
    let env = cloud_env(KeyProviderKind::AwsKms, &mock.endpoint, false, "");
    let provider = KeyProvider::new(KeyProviderKind::AwsKms, &env, root.path(), None).unwrap();
    let dek = ScopeDek::generate().unwrap();
    let entry = provider.wrap(&context(), &dek).await.unwrap();
    assert_eq!(entry.metadata["key_id"], AWS_KEY_ARN);
    mock.alias_moved.store(true, Ordering::SeqCst);
    assert_eq!(
        provider
            .unwrap(&context(), &entry)
            .await
            .unwrap()
            .as_bytes(),
        dek.as_bytes()
    );
    // Recovery can explicitly select the original concrete ARN instead of the alias.
    let recovery = environment(&[
        ("VREALM_AWS_KMS_KEY_ID", AWS_KEY_ARN),
        ("AWS_ENDPOINT_URL", &mock.endpoint),
    ]);
    let recovery = KeyProvider::new(KeyProviderKind::AwsKms, &recovery, root.path(), None).unwrap();
    assert_eq!(
        recovery
            .unwrap(&context(), &entry)
            .await
            .unwrap()
            .as_bytes(),
        dek.as_bytes()
    );
    let unrelated = environment(&[
        (
            "VREALM_AWS_KMS_KEY_ID",
            "arn:aws:kms:us-east-1:000000000000:key/other-fixture",
        ),
        ("AWS_ENDPOINT_URL", &mock.endpoint),
    ]);
    let unrelated =
        KeyProvider::new(KeyProviderKind::AwsKms, &unrelated, root.path(), None).unwrap();
    assert_eq!(
        unrelated
            .unwrap(&context(), &entry)
            .await
            .unwrap()
            .as_bytes(),
        dek.as_bytes(),
        "an explicit different ARN must not override an already pinned entry"
    );
    assert_eq!(mock.count.load(Ordering::SeqCst), 4);
}

#[tokio::test]
async fn aws_refuses_alias_or_missing_key_arn_in_encrypt_response() {
    let root = tempfile::tempdir().unwrap();
    let mock = mock(KeyProviderKind::AwsKms, false).await;
    let env = cloud_env(KeyProviderKind::AwsKms, &mock.endpoint, false, "");
    let provider = KeyProvider::new(KeyProviderKind::AwsKms, &env, root.path(), None).unwrap();
    let dek = ScopeDek::generate().unwrap();
    for mode in [1, 2] {
        mock.key_response.store(mode, Ordering::SeqCst);
        assert!(provider.wrap(&context(), &dek).await.is_err());
    }
}

#[tokio::test]
async fn cloud_service_failures_are_not_retried() {
    let root = tempfile::tempdir().unwrap();
    let dek = ScopeDek::generate().unwrap();
    for status in [429, 500, 503] {
        let mock = mock(KeyProviderKind::AwsKms, false).await;
        mock.status.store(status, Ordering::SeqCst);
        let env = cloud_env(KeyProviderKind::AwsKms, &mock.endpoint, false, "");
        let provider = KeyProvider::new(KeyProviderKind::AwsKms, &env, root.path(), None).unwrap();
        assert!(provider.wrap(&context(), &dek).await.is_err());
        assert_eq!(mock.count.load(Ordering::SeqCst), 1);
    }
}

fn cloud_env(
    kind: KeyProviderKind,
    endpoint: &str,
    signed: bool,
    algorithm: &str,
) -> ProviderEnvironment {
    let mut pairs = match kind {
        KeyProviderKind::AwsKms => vec![
            ("VREALM_AWS_KMS_KEY_ID".into(), "alias/fixture".into()),
            ("AWS_ENDPOINT_URL".into(), endpoint.into()),
        ],
        KeyProviderKind::AzureKv => vec![
            (
                "VREALM_AZURE_KV_KEY_URL".into(),
                format!("{endpoint}/keys/fixture/version"),
            ),
            ("VREALM_AZURE_KV_TOKEN".into(), "fixture-token".into()),
            ("VREALM_AZURE_KV_ALG".into(), algorithm.into()),
        ],
        KeyProviderKind::GcpKms => vec![
            (
                "VREALM_GCP_KMS_KEY_NAME".into(),
                "projects/fixture/locations/global/keyRings/fixture/cryptoKeys/fixture".into(),
            ),
            ("VREALM_GCP_KMS_ENDPOINT".into(), endpoint.into()),
            ("VREALM_GCP_KMS_TOKEN".into(), "fixture-token".into()),
        ],
        _ => unreachable!(),
    };
    if signed {
        pairs.extend([
            ("AWS_ACCESS_KEY_ID".into(), "fixture-access".into()),
            ("AWS_SECRET_ACCESS_KEY".into(), "fixture-secret".into()),
            ("AWS_SESSION_TOKEN".into(), "fixture-session".into()),
        ]);
    }
    ProviderEnvironment::from_pairs(pairs)
}

#[tokio::test]
async fn cloud_rest_roundtrips_scope_binding_and_redirect_refusal() {
    let root = tempfile::tempdir().unwrap();
    let dek = ScopeDek::generate().unwrap();
    for (kind, signed, algorithm) in [
        (KeyProviderKind::AwsKms, false, ""),
        (KeyProviderKind::AwsKms, true, ""),
        (KeyProviderKind::AzureKv, false, "RSA-OAEP-256"),
        (KeyProviderKind::AzureKv, false, "A256KW"),
        (KeyProviderKind::GcpKms, false, ""),
    ] {
        let mock = mock(kind, false).await;
        let env = cloud_env(kind, &mock.endpoint, signed, algorithm);
        let provider = KeyProvider::new(kind, &env, root.path(), None).unwrap();
        let entry = provider.wrap(&context(), &dek).await.unwrap();
        assert_eq!(
            provider
                .unwrap(&context(), &entry)
                .await
                .unwrap()
                .as_bytes(),
            dek.as_bytes()
        );
        assert!(
            provider
                .unwrap(
                    &ScopeKeyContext {
                        stage: "other",
                        ..context()
                    },
                    &entry
                )
                .await
                .is_err()
        );
        assert!(
            provider
                .unwrap(
                    &ScopeKeyContext {
                        state_id: None,
                        ..context()
                    },
                    &entry
                )
                .await
                .is_err()
        );
        assert_eq!(mock.count.load(Ordering::SeqCst), 4);
        if kind == KeyProviderKind::AwsKms {
            assert_eq!(
                entry.metadata["authentication"],
                if signed {
                    "sigv4"
                } else {
                    "unsigned-loopback-emulator"
                }
            );
        }
        let redirect = self::mock(kind, true).await;
        let env = cloud_env(kind, &redirect.endpoint, signed, algorithm);
        let provider = KeyProvider::new(kind, &env, root.path(), None).unwrap();
        assert!(provider.wrap(&context(), &dek).await.is_err());
        assert_eq!(
            redirect.count.load(Ordering::SeqCst),
            1,
            "must not follow redirects"
        );
    }
}

#[tokio::test]
async fn cloud_rejects_insecure_nonloopback_and_missing_credentials_before_send() {
    let root = tempfile::tempdir().unwrap();
    let dek = ScopeDek::generate().unwrap();
    // Reserved documentation address, not a real endpoint.
    for kind in [
        KeyProviderKind::AwsKms,
        KeyProviderKind::AzureKv,
        KeyProviderKind::GcpKms,
    ] {
        let env = cloud_env(kind, "http://192.0.2.1", false, "RSA-OAEP-256");
        let provider = KeyProvider::new(kind, &env, root.path(), None).unwrap();
        assert!(provider.wrap(&context(), &dek).await.is_err());
    }
    let env = environment(&[("VREALM_AWS_KMS_KEY_ID", "alias/fixture")]);
    let provider = KeyProvider::new(KeyProviderKind::AwsKms, &env, root.path(), None).unwrap();
    assert!(provider.wrap(&context(), &dek).await.is_err());
}
