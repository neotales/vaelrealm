//! Shared host state and the five `vael:realm*` module constructors.

pub(crate) mod docker;
pub(crate) mod http;
pub(crate) mod realm;
pub(crate) mod sql;
pub(crate) mod vault;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use serde_json::Value;
use vaeljs_lite_core::{HostModule, JsFunctionHandle};
use vrealm_core::{DriftPolicy, SecretRedactor, SecretRef, SecretVaultArena, TelemetrySink};
use vrealm_state::StateBackend;

pub(crate) use vault::VaultRuntime;

/// Marker key for a resolved (non-ephemeral) secret handle.
pub(crate) const SECRET_KEY: &str = "$vaelSecret";

/// Marker key for an ephemeral secret handle.
pub(crate) const EPHEMERAL_SECRET_KEY: &str = "$vaelEphemeralSecret";

/// Placeholder substituted for both secret markers when hashing or diffing.
pub(crate) const SECRET_SENTINEL: &str = "$vaelSecretPlaceholder";

/// A resource captured during phase-1 evaluation.
#[derive(Clone, Debug)]
pub(crate) struct RegisteredResource {
    /// Fully-qualified name.
    pub fqn: String,
    /// Provider type, for example `test:widget`.
    pub resource_type: String,
    /// Raw desired inputs, still containing `$vaelRef` and secret markers.
    pub inputs: Value,
    /// Explicit dependency edges.
    pub depends_on: Vec<String>,
    /// Previous names that adopt this resource's state.
    pub aliases: Vec<String>,
    /// Fields whose change forces a replacement.
    pub replace_on_change: Vec<String>,
    /// Per-resource drift policy.
    pub drift_policy: DriftPolicy,
    /// Observation freshness window in reconcile mode.
    pub refresh_ttl_secs: Option<u64>,
    /// `create` / `open` hook.
    pub create: Option<JsFunctionHandle>,
    /// `read` hook.
    pub read: Option<JsFunctionHandle>,
    /// `update` hook.
    pub update: Option<JsFunctionHandle>,
    /// `delete` / `close` hook.
    pub delete: Option<JsFunctionHandle>,
    /// Coalesced read hook.
    pub batch_read: Option<JsFunctionHandle>,
}

/// State shared by every host module and the engine.
pub(crate) struct RealmHostState {
    /// Project scope.
    pub project: String,
    /// Stage scope.
    pub stage: String,
    /// Process-local secret plaintext.
    pub arena: Mutex<SecretVaultArena>,
    /// Ids inserted through `realm.ephemeralSecret`.
    pub ephemeral_ids: Mutex<BTreeSet<String>>,
    /// Registered secret substrings, shared with every module.
    pub redactor: Arc<SecretRedactor>,
    /// Resources captured in phase 1.
    pub registry: Mutex<BTreeMap<String, RegisteredResource>>,
    /// Outputs handed to `realm.export`.
    pub exports: Mutex<Value>,
    /// Telemetry sink.
    pub telemetry: Arc<dyn TelemetrySink>,
    /// State backend used by `realm.fromState`.
    pub backend: Arc<dyn StateBackend + Send + Sync>,
    /// Shared HTTP transport.
    pub http: http::HttpRuntime,
    /// Vault registry.
    pub vault: Mutex<VaultRuntime>,
}

impl RealmHostState {
    /// Builds the shared host state for one engine.
    ///
    /// # Errors
    ///
    /// Returns a message when the HTTP transport cannot be built.
    pub(crate) fn new(
        project: String,
        stage: String,
        backend: Arc<dyn StateBackend + Send + Sync>,
        telemetry: Arc<dyn TelemetrySink>,
    ) -> Result<Self, String> {
        let http = http::HttpRuntime::new()
            .map_err(|error| format!("could not build the HTTP client: {error}"))?;
        Ok(Self {
            project,
            stage,
            arena: Mutex::new(SecretVaultArena::new()),
            ephemeral_ids: Mutex::new(BTreeSet::new()),
            redactor: Arc::new(SecretRedactor::new()),
            registry: Mutex::new(BTreeMap::new()),
            exports: Mutex::new(Value::Null),
            telemetry,
            backend,
            http,
            vault: Mutex::new(VaultRuntime::new()),
        })
    }

