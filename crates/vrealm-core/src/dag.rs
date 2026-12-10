//! Deterministic resource graph and the diff that turns it into a plan.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Map, Value};

use crate::{CoreError, DriftPolicy, OnDrift, PlanAction, ResourceRecord, ResourceSpec};

/// A resource graph whose apply order does not depend on input order.
///
/// Edges come from [`ResourceSpec::depends_on`] and from `$vaelRef` objects in
/// `inputs`. A marker is an object with a string `$vaelRef` field naming the
/// dependency. Nested markers count. Construction fails if an edge is missing
/// or the graph contains a cycle.
#[derive(Debug, Clone, PartialEq)]
pub struct ResourceGraph {
    specs: BTreeMap<String, ResourceSpec>,
    dependencies: BTreeMap<String, BTreeSet<String>>,
}

impl ResourceGraph {
    /// Builds a graph from specs.
    ///
    /// Specs are keyed by `fqn`. Duplicate names, unknown dependencies, invalid
    /// `$vaelRef` markers, and cycles are errors. The cycle error names every
    /// node on the loop, including the repeated closing node.
    ///
    /// # Errors
    ///
    /// Returns [`CoreError`] for the cases above.
    pub fn try_from_specs(
        specs: impl IntoIterator<Item = ResourceSpec>,
    ) -> Result<Self, CoreError> {
        let mut by_name = BTreeMap::new();
        for spec in specs {
            let fqn = spec.fqn.clone();
            if by_name.insert(fqn.clone(), spec).is_some() {
                return Err(CoreError::DuplicateResource { fqn });
            }
        }

        let mut dependencies = BTreeMap::new();
        for (fqn, spec) in &by_name {
            let mut deps = BTreeSet::new();
            for dependency in &spec.depends_on {
                deps.insert(dependency.clone());
            }
            collect_refs(&spec.inputs, fqn, &mut deps)?;
            for dependency in &deps {
                if !by_name.contains_key(dependency) {
                    return Err(CoreError::UnknownDependency {
                        fqn: fqn.clone(),
                        dependency: dependency.clone(),
                    });
                }
            }
            dependencies.insert(fqn.clone(), deps);
        }

        detect_cycle(&dependencies)?;
        Ok(Self {
            specs: by_name,
            dependencies,
        })
    }

    /// Specs in fully-qualified-name order.
    pub fn specs(&self) -> impl Iterator<Item = &ResourceSpec> {
        self.specs.values()
    }

    /// Direct dependencies of `fqn`, if the resource is in the graph.
    #[must_use]
    pub fn dependencies_of(&self, fqn: &str) -> Option<&BTreeSet<String>> {
        self.dependencies.get(fqn)
    }

    /// Creation order: dependencies before dependents.
    ///
    /// When several nodes are ready, the lexicographically smallest name runs
    /// first, so the same graph always yields the same order.
    #[must_use]
    pub fn apply_order(&self) -> Vec<String> {
        topo_order(&self.dependencies)
    }

    /// Destruction order: the reverse of [`Self::apply_order`].
    #[must_use]
    pub fn destroy_order(&self) -> Vec<String> {
        let mut order = self.apply_order();
        order.reverse();
        order
    }
}

/// Blake3 digest of the canonical planning input.
///
/// The hashed document is `{"dep_hashes", "inputs", "resource_type"}` with
/// object keys sorted at every level. Array order is preserved. The returned
/// string is `blake3:` plus lowercase hex. Equal logical JSON produces an
/// equal hash regardless of input key order.
#[must_use]
pub fn compute_input_hash(
    resource_type: &str,
    inputs: &Value,
    dep_hashes: &BTreeMap<String, String>,
) -> String {
    let mut deps = Map::new();
    for (name, hash) in dep_hashes {
        deps.insert(name.clone(), Value::String(hash.clone()));
    }
    let mut document = Map::new();
    document.insert("dep_hashes".to_owned(), Value::Object(deps));
    document.insert("inputs".to_owned(), canonicalize(inputs));
    document.insert(
        "resource_type".to_owned(),
        Value::String(resource_type.to_owned()),
    );
    let bytes =
        serde_json::to_vec(&Value::Object(document)).expect("canonical json values serialize");
    format!("blake3:{}", blake3::hash(&bytes).to_hex())
}

