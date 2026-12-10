//! The two-phase plan/apply engine.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};
use vaeljs_lite_core::{HostValue, Runtime, RuntimeOptions};
use vrealm_core::{
    ExecutionMode, OnDrift, PlanAction, RESOURCE_SCHEMA, ResourceGraph, ResourceRecord,
    ResourceSpec, SecretVaultArena, TelemetrySink, compute_input_hash, diff_resource,
    needs_remote_read,
};
use vrealm_state::{
    AgeParty, FieldCipher, LocalFsBackend, LockLease, ResourceIndex, ScopeDek, StateBackend,
    StateError,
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
}

/// A full plan.
#[derive(Debug, Clone)]
pub struct ExecutionPlan {
    /// Steps in execution order.
    pub actions: Vec<PlannedAction>,
}

impl ExecutionPlan {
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
    config: EngineConfig,
    backend: Arc<LocalFsBackend>,
    host: Arc<RealmHostState>,
    runtime: Option<Runtime>,
    registry: BTreeMap<String, RegisteredResource>,
    loaded: Option<LoadedTopology>,
    scope: Option<ScopeState>,
}

impl VrealmEngine {
    /// Builds an engine and its shared host state.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError`] when the HTTP transport or host state cannot be
    /// built.
    pub fn new(config: EngineConfig) -> Result<Self, EngineError> {
        let backend = Arc::new(LocalFsBackend::new(config.state_root.clone()));
        let host = Arc::new(
            RealmHostState::new(
                config.project.clone(),
                config.stage.clone(),
                backend.clone(),
                Arc::clone(&config.telemetry_sink),
            )
            .map_err(EngineError::InvalidArgument)?,
        );
        Ok(Self {
            config,
            backend,
            host,
            runtime: None,
            registry: BTreeMap::new(),
            loaded: None,
            scope: None,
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
        let mut runtime =
            Runtime::with_options(options).map_err(|error| EngineError::Load(error.to_string()))?;
        runtime
            .load_file_async(entry_path)
            .await
            .map_err(|error| EngineError::Load(error.to_string()))?;

        self.registry = self.host.snapshot_registry();
        let specs = self.registry.values().map(spec_of).collect::<Vec<_>>();
        let graph = ResourceGraph::try_from_specs(specs)?;
        let topology = LoadedTopology {
            resources: self.registry.keys().cloned().collect(),
            apply_order: graph.apply_order(),
        };
        self.runtime = Some(runtime);
        self.loaded = Some(topology.clone());
        self.scope = None;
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
        let (plan, _steps) = self.plan_inner(mode, on_drift).await?;
        Ok(plan)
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
    /// A single [`PlanAction::DriftError`] aborts the run before any mutation.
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
        let outcome = self.apply_inner(mode, on_drift).await;
        self.release_lock(&lease);
        outcome
    }

    /// Destroys every stored resource under an exclusive scope lock.
    ///
    /// Resources still present in the loaded code are removed through their
    /// `delete` hook; records with no current hook are dropped from state only.
    ///
    /// # Errors
    ///
    /// Returns [`EngineError`] for hook, state, or lock failures.
    pub async fn destroy(&mut self) -> Result<DestroyReport, EngineError> {
        let _phase = self.host.enter_phase(ExecutionPhase::Destroy);
        self.require_loaded()?;
        let lease = self.acquire_lock("destroy")?;
        let outcome = self.destroy_inner().await;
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
        self.loaded = None;
        self.runtime = None;
        self.scope = None;
    }

    fn require_loaded(&self) -> Result<(), EngineError> {
        if self.runtime.is_some() && self.loaded.is_some() {
            Ok(())
        } else {
            Err(EngineError::NotLoaded)
        }
    }

    async fn plan_inner(
        &mut self,
        mode: ExecutionMode,
        on_drift: OnDrift,
    ) -> Result<(ExecutionPlan, Vec<PlanStep>), EngineError> {
        let _phase = self.host.enter_phase(ExecutionPhase::Plan);
        self.require_loaded()?;
        let host = Arc::clone(&self.host);
        let backend = Arc::clone(&self.backend);
        let registry = self.registry.clone();
        // Validate the complete state layout before invoking any provider read.
        let stored = backend.list_resources(&self.config.project, &self.config.stage)?;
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
        let graph = ResourceGraph::try_from_specs(specs)?;
        let order = graph.apply_order();

        let mut priors = BTreeMap::new();
        for fqn in registry.keys() {
            if let Some(body) =
                backend.read_resource(&self.config.project, &self.config.stage, fqn)?
            {
                let record = resource_record(body)?;
                priors.insert(fqn.clone(), record);
            }
        }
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
                Ok((fqn.clone(), compared))
            })
            .collect::<Result<_, StateError>>()?;

        let outputs: BTreeMap<String, Value> = priors
            .iter()
            .map(|(fqn, record)| (fqn.clone(), record.outputs.clone()))
            .collect();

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
                let etag = priors
                    .get(fqn)
                    .map(|record| record.etag.as_str())
                    .unwrap_or("");
                let ctx = read_context(&host, resource, &outputs, etag)?;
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
            let etag = priors
                .get(&fqn)
                .map(|record| record.etag.as_str())
                .unwrap_or("");
            let ctx = read_context(&host, resource, &outputs, etag)?;
            let result = self.call_hook(&fqn, handle, json_to_host(&ctx)).await?;
            let prior_outputs = outputs.get(&fqn);
            if let Some(observation) = interpret_read(&result, prior_outputs) {
                observations.insert(fqn.clone(), observation);
            }
        }