    /// Inserts a secret and returns its handle id.
    pub(crate) fn insert_secret(&self, plaintext: &str, ephemeral: bool) -> String {
        let reference = {
            let mut arena = self.arena.lock().expect("secret arena poisoned");
            arena.insert(plaintext)
        };
        self.redactor.register(plaintext);
        if ephemeral {
            self.ephemeral_ids
                .lock()
                .expect("ephemeral ids poisoned")
                .insert(reference.id.clone());
        }
        reference.id
    }

    /// Replaces every secret marker in `value` with its plaintext string.
    ///
    /// The arena lock is released before the result is returned, so callers may
    /// await or re-enter JavaScript after calling this.
    pub(crate) fn resolve_value(&self, value: &Value) -> Result<Value, String> {
        let arena = self.arena.lock().expect("secret arena poisoned");
        resolve_with(&arena, value)
    }

    /// Converts secret markers into `$seal` / `$ephemeral` markers.
    ///
    /// The returned document can be sealed by [`vrealm_state::FieldCipher`]
    /// without exposing a plaintext handle to disk.
    pub(crate) fn storage_inputs(&self, value: &Value) -> Result<Value, String> {
        let arena = self.arena.lock().expect("secret arena poisoned");
        storage_with(&arena, value)
    }

    /// Replaces `$vaelRef` markers in `value` with values from `outputs`.
    ///
    /// # Errors
    ///
    /// Returns an error naming a missing dependency when a marker references a
    /// resource that has no output yet.
    pub(crate) fn resolve_refs(
        &self,
        value: &Value,
        outputs: &BTreeMap<String, Value>,
    ) -> Result<Value, String> {
        resolve_refs_with(value, outputs)
    }

    /// A snapshot of the phase-1 registry.
    pub(crate) fn snapshot_registry(&self) -> BTreeMap<String, RegisteredResource> {
        self.registry.lock().expect("registry poisoned").clone()
    }
}

/// Replaces secret-marker objects with plaintext strings.
fn resolve_with(arena: &SecretVaultArena, value: &Value) -> Result<Value, String> {
    if let Some(id) = secret_marker_id(value) {
        let reference = SecretRef { id: id.to_owned() };
        return arena
            .resolve(&reference)
            .map(|plaintext| Value::String(plaintext.to_owned()))
            .ok_or_else(|| "secret handle is not present in the arena".to_owned());
    }
    match value {
        Value::Object(map) => {
            let mut out = serde_json::Map::new();
            for (key, child) in map {
                out.insert(key.clone(), resolve_with(arena, child)?);
            }
            Ok(Value::Object(out))
        }
        Value::Array(items) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(resolve_with(arena, item)?);
            }
            Ok(Value::Array(out))
        }
        other => Ok(other.clone()),
    }
}

/// Replaces secret-marker objects with `$seal` / `$ephemeral` markers.
fn storage_with(arena: &SecretVaultArena, value: &Value) -> Result<Value, String> {
    if let Some(object) = value.as_object() {
        if let Some(id) = object.get(SECRET_KEY).and_then(Value::as_str) {
            let plaintext = lookup(arena, id)?;
            return Ok(serde_json::json!({ "$seal": plaintext }));
        }
        if let Some(id) = object.get(EPHEMERAL_SECRET_KEY).and_then(Value::as_str) {
            let plaintext = lookup(arena, id)?;
            return Ok(serde_json::json!({ "$ephemeral": plaintext }));
        }
    }
    match value {
        Value::Object(map) => {
            let mut out = serde_json::Map::new();
            for (key, child) in map {
                out.insert(key.clone(), storage_with(arena, child)?);
            }
            Ok(Value::Object(out))
        }
        Value::Array(items) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(storage_with(arena, item)?);
            }
            Ok(Value::Array(out))
        }
        other => Ok(other.clone()),
    }
}

