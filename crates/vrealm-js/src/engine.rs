//! The two-phase plan/apply engine.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};
use vaeljs_lite_core::{HostValue, Runtime, RuntimeOptions};
use vrealm_core::{
    CoreError, DriftPolicy, ExecutionMode, OnDrift, PlanAction, RESOURCE_SCHEMA, ResourceGraph,
    ResourceRecord, ResourceSpec, SecretRedactor, SecretVaultArena, TelemetrySink,
    compute_input_hash, diff_resource, needs_remote_read,
};
use vrealm_state::{
    AgeParty, FieldCipher, LocalFsBackend, ResourceIndex, ScopeDek, StateBackend, StateError,
    StateLockGuard,
};

use crate::convert::{host_to_json, json_to_host};
use crate::error::{DriftBlock, DriftEntry, EngineError};
use crate::host::{ExecutionPhase, RealmHostState, RegisteredResource, build_host_modules};

const LOCK_TTL: Duration = Duration::from_secs(300);
const LOCK_OWNER: &str = "vrealm-engine";

/// Construction inputs for [`VrealmEngine`].
pub struct EngineConfig {
    /// Project scope, first state path segment.
    pub project: String,
    /// Stage scope, second state path segment.
    pub stage: String,
    /// Root directory for `state/` and `.vrealm/`.
    pub state_root: std::path::PathBuf,
    /// age recipient and identity that wrap and open `scope.key.age`.
    pub age_party: AgeParty,
    /// Telemetry sink shared by every host module.
    pub telemetry_sink: Arc<dyn TelemetrySink>,
}

/// Engine inputs when the caller has already unlocked a persisted scope key.
/// No age identity is needed; providers and credentials stay outside the engine.
pub struct UnlockedEngineConfig {
    pub project: String,
    pub stage: String,
    pub state_root: std::path::PathBuf,
    pub dek: ScopeDek,
    pub kid: String,
    pub telemetry_sink: Arc<dyn TelemetrySink>,
}

struct EngineSettings {
    project: String,
    stage: String,
    state_root: std::path::PathBuf,
    age_party: Option<AgeParty>,
    telemetry_sink: Arc<dyn TelemetrySink>,
}

/// Summary of one resource, returned by [`VrealmEngine::load`].
#[derive(Debug, Clone)]
pub struct LoadedTopology {
    /// Registered fully-qualified names, sorted.
    pub resources: Vec<String>,
    /// Deterministic creation order.
    pub apply_order: Vec<String>,
}

/// One planned step, as returned by [`VrealmEngine::plan`].
#[derive(Debug, Clone)]
pub struct PlannedAction {
    /// Fully-qualified name.
    pub fqn: String,
    /// Provider type.
    pub resource_type: String,
    /// Decided action.
    pub action: PlanAction,
    /// A remote observation differs from prior outputs, or drift found no tracking record.
    /// Independent of pending local input changes.
    pub remote_drifted: bool,
}

/// A full plan.
#[derive(Debug, Clone)]
pub struct ExecutionPlan {
    /// Steps in execution order.
    pub actions: Vec<PlannedAction>,
}

impl ExecutionPlan {
    /// True for observed remote drift or an untracked resource during drift,
    /// not for local-only desired input edits.
    #[must_use]
    pub fn has_drift(&self) -> bool {
        self.actions.iter().any(|step| step.remote_drifted)
    }

    /// True when any step is a hard drift failure.
    #[must_use]
    pub fn has_drift_error(&self) -> bool {
        self.actions
            .iter()
            .any(|action| matches!(action.action, PlanAction::DriftError { .. }))
    }

    /// True when no step mutates remote state.
    #[must_use]
    pub fn is_noop(&self) -> bool {
        self.actions.iter().all(|action| {
            matches!(
                action.action,
                PlanAction::Noop | PlanAction::DriftObserved { .. }
            )
        })
    }
}

/// One mutation that ran.
#[derive(Debug, Clone)]
pub struct AppliedChange {
    /// Fully-qualified name.
    pub fqn: String,
    /// Lowercase action label.
    pub action: &'static str,
    /// Persisted serial.
    pub serial: u64,
}

/// Result of [`VrealmEngine::apply`].
#[derive(Debug, Clone, Default)]
pub struct ApplyReport {
    /// Mutations that ran.
    pub applied: Vec<AppliedChange>,
    /// Number of resource files written.
    pub resources_written: usize,
}

/// Result of [`VrealmEngine::destroy`].
#[derive(Debug, Clone, Default)]
pub struct DestroyReport {
    /// Fully-qualified names removed.
    pub destroyed: Vec<String>,
    /// Number of resource files deleted.
    pub records_removed: usize,
}

struct PlanStep {
    fqn: String,
    resource: Option<RegisteredResource>,
    spec: Option<ResourceSpec>,
    prior: Option<ResourceRecord>,
    action: PlanAction,
    input_hash: String,
    remote_drifted: bool,
    drifted_fields: Vec<String>,
}

struct ScopeState {
    dek: ScopeDek,
    kid: String,
    persisted: bool,
}

/// A read hook's interpreted result.
enum Observation {
    /// The resource exists with these outputs.
    Present(Value),
    /// The resource is confirmed absent.
    Absent,
}

/// Interprets a `read`/`batchRead` result.
///
/// A `ReadResult` (`{ exists, unchanged?, outputs?, ... }`) is unwrapped so the
/// diff compares outputs with outputs. A bare value is kept as-is for
/// compatibility with resources that return their outputs directly. A null
/// result means "not observed" and produces no drift.
fn interpret_read(value: &Value, prior_outputs: Option<&Value>) -> Option<Observation> {
    if value.is_null() {
        return None;
    }
    let Some(object) = value.as_object() else {
        return Some(Observation::Present(value.clone()));
    };
    let Some(exists) = object.get("exists").and_then(Value::as_bool) else {
        return Some(Observation::Present(value.clone()));
    };
    if !exists {
        return Some(Observation::Absent);
    }
    if object.get("unchanged").and_then(Value::as_bool) == Some(true) {
        return Some(Observation::Present(
            prior_outputs.cloned().unwrap_or_else(|| json!({})),
        ));
    }
    Some(Observation::Present(
        object.get("outputs").cloned().unwrap_or_else(|| json!({})),
    ))
}

/// A mutation hook's result: outputs plus an optional concurrency token.
struct HookOutput {
    outputs: Value,
    etag: Option<String>,
}

/// Interprets a `create`/`update` result.
///
/// The host contract is `{ outputs, etag? }`; a bare value is treated as the
/// outputs themselves, with its `etag` field promoted to the record token.
fn interpret_mutation(value: Value) -> HookOutput {
    if let Value::Object(map) = &value
        && let Some(outputs) = map.get("outputs")
    {
        let etag = map
            .get("etag")
            .and_then(Value::as_str)
            .filter(|text| !text.is_empty())
            .map(str::to_owned);
        return HookOutput {
            outputs: outputs.clone(),
            etag,
        };
    }
    let etag = value
        .get("etag")
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
        .map(str::to_owned);
    HookOutput {
        outputs: value,
        etag,
    }
}

