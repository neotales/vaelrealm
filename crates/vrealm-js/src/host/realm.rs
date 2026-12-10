//! The `vael:realm` host module: resource registration, secrets, exports, and
//! telemetry.
//!
//! Phase-1 registration never touches a network or the filesystem. It records
//! the resource definition and the JavaScript hooks the engine later calls.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde_json::Value;
use vaeljs_lite_core::{HostError, HostModule, HostValue, JsFunctionHandle};
use vrealm_core::{DriftPolicy, LogLevel, TelemetryEvent};

use crate::convert::{
    host_object, host_to_json, json_to_host, optional_string, optional_u64, string_array,
};
use crate::host::{EPHEMERAL_SECRET_KEY, RealmHostState, RegisteredResource, SECRET_KEY};

const NATIVE: &str = "vael:realm";

/// Builds the `vael:realm` module.
pub(crate) fn module(state: Arc<RealmHostState>) -> HostModule {
    let register_state = Arc::clone(&state);
    let ephemeral_state = Arc::clone(&state);
    let secret_state = Arc::clone(&state);
    let ephemeral_secret_state = Arc::clone(&state);
    let export_state = Arc::clone(&state);
    let from_state = Arc::clone(&state);
    let telemetry_state = Arc::clone(&state);
    let span_end_state = Arc::clone(&state);
    let counter_state = Arc::clone(&state);
    let histogram_state = Arc::clone(&state);
    let log_state = Arc::clone(&state);

    HostModule::new(NATIVE)
        .with_sync_fn("registerResource", move |_ctx, args| {
            register(register_state.as_ref(), args, false)
        })
        .with_sync_fn("registerEphemeral", move |_ctx, args| {
            register(ephemeral_state.as_ref(), args, true)
        })
        .with_sync_fn("secret", move |_ctx, args| {
            let value = argument_string(&args, 0, "secret(value)")?;
            let id = secret_state.insert_secret(&value, false);
            Ok(marker(SECRET_KEY, id))
        })
        .with_sync_fn("ephemeralSecret", move |_ctx, args| {
            let value = argument_string(&args, 0, "ephemeralSecret(value)")?;
            let id = ephemeral_secret_state.insert_secret(&value, true);
            Ok(marker(EPHEMERAL_SECRET_KEY, id))
        })
        .with_sync_fn("exportOutputs", move |_ctx, args| {
            let value = args
                .first()
                .map(host_to_json)
                .transpose()
                .map_err(bad_argument)?
                .unwrap_or(Value::Null);
            if value
                .as_object()
                .is_some_and(|map| map.contains_key("$stateId"))
            {
                return Err(HostError::with_code(
                    "EXPORT_INVALID",
                    "export name \"$stateId\" is reserved for scope identity",
                ));
            }
            if value.as_object().is_none_or(|map| map.contains_key("$vaelRef")) {
                return Err(HostError::with_code(
                    "EXPORT_INVALID",
                    "realm.export requires a named export object with references nested under user keys; use realm.export({ thing: realm.ref(\"thing\") })",
                ));
            }
            *export_state.exports.lock().expect("exports poisoned") = value;
            Ok(HostValue::Undefined)
        })
        .with_sync_fn("readExports", move |_ctx, args| {
            let scope = argument_string(&args, 0, "fromState(project@stage or id:stateId)")?;
            let located;
            let (project, stage) = if let Some(id) = scope.strip_prefix("id:") {
                located = from_state.backend.find_scope_by_id(id).map_err(|error| {
                    HostError::with_code("STATE_SCOPE", from_state.scrub(&error.to_string()))
                })?;
                match located.as_ref() {
                    Some((project, stage)) => (project.as_str(), stage.as_str()),
                    None => return Ok(HostValue::Null),
                }
            } else {
                scope.split_once('@').ok_or_else(|| {
                    HostError::with_code(
                        "STATE_SCOPE",
                        "fromState requires <project>@<stage> or id:<stateId>",
                    )
                })?
            };
            if [project, stage].iter().any(|part| {
                part.is_empty()
                    || !part
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || b"_-.".contains(&byte))
                    || *part == "."
                    || *part == ".."
            }) {
                return Err(HostError::with_code(
                    "STATE_SCOPE",
                    "fromState requires valid <project>@<stage> segments",
                ));
            }
            let exports = from_state
                .backend
                .read_exports(project, stage)
                .map_err(|error| {
                    HostError::with_code("STATE_ERROR", from_state.scrub(&error.to_string()))
                })?;
            Ok(exports
                .as_ref()
                .map(json_to_host)
                .unwrap_or(HostValue::Null))
        })
        .with_sync_fn("spanStart", move |_ctx, args| {
            let name = argument_string(&args, 0, "spanStart(name)")?;
            telemetry_state.telemetry.record(TelemetryEvent::SpanStart {
                name,
                attributes: attributes(&telemetry_state, args.get(1)),
            });
            Ok(HostValue::Undefined)
        })
        .with_sync_fn("spanEnd", move |_ctx, args| {
            let name = argument_string(&args, 0, "spanEnd(name)")?;
            let duration_ms = args
                .get(1)
                .and_then(HostValue::as_f64)
                .map(|value| value.max(0.0) as u64)
                .unwrap_or(0);
            let ok = args.get(2).and_then(HostValue::as_bool).unwrap_or(true);
            let error = args
                .get(3)
                .and_then(HostValue::as_str)
                .filter(|text| !text.is_empty())
                .map(|text| span_end_state.scrub(text));
            span_end_state.telemetry.record(TelemetryEvent::SpanEnd {
                name,
                duration_ms,
                ok,
                error,
                attributes: attributes(&span_end_state, args.get(4)),
            });
            Ok(HostValue::Undefined)
        })
        .with_sync_fn("counter", move |_ctx, args| {
            let name = argument_string(&args, 0, "counter(name)")?;
            let value = args
                .get(1)
                .and_then(HostValue::as_f64)
                .map(|value| value.max(0.0) as u64)
                .unwrap_or(0);
            counter_state.telemetry.record(TelemetryEvent::Counter {
                name,
                value,
                attributes: attributes(&counter_state, args.get(2)),
            });
            Ok(HostValue::Undefined)
        })
        .with_sync_fn("histogram", move |_ctx, args| {
            let name = argument_string(&args, 0, "histogram(name)")?;
            let value = args
                .get(1)
                .and_then(HostValue::as_f64)
                .ok_or_else(|| HostError::type_error("histogram(name, value) requires a number"))?;
            histogram_state.telemetry.record(TelemetryEvent::Histogram {
                name,
                value,
                attributes: attributes(&histogram_state, args.get(2)),
            });
            Ok(HostValue::Undefined)
        })
        .with_sync_fn("log", move |_ctx, args| {
            let level = args
                .first()
                .and_then(HostValue::as_str)
                .map(parse_level)
                .unwrap_or(LogLevel::Info);
            let message = args.get(1).and_then(HostValue::as_str).unwrap_or_default();
            log_state.telemetry.record(TelemetryEvent::Log {
                level,
                message: log_state.scrub(message),
                attributes: attributes(&log_state, args.get(2)),
            });
            Ok(HostValue::Undefined)
        })
        .with_esm_wrapper(ESM_WRAPPER)
}