/// Diffs one resource against stored state and an optional live observation.
///
/// `spec` is `None` when the resource left the program: the action is
/// [`PlanAction::Delete`] if any stored or observed state remains.
///
/// Input changes are compared before drift. A changed `replace_on_change`
/// field yields [`PlanAction::Replace`]; any other input change yields
/// [`PlanAction::Update`]. Drift is the difference between `observed_remote`
/// and `prior_state.outputs`. A missing observation is not drift — reconcile
/// mode skips that read.
///
/// Ignore-field policies drop matching paths first. [`OnDrift::Observe`] never
/// returns a write. [`OnDrift::Error`] fails if any drift remains.
/// [`OnDrift::Autofix`] defers to the resource policy, and a resource policy of
/// [`DriftPolicy::Error`] or [`DriftPolicy::Observe`] still wins over an
/// autofix run.
///
pub fn diff_resource(
    spec: Option<&ResourceSpec>,
    prior_state: Option<&ResourceRecord>,
    observed_remote: Option<&Value>,
    on_drift: OnDrift,
) -> PlanAction {
    let Some(spec) = spec else {
        return if prior_state.is_some() || observed_remote.is_some() {
            PlanAction::Delete
        } else {
            PlanAction::Noop
        };
    };
    let Some(prior) = prior_state else {
        return PlanAction::Create;
    };

    let mut changed = Vec::new();
    changed_paths(&prior.inputs, &spec.inputs, "", &mut changed);
    changed.sort();
    changed.dedup();

    if !changed.is_empty() {
        let replace_fields: Vec<String> = spec
            .replace_on_change
            .iter()
            .filter(|field| changed.iter().any(|path| path_matches(path, field)))
            .cloned()
            .collect();
        if replace_fields.is_empty() {
            return PlanAction::Update {
                changed_fields: changed,
            };
        }
        return PlanAction::Replace { replace_fields };
    }

    let Some(observed) = observed_remote else {
        return PlanAction::Noop;
    };
    let mut drifted = Vec::new();
    changed_paths(&prior.outputs, observed, "", &mut drifted);
    drifted.sort();
    drifted.dedup();
    let drifted = filter_ignored(&spec.drift_policy, drifted);
    if drifted.is_empty() {
        return PlanAction::Noop;
    }
    drift_action(&spec.drift_policy, on_drift, drifted)
}

fn drift_action(
    policy: &DriftPolicy,
    on_drift: OnDrift,
    drifted_fields: Vec<String>,
) -> PlanAction {
    if on_drift == OnDrift::Observe {
        return PlanAction::DriftObserved { drifted_fields };
    }
    if on_drift == OnDrift::Error {
        return PlanAction::DriftError { drifted_fields };
    }
    match policy {
        DriftPolicy::Error => PlanAction::DriftError { drifted_fields },
        DriftPolicy::Observe => PlanAction::DriftObserved { drifted_fields },
        DriftPolicy::Recreate => PlanAction::Replace {
            replace_fields: drifted_fields,
        },
        DriftPolicy::Autofix | DriftPolicy::IgnoreFields(_) => {
            PlanAction::DriftAutofix { drifted_fields }
        }
    }
}

fn filter_ignored(policy: &DriftPolicy, drifted: Vec<String>) -> Vec<String> {
    let DriftPolicy::IgnoreFields(ignored) = policy else {
        return drifted;
    };
    drifted
        .into_iter()
        .filter(|path| !ignored.iter().any(|field| path_matches(path, field)))
        .collect()
}

fn path_matches(path: &str, field: &str) -> bool {
    path == field
        || path
            .strip_prefix(field)
            .is_some_and(|rest| rest.starts_with('.'))
}

fn changed_paths(left: &Value, right: &Value, prefix: &str, out: &mut Vec<String>) {
    match (left, right) {
        (Value::Object(left_map), Value::Object(right_map)) => {
            let keys: BTreeSet<&String> = left_map.keys().chain(right_map.keys()).collect();
            for key in keys {
                let next = join_path(prefix, key);
                match (left_map.get(key), right_map.get(key)) {
                    (Some(left_value), Some(right_value)) if left_value == right_value => {}
                    (Some(left_value), Some(right_value)) => {
                        changed_paths(left_value, right_value, &next, out);
                    }
                    _ => out.push(next),
                }
            }
        }
        (Value::Array(left_items), Value::Array(right_items))
            if left_items.len() == right_items.len() =>
        {
            for (index, (left_value, right_value)) in
                left_items.iter().zip(right_items.iter()).enumerate()
            {
                if left_value != right_value {
                    let next = join_path(prefix, &index.to_string());
                    changed_paths(left_value, right_value, &next, out);
                }
            }
        }
        _ if left != right && !prefix.is_empty() => out.push(prefix.to_owned()),
        _ => {}
    }
}

