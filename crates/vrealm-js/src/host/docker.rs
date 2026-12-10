//! The `vael:realm/docker` host module.
//!
//! A thin, typed facade over [`neotales_docker`]. Secret handles inside
//! container environment values are materialized in Rust before the Engine API
//! request is built; every operation records a telemetry span.

use std::sync::Arc;

use neotales_docker::{
    ContainerCreateOptions, ContainerHostConfig, ContainerPortBinding, DockerClient, Endpoint,
    ImagePullOptions, ImageRemoveOptions, NetworkCreateOptions, PortMapping, RestartPolicy,
    VolumeCreateOptions,
};
use serde_json::Value;
use vaeljs_lite_core::{HostError, HostModule, HostValue};
use vrealm_core::TelemetryEvent;

use crate::convert::{host_to_json, json_to_host};
use crate::host::RealmHostState;

const NATIVE: &str = "vael:realm/docker";

const OPERATIONS: &[&str] = &[
    "listContainers",
    "inspectContainer",
    "createContainer",
    "startContainer",
    "stopContainer",
    "removeContainer",
    "listNetworks",
    "inspectNetwork",
    "createNetwork",
    "removeNetwork",
    "listVolumes",
    "inspectVolume",
    "createVolume",
    "removeVolume",
    "pullImage",
    "inspectImage",
    "removeImage",
];

/// Builds the `vael:realm/docker` module.
pub(crate) fn module(state: Arc<RealmHostState>) -> HostModule {
    let mut module = HostModule::new(NATIVE);
    for operation in OPERATIONS {
        module = add(module, operation, &state);
    }
    module.with_esm_wrapper(ESM_WRAPPER)
}

fn add(module: HostModule, operation: &'static str, state: &Arc<RealmHostState>) -> HostModule {
    let state = Arc::clone(state);
    module.with_async_fn(operation, move |_ctx, args| {
        let state = Arc::clone(&state);
        async move { dispatch(state.as_ref(), operation, args).await }
    })
}

async fn dispatch(
    state: &RealmHostState,
    operation: &str,
    args: Vec<HostValue>,
) -> Result<HostValue, HostError> {
    let started = std::time::Instant::now();
    state.telemetry.record(TelemetryEvent::SpanStart {
        name: format!("docker.{operation}"),
        attributes: presentation(operation),
    });
    let result = run(state, operation, args).await;
    state.telemetry.record(TelemetryEvent::SpanEnd {
        name: format!("docker.{operation}"),
        duration_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
        ok: result.is_ok(),
        error: result.as_ref().err().map(|error| error.message.clone()),
        attributes: presentation(operation),
    });
    result
}

