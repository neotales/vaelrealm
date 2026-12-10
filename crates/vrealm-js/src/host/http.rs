//! The `vael:realm/http` host module.
//!
//! Backed by a pooled `reqwest` client. Retries use the shared
//! `neotales-resilience` policy engine and the `neotales-resilience-http`
//! classifiers, so `408`, `429`, and `5xx` are retried with `Retry-After`
//! honoured for replayable methods. Secret handles are materialized only after
//! the JSON options have been decoded and are never placed into telemetry.

use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use neotales_resilience::{Delay, RetryPolicy};
use neotales_resilience_http::{may_retry_method, retry_after, retry_status};
use reqwest::header::{HeaderMap, HeaderName, HeaderValue, RETRY_AFTER};
use reqwest::{Client, Method, Response, StatusCode};
use serde_json::Value;
use vaeljs_lite_core::{HostError, HostModule, HostValue};
use vrealm_core::TelemetryEvent;

use crate::convert::{host_to_json, json_to_host};
use crate::host::RealmHostState;

const NATIVE: &str = "vael:realm/http";
const MAX_RETRY_WAIT: Duration = Duration::from_secs(30);
const DEFAULT_MAX_RETRIES: u32 = 2;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_RESPONSE_BYTES: usize = 16 * 1024 * 1024;

fn client_builder() -> reqwest::ClientBuilder {
    Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(CONNECT_TIMEOUT)
        .timeout(REQUEST_TIMEOUT)
}

/// Shared HTTP transport for one engine.
pub(crate) struct HttpRuntime {
    client: Client,
}

impl HttpRuntime {
    /// Builds a pooled client with rustls TLS and no redirect surprises.
    pub(crate) fn new() -> Result<Self, reqwest::Error> {
        let client = client_builder().pool_max_idle_per_host(8).build()?;
        Ok(Self { client })
    }
}

/// Builds the `vael:realm/http` module.
pub(crate) fn module(state: Arc<RealmHostState>) -> HostModule {
    HostModule::new(NATIVE)
        .with_async_fn("request", move |_ctx, args| {
            let state = Arc::clone(&state);
            async move { perform(state.as_ref(), args).await }
        })
        .with_esm_wrapper(ESM_WRAPPER)
}

#[derive(Debug)]
enum Auth {
    None,
    Bearer(String),
    PveApiToken { token_id: String, secret: String },
    Basic { username: String, password: String },
}

struct RequestSpec {
    method: Method,
    url: String,
    headers: HeaderMap,
    auth: Auth,
    body: Option<Vec<u8>>,
    timeout: Duration,
    replayable: bool,
    max_attempts: u32,
    insecure: bool,
    read_only: bool,
}

enum AttemptError {
    Transport(reqwest::Error),
    Retryable(Response),
}

async fn perform(state: &RealmHostState, args: Vec<HostValue>) -> Result<HostValue, HostError> {
    let raw = args
        .first()
        .map(host_to_json)
        .transpose()
        .map_err(|message| HostError::with_code("HTTP_INVALID", state.scrub(&message)))?
        .unwrap_or(Value::Null);
    // Reject load before resolving credentials. In plan, authorize the final
    // decoded method as well: a handle in `method` must not change its authority.
    state.authorize_remote(true)?;
    let materialized = state
        .resolve_value(&raw)
        .map_err(|message| HostError::with_code("HTTP_SECRET", state.scrub(&message)))?;
    let spec = build_spec(&materialized).map_err(|mut error| {
        error.message = state.scrub(&error.message);
        error
    })?;
    state.authorize_remote(spec.read_only)?;

    let started = std::time::Instant::now();
    state.telemetry.record(TelemetryEvent::SpanStart {
        name: "http.request".to_owned(),
        attributes: span_attributes(&spec.method),
    });

    // Includes retries, server backoff, headers and body consumption in one budget.
    let result = tokio::time::timeout(spec.timeout, execute(state, &spec))
        .await
        .unwrap_or_else(|_| {
            Err(HostError::with_code(
                "HTTP_TIMEOUT",
                "HTTP request deadline exceeded",
            ))
        });
    let duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    match &result {
        Ok(value) => {
            let status = value
                .as_object()
                .and_then(|map| map.get("status"))
                .and_then(Value::as_u64)
                .unwrap_or(0);
            state.telemetry.record(TelemetryEvent::SpanEnd {
                name: "http.request".to_owned(),
                duration_ms,
                ok: true,
                error: None,
                attributes: span_attributes(&spec.method),
            });
            state.telemetry.record(TelemetryEvent::Counter {
                name: "http.requests".to_owned(),
                value: 1,
                attributes: status_attributes(&spec.method, status),
            });
        }
        Err(error) => {
            state.telemetry.record(TelemetryEvent::SpanEnd {
                name: "http.request".to_owned(),
                duration_ms,
                ok: false,
                error: Some(error.message.clone()),
                attributes: span_attributes(&spec.method),
            });
        }
    }
    result.map(|value| json_to_host(&value))
}

