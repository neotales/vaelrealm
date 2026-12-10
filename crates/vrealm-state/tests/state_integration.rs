//! Proofs for scope-key wrapping, field AEAD, locks, and the derived index.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use vrealm_state::{AgeParty, FieldCipher, LocalFsBackend, ScopeDek, StateBackend, StateError};

struct TempRoot(PathBuf);

impl TempRoot {
    fn new() -> Self {
        static NEXT_ROOT: AtomicU64 = AtomicU64::new(0);
        let sequence = NEXT_ROOT.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "vrealm-test-{nanos}-{}-{sequence}",
            std::process::id()
        ));
        fs::create_dir(&path).expect("exclusive temp root");
        Self(path)
    }
}

impl Drop for TempRoot {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn document() -> serde_json::Value {
    serde_json::json!({
        "fqn": "prod/edge/dns/api-record",
        "inputs": {
            "name": "api",
            "webhookAuth": { "$seal": "vaelrealm-secret-plaintext-hunter2" },
            "token": { "$seal": "second-secret-value" },
            "dbBootstrapPassword": { "$ephemeral": "bootstrap-secret" }
        }
    })
}

#[test]
fn colliding_fqn_hints_never_alias_and_identity_mismatch_is_non_destructive() {
    let root = TempRoot::new();
    let backend = LocalFsBackend::new(&root.0);
    let first = "a/b";
    let second = "a_b";
    let first_path = backend.resource_rel_path("proj", "prod", first).unwrap();
    let second_path = backend.resource_rel_path("proj", "prod", second).unwrap();
    assert_ne!(first_path, second_path);
    for fqn in [first, second] {
        backend
            .write_resource("proj", "prod", fqn, &serde_json::json!({"fqn":fqn}))
            .unwrap();
        assert_eq!(
            backend.read_resource("proj", "prod", fqn).unwrap().unwrap()["fqn"],
            fqn
        );
    }
    backend.delete_resource("proj", "prod", first).unwrap();
    assert!(
        backend
            .read_resource("proj", "prod", second)
            .unwrap()
            .is_some()
    );
    // A state editor cannot cause reads/deletes to operate under another identity.
    fs::write(root.0.join(&second_path), r#"{"fqn":"other"}"#).unwrap();
    assert!(matches!(
        backend.read_resource("proj", "prod", second),
        Err(StateError::FqnMismatch)
    ));
    assert!(matches!(
        backend.delete_resource("proj", "prod", second),
        Err(StateError::FqnMismatch)
    ));
    assert!(root.0.join(second_path).exists());
}

#[test]
fn legacy_resource_names_and_cipher_contexts_fail_closed() {
    let root = TempRoot::new();
    let backend = LocalFsBackend::new(&root.0);
    let directory = root.0.join("state/proj/prod/resources");
    fs::create_dir_all(&directory).unwrap();
    let old = directory.join(format!(
        "{}__a_b.json",
        vrealm_state::scope_hash("proj", "prod")
    ));
    fs::write(&old, r#"{"fqn":"a/b"}"#).unwrap();
    assert!(matches!(
        backend.read_resource("proj", "prod", "a/b"),
        Err(StateError::LegacyLayout)
    ));
    assert!(matches!(
        backend.delete_resource("proj", "prod", "a/b"),
        Err(StateError::LegacyLayout)
    ));
    assert!(matches!(
        backend.list_resources("proj", "prod"),
        Err(StateError::LegacyLayout)
    ));
    assert!(old.exists());
    let dek = ScopeDek::generate().unwrap();
    let cipher = FieldCipher::new("proj", "prod", "a/b", "kid", &dek);
    let mut envelope = cipher
        .seal_json(&serde_json::json!({"password":{"$seal":"value"}}), None)
        .unwrap();
    envelope["password"]["$secret"] = serde_json::json!("vael:enc:v1");
    assert!(matches!(
        cipher.open_json(&envelope),
        Err(StateError::InvalidEnvelope)
    ));
}

#[test]
fn encrypted_state_round_trip_preserve_and_fail_closed() {
    let dek = ScopeDek::generate().expect("dek");
    let alice = AgeParty::generate().expect("alice");
    let bob = AgeParty::generate().expect("bob");
    let stranger = AgeParty::generate().expect("stranger");
    let wrapped = dek.wrap_for(&[&alice, &bob]).expect("wrap");

    let root = TempRoot::new();
    let backend = LocalFsBackend::new(&root.0);
    backend
        .write_scope_key("proj", "prod", &wrapped)
        .expect("write key");
    let stored = backend
        .read_scope_key("proj", "prod")
        .expect("read key")
        .expect("key present");
    assert_eq!(stored, wrapped);
    let opened = ScopeDek::open_for(&stored, &bob).expect("bob");
    assert_eq!(opened.as_bytes(), dek.as_bytes());
    let rejected = ScopeDek::open_for(&stored, &stranger).expect_err("stranger");
    assert!(matches!(rejected, StateError::AgeRejected));
    assert!(!rejected.to_string().contains("AGE-SECRET"));

    let cipher = FieldCipher::new("proj", "prod", "prod/edge/dns/api-record", "dek-1", &dek);
    let plain = document();
    let sealed = cipher.seal_json(&plain, None).expect("seal");
    assert_eq!(
        cipher.open_json(&sealed).expect("open")["inputs"]["name"],
        "api"
    );
    assert_eq!(
        cipher.open_json(&sealed).expect("open")["inputs"]["webhookAuth"]["$seal"],
        "vaelrealm-secret-plaintext-hunter2"
    );
    assert!(sealed.to_string().contains("hmac-blake3:"));
    assert!(!sealed.to_string().contains("bootstrap-secret"));
    assert!(!sealed.to_string().contains("hunter2"));

    let mut edited = plain.clone();
    edited["inputs"]["name"] = serde_json::json!("edge");
    let preserved = cipher.seal_json(&edited, Some(&sealed)).expect("preserve");
    assert_eq!(
        preserved["inputs"]["webhookAuth"]["nonce"],
        sealed["inputs"]["webhookAuth"]["nonce"]
    );
    assert_eq!(
        preserved["inputs"]["webhookAuth"]["ct"],
        sealed["inputs"]["webhookAuth"]["ct"]
    );
    assert_eq!(preserved["inputs"]["name"], "edge");

    let mut cross_field = sealed.clone();
    cross_field["inputs"]["token"] = cross_field["inputs"]["webhookAuth"].clone();
    assert!(cipher.open_json(&cross_field).is_err());
    let other = FieldCipher::new("proj", "prod", "other/resource", "dek-1", &dek);
    assert!(other.open_json(&sealed).is_err());

    let hash = &sealed["inputs"]["dbBootstrapPassword"];
    assert!(cipher.ephemeral_matches("/inputs/dbBootstrapPassword", "bootstrap-secret", hash));
    assert!(!cipher.ephemeral_matches("/inputs/dbBootstrapPassword", "rotated", hash));
    assert!(hash.get("ct").is_none());
    assert!(hash.get("$seal").is_none());
}

#[test]
fn advisory_lock_survives_expiry_and_releases_on_drop_in_same_process() {
    let root = TempRoot::new();
    let first = LocalFsBackend::new(&root.0);
    let second = LocalFsBackend::new(&root.0);
    let lease = first
        .acquire_lock("proj", "prod", "same", "apply", Duration::ZERO)
        .unwrap();
    assert!(matches!(
        second.acquire_lock("proj", "prod", "same", "apply", Duration::ZERO),
        Err(StateError::LockHeld { .. })
    ));
    drop(lease);
    let next = second
        .acquire_lock("proj", "prod", "same", "apply", Duration::ZERO)
        .unwrap();
    drop(next);
    let result = std::panic::catch_unwind(|| {
        let _guard = first
            .acquire_lock("proj", "prod", "same", "apply", Duration::ZERO)
            .unwrap();
        panic!("test unwind");
    });
    assert!(result.is_err());
    second
        .acquire_lock("proj", "prod", "same", "apply", Duration::ZERO)
        .unwrap();
}

#[test]
fn stale_guard_cannot_release_a_new_same_owner_same_pid_acquisition() {
    let root = TempRoot::new();
    let backend = LocalFsBackend::new(&root.0);
    let old = backend
        .acquire_lock("proj", "prod", "same", "apply", Duration::ZERO)
        .unwrap();
    backend.release_lock("proj", "prod", &old).unwrap();
    let current = backend
        .acquire_lock("proj", "prod", "same", "apply", Duration::ZERO)
        .unwrap();
    assert_ne!(old.token, current.token);
    assert!(matches!(
        backend.release_lock("proj", "prod", &old),
        Err(StateError::LockNotHeld)
    ));
    drop(old);
    assert!(matches!(
        backend.acquire_lock("proj", "prod", "same", "apply", Duration::ZERO),
        Err(StateError::LockHeld { .. })
    ));
    drop(current);
    // A crash/legacy writer may leave malformed diagnostics. They are not authority.
    let lock_path = root.0.join(".vrealm/locks/proj__prod.lock");
    std::fs::write(&lock_path, b"{").unwrap();
    backend
        .acquire_lock("proj", "prod", "same", "apply", Duration::ZERO)
        .unwrap();
}

#[test]
fn concurrent_atomic_writes_leave_complete_private_files() {
    let root = TempRoot::new();
    let backend = LocalFsBackend::new(&root.0);
    std::thread::scope(|scope| {
        for worker in 0..8 {
            let backend = &backend;
            scope.spawn(move || {
                for round in 0..20 {
                    backend
                        .write_exports(
                            "proj",
                            "prod",
                            &serde_json::json!({
                                "worker": worker, "round": round, "padding": "x".repeat(4096)
                            }),
                        )
                        .unwrap();
                }
            });
        }
    });
    assert!(backend.read_exports("proj", "prod").unwrap().unwrap()["worker"].is_number());
    let dir = root.0.join("state/proj/prod");
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(dir.join("exports.json"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
    }
}

#[test]
fn lock_contention_release_and_force_unlock() {
    let root = TempRoot::new();
    let backend = LocalFsBackend::new(&root.0);
    let lease = backend
        .acquire_lock("proj", "prod", "alice", "apply", Duration::from_secs(60))
        .expect("acquire");
    let blocked = backend
        .acquire_lock("proj", "prod", "bob", "plan", Duration::from_secs(60))
        .expect_err("contention");
    let StateError::LockHeld {
        owner,
        pid,
        operation,
    } = blocked
    else {
        panic!("expected lock held");
    };
    assert_eq!(owner, "alice");
    assert_eq!(pid, std::process::id());
    assert_eq!(operation, "apply");
    let rendered = StateError::LockHeld {
        owner: owner.clone(),
        pid,
        operation,
    }
    .to_string();
    assert!(rendered.contains("alice"));
    assert!(rendered.contains(&pid.to_string()));
    assert!(!rendered.contains("vrealm-test"));

    backend
        .release_lock("proj", "prod", &lease)
        .expect("release");
    let again = backend
        .acquire_lock("proj", "prod", "bob", "apply", Duration::from_secs(60))
        .expect("reacquire");
    assert!(matches!(
        backend.force_unlock("proj", "prod"),
        Err(StateError::LockHeld { .. })
    ));
    drop(again);
    backend.force_unlock("proj", "prod").expect("stale cleanup");
    let after_force = backend
        .acquire_lock("proj", "prod", "carol", "apply", Duration::from_secs(60))
        .expect("after force");
    assert_eq!(after_force.owner, "carol");
    let _ = lease;
}

#[test]
fn index_rebuilds_after_the_sqlite_file_is_deleted() {
    let root = TempRoot::new();
    let backend = LocalFsBackend::new(&root.0);
    let body = serde_json::json!({
        "schema": "vaelrealm.resource.v1",
        "fqn": "prod/edge/dns/api-record",
        "type": "cloudflare:dns/record",
        "serial": 42,
        "inputHash": "blake3:abc",
        "driftPolicy": "reconcile",
        "etag": "91a4c2d0",
        "observedAt": "100",
        "inputs": {"name": "api"},
        "outputs": {"id": "1"}
    });
    backend
        .write_resource("proj", "prod", "prod/edge/dns/api-record", &body)
        .expect("write resource");
    let index_path = root.0.join(".vrealm").join("index.sqlite");
    {
        let mut index = vrealm_state::ResourceIndex::open(&index_path).expect("open");
        assert_eq!(
            index
                .rebuild_from_backend(&backend, "proj", "prod")
                .expect("rebuild"),
            1
        );
        let row = index
            .get("prod/edge/dns/api-record")
            .expect("get")
            .expect("row");
        assert_eq!(row.resource_type, "cloudflare:dns/record");
        assert_eq!(row.serial, 42);
        assert_eq!(row.input_hash, "blake3:abc");
        assert!(row.file_path.contains("resources/"));
        assert!(row.file_path.contains("__"));
    }
    for suffix in ["", "-wal", "-shm"] {
        let _ = fs::remove_file(format!("{}{suffix}", index_path.display()));
    }
    assert!(!index_path.exists());
    let mut index = vrealm_state::ResourceIndex::open(&index_path).expect("reopen");
    assert_eq!(
        index
            .rebuild_from_backend(&backend, "proj", "prod")
            .expect("rebuild again"),
        1
    );
    assert_eq!(index.list().expect("list").len(), 1);
}