async fn run(
    state: &RealmHostState,
    operation: &str,
    args: Vec<HostValue>,
) -> Result<HostValue, HostError> {
    state.authorize_remote(matches!(
        operation,
        "listContainers"
            | "inspectContainer"
            | "listNetworks"
            | "inspectNetwork"
            | "listVolumes"
            | "inspectVolume"
            | "inspectImage"
    ))?;
    match operation {
        "listContainers" => {
            let options = options_at(&args, 0)?;
            let client = connect(options.as_ref()).await?;
            let containers = client
                .list_containers_with_options(None)
                .await
                .map_err(|error| docker_error(state, &error))?;
            to_host(state, &containers)
        }
        "inspectContainer" => {
            let id = string_arg(state, &args, 0, "inspectContainer(id)")?;
            let client = connect(options_at(&args, 1)?.as_ref()).await?;
            match client.inspect_container(&id).await {
                Ok(mut value) => {
                    // A fresh engine may inspect a container whose secret handles
                    // belonged to another arena. Never expose raw environment
                    // values, even when no current redactor knows the plaintext.
                    if let Some(env) = value.pointer_mut("/Config/Env") {
                        *env = Value::Null;
                    }
                    to_host(state, &value)
                }
                Err(error) if is_not_found(&error) => Ok(HostValue::Null),
                Err(error) => Err(docker_error(state, &error)),
            }
        }
        "createContainer" => {
            let raw = options_at(&args, 0)?.unwrap_or(Value::Null);
            let materialized = state
                .resolve_value(&raw)
                .map_err(|message| HostError::with_code("DOCKER_SECRET", message))?;
            let client = connect(Some(&materialized)).await?;
            let options = create_options(&materialized)?;
            let result = client
                .create_container(options)
                .await
                .map_err(|error| docker_error(state, &error))?;
            to_host(state, &result)
        }
        "startContainer" => {
            let id = string_arg(state, &args, 0, "startContainer(id)")?;
            let client = connect(options_at(&args, 1)?.as_ref()).await?;
            client
                .start_container(&id)
                .await
                .map_err(|error| docker_error(state, &error))?;
            Ok(HostValue::Undefined)
        }
        "stopContainer" => {
            let id = string_arg(state, &args, 0, "stopContainer(id)")?;
            let client = connect(options_at(&args, 1)?.as_ref()).await?;
            client
                .stop_container(&id, None)
                .await
                .map_err(|error| docker_error(state, &error))?;
            Ok(HostValue::Undefined)
        }
        "removeContainer" => {
            let id = string_arg(state, &args, 0, "removeContainer(id)")?;
            let client = connect(options_at(&args, 1)?.as_ref()).await?;
            client
                .remove_container(&id, None)
                .await
                .map_err(|error| docker_error(state, &error))?;
            Ok(HostValue::Undefined)
        }
        "listNetworks" => {
            let client = connect(options_at(&args, 0)?.as_ref()).await?;
            let networks = client
                .list_networks(None)
                .await
                .map_err(|error| docker_error(state, &error))?;
            to_host(state, &networks)
        }
        "createNetwork" => {
            let options = options_at(&args, 0)?.unwrap_or(Value::Null);
            let client = connect(Some(&options)).await?;
            let name = options
                .get("name")
                .and_then(Value::as_str)
                .ok_or_else(|| HostError::type_error("createNetwork requires a `name`"))?;
            let mut create = NetworkCreateOptions::new(name);
            if let Some(driver) = options.get("driver").and_then(Value::as_str) {
                create.driver = Some(driver.to_owned());
            }
            create.internal = options.get("internal").and_then(Value::as_bool);
            create.labels = string_map(&options, "labels")?;
            create.options = string_map(&options, "options")?;
            let result = client
                .create_network(create)
                .await
                .map_err(|error| docker_error(state, &error))?;
            to_host(state, &result)
        }
        "inspectNetwork" => {
            let id = string_arg(state, &args, 0, "inspectNetwork(id)")?;
            let client = connect(options_at(&args, 1)?.as_ref()).await?;
            match client.inspect_network(&id, None).await {
                Ok(value) => to_host(state, &value),
                Err(error) if is_not_found(&error) => Ok(HostValue::Null),
                Err(error) => Err(docker_error(state, &error)),
            }
        }
        "removeNetwork" => {
            let name = string_arg(state, &args, 0, "removeNetwork(name)")?;
            let client = connect(options_at(&args, 1)?.as_ref()).await?;
            client
                .remove_network(&name)
                .await
                .map_err(|error| docker_error(state, &error))?;
            Ok(HostValue::Undefined)
        }
        "listVolumes" => {
            let client = connect(options_at(&args, 0)?.as_ref()).await?;
            let volumes = client
                .list_volumes(None)
                .await
                .map_err(|error| docker_error(state, &error))?;
            to_host(state, &volumes)
        }
        "inspectVolume" => {
            let name = string_arg(state, &args, 0, "inspectVolume(name)")?;
            let client = connect(options_at(&args, 1)?.as_ref()).await?;
            match client.inspect_volume(&name).await {
                Ok(volume) => to_host(state, &volume),
                Err(error) if is_not_found(&error) => Ok(HostValue::Null),
                Err(error) => Err(docker_error(state, &error)),
            }
        }
        "createVolume" => {
            let options = options_at(&args, 0)?.unwrap_or(Value::Null);
            let client = connect(Some(&options)).await?;
            let mut create = VolumeCreateOptions::new();
            if let Some(name) = options.get("name").and_then(Value::as_str) {
                create = create.with_name(name);
            }
            if let Some(driver) = options.get("driver").and_then(Value::as_str) {
                create.driver = Some(driver.to_owned());
            }
            create.labels = string_map(&options, "labels")?;
            create.driver_options = string_map(&options, "driverOpts")?;
            let volume = client
                .create_volume(create)
                .await
                .map_err(|error| docker_error(state, &error))?;
            to_host(state, &volume)
        }
        "removeVolume" => {
            let name = string_arg(state, &args, 0, "removeVolume(name)")?;
            let client = connect(options_at(&args, 1)?.as_ref()).await?;
            client
                .remove_volume(&name, None)
                .await
                .map_err(|error| docker_error(state, &error))?;
            Ok(HostValue::Undefined)
        }
        "pullImage" => {
            let image = string_arg(state, &args, 0, "pullImage(image)")?;
            let options = options_at(&args, 1)?.unwrap_or(Value::Null);
            let client = connect(Some(&options)).await?;
            let pull = ImagePullOptions {
                tag: options
                    .get("tag")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                platform: options
                    .get("platform")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
            };
            let mut stream = client.pull_image(&image, Some(pull));
            let mut events = Vec::new();
            while let Some(item) = stream.next().await {
                let event = item.map_err(|error| docker_error(state, &error))?;
                // Bound retained progress, not the pull itself: dropping the
                // stream early can cancel an unfinished image download.
                if events.len() < 256 {
                    events.push(serde_json::to_value(&event).unwrap_or(Value::Null));
                }
            }
            to_host(
                state,
                &serde_json::json!({
                    "pulled": true,
                    "events": events,
                }),
            )
        }
        "inspectImage" => {
            let image = string_arg(state, &args, 0, "inspectImage(image)")?;
            let client = connect(options_at(&args, 1)?.as_ref()).await?;
            match client.inspect_image(&image).await {
                Ok(value) => to_host(state, &value),
                Err(error) if is_not_found(&error) => Ok(HostValue::Null),
                Err(error) => Err(docker_error(state, &error)),
            }
        }
        "removeImage" => {
            let image = string_arg(state, &args, 0, "removeImage(image)")?;
            let options = options_at(&args, 1)?.unwrap_or(Value::Null);
            let client = connect(Some(&options)).await?;
            client
                .remove_image(
                    &image,
                    Some(ImageRemoveOptions {
                        force: options
                            .get("force")
                            .and_then(Value::as_bool)
                            .unwrap_or(false),
                        no_prune: options
                            .get("noPrune")
                            .and_then(Value::as_bool)
                            .unwrap_or(false),
                    }),
                )
                .await
                .map_err(|error| docker_error(state, &error))?;
            Ok(HostValue::Undefined)
        }
        other => Err(HostError::with_code(
            "DOCKER_OP",
            format!("unsupported docker operation `{other}`"),
        )),
    }
}