fn build_spec(value: &Value) -> Result<RequestSpec, HostError> {
    let Some(object) = value.as_object() else {
        return Err(HostError::type_error(
            "http.request(opts) requires an object",
        ));
    };
    let method_text = object
        .get("method")
        .and_then(Value::as_str)
        .unwrap_or("GET");
    let method = Method::from_bytes(method_text.to_ascii_uppercase().as_bytes())
        .map_err(|_| HostError::with_code("HTTP_INVALID", "invalid HTTP method"))?;
    let url = object
        .get("url")
        .and_then(Value::as_str)
        .ok_or_else(|| HostError::with_code("HTTP_INVALID", "http request requires a `url`"))?;

    let mut headers = HeaderMap::new();
    if let Some(Value::Object(map)) = object.get("headers") {
        for (name, header_value) in map {
            let header_name = HeaderName::from_bytes(name.as_bytes())
                .map_err(|_| HostError::with_code("HTTP_INVALID", "invalid header name"))?;
            let text = header_value.as_str().ok_or_else(|| {
                HostError::with_code("HTTP_INVALID", "header values must be strings")
            })?;
            let header_value = HeaderValue::from_str(text)
                .map_err(|_| HostError::with_code("HTTP_INVALID", "invalid header value"))?;
            headers.insert(header_name, header_value);
        }
    }

    let auth = match object.get("auth") {
        Some(Value::Object(auth)) => parse_auth(auth)?,
        _ => Auth::None,
    };

    let (body, content_type) = if let Some(json) = object.get("json") {
        let bytes = serde_json::to_vec(json)
            .map_err(|_| HostError::with_code("HTTP_INVALID", "json body is not serializable"))?;
        (Some(bytes), true)
    } else if let Some(Value::String(text)) = object.get("body") {
        (Some(text.clone().into_bytes()), false)
    } else {
        (None, false)
    };
    if content_type && !headers.contains_key(reqwest::header::CONTENT_TYPE) {
        headers.insert(
            reqwest::header::CONTENT_TYPE,
            HeaderValue::from_static("application/json"),
        );
    }

    if let Some(if_none_match) = object.get("ifNoneMatch").and_then(Value::as_str) {
        let header_value = HeaderValue::from_str(if_none_match)
            .map_err(|_| HostError::with_code("HTTP_INVALID", "invalid ifNoneMatch value"))?;
        headers.insert(reqwest::header::IF_NONE_MATCH, header_value);
    }

    let timeout = match object.get("timeoutMs") {
        None => REQUEST_TIMEOUT,
        Some(value) => {
            Duration::from_millis(value.as_u64().filter(|ms| *ms > 0).ok_or_else(|| {
                HostError::with_code("HTTP_INVALID", "timeoutMs must be a positive integer")
            })?)
        }
    };
    let max_retries = object
        .get("maxRetries")
        .and_then(Value::as_u64)
        .and_then(|value| u32::try_from(value).ok())
        .unwrap_or(DEFAULT_MAX_RETRIES);
    let insecure = object
        .get("insecureSkipVerify")
        .and_then(Value::as_bool)
        .unwrap_or(false);

    // A body is always rewindable here because it is owned bytes, so the
    // resilience-http method classifier is the only gate.
    let replayable = may_retry_method(&method, true);
    // The opt-in is not authority by itself. Classify the final, materialized
    // target header, not the body or an unresolved secret handle. Load remains
    // denied above, including otherwise read-only requests.
    let aws_target_read_only = headers
        .get("x-amz-target")
        .map(|value| value.to_str().is_ok_and(aws_read_target));
    let read_only = match method {
        // Never let a mutating AWS target borrow a safe HTTP method's authority.
        Method::GET | Method::HEAD | Method::OPTIONS => aws_target_read_only.unwrap_or(true),
        Method::POST => {
            object.get("awsReadOnly") == Some(&Value::Bool(true))
                && aws_target_read_only == Some(true)
        }
        _ => false,
    };

    Ok(RequestSpec {
        method,
        url: url.to_owned(),
        headers,
        auth,
        body,
        timeout,
        replayable,
        max_attempts: max_retries.saturating_add(1),
        insecure,
        read_only,
    })
}