/// The two-phase Vaelrealm engine.
pub struct VrealmEngine {
    config: EngineSettings,
    backend: Arc<LocalFsBackend>,
    host: Arc<RealmHostState>,
    runtime: Option<Runtime>,
    registry: BTreeMap<String, RegisteredResource>,
    ephemeral_outputs: BTreeMap<String, Value>,
    opened_ephemerals: Vec<RegisteredResource>,
    loaded: Option<LoadedTopology>,
    scope: Option<ScopeState>,
    scope_key_injected: bool,
}

impl VrealmEngine {
    /// Shares the engine's redactor for final error rendering, even after engine drop.
    #[must_use]
    pub fn secret_redactor(&self) -> Arc<SecretRedactor> {
        Arc::clone(&self.host.redactor)
    }

    fn graph(&self) -> Result<ResourceGraph, EngineError> {
        ResourceGraph::try_from_specs(self.all_specs()).map_err(|error| {
            let scrub = |text: &str| self.host.scrub(text);
            EngineError::Core(match error {
                CoreError::DuplicateResource { fqn } => {
                    CoreError::DuplicateResource { fqn: scrub(&fqn) }
                }
                CoreError::UnknownDependency { fqn, dependency } => CoreError::UnknownDependency {
                    fqn: scrub(&fqn),
                    dependency: scrub(&dependency),
                },
                CoreError::InvalidRef { fqn } => CoreError::InvalidRef { fqn: scrub(&fqn) },
                CoreError::Cycle { cycle } => CoreError::Cycle {
                    cycle: scrub(&cycle),
                },
                CoreError::UnknownSecret { id } => CoreError::UnknownSecret { id: scrub(&id) },
            })
        })
    }

    /// Builds an engine and its shared host state.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError`] when the HTTP transport or host state cannot be
    /// built.
    pub fn new(config: EngineConfig) -> Result<Self, EngineError> {
        Self::build(
            EngineSettings {
                project: config.project,
                stage: config.stage,
                state_root: config.state_root,
                age_party: Some(config.age_party),
                telemetry_sink: config.telemetry_sink,
            },
            None,
        )
    }

    /// Uses an already authenticated scope DEK without generating an age identity.
    pub fn with_scope_key(config: UnlockedEngineConfig) -> Result<Self, EngineError> {
        Self::build(
            EngineSettings {
                project: config.project,
                stage: config.stage,
                state_root: config.state_root,
                age_party: None,
                telemetry_sink: config.telemetry_sink,
            },
            Some(ScopeState {
                dek: config.dek,
                kid: config.kid,
                persisted: true,
            }),
        )
    }

    fn build(config: EngineSettings, scope: Option<ScopeState>) -> Result<Self, EngineError> {
        let backend = Arc::new(LocalFsBackend::new(config.state_root.clone()));
        let host = Arc::new(
            RealmHostState::new(backend.clone(), Arc::clone(&config.telemetry_sink))
                .map_err(EngineError::InvalidArgument)?,
        );
        Ok(Self {
            config,
            backend,
            host,
            runtime: None,
            registry: BTreeMap::new(),
            ephemeral_outputs: BTreeMap::new(),
            opened_ephemerals: Vec::new(),
            loaded: None,
            scope_key_injected: scope.is_some(),
            scope,
        })
    }

    /// Runs phase 1: evaluates `entry_path` and captures the resource graph.
    ///
    /// Nothing remote is mutated. Registrations and hooks are captured for the
    /// later `plan`, `apply`, `drift`, and `destroy` calls.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::Load`] when the module fails to evaluate, and
    /// [`EngineError::Core`] when the captured graph is invalid.
    pub async fn load(&mut self, entry_path: &Path) -> Result<LoadedTopology, EngineError> {
        let _phase = self.host.enter_phase(ExecutionPhase::Load);
        self.reset_phase_one();

        let options = RuntimeOptions::new()
            .with_tokio_handle(tokio::runtime::Handle::current())
            .with_host_modules(build_host_modules(Arc::clone(&self.host)));
        let mut runtime = Runtime::with_options(options)
            .map_err(|error| EngineError::Load(self.host.scrub(&error.to_string())))?;
        runtime
            .load_file_async(entry_path)
            .await
            .map_err(|error| EngineError::Load(self.host.scrub(&error.to_string())))?;

        self.registry = self.host.snapshot_registry();
        let graph = self.graph()?;
        let topology = LoadedTopology {
            resources: self.registry.keys().cloned().collect(),
            apply_order: graph
                .apply_order()
                .into_iter()
                .filter(|fqn| self.registry.contains_key(fqn))
                .collect(),
        };
        self.runtime = Some(runtime);
        self.loaded = Some(topology.clone());
        Ok(topology)
    }

    /// Plans a run without mutating remote state or local state.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError`] when state cannot be read or a read hook fails.
    pub async fn plan(
        &mut self,
        mode: ExecutionMode,
        on_drift: OnDrift,
    ) -> Result<ExecutionPlan, EngineError> {
        let _phase = self.host.enter_phase(ExecutionPhase::Plan);
        let outcome = async {
            let priors = self.read_priors()?;
            self.open_ephemerals().await?;
            self.plan_inner(mode, on_drift, priors)
                .await
                .map(|(plan, _)| plan)
        }
        .await;
        self.finish_ephemerals(outcome).await
    }

    /// Reads live state and never writes.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError`] when state cannot be read or a read hook fails.
    pub async fn drift(&mut self) -> Result<ExecutionPlan, EngineError> {
        self.plan(ExecutionMode::Observe, OnDrift::Observe).await
    }

    /// Applies the plan under an exclusive scope lock.
    ///
    /// Error-policy remote drift aborts before any mutation, even with local edits.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError::DriftBlocked`] when drift policy forbids the run,
    /// or another [`EngineError`] for hook, state, or lock failures.
    pub async fn apply(
        &mut self,
        mode: ExecutionMode,
        on_drift: OnDrift,
    ) -> Result<ApplyReport, EngineError> {
        self.require_loaded()?;
        let lease = self.acquire_lock("apply")?;
        let _phase = self.host.enter_phase(ExecutionPhase::Plan);
        // Retain read-only authority through preflight *and its cleanup*. Only a
        // successful preflight grants mutation authority, including to close hooks.
        let mut mutation_phase = None;
        let outcome = async {
            self.refresh_scope()?;
            let priors = self.read_priors()?;
            self.open_ephemerals().await?;
            let (plan, steps) = self.plan_inner(mode, on_drift, priors).await?;
            self.validate_apply(&plan, &steps, on_drift)?;
            // Even an empty run writes exports. Never leave an initialized
            // exports document without the DEK needed by its next operation.
            self.persist_scope()?;
            mutation_phase = Some(self.host.enter_phase(ExecutionPhase::Apply));
            self.apply_inner(&steps).await
        }
        .await;
        let outcome = self.finish_ephemerals(outcome).await;
        drop(mutation_phase);
        self.release_lock(&lease);
        outcome
    }

    /// Destroys every stored resource under an exclusive scope lock.
    ///
    /// Resources still present in the loaded code are removed through their
    /// `delete` hook. Missing declarations or hooks are errors, never implicit forgets.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError`] for hook, state, or lock failures.
    pub async fn destroy(&mut self) -> Result<DestroyReport, EngineError> {
        let _phase = self.host.enter_phase(ExecutionPhase::Plan);
        self.require_loaded()?;
        let lease = self.acquire_lock("destroy")?;
        let mut mutation_phase = None;
        let outcome = async {
            self.refresh_scope()?;
            let priors = self.read_priors()?;
            for (fqn, prior) in &priors {
                if !self.registry.contains_key(fqn) {
                    return Err(orphan_error(fqn));
                }
                validate_prior_identity(&self.host, prior)?;
            }
            self.persist_scope()?;
            mutation_phase = Some(self.host.enter_phase(ExecutionPhase::Destroy));
            self.open_ephemerals().await?;
            self.destroy_inner(priors).await
        }
        .await;
        let outcome = self.finish_ephemerals(outcome).await;
        drop(mutation_phase);
        self.release_lock(&lease);
        outcome
    }