async fn connect(options: Option<&Value>) -> Result<DockerClient, HostError> {
    let host = options
        .and_then(|value| value.get("host"))
        .and_then(Value::as_str);
    let client = match host {
        Some(host) => {
            let endpoint = Endpoint::parse(host)
                .map_err(|_| HostError::with_code("DOCKER_ENDPOINT", "Invalid Docker endpoint"))?;
            DockerClient::connect_endpoint(&endpoint)
                .map_err(|_| HostError::with_code("DOCKER_CONNECT", "Docker connection failed"))
        }
        None => DockerClient::connect_defaults()
            .map_err(|_| HostError::with_code("DOCKER_CONNECT", "Docker connection failed")),
    }?;
    // /version is unversioned; the library lowers to min(client, daemon).
    client.negotiate_version().await.map_err(|_| {
        HostError::with_code("DOCKER_CONNECT", "Docker API version negotiation failed")
    })
}

fn create_options(value: &Value) -> Result<ContainerCreateOptions, HostError> {
    let Some(object) = value.as_object() else {
        return Err(HostError::type_error(
            "createContainer requires an options object",
        ));
    };
    let image = object
        .get("image")
        .and_then(Value::as_str)
        .ok_or_else(|| HostError::type_error("createContainer requires an `image`"))?
        .to_owned();
    let mut options = ContainerCreateOptions {
        image,
        ..ContainerCreateOptions::default()
    };
    if let Some(name) = object.get("name").and_then(Value::as_str) {
        options.name = Some(name.to_owned());
    }
    if let Some(hostname) = object.get("hostname").and_then(Value::as_str) {
        options.hostname = Some(hostname.to_owned());
    }
    if let Some(user) = object.get("user").and_then(Value::as_str) {
        options.user = Some(user.to_owned());
    }
    if let Some(working_dir) = object.get("workingDir").and_then(Value::as_str) {
        options.working_dir = Some(working_dir.to_owned());
    }
    if let Some(cmd) = object.get("cmd").and_then(Value::as_array) {
        options.command = cmd
            .iter()
            .filter_map(|value| value.as_str().map(str::to_owned))
            .collect();
    }
    if let Some(entrypoint) = object.get("entrypoint") {
        options.entrypoint = Some(
            serde_json::from_value(entrypoint.clone())
                .map_err(|_| HostError::type_error("entrypoint must be an array of strings"))?,
        );
    }
    if let Some(exposed) = object.get("exposedPorts").and_then(Value::as_array) {
        options.exposed_ports = exposed
            .iter()
            .filter_map(|value| value.as_str().map(str::to_owned))
            .collect();
    }
    if let Some(env) = object.get("env") {
        options.environment = environment(env);
    }
    if let Some(labels) = object.get("labels").and_then(Value::as_object) {
        options.labels = labels
            .iter()
            .filter_map(|(key, value)| value.as_str().map(|text| (key.clone(), text.to_owned())))
            .collect();
    }

    let mut host = ContainerHostConfig::default();
    let mut host_used = false;
    if let Some(policy) = object.get("restartPolicy") {
        let name = policy
            .as_str()
            .filter(|name| matches!(*name, "no" | "always" | "unless-stopped" | "on-failure"))
            .ok_or_else(|| HostError::type_error("Invalid Docker restartPolicy"))?;
        host.restart_policy = Some(RestartPolicy {
            name: name.to_owned(),
            maximum_retry_count: None,
        });
        host_used = true;
    }

    // Ports are `{ "<container-port>/<proto>": <host-port> }`. Bind them to the
    // loopback interface so a test or local service is not exposed on every
    // interface of the host.
    if let Some(ports) = object.get("ports").and_then(Value::as_object) {
        let mut bindings = Vec::new();
        for (container_port, host_value) in ports {
            let host_port = match host_value {
                Value::Number(number) => number.to_string(),
                Value::String(text) => text.clone(),
                _ => continue,
            };
            bindings.push(PortMapping {
                container_port: container_port.clone(),
                bindings: vec![ContainerPortBinding {
                    host_ip: Some("127.0.0.1".to_owned()),
                    host_port: Some(host_port),
                }],
            });
            if !options.exposed_ports.contains(container_port) {
                options.exposed_ports.push(container_port.clone());
            }
        }
        if !bindings.is_empty() {
            host.port_bindings = bindings;
            host_used = true;
        }
    }

    // Mounts are `[{ source, target, readOnly? }]`. `source` may be a named
    // volume or an absolute host path; either way Docker's bind syntax carries
    // it.
    if let Some(mounts) = object.get("mounts").and_then(Value::as_array) {
        for mount in mounts {
            let (Some(source), Some(target)) = (
                mount.get("source").and_then(Value::as_str),
                mount.get("target").and_then(Value::as_str),
            ) else {
                continue;
            };
            let read_only = mount
                .get("readOnly")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            host.binds.push(if read_only {
                format!("{source}:{target}:ro")
            } else {
                format!("{source}:{target}")
            });
            host_used = true;
        }
    }

    if let Some(network) = object.get("network").and_then(Value::as_str) {
        host.network_mode = Some(network.to_owned());
        host_used = true;
    }

    if host_used {
        options.host_config = Some(host);
    }

    Ok(options)
}