fn aws_read_target(target: &str) -> bool {
    let Some((service, action)) = target.split_once('.') else {
        return false;
    };
    !service.is_empty()
        && service
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
        && action.bytes().all(|byte| byte.is_ascii_alphanumeric())
        && ["Describe", "Get", "List", "Head", "Check"]
            .iter()
            .any(|prefix| action.starts_with(prefix) && action.len() > prefix.len())
}

fn parse_auth(auth: &serde_json::Map<String, Value>) -> Result<Auth, HostError> {
    let kind = auth
        .get("type")
        .and_then(Value::as_str)
        .ok_or_else(|| HostError::with_code("HTTP_INVALID", "auth requires a `type`"))?;
    match kind {
        "bearer" => {
            let token = required(auth, "token")?;
            Ok(Auth::Bearer(token))
        }
        "pveApiToken" => Ok(Auth::PveApiToken {
            token_id: required(auth, "tokenId")?,
            secret: required(auth, "secret")?,
        }),
        "basic" => Ok(Auth::Basic {
            username: required(auth, "username")?,
            password: required(auth, "password")?,
        }),
        other => Err(HostError::with_code(
            "HTTP_INVALID",
            format!("unknown auth type `{other}`"),
        )),
    }
}

fn required(map: &serde_json::Map<String, Value>, key: &str) -> Result<String, HostError> {
    map.get(key)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| {
            HostError::with_code("HTTP_INVALID", format!("auth requires a string `{key}`"))
        })
}

impl RequestSpec {
    async fn send(&self, client: &Client) -> Result<Response, reqwest::Error> {
        let mut builder = client
            .request(self.method.clone(), &self.url)
            .headers(self.headers.clone());
        builder = match &self.auth {
            Auth::None => builder,
            Auth::Bearer(token) => builder.bearer_auth(token),
            Auth::PveApiToken { token_id, secret } => builder.header(
                reqwest::header::AUTHORIZATION,
                format!("PVEAPIToken={token_id}={secret}"),
            ),
            Auth::Basic { username, password } => builder.basic_auth(username, Some(password)),
        };
        builder = builder.timeout(self.timeout);
        if let Some(body) = &self.body {
            builder = builder.body(body.clone());
        }
        builder.send().await
    }
}

async fn execute(state: &RealmHostState, spec: &RequestSpec) -> Result<Value, HostError> {
    let client = if spec.insecure {
        client_builder()
            .danger_accept_invalid_certs(true)
            .build()
            .map_err(|error| transport_error(state, &error))?
    } else {
        state.http.client.clone()
    };

    let policy = RetryPolicy::new(
        spec.max_attempts.max(1),
        Delay::Exponential {
            base: Duration::from_millis(100),
            max: Duration::from_secs(5),
        },
    )
    .map_err(|_| HostError::with_code("HTTP_INVALID", "maxRetries is out of range"))?;

    let pending: Arc<Mutex<Option<Duration>>> = Arc::new(Mutex::new(None));
    let request = spec;
    let client_ref = &client;
    let pending_base = Arc::clone(&pending);

    let outcome = policy
        .run_async(
            move || {
                let pending = Arc::clone(&pending_base);
                async move {
                    let response = request
                        .send(client_ref)
                        .await
                        .map_err(AttemptError::Transport)?;
                    if request.replayable && retry_status(response.status()) {
                        let wait = retry_after(
                            response.headers().get(RETRY_AFTER),
                            SystemTime::now(),
                            MAX_RETRY_WAIT,
                        );
                        *pending.lock().expect("pending wait poisoned") = wait;
                        return Err(AttemptError::Retryable(response));
                    }
                    Ok(response)
                }
            },
            |error| match error {
                AttemptError::Retryable(_) => true,
                AttemptError::Transport(_) => request.replayable,
            },
            || 0_u64,
            move |policy_wait| {
                let server = pending.lock().expect("pending wait poisoned").take();
                let wait = server
                    .map(|wait| wait.max(policy_wait).min(MAX_RETRY_WAIT))
                    .unwrap_or(policy_wait);
                tokio::time::sleep(wait)
            },
        )
        .await;

    let response = match outcome {
        Ok(response) => response,
        Err(AttemptError::Retryable(response)) => response,
        Err(AttemptError::Transport(error)) => return Err(transport_error(state, &error)),
    };
    build_result(state, response).await
}