    fn reset_phase_one(&mut self) {
        *self.host.arena.lock().expect("secret arena poisoned") = SecretVaultArena::new();
        self.host
            .registry
            .lock()
            .expect("registry poisoned")
            .clear();
        *self.host.exports.lock().expect("exports poisoned") = Value::Null;
        self.registry.clear();
        self.host
            .ephemerals
            .lock()
            .expect("ephemerals poisoned")
            .clear();
        self.ephemeral_outputs.clear();
        self.opened_ephemerals.clear();
        self.loaded = None;
        self.runtime = None;
        // Only caller-injected credentials belong to the engine lifetime.
        // In particular a speculative, unpersisted age DEK is not scope state.
        if !self.scope_key_injected {
            self.scope = None;
        }
    }

    fn require_loaded(&self) -> Result<(), EngineError> {
        if self.runtime.is_some() && self.loaded.is_some() {
            Ok(())
        } else {
            Err(EngineError::NotLoaded)
        }
    }

    fn read_priors(&self) -> Result<BTreeMap<String, ResourceRecord>, EngineError> {
        self.require_loaded()?;
        let mut priors = BTreeMap::new();
        for fqn in self
            .backend
            .list_resources(&self.config.project, &self.config.stage)?
        {
            if let Some(body) =
                self.backend
                    .read_resource(&self.config.project, &self.config.stage, &fqn)?
            {
                let prior = resource_record(body)?;
                if let Some(resource) = self.registry.get(&fqn)
                    && prior.resource_type != resource.resource_type
                {
                    return Err(EngineError::InvalidResource {
                        fqn,
                        message: "provider type mismatch with stored resource; state retained; restore the original type for destroy or explicitly run `vrealm state forget <fqn>` (state only, no remote deletion)".into(),
                    });
                }
                priors.insert(fqn, prior);
            }
        }
        Ok(priors)
    }

    fn all_specs(&self) -> Vec<ResourceSpec> {
        self.registry
            .values()
            .chain(
                self.host
                    .ephemerals
                    .lock()
                    .expect("ephemerals poisoned")
                    .values(),
            )
            .map(spec_of)
            .collect()
    }

    async fn open_ephemerals(&mut self) -> Result<(), EngineError> {
        self.require_loaded()?;
        let ephemerals = self
            .host
            .ephemerals
            .lock()
            .expect("ephemerals poisoned")
            .clone();
        let graph = self.graph()?;
        for fqn in graph.apply_order() {
            let Some(resource) = ephemerals.get(&fqn) else {
                continue;
            };
            if graph
                .dependencies_of(&fqn)
                .is_some_and(|deps| deps.iter().any(|dep| self.registry.contains_key(dep)))
            {
                return Err(EngineError::InvalidResource {
                    fqn,
                    message: "ephemeral open cannot depend on a persistent resource; supply its connection configuration explicitly".into(),
                });
            }
            let ctx = self.read_context(resource, None, &self.ephemeral_outputs)?;
            let value = self
                .call_hook(
                    &resource.fqn,
                    resource.create.expect("validated open"),
                    json_to_host(&ctx),
                )
                .await?;
            self.ephemeral_outputs.insert(fqn, value);
            self.opened_ephemerals.push(resource.clone());
        }
        Ok(())
    }

    async fn finish_ephemerals<T>(
        &mut self,
        outcome: Result<T, EngineError>,
    ) -> Result<T, EngineError> {
        let mut cleanup_error = None;
        while let Some(resource) = self.opened_ephemerals.pop() {
            if let Some(close) = resource.delete {
                let outputs = self
                    .ephemeral_outputs
                    .get(&resource.fqn)
                    .cloned()
                    .unwrap_or(Value::Null);
                if let Err(error) = self
                    .call_hook(&resource.fqn, close, json_to_host(&outputs))
                    .await
                {
                    cleanup_error.get_or_insert(error);
                }
            }
        }
        self.ephemeral_outputs.clear();
        // Always close every opened resource, but never mask the original failure.
        match outcome {
            Err(error) => Err(error),
            Ok(value) => cleanup_error.map_or(Ok(value), Err),
        }
    }