fn is_not_found(error: &neotales_docker::Error) -> bool {
    error.api_error().is_some_and(|api| api.status_code == 404)
}

fn environment(value: &Value) -> Vec<String> {
    match value {
        Value::Object(map) => map
            .iter()
            .map(|(key, text)| {
                let rendered = text.as_str().unwrap_or_default();
                format!("{key}={rendered}")
            })
            .collect(),
        Value::Array(items) => items
            .iter()
            .filter_map(|item| item.as_str().map(str::to_owned))
            .collect(),
        _ => Vec::new(),
    }
}

fn options_at(args: &[HostValue], index: usize) -> Result<Option<Value>, HostError> {
    match args.get(index) {
        None | Some(HostValue::Null | HostValue::Undefined) => Ok(None),
        Some(HostValue::Object(_)) => host_to_json(&args[index])
            .map(Some)
            .map_err(|message| HostError::with_code("DOCKER_INVALID", message)),
        Some(_) => Ok(None),
    }
}

fn string_arg(
    state: &RealmHostState,
    args: &[HostValue],
    index: usize,
    operation: &str,
) -> Result<String, HostError> {
    match args.get(index) {
        Some(HostValue::String(text)) if !text.trim().is_empty() => Ok(text.clone()),
        _ => Err(HostError::with_code(
            "DOCKER_INVALID",
            state.scrub(&format!("{operation} requires a non-empty string")),
        )),
    }
}

