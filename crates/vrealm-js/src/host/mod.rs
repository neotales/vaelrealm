//! Shared host state and the six `vael:realm*` module constructors.

pub(crate) mod docker;
pub(crate) mod http;
pub(crate) mod realm;
pub(crate) mod runner;
pub(crate) mod sql;
pub(crate) mod vault;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, RwLock};

use serde_json::Value;
use vaeljs_lite_core::{HostError, HostModule, JsFunctionHandle};
use vrealm_core::{
    DriftPolicy, RedactingTelemetrySink, SecretRedactor, SecretRef, SecretVaultArena, TelemetrySink,
};
use vrealm_state::StateBackend;

pub(crate) use vault::VaultRuntime;

/// Marker key for a resolved (non-ephemeral) secret handle.
pub(crate) const SECRET_KEY: &str = "$vaelSecret";

/// Marker key for an ephemeral secret handle.
pub(crate) const EPHEMERAL_SECRET_KEY: &str = "$vaelEphemeralSecret";

/// Host authority is read-only until the engine explicitly enters a mutation phase.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ExecutionPhase {
    Load,
    Plan,
    Apply,
    Destroy,
}

pub(crate) struct PhaseGuard {
    phase: Arc<RwLock<ExecutionPhase>>,
    previous: ExecutionPhase,
}

impl Drop for PhaseGuard {
    fn drop(&mut self) {
        *self.phase.write().expect("phase poisoned") = self.previous;
    }
}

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
    /// Process-local secret plaintext.
    pub arena: Mutex<SecretVaultArena>,
    /// Rust-owned execution authority; JavaScript cannot change it.
    phase: Arc<RwLock<ExecutionPhase>>,
    /// Registered secret substrings, shared with every module.
    pub redactor: Arc<SecretRedactor>,
    /// Resources captured in phase 1.
    pub registry: Mutex<BTreeMap<String, RegisteredResource>>,
    /// Operation-scoped registrations; never persisted or indexed.
    pub ephemerals: Mutex<BTreeMap<String, RegisteredResource>>,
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
        backend: Arc<dyn StateBackend + Send + Sync>,
        telemetry: Arc<dyn TelemetrySink>,
    ) -> Result<Self, String> {
        let http = http::HttpRuntime::new()
            .map_err(|error| format!("could not build the HTTP client: {error}"))?;
        let redactor = Arc::new(SecretRedactor::new());
        let telemetry = Arc::new(RedactingTelemetrySink::new(telemetry, redactor.clone()));
        Ok(Self {
            arena: Mutex::new(SecretVaultArena::new()),
            phase: Arc::new(RwLock::new(ExecutionPhase::Load)),
            redactor,
            registry: Mutex::new(BTreeMap::new()),
            ephemerals: Mutex::new(BTreeMap::new()),
            exports: Mutex::new(Value::Null),
            telemetry,
            backend,
            http,
            vault: Mutex::new(VaultRuntime::new()),
        })
    }

    pub(crate) fn enter_phase(&self, phase: ExecutionPhase) -> PhaseGuard {
        let mut current = self.phase.write().expect("phase poisoned");
        let previous = *current;
        *current = phase;
        PhaseGuard {
            phase: Arc::clone(&self.phase),
            previous,
        }
    }

    /// Checked before decoding credentials or constructing any remote transport.
    pub(crate) fn authorize_remote(&self, read_only: bool) -> Result<(), HostError> {
        match *self.phase.read().expect("phase poisoned") {
            ExecutionPhase::Load => Err(HostError::with_code(
                "EXECUTION_PHASE",
                "remote operations are forbidden during load",
            )),
            ExecutionPhase::Plan if !read_only => Err(HostError::with_code(
                "EXECUTION_PHASE",
                "mutating operations are forbidden during plan",
            )),
            _ => Ok(()),
        }
    }

    /// Inserts a secret and returns its handle id.
    pub(crate) fn insert_secret(&self, plaintext: &str, ephemeral: bool) -> String {
        let reference = {
            let mut arena = self.arena.lock().expect("secret arena poisoned");
            arena.insert_classified(plaintext, ephemeral)
        };
        self.redactor.register(plaintext);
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
    validate_secret_marker(arena, value)?;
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
    // Validate the whole caller-owned tree before allocating any plaintext.
    reject_storage_markers(value)?;
    storage_at(arena, value)
}