    async fn plan_inner(
        &mut self,
        mode: ExecutionMode,
        on_drift: OnDrift,
        priors: BTreeMap<String, ResourceRecord>,
    ) -> Result<(ExecutionPlan, Vec<PlanStep>), EngineError> {
        let _phase = self.host.enter_phase(ExecutionPhase::Plan);
        self.require_loaded()?;
        let host = Arc::clone(&self.host);
        let registry = self.registry.clone();
        // Planning may need a keyed digest before the first apply. A fresh DEK
        // stays memory-only until a mutation is persisted.
        self.ensure_scope()?;
        let scope = self.scope.as_ref().expect("scope loaded");

        let specs = registry
            .values()
            .map(|resource| {
                let mut spec = spec_of(resource);
                let storage = host
                    .storage_inputs(&resource.inputs)
                    .map_err(EngineError::InvalidArgument)?;
                let cipher = FieldCipher::new(
                    &self.config.project,
                    &self.config.stage,
                    &resource.fqn,
                    &scope.kid,
                    &scope.dek,
                );
                spec.inputs = cipher.comparison_json(&storage)?;
                Ok(spec)
            })
            .collect::<Result<Vec<ResourceSpec>, EngineError>>()?;
        let specs_by_fqn: BTreeMap<String, ResourceSpec> = specs
            .iter()
            .map(|spec| (spec.fqn.clone(), spec.clone()))
            .collect();
        let graph = self.graph()?;
        let order: Vec<String> = graph
            .apply_order()
            .into_iter()
            .filter(|fqn| registry.contains_key(fqn))
            .collect();

        let comparison_priors: BTreeMap<String, ResourceRecord> = priors
            .iter()
            .map(|(fqn, prior)| {
                let mut compared = prior.clone();
                let cipher = FieldCipher::new(
                    &self.config.project,
                    &self.config.stage,
                    fqn,
                    &scope.kid,
                    &scope.dek,
                );
                compared.inputs = cipher.comparison_json(&prior.inputs)?;
                compared.outputs = cipher.for_outputs().comparison_json(&prior.outputs)?;
                Ok((fqn.clone(), compared))
            })
            .collect::<Result<_, StateError>>()?;

        let mut outputs = self.open_prior_outputs(priors.values())?;
        outputs.extend(self.ephemeral_outputs.clone());

        let mut current_hashes: BTreeMap<String, String> = BTreeMap::new();
        for fqn in &order {
            let spec = &specs_by_fqn[fqn];
            let deps = graph.dependencies_of(fqn).cloned().unwrap_or_default();
            let mut dep_hashes = BTreeMap::new();
            for dep in &deps {
                if let Some(hash) = current_hashes.get(dep) {
                    dep_hashes.insert(dep.clone(), hash.clone());
                }
            }
            let hash = compute_input_hash(&spec.resource_type, &spec.inputs, &dep_hashes);
            current_hashes.insert(fqn.clone(), hash);
        }

        let now = now_unix();
        let mut read_handles: BTreeMap<String, vaeljs_lite_core::JsFunctionHandle> =
            BTreeMap::new();
        let mut batch_handles: BTreeMap<String, vaeljs_lite_core::JsFunctionHandle> =
            BTreeMap::new();
        let mut batch_groups: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut single_reads: Vec<String> = Vec::new();

        for fqn in &order {
            let resource = &registry[fqn.as_str()];
            let prior = priors.get(fqn);
            // Uncreated dependencies remain symbolic $vaelRef placeholders in
            // the spec/hash. For tracked resources, only the old identity matters.
            let read_inputs = prior.map_or(&resource.inputs, |prior| {
                prior.resolved_inputs.as_ref().unwrap_or(&prior.inputs)
            });
            if has_pending_ref(read_inputs, &outputs) {
                continue;
            }
            let deps = graph.dependencies_of(fqn).cloned().unwrap_or_default();
            let deps_unchanged = deps.iter().all(|dependency| {
                matches!(
                    (priors.get(dependency), current_hashes.get(dependency)),
                    (Some(prior), Some(current)) if &prior.input_hash == current
                )
            });
            let observed_at = prior.and_then(|record| record.observed_at.parse::<u64>().ok());
            let current_hash = current_hashes
                .get(fqn)
                .map(String::as_str)
                .unwrap_or_default();
            let prior_hash = prior.map(|record| record.input_hash.as_str());
            if !needs_remote_read(
                mode,
                prior_hash,
                current_hash,
                deps_unchanged,
                observed_at,
                resource.refresh_ttl_secs,
                now,
            ) {
                continue;
            }
            if let Some(handle) = resource.batch_read {
                batch_groups
                    .entry(resource.resource_type.clone())
                    .or_default()
                    .push(fqn.clone());
                batch_handles
                    .entry(resource.resource_type.clone())
                    .or_insert(handle);
            } else if let Some(handle) = resource.read {
                read_handles.insert(fqn.clone(), handle);
                single_reads.push(fqn.clone());
            }
        }

        let mut observations: BTreeMap<String, Observation> = BTreeMap::new();

        for (resource_type, fqns) in batch_groups {
            let Some(handle) = batch_handles.get(&resource_type).copied() else {
                continue;
            };
            let mut items = Vec::with_capacity(fqns.len());
            for fqn in &fqns {
                let resource = &registry[fqn.as_str()];
                let ctx = self.read_context(resource, priors.get(fqn), &outputs)?;
                items.push(json_to_host(&ctx));
            }
            let result = self
                .call_hook(
                    &format!("batchRead:{resource_type}"),
                    handle,
                    HostValue::Array(items),
                )
                .await?;
            match result {
                Value::Object(mut by_fqn) => {
                    for fqn in &fqns {
                        if let Some(value) = by_fqn.remove(fqn.as_str()) {
                            let prior_outputs = outputs.get(fqn);
                            if let Some(observation) = interpret_read(&value, prior_outputs) {
                                observations.insert(fqn.clone(), observation);
                            }
                        }
                    }
                }
                // Legacy array form: one entry per request, in request order.
                Value::Array(observed) => {
                    for (index, fqn) in fqns.iter().enumerate() {
                        if let Some(value) = observed.get(index) {
                            let prior_outputs = outputs.get(fqn);
                            if let Some(observation) = interpret_read(value, prior_outputs) {
                                observations.insert(fqn.clone(), observation);
                            }
                        }
                    }
                }
                _ => {}
            }
        }

        for fqn in single_reads {
            let Some(handle) = read_handles.get(&fqn).copied() else {
                continue;
            };
            let resource = &registry[fqn.as_str()];
            let ctx = self.read_context(resource, priors.get(&fqn), &outputs)?;
            let result = self.call_hook(&fqn, handle, json_to_host(&ctx)).await?;
            let prior_outputs = outputs.get(&fqn);
            if let Some(observation) = interpret_read(&result, prior_outputs) {
                observations.insert(fqn.clone(), observation);
            }
        }

        let absent = json!({ "$vaelAbsent": true });
        let scope = self.scope.as_ref().expect("scope loaded");
        let mut steps = Vec::new();
        for fqn in &order {
            let resource = &registry[fqn.as_str()];
            let spec = specs_by_fqn
                .get(fqn)
                .cloned()
                .ok_or(EngineError::NotLoaded)?;
            let prior = priors.get(fqn).cloned();
            let observation = observations
                .get(fqn)
                .map(|observation| -> Result<Value, EngineError> {
                    match observation {
                        Observation::Present(value) => {
                            let storage = host
                                .storage_inputs(value)
                                .map_err(EngineError::InvalidArgument)?;
                            let cipher = FieldCipher::new(
                                &self.config.project,
                                &self.config.stage,
                                fqn,
                                &scope.kid,
                                &scope.dek,
                            );
                            Ok(cipher.for_outputs().comparison_json(&storage)?)
                        }
                        Observation::Absent => Ok(absent.clone()),
                    }
                })
                .transpose()?;
            // Preserve original sealed priors for persistence; only the private
            // comparison copy contains keyed tokens. Never diff display redaction.
            let action = diff_resource(
                Some(&spec),
                comparison_priors.get(fqn),
                observation.as_ref(),
                on_drift,
            );
            // Diff observations against prior outputs independently of desired
            // edits: diff_resource intentionally gives local input edits priority.
            let drifted_fields = if prior.is_some() && observation.is_some() {
                let mut observed_spec = spec.clone();
                observed_spec.inputs = comparison_priors[fqn].inputs.clone();
                match diff_resource(
                    Some(&observed_spec),
                    comparison_priors.get(fqn),
                    observation.as_ref(),
                    OnDrift::Observe,
                ) {
                    PlanAction::DriftObserved { drifted_fields } => drifted_fields,
                    _ => Vec::new(),
                }
            } else {
                Vec::new()
            };
            let remote_drifted = if prior.is_none() {
                mode == ExecutionMode::Observe
            } else {
                matches!(observations.get(fqn), Some(Observation::Absent))
                    || !drifted_fields.is_empty()
            };
            let input_hash = current_hashes.get(fqn).cloned().unwrap_or_default();
            steps.push(PlanStep {
                fqn: fqn.clone(),
                resource: Some(resource.clone()),
                spec: Some(spec),
                prior,
                action,
                input_hash,
                remote_drifted,
                drifted_fields,
            });
        }

        // Orphans are descriptive only: apply refuses them before any mutation.
        let mut orphans: Vec<String> = priors
            .keys()
            .filter(|fqn| !registry.contains_key(*fqn))
            .cloned()
            .collect();
        orphans.sort();
        orphans.reverse();
        for fqn in orphans {
            let prior = priors[&fqn].clone();
            steps.push(PlanStep {
                fqn: fqn.clone(),
                resource: None,
                spec: None,
                action: PlanAction::Delete,
                prior: Some(prior),
                input_hash: String::new(),
                remote_drifted: false,
                drifted_fields: Vec::new(),
            });
        }

        let plan = ExecutionPlan {
            actions: steps
                .iter()
                .map(|step| PlannedAction {
                    fqn: step.fqn.clone(),
                    resource_type: step
                        .spec
                        .as_ref()
                        .map(|spec| spec.resource_type.clone())
                        .or_else(|| step.prior.as_ref().map(|prior| prior.resource_type.clone()))
                        .unwrap_or_default(),
                    action: step.action.clone(),
                    remote_drifted: step.remote_drifted,
                })
                .collect(),
        };
        Ok((plan, steps))
    }