fn register(
    state: &RealmHostState,
    args: Vec<HostValue>,
    ephemeral: bool,
) -> Result<HostValue, HostError> {
    let fqn = argument_string(&args, 0, "resource(fqn, def)")?;
    let Some(HostValue::Object(def)) = args.get(1) else {
        return Err(HostError::type_error(
            "resource(fqn, def) requires an object",
        ));
    };

    let resource_type = if ephemeral {
        optional_string(def.get("type")).unwrap_or_else(|| "vael:ephemeral".to_owned())
    } else {
        def.get("type")
            .and_then(HostValue::as_str)
            .ok_or_else(|| HostError::type_error("resource def requires a string `type`"))?
            .to_owned()
    };

    let inputs = match def.get("inputs") {
        Some(value) => host_to_json(value).map_err(bad_argument)?,
        None => Value::Null,
    };
    let drift_policy = parse_drift_policy(def.get("driftPolicy"))
        .map_err(|message| HostError::with_code("RESOURCE_INVALID", message))?;

    let (create_hook, delete_hook) = if ephemeral {
        (hook(def.get("open")), hook(def.get("close")))
    } else {
        (hook(def.get("create")), hook(def.get("delete")))
    };

    let resource = RegisteredResource {
        fqn: fqn.clone(),
        resource_type,
        inputs,
        depends_on: string_array(def.get("dependsOn")),
        aliases: string_array(def.get("aliases")),
        replace_on_change: string_array(def.get("replaceOnChange")),
        drift_policy,
        refresh_ttl_secs: optional_u64(def.get("refreshTtlSecs")),
        create: create_hook,
        read: if ephemeral {
            None
        } else {
            hook(def.get("read"))
        },
        update: if ephemeral {
            None
        } else {
            hook(def.get("update"))
        },
        delete: delete_hook,
        batch_read: if ephemeral {
            None
        } else {
            hook(def.get("batchRead"))
        },
    };

    let mut registry = state.registry.lock().expect("registry poisoned");
    let mut ephemerals = state.ephemerals.lock().expect("ephemerals poisoned");
    if registry.contains_key(&fqn) || ephemerals.contains_key(&fqn) {
        return Err(HostError::with_code(
            "DUPLICATE_RESOURCE",
            format!("resource `{fqn}` is registered twice"),
        ));
    }
    if ephemeral {
        if resource.create.is_none() {
            return Err(HostError::type_error("ephemeral requires an `open` hook"));
        }
        ephemerals.insert(fqn.clone(), resource);
    } else {
        registry.insert(fqn.clone(), resource);
    }
    Ok(host_object([("fqn", HostValue::String(fqn))]))
}

fn hook(value: Option<&HostValue>) -> Option<JsFunctionHandle> {
    value.and_then(HostValue::as_function)
}