fn to_host<T: serde::Serialize>(state: &RealmHostState, value: &T) -> Result<HostValue, HostError> {
    serde_json::to_value(value)
        .map(|mut value| {
            scrub_value(state, &mut value);
            json_to_host(&value)
        })
        .map_err(|error| HostError::with_code("DOCKER_SERIALIZE", state.scrub(&error.to_string())))
}

fn scrub_value(state: &RealmHostState, value: &mut Value) {
    match value {
        Value::String(text) => *text = state.scrub(text),
        Value::Array(items) => {
            for item in items {
                scrub_value(state, item);
            }
        }
        Value::Object(items) => {
            for item in items.values_mut() {
                scrub_value(state, item);
            }
        }
        _ => {}
    }
}

fn string_map(
    value: &Value,
    key: &str,
) -> Result<Option<std::collections::BTreeMap<String, String>>, HostError> {
    value
        .get(key)
        .map(|map| {
            serde_json::from_value(map.clone())
                .map_err(|_| HostError::type_error(format!("{key} must be a string map")))
        })
        .transpose()
}

fn docker_error(state: &RealmHostState, error: &neotales_docker::Error) -> HostError {
    HostError::with_code("DOCKER_ERROR", state.scrub(&error.to_string()))
}

fn presentation(operation: &str) -> std::collections::BTreeMap<String, String> {
    std::collections::BTreeMap::from([("docker.op".to_owned(), operation.to_owned())])
}

const ESM_WRAPPER: &str = r#"
import * as native from "vael-host-native:vael:realm/docker";

export const docker = {
    listContainers: (opts) => native.listContainers(opts),
    inspectContainer: (id, opts) => native.inspectContainer(id, opts),
    createContainer: (opts) => native.createContainer(opts),
    startContainer: (id, opts) => native.startContainer(id, opts),
    stopContainer: (id, opts) => native.stopContainer(id, opts),
    removeContainer: (id, opts) => native.removeContainer(id, opts),
    listNetworks: (opts) => native.listNetworks(opts),
    inspectNetwork: (id, opts) => native.inspectNetwork(id, opts),
    createNetwork: (opts) => native.createNetwork(opts),
    removeNetwork: (name, opts) => native.removeNetwork(name, opts),
    listVolumes: (opts) => native.listVolumes(opts),
    inspectVolume: (name, opts) => native.inspectVolume(name, opts),
    createVolume: (opts) => native.createVolume(opts),
    removeVolume: (name, opts) => native.removeVolume(name, opts),
    pullImage: (image, opts) => native.pullImage(image, opts),
    inspectImage: (image, opts) => native.inspectImage(image, opts),
    removeImage: (image, opts) => native.removeImage(image, opts),
};
"#;