    fn validate_apply(
        &mut self,
        plan: &ExecutionPlan,
        steps: &[PlanStep],
        on_drift: OnDrift,
    ) -> Result<(), EngineError> {
        if let Some(step) = steps
            .iter()
            .find(|step| matches!(step.action, PlanAction::Delete))
        {
            return Err(orphan_error(&step.fqn));
        }
        let blocked = drift_block(steps, on_drift);
        if !blocked.entries.is_empty() {
            return Err(EngineError::DriftBlocked(blocked));
        }
        if !plan.is_noop() {
            // Legacy symbolic inputs cannot establish a historical identity.
            // Refuse before a parent mutation makes recovery even less certain.
            for prior in steps.iter().filter_map(|step| step.prior.as_ref()) {
                validate_prior_identity(&self.host, prior)?;
            }
        }
        let outputs = self.prior_outputs(steps)?;
        for step in steps {
            if let (Some(resource), Some(prior)) = (&step.resource, &step.prior)
                && (matches!(step.action, PlanAction::Replace { .. })
                    || (matches!(step.action, PlanAction::DriftAutofix { .. })
                        && resource.update.is_none()))
            {
                // Validate old identities and both hooks for the entire graph
                // before any parent is replaced.
                self.deletion_inputs(resource, prior, &outputs)?;
                if resource.delete.is_none() || resource.create.is_none() {
                    return Err(EngineError::InvalidResource {
                        fqn: step.fqn.clone(),
                        message: "replacement requires `delete` and `create` hooks; state retained"
                            .into(),
                    });
                }
            }
        }
        Ok(())
    }