fn join_path(prefix: &str, key: &str) -> String {
    if prefix.is_empty() {
        key.to_owned()
    } else {
        format!("{prefix}.{key}")
    }
}

fn collect_refs(value: &Value, fqn: &str, deps: &mut BTreeSet<String>) -> Result<(), CoreError> {
    match value {
        Value::Object(map) => {
            if let Some(marker) = map.get("$vaelRef") {
                let Value::String(target) = marker else {
                    return Err(CoreError::InvalidRef {
                        fqn: fqn.to_owned(),
                    });
                };
                deps.insert(target.clone());
            }
            for child in map.values() {
                collect_refs(child, fqn, deps)?;
            }
        }
        Value::Array(items) => {
            for item in items {
                collect_refs(item, fqn, deps)?;
            }
        }
        _ => {}
    }
    Ok(())
}

fn detect_cycle(dependencies: &BTreeMap<String, BTreeSet<String>>) -> Result<(), CoreError> {
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Color {
        White,
        Gray,
        Black,
    }

    let mut color: BTreeMap<&str, Color> = dependencies
        .keys()
        .map(|name| (name.as_str(), Color::White))
        .collect();
    let mut stack = Vec::new();

    fn visit<'a>(
        node: &'a str,
        dependencies: &'a BTreeMap<String, BTreeSet<String>>,
        color: &mut BTreeMap<&'a str, Color>,
        stack: &mut Vec<&'a str>,
    ) -> Result<(), CoreError> {
        color.insert(node, Color::Gray);
        stack.push(node);
        if let Some(deps) = dependencies.get(node) {
            for dependency in deps {
                match color.get(dependency.as_str()).copied() {
                    Some(Color::Gray) => {
                        let start = stack
                            .iter()
                            .position(|name| *name == dependency.as_str())
                            .expect("gray dependency is on the visit stack");
                        let mut cycle: Vec<&str> = stack[start..].to_vec();
                        cycle.push(dependency.as_str());
                        return Err(CoreError::Cycle {
                            cycle: cycle.join(" -> "),
                        });
                    }
                    Some(Color::White) | None => {
                        visit(dependency, dependencies, color, stack)?;
                    }
                    Some(Color::Black) => {}
                }
            }
        }
        stack.pop();
        color.insert(node, Color::Black);
        Ok(())
    }

    for name in dependencies.keys() {
        if color.get(name.as_str()) == Some(&Color::White) {
            visit(name, dependencies, &mut color, &mut stack)?;
        }
    }
    Ok(())
}

fn topo_order(dependencies: &BTreeMap<String, BTreeSet<String>>) -> Vec<String> {
    let mut indegree: BTreeMap<&str, usize> = dependencies
        .iter()
        .map(|(name, deps)| (name.as_str(), deps.len()))
        .collect();
    let mut dependents: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
    for (name, deps) in dependencies {
        for dependency in deps {
            dependents
                .entry(dependency.as_str())
                .or_default()
                .insert(name.as_str());
        }
    }

    let mut ready: BTreeSet<&str> = indegree
        .iter()
        .filter(|(_, degree)| **degree == 0)
        .map(|(name, _)| *name)
        .collect();
    let mut order = Vec::with_capacity(dependencies.len());
    while let Some(name) = ready.pop_first() {
        order.push(name.to_owned());
        if let Some(children) = dependents.get(name) {
            for child in children {
                let degree = indegree.get_mut(child).expect("child is a graph node");
                *degree = degree.saturating_sub(1);
                if *degree == 0 {
                    ready.insert(child);
                }
            }
        }
    }
    order
}