        let absent = json!({ "$vaelAbsent": true });
        let mut steps = Vec::new();
        for fqn in &order {
            let resource = &registry[fqn.as_str()];
            let spec = specs_by_fqn
                .get(fqn)
                .cloned()
                .ok_or(EngineError::NotLoaded)?;
            let prior = priors.get(fqn).cloned();
            let observation = observations.get(fqn).map(|observation| match observation {
                Observation::Present(value) => value,
                Observation::Absent => &absent,
            });
            // Preserve original sealed priors for persistence; only the private
            // comparison copy contains keyed tokens. Never diff display redaction.
            let action = diff_resource(
                Some(&spec),
                comparison_priors.get(fqn),
                observation,
                on_drift,
            );
            let input_hash = current_hashes.get(fqn).cloned().unwrap_or_default();
            steps.push(PlanStep {
                fqn: fqn.clone(),
                resource: Some(resource.clone()),
                spec: Some(spec),
                prior,
                action,
                input_hash,
            });
        }

        // Orphans: present in state, absent from code. Reverse lexical order is
        // the deterministic reverse of the stored (sorted) listing.
        let mut orphans: Vec<String> = stored
            .into_iter()
            .filter(|fqn| !registry.contains_key(fqn))
            .collect();
        orphans.sort();
        orphans.reverse();
        for fqn in orphans {
            let body = backend.read_resource(&self.config.project, &self.config.stage, &fqn)?;
            let Some(body) = body else {
                continue;
            };
            let prior = resource_record(body)?;
            steps.push(PlanStep {
                fqn: fqn.clone(),
                resource: None,
                spec: None,
                action: PlanAction::Delete,
                prior: Some(prior),
                input_hash: String::new(),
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
                        .unwrap_or_default(),
                    action: step.action.clone(),
                })
                .collect(),
        };
        Ok((plan, steps))
    }

    async fn apply_inner(
        &mut self,
        mode: ExecutionMode,
        on_drift: OnDrift,
    ) -> Result<ApplyReport, EngineError> {
        let (plan, steps) = self.plan_inner(mode, on_drift).await?;
        if plan.has_drift_error() {
            return Err(EngineError::DriftBlocked(drift_block(&steps)));
        }
        let _phase = self.host.enter_phase(ExecutionPhase::Apply);

        let mut outputs: BTreeMap<String, Value> = steps
            .iter()
            .filter_map(|step| {
                step.prior
                    .as_ref()
                    .map(|prior| (step.fqn.clone(), prior.outputs.clone()))
            })
            .collect();

        let mut report = ApplyReport::default();
        for step in &steps {
            let label = match &step.action {
                PlanAction::Noop | PlanAction::DriftObserved { .. } => continue,
                PlanAction::Delete => {
                    // Orphans have no current hook; remove their record only.
                    self.backend.delete_resource(
                        &self.config.project,
                        &self.config.stage,
                        &step.fqn,
                    )?;
                    report.resources_written += 1;
                    continue;
                }
                PlanAction::DriftError { .. } => {
                    return Err(EngineError::DriftBlocked(drift_block(&steps)));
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
            let mutated = self.mutate(&resource, &step.action, &outputs, etag).await?;
            let serial = self.persist(step, &mutated)?;
            outputs.insert(step.fqn.clone(), mutated.outputs);
            report.applied.push(AppliedChange {
                fqn: step.fqn.clone(),
                action: label,
                serial,
            });
            report.resources_written += 1;
        }

        self.write_exports()?;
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
            PlanAction::Replace { .. } | PlanAction::DriftAutofix { .. } => {
                if let Some(handle) = resource.update {
                    return self
                        .call_hook(&resource.fqn, handle, ctx_host)
                        .await
                        .map(interpret_mutation);
                }
                // No update hook: recreate through delete then create.
                if let Some(handle) = resource.delete {
                    self.call_hook(&resource.fqn, handle, ctx_host.clone())
                        .await?;
                }
                let handle = resource
                    .create
                    .ok_or_else(|| EngineError::InvalidResource {
                        fqn: resource.fqn.clone(),
                        message: "recreate requires a `create` hook".to_owned(),
                    })?;
                self.call_hook(&resource.fqn, handle, ctx_host)
                    .await
                    .map(interpret_mutation)
            }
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

    fn persist(&mut self, step: &PlanStep, mutated: &HookOutput) -> Result<u64, EngineError> {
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
        let scope = self.scope.as_ref().expect("scope loaded");
        let cipher = FieldCipher::new(
            &self.config.project,
            &self.config.stage,
            &resource.fqn,
            &scope.kid,
            &scope.dek,
        );
        let sealed = cipher.seal_json(&storage, prior_inputs)?;

        let now = now_unix();
        let mut record = ResourceRecord::new(spec, step.input_hash.as_str(), now);
        record.serial = step
            .prior
            .as_ref()
            .map_or(1, |prior| prior.serial.saturating_add(1));
        record.schema = RESOURCE_SCHEMA.to_owned();
        record.inputs = sealed;
        record.outputs = mutated.outputs.clone();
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

    async fn destroy_inner(&mut self) -> Result<DestroyReport, EngineError> {
        let host = Arc::clone(&self.host);
        let backend = Arc::clone(&self.backend);
        let stored = backend.list_resources(&self.config.project, &self.config.stage)?;

        let mut priors = BTreeMap::new();
        for fqn in &stored {
            if let Some(body) =
                backend.read_resource(&self.config.project, &self.config.stage, fqn)?
            {
                priors.insert(fqn.clone(), resource_record(body)?);
            }
        }
        let outputs: BTreeMap<String, Value> = priors
            .iter()
            .map(|(fqn, record)| (fqn.clone(), record.outputs.clone()))
            .collect();

        let mut order = stored.clone();
        order.sort();
        order.reverse();

        let mut report = DestroyReport::default();
        for fqn in order {
            if let Some(resource) = self.registry.get(&fqn).cloned()
                && let Some(handle) = resource.delete
            {
                let inputs = resolved_inputs(&host, &resource, &outputs)?;
                let state = outputs.get(&fqn).cloned().unwrap_or(Value::Null);
                let etag = priors
                    .get(&fqn)
                    .map(|record| record.etag.clone())
                    .unwrap_or_default();
                let ctx = json!({
                    "fqn": resource.fqn,
                    "type": resource.resource_type,
                    "inputs": inputs,
                    "state": state,
                    "outputs": state,
                    "etag": etag,
                });
                let _ = self.call_hook(&fqn, handle, json_to_host(&ctx)).await;
            }
            self.backend
                .delete_resource(&self.config.project, &self.config.stage, &fqn)?;
            report.destroyed.push(fqn);
            report.records_removed += 1;
        }

        let empty = serde_json::json!({});
        self.backend
            .write_exports(&self.config.project, &self.config.stage, &empty)?;
        self.update_index()?;
        Ok(report)
    }

    fn write_exports(&self) -> Result<(), EngineError> {
        let exports = self.host.exports.lock().expect("exports poisoned").clone();
        let body = if exports.is_null() {
            serde_json::json!({})
        } else {
            exports
        };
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

    fn ensure_scope(&mut self) -> Result<(), EngineError> {
        if self.scope.is_some() {
            return Ok(());
        }
        match self
            .backend
            .read_scope_key(&self.config.project, &self.config.stage)?
        {
            Some(bytes) => {
                let dek = ScopeDek::open_for(&bytes, &self.config.age_party)?;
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
            let wrapped = scope.dek.wrap_for(&[&self.config.age_party])?;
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

    fn acquire_lock(&self, operation: &str) -> Result<LockLease, EngineError> {
        Ok(self.backend.acquire_lock(
            &self.config.project,
            &self.config.stage,
            LOCK_OWNER,
            operation,
            LOCK_TTL,
        )?)
    }

    fn release_lock(&self, lease: &LockLease) {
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

fn read_context(
    host: &RealmHostState,
    resource: &RegisteredResource,
    outputs: &BTreeMap<String, Value>,
    etag: &str,
) -> Result<Value, EngineError> {
    let inputs = resolved_inputs(host, resource, outputs)?;
    let state = outputs.get(&resource.fqn).cloned().unwrap_or(Value::Null);
    Ok(json!({
        "fqn": resource.fqn,
        "type": resource.resource_type,
        "inputs": inputs,
        "state": state,
        "outputs": state,
        "etag": etag,
    }))
}

fn drift_block(steps: &[PlanStep]) -> DriftBlock {
    let entries: Vec<DriftEntry> = steps
        .iter()
        .filter_map(|step| match &step.action {
            PlanAction::DriftError { drifted_fields } => Some(DriftEntry {
                fqn: step.fqn.clone(),
                fields: drifted_fields.clone(),
            }),
            _ => None,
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