    fn open_prior_outputs<'a>(
        &self,
        priors: impl Iterator<Item = &'a ResourceRecord>,
    ) -> Result<BTreeMap<String, Value>, EngineError> {
        let scope = self.scope.as_ref().ok_or(EngineError::NotLoaded)?;
        priors
            .map(|prior| {
                let cipher = FieldCipher::new(
                    &self.config.project,
                    &self.config.stage,
                    &prior.fqn,
                    &scope.kid,
                    &scope.dek,
                )
                .for_outputs();
                Ok((
                    prior.fqn.clone(),
                    open_output_handles(&self.host, &cipher, &prior.outputs, "")?,
                ))
            })
            .collect()
    }

    fn prior_outputs(&self, steps: &[PlanStep]) -> Result<BTreeMap<String, Value>, EngineError> {
        let mut outputs =
            self.open_prior_outputs(steps.iter().filter_map(|step| step.prior.as_ref()))?;
        outputs.extend(self.ephemeral_outputs.clone());
        Ok(outputs)
    }

    async fn apply_inner(&mut self, steps: &[PlanStep]) -> Result<ApplyReport, EngineError> {
        // Immutable snapshot: earlier parent mutations must never change a
        // child's old deletion context within this run.
        let prior_outputs_map = self.prior_outputs(steps)?;
        let mut outputs = prior_outputs_map.clone();

        let mut report = ApplyReport::default();
        for step in steps {
            let label = match &step.action {
                PlanAction::Noop | PlanAction::DriftObserved { .. } => continue,
                PlanAction::Delete => {
                    return Err(orphan_error(&step.fqn));
                }
                PlanAction::DriftError { .. } => {
                    return Err(EngineError::DriftBlocked(drift_block(
                        steps,
                        OnDrift::Error,
                    )));
                }
                PlanAction::Create => "create",
                PlanAction::Update { .. } => "update",
                PlanAction::Replace { .. } => "replace",
                PlanAction::DriftAutofix { .. } => "autofix",
            };
            let resource = step
                .resource
                .as_ref()
                .ok_or_else(|| EngineError::InvalidResource {
                    fqn: step.fqn.clone(),
                    message: "mutation has no resource definition".to_owned(),
                })?
                .clone();
            let etag = step
                .prior
                .as_ref()
                .map(|prior| prior.etag.as_str())
                .unwrap_or_default();
            let inputs = durable_inputs(
                &self.host,
                &resource.inputs,
                &outputs,
                &self.ephemeral_outputs,
            )?;
            let mutated = if matches!(step.action, PlanAction::Replace { .. })
                || (matches!(step.action, PlanAction::DriftAutofix { .. })
                    && resource.update.is_none())
            {
                self.recreate(&resource, step.prior.as_ref(), &prior_outputs_map, &outputs)
                    .await?
            } else {
                self.mutate(&resource, &step.action, &outputs, etag).await?
            };
            let serial = self.persist(step, &mutated, &inputs)?;
            outputs.insert(step.fqn.clone(), mutated.outputs);
            report.applied.push(AppliedChange {
                fqn: step.fqn.clone(),
                action: label,
                serial,
            });
            report.resources_written += 1;
        }

        self.write_exports(&outputs)?;
        if report.resources_written > 0 {
            self.update_index()?;
        }
        Ok(report)
    }

    async fn mutate(
        &mut self,
        resource: &RegisteredResource,
        action: &PlanAction,
        outputs: &BTreeMap<String, Value>,
        etag: &str,
    ) -> Result<HookOutput, EngineError> {
        let host = Arc::clone(&self.host);
        let inputs = resolved_inputs(&host, resource, outputs)?;
        let prior_outputs = outputs.get(&resource.fqn).cloned().unwrap_or(Value::Null);
        let ctx = json!({
            "fqn": resource.fqn,
            "type": resource.resource_type,
            "inputs": inputs,
            "state": prior_outputs,
            "outputs": prior_outputs,
            "etag": etag,
        });
        let ctx_host = json_to_host(&ctx);

        match action {
            PlanAction::Create => {
                let handle = resource
                    .create
                    .ok_or_else(|| EngineError::InvalidResource {
                        fqn: resource.fqn.clone(),
                        message: "create action requires a `create` hook".to_owned(),
                    })?;
                self.call_hook(&resource.fqn, handle, ctx_host)
                    .await
                    .map(interpret_mutation)
            }
            PlanAction::Update { .. } => {
                let handle = resource
                    .update
                    .ok_or_else(|| EngineError::InvalidResource {
                        fqn: resource.fqn.clone(),
                        message: "update action requires an `update` hook".to_owned(),
                    })?;
                self.call_hook(&resource.fqn, handle, ctx_host)
                    .await
                    .map(interpret_mutation)
            }
            PlanAction::DriftAutofix { .. } => {
                let handle = resource
                    .update
                    .ok_or_else(|| EngineError::InvalidResource {
                        fqn: resource.fqn.clone(),
                        message: "autofix requires an `update` hook or recreation".to_owned(),
                    })?;
                self.call_hook(&resource.fqn, handle, ctx_host)
                    .await
                    .map(interpret_mutation)
            }
            PlanAction::Replace { .. } => Err(EngineError::InvalidArgument(
                "replacement requires prior state and delete/create".into(),
            )),
            PlanAction::Noop | PlanAction::DriftObserved { .. } | PlanAction::Delete => {
                Ok(HookOutput {
                    outputs: Value::Null,
                    etag: None,
                })
            }
            PlanAction::DriftError { .. } => Err(EngineError::InvalidArgument(
                "drift error cannot be executed".to_owned(),
            )),
        }
    }

    async fn recreate(
        &mut self,
        resource: &RegisteredResource,
        prior: Option<&ResourceRecord>,
        prior_outputs: &BTreeMap<String, Value>,
        outputs: &BTreeMap<String, Value>,
    ) -> Result<HookOutput, EngineError> {
        // Validate both hooks before deleting anything.
        if resource.create.is_none() {
            return Err(EngineError::InvalidResource {
                fqn: resource.fqn.clone(),
                message: "replacement requires a `create` hook".into(),
            });
        }
        if let Some(prior) = prior {
            self.delete_prior(resource, prior, prior_outputs).await?;
            self.remove_record(&resource.fqn)?;
        }
        let mut remaining = outputs.clone();
        remaining.remove(&resource.fqn);
        self.mutate(resource, &PlanAction::Create, &remaining, "")
            .await
            .map_err(|source| EngineError::RecreateFailed {
                fqn: resource.fqn.clone(),
                source: Box::new(source),
            })
    }

    async fn delete_prior(
        &mut self,
        resource: &RegisteredResource,
        prior: &ResourceRecord,
        outputs: &BTreeMap<String, Value>,
    ) -> Result<(), EngineError> {
        let delete = resource
            .delete
            .ok_or_else(|| EngineError::InvalidResource {
                fqn: resource.fqn.clone(),
                message: "deletion requires a `delete` hook; state retained".into(),
            })?;
        let inputs = self.deletion_inputs(resource, prior, outputs)?;
        let prior_outputs = outputs.get(&resource.fqn).cloned().unwrap_or(Value::Null);
        let ctx = json!({
            "fqn": resource.fqn, "type": prior.resource_type, "inputs": inputs,
            "state": prior_outputs, "outputs": prior_outputs, "etag": prior.etag,
        });
        self.call_hook(&resource.fqn, delete, json_to_host(&ctx))
            .await?;
        Ok(())
    }

    fn deletion_inputs(
        &mut self,
        resource: &RegisteredResource,
        prior: &ResourceRecord,
        outputs: &BTreeMap<String, Value>,
    ) -> Result<Value, EngineError> {
        self.ensure_scope()?;
        self.last_applied_inputs(resource, prior, outputs)
    }

    /// Recover durable identity, but bind transient references and handles to this run.
    fn last_applied_inputs(
        &self,
        resource: &RegisteredResource,
        prior: &ResourceRecord,
        outputs: &BTreeMap<String, Value>,
    ) -> Result<Value, EngineError> {
        validate_prior_identity(&self.host, prior)?;
        let scope = self.scope.as_ref().expect("scope loaded");
        let cipher = FieldCipher::new(
            &self.config.project,
            &self.config.stage,
            &resource.fqn,
            &scope.kid,
            &scope.dek,
        );
        let opened = cipher.open_json(prior.resolved_inputs.as_ref().unwrap_or(&prior.inputs))?;
        // Restore handles before resolving symbolic ephemeral references: their
        // outputs already contain current arena handles, not stored secret markers.
        let restored = restore_handles(&self.host, &opened, &resource.inputs, outputs)?;
        self.host
            .resolve_refs(&restored, outputs)
            .map_err(EngineError::InvalidArgument)
    }

    fn read_context(
        &self,
        resource: &RegisteredResource,
        prior: Option<&ResourceRecord>,
        outputs: &BTreeMap<String, Value>,
    ) -> Result<Value, EngineError> {
        let inputs = match prior {
            Some(prior) => self.last_applied_inputs(resource, prior, outputs)?,
            None => resolved_inputs(&self.host, resource, outputs)?,
        };
        let state = outputs.get(&resource.fqn).cloned().unwrap_or(Value::Null);
        Ok(json!({
            "fqn": resource.fqn,
            "type": resource.resource_type,
            "inputs": inputs,
            "state": state,
            "outputs": state,
            "etag": prior.map_or("", |prior| prior.etag.as_str()),
        }))
    }

    fn remove_record(&self, fqn: &str) -> Result<(), EngineError> {
        self.backend
            .delete_resource(&self.config.project, &self.config.stage, fqn)?;
        // A completed deletion is durable even if a later hook fails.
        self.backend
            .write_exports(&self.config.project, &self.config.stage, &json!({}))?;
        self.update_index()
    }

    async fn call_hook(
        &mut self,
        fqn: &str,
        handle: vaeljs_lite_core::JsFunctionHandle,
        argument: HostValue,
    ) -> Result<Value, EngineError> {
        let runtime = self.runtime.as_mut().ok_or(EngineError::NotLoaded)?;
        let value = runtime
            .call_function_async(handle, vec![argument])
            .await
            .map_err(|error| EngineError::Hook {
                fqn: fqn.to_owned(),
                message: self.host.redactor.scrub(&error.to_string()),
            })?;
        host_to_json(&value).map_err(|message| EngineError::Hook {
            fqn: fqn.to_owned(),
            message,
        })
    }

    fn persist(
        &mut self,
        step: &PlanStep,
        mutated: &HookOutput,
        resolved_inputs: &Value,
    ) -> Result<u64, EngineError> {
        self.ensure_scope()?;
        self.persist_scope()?;
        let resource = step
            .resource
            .as_ref()
            .ok_or_else(|| EngineError::InvalidResource {
                fqn: step.fqn.clone(),
                message: "cannot persist a resource without a definition".to_owned(),
            })?;
        let spec = step
            .spec
            .as_ref()
            .ok_or_else(|| EngineError::InvalidResource {
                fqn: step.fqn.clone(),
                message: "cannot persist a resource without a spec".to_owned(),
            })?;
        let storage = self
            .host
            .storage_inputs(&resource.inputs)
            .map_err(|message| EngineError::Hook {
                fqn: resource.fqn.clone(),
                message,
            })?;
        let prior_inputs = step.prior.as_ref().map(|prior| &prior.inputs);
        let resolved_storage = self
            .host
            .storage_inputs(resolved_inputs)
            .map_err(EngineError::InvalidArgument)?;
        let output_storage = self
            .host
            .storage_inputs(&mutated.outputs)
            .map_err(EngineError::InvalidArgument)?;
        if contains_marker(&output_storage, &|value| {
            value.get("$ephemeral").is_some() || value.get("$ephemeralHash").is_some()
        }) {
            return Err(EngineError::InvalidArgument(
                "ephemeral secrets cannot be persisted in resource outputs".into(),
            ));
        }
        let scope = self.scope.as_ref().expect("scope loaded");
        let cipher = FieldCipher::new(
            &self.config.project,
            &self.config.stage,
            &resource.fqn,
            &scope.kid,
            &scope.dek,
        );
        let sealed = cipher.seal_json(&storage, prior_inputs)?;
        let sealed_resolved = cipher.seal_json(
            &resolved_storage,
            step.prior
                .as_ref()
                .and_then(|prior| prior.resolved_inputs.as_ref()),
        )?;
        let prior_outputs = step.prior.as_ref().map(|prior| &prior.outputs);
        let sealed_outputs = cipher
            .for_outputs()
            .seal_json(&output_storage, prior_outputs)?;

        let now = now_unix();
        let mut record = ResourceRecord::new(spec, step.input_hash.as_str(), now);
        record.serial = step
            .prior
            .as_ref()
            .map_or(1, |prior| prior.serial.saturating_add(1));
        record.schema = RESOURCE_SCHEMA.to_owned();
        record.inputs = sealed;
        record.resolved_inputs = Some(sealed_resolved);
        record.outputs = sealed_outputs;
        record.etag = mutated
            .etag
            .clone()
            .or_else(|| {
                mutated
                    .outputs
                    .get("etag")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
            })
            .unwrap_or_default();
        record.observed_at = now.to_string();

        let body = serde_json::to_value(&record).map_err(|_| StateError::InvalidDocument)?;
        self.backend.write_resource(
            &self.config.project,
            &self.config.stage,
            &resource.fqn,
            &body,
        )?;
        Ok(record.serial)
    }

    async fn destroy_inner(
        &mut self,
        priors: BTreeMap<String, ResourceRecord>,
    ) -> Result<DestroyReport, EngineError> {
        let mut outputs = self.open_prior_outputs(priors.values())?;
        outputs.extend(self.ephemeral_outputs.clone());

        let graph = self.graph()?;
        let order = graph.destroy_order();

        let mut report = DestroyReport::default();
        for fqn in order {
            let Some(prior) = priors.get(&fqn) else {
                continue;
            };
            let resource = self.registry[&fqn].clone();
            self.delete_prior(&resource, prior, &outputs)
                .await
                .map_err(|source| EngineError::DestroyFailed {
                    completed: report.destroyed.clone(),
                    source: Box::new(source),
                })?;
            self.remove_record(&fqn)?;
            report.destroyed.push(fqn);
            report.records_removed += 1;
        }

        let empty = serde_json::json!({});
        self.backend
            .write_exports(&self.config.project, &self.config.stage, &empty)?;
        self.update_index()?;
        Ok(report)
    }

    fn write_exports(&self, outputs: &BTreeMap<String, Value>) -> Result<(), EngineError> {
        let exports = self.host.exports.lock().expect("exports poisoned").clone();
        if contains_marker(&exports, &|value| {
            value
                .get("$vaelRef")
                .and_then(Value::as_str)
                .is_some_and(|fqn| self.ephemeral_outputs.contains_key(fqn))
        }) {
            return Err(EngineError::InvalidArgument(
                "ephemeral outputs are operation-scoped and cannot be exported".into(),
            ));
        }
        let body = if exports.is_null() {
            serde_json::json!({})
        } else {
            self.host
                .resolve_refs(&exports, outputs)
                .map_err(EngineError::InvalidArgument)?
        };
        if contains_marker(&body, &|value| {
            value.get("$vaelSecret").is_some() || value.get("$vaelEphemeralSecret").is_some()
        }) {
            return Err(EngineError::InvalidArgument(
                "secret handles cannot be written to exports".into(),
            ));
        }
        self.backend
            .write_exports(&self.config.project, &self.config.stage, &body)?;
        Ok(())
    }

    fn update_index(&self) -> Result<(), EngineError> {
        let path = self.config.state_root.join(".vrealm").join("index.sqlite");
        let mut index = ResourceIndex::open(&path)?;
        index.rebuild_from_backend(
            self.backend.as_ref(),
            &self.config.project,
            &self.config.stage,
        )?;
        Ok(())
    }

    // Called under the mutation lock, before even read/ephemeral hooks. Another
    // writer may have initialized the scope since a memory-only plan.
    fn refresh_scope(&mut self) -> Result<(), EngineError> {
        if !self.scope_key_injected {
            self.scope = None;
        }
        self.ensure_scope()
    }

    fn ensure_scope(&mut self) -> Result<(), EngineError> {
        if self.scope.is_some() {
            return Ok(());
        }
        if let Some(ring) = self
            .backend
            .read_scope_keyring(&self.config.project, &self.config.stage)?
        {
            let party = self.config.age_party.as_ref().ok_or_else(|| {
                EngineError::InvalidArgument(
                    "use with_scope_key for an unlocked non-age keyring".into(),
                )
            })?;
            let dek = ring.open_with_age(party)?;
            let kid = self
                .backend
                .read_scope_meta(&self.config.project, &self.config.stage)?
                .and_then(|meta| meta.get("kid").and_then(Value::as_str).map(str::to_owned))
                .unwrap_or_else(|| "dek".into());
            self.scope = Some(ScopeState {
                dek,
                kid,
                persisted: true,
            });
            return Ok(());
        }
        match self
            .backend
            .read_scope_key(&self.config.project, &self.config.stage)?
        {
            Some(bytes) => {
                let party = self.config.age_party.as_ref().ok_or_else(|| {
                    EngineError::InvalidArgument("scope key was not supplied".into())
                })?;
                let dek = ScopeDek::open_for(&bytes, party)?;
                let kid = self
                    .backend
                    .read_scope_meta(&self.config.project, &self.config.stage)?
                    .and_then(|meta| meta.get("kid").and_then(Value::as_str).map(str::to_owned))
                    .unwrap_or_else(|| "dek".to_owned());
                self.scope = Some(ScopeState {
                    dek,
                    kid,
                    persisted: true,
                });
            }
            None => {
                if self
                    .backend
                    .read_scope_meta(&self.config.project, &self.config.stage)?
                    .is_some()
                    || self
                        .backend
                        .read_exports(&self.config.project, &self.config.stage)?
                        .is_some()
                    || !self
                        .backend
                        .list_resources(&self.config.project, &self.config.stage)?
                        .is_empty()
                {
                    return Err(EngineError::InvalidArgument(
                        "scope key is missing on an initialized scope; restore the original keyring".into(),
                    ));
                }
                let dek = ScopeDek::generate()?;
                let kid = format!("dek-{}", now_unix());
                self.scope = Some(ScopeState {
                    dek,
                    kid,
                    persisted: false,
                });
            }
        }
        Ok(())
    }

    fn persist_scope(&mut self) -> Result<(), EngineError> {
        let scope = self.scope.as_mut().expect("scope loaded");
        if !scope.persisted {
            let party =
                self.config.age_party.as_ref().ok_or_else(|| {
                    EngineError::InvalidArgument("scope key was not supplied".into())
                })?;
            let wrapped = scope.dek.wrap_for(&[party])?;
            self.backend
                .write_scope_key(&self.config.project, &self.config.stage, &wrapped)?;
            self.backend.write_scope_meta(
                &self.config.project,
                &self.config.stage,
                &serde_json::json!({"kid": scope.kid}),
            )?;
            scope.persisted = true;
        }
        Ok(())
    }

    fn acquire_lock(&self, operation: &str) -> Result<StateLockGuard, EngineError> {
        Ok(self.backend.acquire_lock(
            &self.config.project,
            &self.config.stage,
            LOCK_OWNER,
            operation,
            LOCK_TTL,
        )?)
    }

    fn release_lock(&self, lease: &StateLockGuard) {
        let _ = self
            .backend
            .release_lock(&self.config.project, &self.config.stage, lease);
    }
}