fn canonicalize(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            let mut sorted = Map::new();
            for key in keys {
                let child = map.get(key).expect("key came from this map");
                sorted.insert(key.clone(), canonicalize(child));
            }
            Value::Object(sorted)
        }
        Value::Array(items) => Value::Array(items.iter().map(canonicalize).collect()),
        other => other.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ExecutionMode;

    fn spec(fqn: &str, depends_on: &[&str], inputs: Value) -> ResourceSpec {
        let mut spec = ResourceSpec::new(fqn, "test:resource", inputs);
        spec.depends_on = depends_on.iter().map(|dep| (*dep).to_owned()).collect();
        spec
    }

    fn record(spec: &ResourceSpec, outputs: Value) -> ResourceRecord {
        let mut record = ResourceRecord::new(spec, "blake3:prior", 10);
        record.outputs = outputs;
        record
    }

    #[test]
    fn apply_order_is_deterministic_for_a_diamond() {
        let graph = ResourceGraph::try_from_specs([
            spec("c", &["a", "b"], Value::Null),
            spec("b", &["a"], Value::Null),
            spec("a", &[], Value::Null),
            spec("d", &["a"], Value::Null),
        ])
        .expect("graph");
        assert_eq!(
            graph.apply_order(),
            vec![
                "a".to_owned(),
                "b".to_owned(),
                "c".to_owned(),
                "d".to_owned()
            ]
        );
        assert_eq!(
            graph.destroy_order(),
            vec![
                "d".to_owned(),
                "c".to_owned(),
                "b".to_owned(),
                "a".to_owned()
            ]
        );
    }

    #[test]
    fn cycle_error_names_the_loop() {
        let error = ResourceGraph::try_from_specs([
            spec("a", &["c"], Value::Null),
            spec("b", &["a"], Value::Null),
            spec("c", &["b"], Value::Null),
        ])
        .expect_err("cycle");
        let CoreError::Cycle { cycle } = error else {
            panic!("expected cycle, got {error:?}");
        };
        assert!(cycle.contains("a"), "{cycle}");
        assert!(cycle.contains("b"), "{cycle}");
        assert!(cycle.contains("c"), "{cycle}");
        assert!(cycle.ends_with(cycle.split(" -> ").next().unwrap_or("")));
    }

    #[test]
    fn self_cycle_is_named() {
        let error = ResourceGraph::try_from_specs([spec("solo", &["solo"], Value::Null)])
            .expect_err("self cycle");
        assert_eq!(
            error,
            CoreError::Cycle {
                cycle: "solo -> solo".to_owned(),
            }
        );
    }

    #[test]
    fn vael_ref_is_an_implicit_edge() {
        let inputs = serde_json::json!({
            "name": "api",
            "nested": {
                "hook": { "$vaelRef": "dns", "path": ["id"] },
                "extra": [{ "$vaelRef": "zone", "path": ["name"] }]
            }
        });
        let graph = ResourceGraph::try_from_specs([
            spec("zone", &[], Value::Null),
            spec("dns", &[], Value::Null),
            spec("worker", &["zone"], inputs),
        ])
        .expect("graph");
        let deps = graph.dependencies_of("worker").expect("worker");
        assert!(deps.contains("dns"));
        assert!(deps.contains("zone"));
        assert_eq!(
            graph.apply_order().last().map(String::as_str),
            Some("worker")
        );
    }

    #[test]
    fn invalid_ref_and_unknown_dependency_fail() {
        let bad = spec("worker", &[], serde_json::json!({ "$vaelRef": 7 }));
        assert!(matches!(
            ResourceGraph::try_from_specs([bad]),
            Err(CoreError::InvalidRef { .. })
        ));
        let missing = spec("worker", &["ghost"], Value::Null);
        assert!(matches!(
            ResourceGraph::try_from_specs([missing]),
            Err(CoreError::UnknownDependency { .. })
        ));
    }

    #[test]
    fn input_hash_ignores_key_order_and_tracks_deps() {
        let left = serde_json::json!({"b": 1, "a": {"d": true, "c": "x"}});
        let right = serde_json::json!({"a": {"c": "x", "d": true}, "b": 1});
        let mut deps = BTreeMap::new();
        deps.insert("zone".to_owned(), "blake3:aaa".to_owned());
        let first = compute_input_hash("cloudflare:dns/record", &left, &deps);
        let second = compute_input_hash("cloudflare:dns/record", &right, &deps);
        assert_eq!(first, second);
        assert!(first.starts_with("blake3:"));

        deps.insert("zone".to_owned(), "blake3:bbb".to_owned());
        assert_ne!(
            first,
            compute_input_hash("cloudflare:dns/record", &left, &deps)
        );
        assert_ne!(
            first,
            compute_input_hash("other:type", &left, &BTreeMap::new())
        );
    }

    #[test]
    fn diff_covers_create_update_replace_delete_and_noop() {
        let mut desired = spec("dns", &[], serde_json::json!({"name": "api", "ttl": 60}));
        assert_eq!(
            diff_resource(Some(&desired), None, None, OnDrift::Autofix),
            PlanAction::Create
        );

        let prior = record(&desired, serde_json::json!({"id": "1"}));
        assert_eq!(
            diff_resource(Some(&desired), Some(&prior), None, OnDrift::Autofix),
            PlanAction::Noop
        );

        desired.inputs = serde_json::json!({"name": "api", "ttl": 30});
        assert_eq!(
            diff_resource(Some(&desired), Some(&prior), None, OnDrift::Autofix),
            PlanAction::Update {
                changed_fields: vec!["ttl".to_owned()],
            }
        );

        desired.replace_on_change = vec!["name".to_owned()];
        desired.inputs = serde_json::json!({"name": "edge", "ttl": 60});
        assert_eq!(
            diff_resource(Some(&desired), Some(&prior), None, OnDrift::Autofix),
            PlanAction::Replace {
                replace_fields: vec!["name".to_owned()],
            }
        );

        assert_eq!(
            diff_resource(None, Some(&prior), None, OnDrift::Autofix),
            PlanAction::Delete
        );
        assert_eq!(
            diff_resource(None, None, None, OnDrift::Autofix),
            PlanAction::Noop
        );
    }

    #[test]
    fn drift_matrix_respects_policy_override_and_ignore_fields() {
        let mut desired = spec("dns", &[], serde_json::json!({"name": "api"}));
        let prior = record(
            &desired,
            serde_json::json!({"id": "1", "tags": {"env": "dev"}}),
        );
        let observed = serde_json::json!({"id": "1", "tags": {"env": "prod"}});
        let cases = [
            (DriftPolicy::Autofix, OnDrift::Autofix, "autofix"),
            (DriftPolicy::Error, OnDrift::Autofix, "error"),
            (DriftPolicy::Observe, OnDrift::Autofix, "observe"),
            (DriftPolicy::Recreate, OnDrift::Autofix, "recreate"),
            (DriftPolicy::Autofix, OnDrift::Error, "error"),
            (DriftPolicy::Autofix, OnDrift::Observe, "observe"),
            (DriftPolicy::Recreate, OnDrift::Error, "error"),
            (DriftPolicy::Recreate, OnDrift::Observe, "observe"),
            (DriftPolicy::Error, OnDrift::Observe, "observe"),
            (DriftPolicy::Observe, OnDrift::Error, "error"),
        ];
        for (policy, on_drift, expect) in cases {
            desired.drift_policy = policy;
            let action = diff_resource(Some(&desired), Some(&prior), Some(&observed), on_drift);
            match expect {
                "autofix" => assert!(
                    matches!(action, PlanAction::DriftAutofix { .. }),
                    "{action:?}"
                ),
                "error" => assert!(
                    matches!(action, PlanAction::DriftError { .. }),
                    "{action:?}"
                ),
                "observe" => {
                    assert!(
                        matches!(action, PlanAction::DriftObserved { .. }),
                        "{action:?}"
                    );
                }
                "recreate" => {
                    assert!(matches!(action, PlanAction::Replace { .. }), "{action:?}");
                }
                _ => unreachable!(),
            }
        }

        desired.drift_policy = DriftPolicy::IgnoreFields(vec!["tags".to_owned()]);
        assert_eq!(
            diff_resource(
                Some(&desired),
                Some(&prior),
                Some(&observed),
                OnDrift::Error
            ),
            PlanAction::Noop
        );

        let drifted_id = serde_json::json!({"id": "2", "tags": {"env": "prod"}});
        let action = diff_resource(
            Some(&desired),
            Some(&prior),
            Some(&drifted_id),
            OnDrift::Autofix,
        );
        assert_eq!(
            action,
            PlanAction::DriftAutofix {
                drifted_fields: vec!["id".to_owned()],
            }
        );
    }

    #[test]
    fn reconcile_skips_the_read_only_when_hash_deps_and_ttl_agree() {
        assert!(!crate::needs_remote_read(
            ExecutionMode::Reconcile,
            Some("blake3:abc"),
            "blake3:abc",
            true,
            Some(100),
            Some(30),
            120,
        ));
        assert!(crate::needs_remote_read(
            ExecutionMode::Reconcile,
            Some("blake3:abc"),
            "blake3:abc",
            true,
            Some(100),
            Some(30),
            130,
        ));
        assert!(crate::needs_remote_read(
            ExecutionMode::Reconcile,
            Some("blake3:abc"),
            "blake3:def",
            true,
            Some(100),
            None,
            100,
        ));
        assert!(crate::needs_remote_read(
            ExecutionMode::Strict,
            Some("blake3:abc"),
            "blake3:abc",
            true,
            Some(100),
            None,
            100,
        ));
        assert!(!crate::needs_remote_read(
            ExecutionMode::Adopt,
            Some("blake3:abc"),
            "blake3:abc",
            true,
            Some(100),
            None,
            100,
        ));
    }
}
