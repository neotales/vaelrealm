//! Resource IR and the actions a plan can emit.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Schema identifier stored on every persisted resource record.
pub const RESOURCE_SCHEMA: &str = "vaelrealm.resource.v1";

/// How a single resource reacts when live state disagrees with the last apply.
///
/// The default is [`DriftPolicy::Autofix`]. [`OnDrift`] can make a run stricter
/// (fail, or report only) but cannot weaken a resource that already refuses
/// automatic writes. [`DriftPolicy::IgnoreFields`] always filters the named
/// fields before either side chooses an action.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum DriftPolicy {
    /// Converge remote state back to the spec.
    ///
    /// Persisted as `"reconcile"`. `"autofix"` is accepted on read.
    #[default]
    #[serde(rename = "reconcile", alias = "autofix")]
    Autofix,
    /// Fail the plan when drift remains after ignore filters.
    #[serde(rename = "error")]
    Error,
    /// Report drift and do not write.
    #[serde(rename = "observe-only", alias = "observe")]
    Observe,
    /// Replace the resource when drifted fields remain.
    #[serde(rename = "recreate-on-drift", alias = "recreate")]
    Recreate,
    /// Drop these field paths from the drift set. Remaining fields follow autofix.
    #[serde(rename = "ignoreFields")]
    IgnoreFields(Vec<String>),
}

/// Run-level override applied on top of each resource's [`DriftPolicy`].
///
/// [`OnDrift::Autofix`] defers to the resource. [`OnDrift::Error`] fails closed
/// on any remaining drift. [`OnDrift::Observe`] never returns a mutating action.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum OnDrift {
    /// Use the resource policy after ignore filters.
    #[default]
    Autofix,
    /// Fail the plan if any drifted field remains.
    Error,
    /// Report drift and do not mutate, regardless of the resource policy.
    Observe,
}

/// How much live state a run is willing to read before planning.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum ExecutionMode {
    /// Skip the remote read when the input hash, dependency digests, and TTL agree.
    #[default]
    Reconcile,
    /// Always read live state before planning.
    Strict,
    /// Read-only drift audit. Never a reason to skip the read.
    Observe,
    /// Import a remote resource into state.
    Adopt,
}

/// Desired shape of one resource, as produced by phase-1 evaluation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResourceSpec {
    /// Fully-qualified resource name. Unique inside one graph.
    pub fqn: String,
    /// Provider type, for example `cloudflare:dns/record`.
    pub resource_type: String,
    /// Desired inputs. May contain `$vaelRef` objects.
    pub inputs: Value,
    /// Explicit edges. `$vaelRef` markers are added on top of these.
    pub depends_on: Vec<String>,
    /// Previous fully-qualified names that should adopt this resource's state.
    pub aliases: Vec<String>,
    /// Input field paths whose change forces a replace instead of an update.
    pub replace_on_change: Vec<String>,
    /// Per-resource drift behaviour. Defaults to autofix / reconcile.
    pub drift_policy: DriftPolicy,
    /// Seconds the last observation stays fresh in [`ExecutionMode::Reconcile`].
    ///
    /// `None` means an unchanged hash never expires.
    pub refresh_ttl_secs: Option<u64>,
}

impl ResourceSpec {
    /// Builds a spec with empty edges and the default drift policy.
    #[must_use]
    pub fn new(fqn: impl Into<String>, resource_type: impl Into<String>, inputs: Value) -> Self {
        Self {
            fqn: fqn.into(),
            resource_type: resource_type.into(),
            inputs,
            depends_on: Vec::new(),
            aliases: Vec::new(),
            replace_on_change: Vec::new(),
            drift_policy: DriftPolicy::Autofix,
            refresh_ttl_secs: None,
        }
    }
}

/// Canonical persisted resource document (`vaelrealm.resource.v1`).
///
/// JSON field names follow the architecture record: `type`, `inputHash`,
/// `driftPolicy`, and `observedAt`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResourceRecord {
    /// Always [`RESOURCE_SCHEMA`] for documents this crate writes.
    pub schema: String,
    /// Fully-qualified resource name.
    pub fqn: String,
    /// Provider type. Serialized as `type`.
    #[serde(rename = "type", alias = "resourceType")]
    pub resource_type: String,
    /// Monotonic write counter for this resource.
    pub serial: u64,
    /// Output of [`crate::compute_input_hash`], prefixed `blake3:`.
    pub input_hash: String,
    /// Policy stored with the record so a later plan can explain itself.
    pub drift_policy: DriftPolicy,
    /// Provider concurrency token from the last read, if any.
    pub etag: String,
    /// Unix seconds of the last remote observation, as a decimal string.
    pub observed_at: String,
    /// Inputs as last applied. Secret fields are envelopes, not plaintext.
    pub inputs: Value,
    /// Last-applied inputs with output references resolved, for deletion identity.
    /// Secret fields use the same envelopes as `inputs`. Absent in older records.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolved_inputs: Option<Value>,
    /// Outputs as last observed or returned by apply.
    pub outputs: Value,
}