fn parse_drift_policy(value: Option<&HostValue>) -> Result<DriftPolicy, String> {
    match value {
        None | Some(HostValue::Undefined | HostValue::Null) => Ok(DriftPolicy::Autofix),
        Some(HostValue::String(text)) => match text.as_str() {
            "autofix" | "reconcile" => Ok(DriftPolicy::Autofix),
            "error" => Ok(DriftPolicy::Error),
            "observe" | "observe-only" => Ok(DriftPolicy::Observe),
            "recreate" | "recreate-on-drift" => Ok(DriftPolicy::Recreate),
            other => Err(format!("unknown drift policy `{other}`")),
        },
        Some(HostValue::Object(map)) => {
            let fields = string_array(map.get("ignoreFields"));
            Ok(DriftPolicy::IgnoreFields(fields))
        }
        Some(_) => Err("driftPolicy must be a string or { ignoreFields: [...] }".to_owned()),
    }
}

fn marker(key: &str, id: String) -> HostValue {
    let mut map = BTreeMap::new();
    map.insert(key.to_owned(), HostValue::String(id));
    HostValue::Object(map)
}

fn argument_string(args: &[HostValue], index: usize, operation: &str) -> Result<String, HostError> {
    match args.get(index) {
        Some(HostValue::String(text)) if !text.trim().is_empty() => Ok(text.clone()),
        _ => Err(HostError::type_error(format!(
            "{operation} requires a non-empty string"
        ))),
    }
}

fn bad_argument(message: String) -> HostError {
    HostError::with_code("RESOURCE_INVALID", message)
}

fn parse_level(text: &str) -> LogLevel {
    match text {
        "error" => LogLevel::Error,
        "warn" | "warning" => LogLevel::Warn,
        "debug" => LogLevel::Debug,
        "trace" => LogLevel::Trace,
        _ => LogLevel::Info,
    }
}

fn attributes(state: &RealmHostState, value: Option<&HostValue>) -> BTreeMap<String, String> {
    let Some(HostValue::Object(map)) = value else {
        return BTreeMap::new();
    };
    map.iter()
        .map(|(key, child)| (state.scrub(key), attribute_text(state, child)))
        .collect()
}

fn attribute_text(state: &RealmHostState, value: &HostValue) -> String {
    match value {
        HostValue::String(text) => text.clone(),
        HostValue::Bool(flag) => flag.to_string(),
        HostValue::Int(number) => number.to_string(),
        HostValue::Float(number) => number.to_string(),
        HostValue::BigInt(number) => number.to_string(),
        HostValue::Null | HostValue::Undefined => String::new(),
        _ => host_to_json(value)
            .map(|value| state.redactor.scrub_json(&value).to_string())
            .unwrap_or_default(),
    }
}

impl RealmHostState {
    /// Scrubs registered secret substrings out of error text.
    pub(crate) fn scrub(&self, text: &str) -> String {
        self.redactor.scrub(text)
    }
}

const ESM_WRAPPER: &str = r#"
import * as native from "vael-host-native:vael:realm";

function resource(fqn, def) {
    native.registerResource(fqn, def);
    return {
        fqn,
        output(key) {
            return { $vaelRef: fqn, path: [key] };
        },
    };
}

function ephemeral(fqn, def) {
    native.registerEphemeral(fqn, def);
    return { fqn, output(key) { return { $vaelRef: fqn, path: [key] }; } };
}

function secret(value) {
    return native.secret(value);
}

function ephemeralSecret(value) {
    return native.ephemeralSecret(value);
}

function ref(fqn, ...path) {
    return { $vaelRef: fqn, path };
}

function exportOutputs(value) {
    native.exportOutputs(value);
}

function fromState(scope) {
    return native.readExports(scope);
}

function attributes(input) {
    return input && typeof input === "object" ? input : {};
}

function errorText(error) {
    if (error && typeof error.message === "string") {
        return error.message;
    }
    return String(error);
}

function span(name, attrs, fn) {
    const started = Date.now();
    native.spanStart(name, attributes(attrs));
    try {
        const out = fn();
        if (out && typeof out.then === "function") {
            return out.then(
                (value) => {
                    native.spanEnd(name, Date.now() - started, true, "", attributes(attrs));
                    return value;
                },
                (error) => {
                    native.spanEnd(name, Date.now() - started, false, errorText(error), attributes(attrs));
                    throw error;
                },
            );
        }
        native.spanEnd(name, Date.now() - started, true, "", attributes(attrs));
        return out;
    } catch (error) {
        native.spanEnd(name, Date.now() - started, false, errorText(error), attributes(attrs));
        throw error;
    }
}

export const realm = {
    resource,
    ephemeral,
    secret,
    ephemeralSecret,
    ref,
    export: exportOutputs,
    fromState,
    telemetry: {
        span,
        counter(name, value, attrs) {
            native.counter(name, value, attributes(attrs));
        },
        histogram(name, value, attrs) {
            native.histogram(name, value, attributes(attrs));
        },
        log(level, message, attrs) {
            native.log(level, message, attributes(attrs));
        },
    },
};
"#;