fn spec_of(resource: &RegisteredResource) -> ResourceSpec {
    let mut spec = ResourceSpec::new(
        resource.fqn.clone(),
        resource.resource_type.clone(),
        resource.inputs.clone(),
    );
    spec.depends_on = resource.depends_on.clone();
    spec.aliases = resource.aliases.clone();
    spec.replace_on_change = resource.replace_on_change.clone();
    spec.drift_policy = resource.drift_policy.clone();
    spec.refresh_ttl_secs = resource.refresh_ttl_secs;
    spec
}

fn resource_record(body: Value) -> Result<ResourceRecord, EngineError> {
    serde_json::from_value(body).map_err(|_| EngineError::State(StateError::InvalidDocument))
}

fn orphan_error(fqn: &str) -> EngineError {
    EngineError::InvalidResource {
        fqn: fqn.to_owned(),
        message: "stored resource has no declaration; restore the declaration for destroy or explicitly run `vrealm state forget <fqn>` (state only, no remote deletion)".into(),
    }
}

fn validate_prior_identity(
    host: &RealmHostState,
    prior: &ResourceRecord,
) -> Result<(), EngineError> {
    let ephemerals = host.ephemerals.lock().expect("ephemerals poisoned");
    let symbolic = |value: &Value| {
        value.get("$vaelRef").is_some_and(|target| {
            target
                .as_str()
                .is_none_or(|fqn| !ephemerals.contains_key(fqn))
        })
    };
    if prior.resolved_inputs.as_ref().map_or_else(
        || contains_marker(&prior.inputs, &symbolic),
        |inputs| contains_marker(inputs, &symbolic),
    ) {
        return Err(EngineError::InvalidResource {
            fqn: prior.fqn.clone(),
            message: "stored referenced inputs lack a safe last-applied resolved identity; state retained. Recover the original deletion identity before retrying, or explicitly run `vrealm state forget <fqn>` (state only, no remote deletion)".into(),
        });
    }
    Ok(())
}