async fn build_result(state: &RealmHostState, mut response: Response) -> Result<Value, HostError> {
    let status = response.status();
    let headers = response.headers().clone();
    let etag = headers
        .get(reqwest::header::ETAG)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .to_owned();
    let too_large = || HostError::with_code("HTTP_RESPONSE_LIMIT", "HTTP response exceeds 16 MiB");
    if response
        .content_length()
        .is_some_and(|size| size > MAX_RESPONSE_BYTES as u64)
    {
        return Err(too_large());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|error| transport_error(state, &error))?
    {
        if chunk.len() > MAX_RESPONSE_BYTES.saturating_sub(bytes.len()) {
            return Err(too_large());
        }
        bytes.extend_from_slice(&chunk);
    }
    let text = String::from_utf8_lossy(&bytes).into_owned();
    let json: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
    let not_modified = status == StatusCode::NOT_MODIFIED;

    let mut header_object = serde_json::Map::new();
    for (name, value) in &headers {
        if let Ok(text) = value.to_str() {
            header_object.insert(name.as_str().to_owned(), Value::String(text.to_owned()));
        }
    }

    Ok(serde_json::json!({
        "status": status.as_u16(),
        "ok": status.is_success(),
        "notModified": not_modified,
        "headers": Value::Object(header_object),
        "etag": etag,
        "text": text,
        "json": json,
    }))
}

fn transport_error(state: &RealmHostState, error: &reqwest::Error) -> HostError {
    if error.is_timeout() {
        return HostError::with_code("HTTP_TIMEOUT", "HTTP request deadline exceeded");
    }
    HostError::with_code("HTTP_TRANSPORT", state.scrub(&error.to_string()))
}

fn span_attributes(method: &Method) -> std::collections::BTreeMap<String, String> {
    std::collections::BTreeMap::from([("http.method".to_owned(), method.as_str().to_owned())])
}

fn status_attributes(method: &Method, status: u64) -> std::collections::BTreeMap<String, String> {
    std::collections::BTreeMap::from([
        ("http.method".to_owned(), method.as_str().to_owned()),
        ("http.status".to_owned(), status.to_string()),
    ])
}

const ESM_WRAPPER: &str = r#"
import * as native from "vael-host-native:vael:realm/http";

function withMethod(method) {
    return (url, opts) => native.request({ ...(opts ?? {}), method, url });
}

export const http = {
    request: (opts) => native.request(opts),
    get: withMethod("GET"),
    post: withMethod("POST"),
    put: withMethod("PUT"),
    patch: withMethod("PATCH"),
    del: withMethod("DELETE"),
};
"#;

#[cfg(test)]
mod tests {
    use super::*;

    // Critical budget decoder: defaults are bounded and zero cannot disable a timeout.
    #[test]
    fn request_timeout_defaults_and_overrides_are_finite() {
        assert_eq!(
            build_spec(&serde_json::json!({"url":"http://localhost"}))
                .unwrap()
                .timeout,
            REQUEST_TIMEOUT
        );
        assert_eq!(
            build_spec(&serde_json::json!({"url":"http://localhost","timeoutMs":7}))
                .unwrap()
                .timeout,
            Duration::from_millis(7)
        );
        for invalid in [
            serde_json::json!(0),
            serde_json::json!(-1),
            Value::Null,
            serde_json::json!("none"),
        ] {
            assert!(
                build_spec(&serde_json::json!({"url":"http://localhost","timeoutMs":invalid}))
                    .is_err()
            );
        }
    }
}