fn reject_storage_markers(value: &Value) -> Result<(), String> {
    match value {
        Value::Object(map) => {
            if ["$seal", "$secret", "$ephemeral", "$ephemeralHash"]
                .iter()
                .any(|key| map.contains_key(*key))
            {
                return Err("storage-only secret markers are forbidden in provider values".into());
            }
            for child in map.values() {
                reject_storage_markers(child)?;
            }
        }
        Value::Array(items) => {
            for child in items {
                reject_storage_markers(child)?;
            }
        }
        _ => {}
    }
    Ok(())
}

fn storage_at(arena: &SecretVaultArena, value: &Value) -> Result<Value, String> {
    validate_secret_marker(arena, value)?;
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
                out.insert(key.clone(), storage_at(arena, child)?);
            }
            Ok(Value::Object(out))
        }
        Value::Array(items) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(storage_at(arena, item)?);
            }
            Ok(Value::Array(out))
        }
        other => Ok(other.clone()),
    }
}

fn validate_secret_marker(arena: &SecretVaultArena, value: &Value) -> Result<(), String> {
    let Some(object) = value.as_object() else {
        return Ok(());
    };
    if !object.contains_key(SECRET_KEY) && !object.contains_key(EPHEMERAL_SECRET_KEY) {
        return Ok(());
    }
    let id = secret_marker_id(value).ok_or("malformed secret marker")?;
    if object.len() != 1 {
        return Err("ambiguous secret marker".into());
    }
    let ephemeral = arena
        .is_ephemeral(&SecretRef { id: id.into() })
        .ok_or("secret handle is not present in the arena")?;
    if ephemeral != object.contains_key(EPHEMERAL_SECRET_KEY) {
        return Err("secret marker persistence class does not match arena entry".into());
    }
    Ok(())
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

/// Builds every host module, all sharing `state`.
pub(crate) fn build_host_modules(state: Arc<RealmHostState>) -> Vec<HostModule> {
    vec![
        realm::module(Arc::clone(&state)),
        http::module(Arc::clone(&state)),
        docker::module(Arc::clone(&state)),
        sql::module(Arc::clone(&state)),
        runner::module(Arc::clone(&state)),
        vault::module(state),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    // Critical capability validation boundary; no runtime fixture is necessary.
    #[test]
    fn storage_markers_are_rejected_before_any_handle_is_materialized() {
        let arena = SecretVaultArena::new();
        for marker in ["$seal", "$secret", "$ephemeral", "$ephemeralHash"] {
            let value = serde_json::json!({
                "a": {SECRET_KEY: "not-in-the-arena"},
                "z": [{marker: "caller-supplied"}]
            });
            // The invalid handle would fail first without a whole-tree preflight.
            assert_eq!(
                storage_with(&arena, &value).unwrap_err(),
                "storage-only secret markers are forbidden in provider values"
            );
        }
    }

    // Critical capability validation boundary; no runtime fixture is necessary.
    #[test]
    fn ephemeral_persistence_class_and_marker_shape_are_authoritative() {
        let mut arena = SecretVaultArena::new();
        let ephemeral = arena.insert_classified("ephemeral-value", true);
        let persistent = arena.insert("persistent-value");
        let valid = serde_json::json!({EPHEMERAL_SECRET_KEY: ephemeral.id});
        assert_eq!(
            storage_with(&arena, &valid).unwrap(),
            serde_json::json!({"$ephemeral": "ephemeral-value"})
        );
        for forged in [
            serde_json::json!({SECRET_KEY: ephemeral.id}),
            serde_json::json!({EPHEMERAL_SECRET_KEY: persistent.id}),
            serde_json::json!({SECRET_KEY: persistent.id, EPHEMERAL_SECRET_KEY: ephemeral.id}),
            serde_json::json!({SECRET_KEY: persistent.id, "extra": true}),
            serde_json::json!({SECRET_KEY: 1}),
            serde_json::json!({SECRET_KEY: "sec-0000000000000001"}),
        ] {
            assert!(storage_with(&arena, &forged).is_err());
            assert!(resolve_with(&arena, &forged).is_err());
        }
        let mut other = SecretVaultArena::new();
        other.insert("other-value");
        assert!(storage_with(&other, &valid).is_err());
    }
}