fn contains_marker(value: &Value, predicate: &impl Fn(&Value) -> bool) -> bool {
    predicate(value)
        || match value {
            Value::Object(map) => map.values().any(|value| contains_marker(value, predicate)),
            Value::Array(items) => items.iter().any(|value| contains_marker(value, predicate)),
            _ => false,
        }
}

fn has_pending_ref(value: &Value, outputs: &BTreeMap<String, Value>) -> bool {
    match value {
        Value::Object(map) => {
            if let Some(target) = map.get("$vaelRef").and_then(Value::as_str) {
                !outputs.contains_key(target)
            } else {
                map.values().any(|value| has_pending_ref(value, outputs))
            }
        }
        Value::Array(items) => items.iter().any(|value| has_pending_ref(value, outputs)),
        _ => false,
    }
}

/// Decrypt output envelopes directly into arena handles, without a plaintext JSON copy.
fn open_output_handles(
    host: &RealmHostState,
    cipher: &FieldCipher<'_>,
    value: &Value,
    path: &str,
) -> Result<Value, EngineError> {
    if value.get("$secret").is_some() {
        let plaintext = cipher.open_field(path, value)?;
        return Ok(json!({"$vaelSecret": host.insert_secret(plaintext.as_str(), false)}));
    }
    match value {
        Value::Object(map) => map
            .iter()
            .map(|(key, child)| {
                let segment = key.replace('~', "~0").replace('/', "~1");
                Ok((
                    key.clone(),
                    open_output_handles(host, cipher, child, &format!("{path}/{segment}"))?,
                ))
            })
            .collect::<Result<serde_json::Map<_, _>, EngineError>>()
            .map(Value::Object),
        Value::Array(items) => items
            .iter()
            .enumerate()
            .map(|(index, child)| {
                open_output_handles(host, cipher, child, &format!("{path}/{index}"))
            })
            .collect::<Result<Vec<_>, _>>()
            .map(Value::Array),
        other => Ok(other.clone()),
    }
}

/// Restore sealed prior inputs to arena handles, never plaintext JS values.
fn restore_handles(
    host: &RealmHostState,
    value: &Value,
    desired: &Value,
    outputs: &BTreeMap<String, Value>,
) -> Result<Value, EngineError> {
    if let Some(plaintext) = value.get("$seal").and_then(Value::as_str) {
        return Ok(json!({"$vaelSecret": host.insert_secret(plaintext, false)}));
    }
    if value.get("$ephemeralHash").is_some() {
        let desired = host
            .resolve_refs(desired, outputs)
            .map_err(EngineError::InvalidArgument)?;
        if desired.get("$vaelEphemeralSecret").is_some() {
            host.storage_inputs(&desired)
                .map_err(EngineError::InvalidArgument)?;
            return Ok(desired);
        }
        return Err(EngineError::InvalidArgument(
            "tracked operation requires the ephemeral secret input to be supplied again".into(),
        ));
    }
    match value {
        Value::Object(map) => map
            .iter()
            .map(|(key, value)| {
                Ok((
                    key.clone(),
                    restore_handles(host, value, &desired[key], outputs)?,
                ))
            })
            .collect::<Result<serde_json::Map<_, _>, EngineError>>()
            .map(Value::Object),
        Value::Array(items) => items
            .iter()
            .enumerate()
            .map(|(index, value)| restore_handles(host, value, &desired[index], outputs))
            .collect::<Result<Vec<_>, _>>()
            .map(Value::Array),
        other => Ok(other.clone()),
    }
}

fn resolved_inputs(
    host: &RealmHostState,
    resource: &RegisteredResource,
    outputs: &BTreeMap<String, Value>,
) -> Result<Value, EngineError> {
    // Secrets deliberately stay as opaque handles here: they are resolved only
    // by the host operation that sends them (http/docker/sql), never exposed to
    // user JavaScript as plaintext.
    host.resolve_refs(&resource.inputs, outputs)
        .map_err(|message| EngineError::Hook {
            fqn: resource.fqn.clone(),
            message,
        })
}

/// Snapshot persistent parent identities without copying operation-scoped outputs.
fn durable_inputs(
    host: &RealmHostState,
    value: &Value,
    outputs: &BTreeMap<String, Value>,
    ephemerals: &BTreeMap<String, Value>,
) -> Result<Value, EngineError> {
    if let Some(target) = value.get("$vaelRef").and_then(Value::as_str) {
        return if ephemerals.contains_key(target) {
            Ok(value.clone())
        } else {
            host.resolve_refs(value, outputs)
                .map_err(EngineError::InvalidArgument)
        };
    }
    match value {
        Value::Object(map) => map
            .iter()
            .map(|(key, value)| {
                Ok((
                    key.clone(),
                    durable_inputs(host, value, outputs, ephemerals)?,
                ))
            })
            .collect::<Result<serde_json::Map<_, _>, EngineError>>()
            .map(Value::Object),
        Value::Array(items) => items
            .iter()
            .map(|value| durable_inputs(host, value, outputs, ephemerals))
            .collect::<Result<Vec<_>, _>>()
            .map(Value::Array),
        other => Ok(other.clone()),
    }
}

fn drift_block(steps: &[PlanStep], on_drift: OnDrift) -> DriftBlock {
    let entries: Vec<DriftEntry> = steps
        .iter()
        .filter(|step| {
            matches!(step.action, PlanAction::DriftError { .. })
                || (step.remote_drifted
                    && (on_drift == OnDrift::Error
                        || step
                            .spec
                            .as_ref()
                            .is_some_and(|spec| spec.drift_policy == DriftPolicy::Error)))
        })
        .map(|step| DriftEntry {
            fqn: step.fqn.clone(),
            fields: step.drifted_fields.clone(),
        })
        .collect();
    DriftBlock { entries }
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or(0)
}