impl ResourceRecord {
    /// A new record at `serial` 1 with empty outputs.
    #[must_use]
    pub fn new(spec: &ResourceSpec, input_hash: impl Into<String>, observed_at_unix: u64) -> Self {
        Self {
            schema: RESOURCE_SCHEMA.to_owned(),
            fqn: spec.fqn.clone(),
            resource_type: spec.resource_type.clone(),
            serial: 1,
            input_hash: input_hash.into(),
            drift_policy: spec.drift_policy.clone(),
            etag: String::new(),
            observed_at: observed_at_unix.to_string(),
            inputs: spec.inputs.clone(),
            resolved_inputs: None,
            outputs: Value::Null,
        }
    }
}

/// One planned step for a single resource.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlanAction {
    /// Desired state, stored state, and the observation (if any) already agree.
    Noop,
    /// No stored record exists yet.
    Create,
    /// Inputs changed and none of the changes require replacement.
    Update {
        /// Dotted field paths whose desired value differs from stored inputs.
        changed_fields: Vec<String>,
    },
    /// A `replace_on_change` input changed, or drift policy says recreate.
    Replace {
        /// Fields that forced the replacement.
        replace_fields: Vec<String>,
    },
    /// The spec is gone and stored or observed state still exists.
    Delete,
    /// Drift remains and the effective policy is to converge.
    DriftAutofix {
        /// Dotted field paths that differ from the last stored outputs.
        drifted_fields: Vec<String>,
    },
    /// Drift remains and the effective policy is to fail the plan.
    DriftError {
        /// Dotted field paths that differ from the last stored outputs.
        drifted_fields: Vec<String>,
    },
    /// Drift remains and the effective policy is report-only.
    DriftObserved {
        /// Dotted field paths that differ from the last stored outputs.
        drifted_fields: Vec<String>,
    },
}

/// Whether [`ExecutionMode::Reconcile`] can skip the remote read.
///
/// `prior_input_hash` is `None` when the resource has never been stored.
/// `deps_unchanged` is true when every dependency digest matches the last apply.
/// `refresh_ttl_secs` of `None` means a matching hash does not expire.
#[must_use]
pub fn needs_remote_read(
    mode: ExecutionMode,
    prior_input_hash: Option<&str>,
    current_input_hash: &str,
    deps_unchanged: bool,
    observed_at_unix: Option<u64>,
    refresh_ttl_secs: Option<u64>,
    now_unix: u64,
) -> bool {
    match mode {
        ExecutionMode::Strict | ExecutionMode::Observe => true,
        ExecutionMode::Adopt => prior_input_hash.is_none(),
        ExecutionMode::Reconcile => {
            let Some(prior) = prior_input_hash else {
                return true;
            };
            if prior != current_input_hash || !deps_unchanged {
                return true;
            }
            match (refresh_ttl_secs, observed_at_unix) {
                (None, _) => false,
                (Some(_), None) => true,
                (Some(ttl), Some(observed)) => now_unix.saturating_sub(observed) >= ttl,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drift_policy_json_matches_the_resource_schema() {
        assert_eq!(
            serde_json::to_value(DriftPolicy::Autofix).expect("autofix"),
            serde_json::json!("reconcile")
        );
        assert_eq!(
            serde_json::from_value::<DriftPolicy>(serde_json::json!("autofix")).expect("alias"),
            DriftPolicy::Autofix
        );
        assert_eq!(
            serde_json::to_value(DriftPolicy::IgnoreFields(vec!["tags".to_owned()]))
                .expect("ignore"),
            serde_json::json!({"ignoreFields": ["tags"]})
        );
        let record = ResourceRecord::new(
            &ResourceSpec::new("dns", "cloudflare:dns/record", serde_json::json!({})),
            "blake3:abc",
            10,
        );
        let encoded = serde_json::to_value(&record).expect("record");
        assert_eq!(encoded["schema"], RESOURCE_SCHEMA);
        assert_eq!(encoded["type"], "cloudflare:dns/record");
        assert_eq!(encoded["inputHash"], "blake3:abc");
        assert_eq!(encoded["driftPolicy"], "reconcile");
        assert_eq!(encoded["observedAt"], "10");
    }
}