fn lookup(arena: &SecretVaultArena, id: &str) -> Result<String, String> {
    let reference = SecretRef { id: id.to_owned() };
    arena
        .resolve(&reference)
        .map(str::to_owned)
        .ok_or_else(|| "secret handle is not present in the arena".to_owned())
}

fn resolve_refs_with(value: &Value, outputs: &BTreeMap<String, Value>) -> Result<Value, String> {
    if let Some(object) = value.as_object()
        && let Some(target) = object.get("$vaelRef").and_then(Value::as_str)
    {
        let source = outputs
            .get(target)
            .ok_or_else(|| format!("dependency `{target}` has no output yet"))?;
        let path = object
            .get("path")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let mut current = source.clone();
        for segment in path {
            let key = match &segment {
                Value::String(text) => text.clone(),
                Value::Number(number) => number.to_string(),
                _ => return Err("$vaelRef path segment must be a string or number".to_owned()),
            };
            current = match &current {
                Value::Object(map) => map.get(&key).cloned().ok_or_else(|| {
                    format!("dependency `{target}` has no field `{key}` in its output")
                })?,
                Value::Array(items) => {
                    let index: usize = key
                        .parse()
                        .map_err(|_| "array path segment must be an index".to_owned())?;
                    items.get(index).cloned().ok_or_else(|| {
                        format!("dependency `{target}` index `{index}` is out of range")
                    })?
                }
                _ => {
                    return Err(format!(
                        "dependency `{target}` cannot be indexed below `{key}`"
                    ));
                }
            };
        }
        return Ok(current);
    }
    match value {
        Value::Object(map) => {
            let mut out = serde_json::Map::new();
            for (key, child) in map {
                out.insert(key.clone(), resolve_refs_with(child, outputs)?);
            }
            Ok(Value::Object(out))
        }
        Value::Array(items) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(resolve_refs_with(item, outputs)?);
            }
            Ok(Value::Array(out))
        }
        other => Ok(other.clone()),
    }
}

/// Returns the id inside a secret-marker object, if `value` is one.
pub(crate) fn secret_marker_id(value: &Value) -> Option<&str> {
    let object = value.as_object()?;
    object
        .get(SECRET_KEY)
        .or_else(|| object.get(EPHEMERAL_SECRET_KEY))
        .and_then(Value::as_str)
}

/// Returns true when `value` is a persisted or in-memory secret marker.
fn is_secret_marker(value: &Value) -> bool {
    let Some(object) = value.as_object() else {
        return false;
    };
    object.contains_key(SECRET_KEY)
        || object.contains_key(EPHEMERAL_SECRET_KEY)
        || object.contains_key("$seal")
        || object.contains_key("$ephemeralHash")
}

/// Collapses both sides of a diff to a stable secret placeholder.
///
/// A registered secret handle and a decrypted prior secret both become the same
/// sentinel, so a secret value does not churn the input hash or the diff while
/// its plaintext never enters the hash preimage.
pub(crate) fn normalize_for_diff(value: &Value) -> Value {
    if is_secret_marker(value) {
        return serde_json::json!({ "$vaelSecret": SECRET_SENTINEL });
    }
    match value {
        Value::Object(map) => {
            let mut out = serde_json::Map::new();
            for (key, child) in map {
                out.insert(key.clone(), normalize_for_diff(child));
            }
            Value::Object(out)
        }
        Value::Array(items) => Value::Array(items.iter().map(normalize_for_diff).collect()),
        other => other.clone(),
    }
}

/// Builds every host module, all sharing `state`.
pub(crate) fn build_host_modules(state: Arc<RealmHostState>) -> Vec<HostModule> {
    vec![
        realm::module(Arc::clone(&state)),
        http::module(Arc::clone(&state)),
        docker::module(Arc::clone(&state)),
        sql::module(Arc::clone(&state)),
        vault::module(state),
    ]
}
