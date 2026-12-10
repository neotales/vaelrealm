//! Bounded local processes and SSH sessions. Credentials never leave Rust.

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::sync::Arc;
use std::time::{Duration, Instant};

use neotales_ssh::session::SessionEvent;
use neotales_ssh::{ClientAuthMethod, ClientConfig, ClientSessions, KnownHosts};
use serde::Deserialize;
use serde_json::Value;
use tokio::io::AsyncReadExt;
use vaeljs_lite_core::{HostError, HostModule, HostValue};
use vrealm_core::TelemetryEvent;

use super::{RealmHostState, secret_marker_id};
use crate::convert::{host_to_json, json_to_host};

const MAX_OUTPUT: usize = 4 * 1024 * 1024;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Options {
    cmd: String,
    #[serde(default)]
    args: Vec<String>,
    cwd: Option<String>,
    #[serde(default)]
    env: BTreeMap<String, String>,
    timeout_ms: Option<u64>,
    #[serde(default)]
    read_only: bool,
    host: Option<String>,
    port: Option<u16>,
    username: Option<String>,
    auth: Option<Auth>,
    known_hosts: Option<String>,
    #[serde(default)]
    insecure_accept_host_key: bool,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
enum Auth {
    Password {
        password: String,
    },
    Key {
        #[serde(rename = "privateKey")]
        private_key: String,
        passphrase: Option<String>,
    },
}

pub(crate) fn module(state: Arc<RealmHostState>) -> HostModule {
    let local = Arc::clone(&state);
    HostModule::new("vael:realm/runner")
        .with_async_fn("local", move |_ctx, args| {
            let state = Arc::clone(&local);
            async move { dispatch(&state, false, args).await }
        })
        .with_async_fn("ssh", move |_ctx, args| {
            let state = Arc::clone(&state);
            async move { dispatch(&state, true, args).await }
        })
        .with_esm_wrapper(
            r#"import * as native from "vael-host-native:vael:realm/runner";
export const runner = { local: opts => native.local(opts), ssh: opts => native.ssh(opts) };"#,
        )
}

fn invalid() -> HostError {
    HostError::with_code("RUNNER_INVALID", "invalid runner options")
}

async fn dispatch(
    state: &RealmHostState,
    ssh: bool,
    args: Vec<HostValue>,
) -> Result<HostValue, HostError> {
    let raw = args
        .first()
        .map(host_to_json)
        .transpose()
        .map_err(|_| invalid())?;
    // Authority is checked before credential resolution, even for malformed inputs.
    let read_only = raw
        .as_ref()
        .and_then(|v| v.get("readOnly"))
        .and_then(Value::as_bool)
        == Some(true);
    state.authorize_remote(read_only)?;
    let raw = raw.ok_or_else(invalid)?;
    let name = if ssh { "runner.ssh" } else { "runner.local" };
    let start = Instant::now();
    state.telemetry.record(TelemetryEvent::SpanStart {
        name: name.into(),
        attributes: BTreeMap::new(),
    });
    let result = run(state, ssh, raw).await;
    state.telemetry.record(TelemetryEvent::SpanEnd {
        name: name.into(),
        duration_ms: u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX),
        ok: result.is_ok(),
        error: result.as_ref().err().map(|e| e.message.clone()),
        attributes: BTreeMap::new(),
    });
    result
}

async fn run(state: &RealmHostState, ssh: bool, raw: Value) -> Result<HostValue, HostError> {
    if ssh {
        let auth = raw.get("auth").ok_or_else(invalid)?;
        let fields: &[&str] = match auth.get("type").and_then(Value::as_str) {
            Some("key") => &["privateKey", "passphrase"],
            Some("password") => &["password"],
            _ => return Err(invalid()),
        };
        for field in fields {
            if let Some(value) = auth.get(*field) {
                if secret_marker_id(value).is_none() {
                    return Err(HostError::with_code(
                        "RUNNER_SECRET",
                        "SSH credentials require secret handles",
                    ));
                }
            } else if *field != "passphrase" {
                return Err(invalid());
            }
        }
    }
    let resolved = state.resolve_value(&raw).map_err(|_| {
        HostError::with_code("RUNNER_SECRET", "could not resolve runner secret handle")
    })?;
    let opts: Options = serde_json::from_value(resolved).map_err(|_| invalid())?;
    validate(&opts, ssh)?;
    let timeout = Duration::from_millis(opts.timeout_ms.unwrap_or(60_000));
    let (code, stdout, stderr) = if ssh {
        let deadline = Instant::now() + timeout;
        let host = opts.host.as_deref().ok_or_else(invalid)?;
        let stream = tokio::time::timeout(
            timeout,
            tokio::net::TcpStream::connect((host, opts.port.unwrap_or(22))),
        )
        .await
        .map_err(|_| timed_out())?
        .map_err(|_| failed())?;
        let stream = stream.into_std().map_err(|_| failed())?;
        stream.set_nonblocking(false).map_err(|_| failed())?;
        // The library is synchronous. Every socket read/write uses the same
        // absolute deadline; dropping a timed-out future cannot strand a worker.
        let result =
            tokio::task::spawn_blocking(move || run_ssh(opts, DeadlineStream { stream, deadline }))
                .await
                .map_err(|_| failed())?;
        result.map_err(|error| {
            if Instant::now() >= deadline {
                timed_out()
            } else {
                error
            }
        })?
    } else {
        run_local(opts, timeout).await?
    };
    Ok(json_to_host(&serde_json::json!({
        "exitCode": code,
        "stdout": state.scrub(&String::from_utf8_lossy(&stdout)),
        "stderr": state.scrub(&String::from_utf8_lossy(&stderr)),
    })))
}

fn validate(opts: &Options, ssh: bool) -> Result<(), HostError> {
    if opts.cmd.is_empty()
        || opts.cmd.contains('\0')
        || opts.args.iter().any(|s| s.contains('\0'))
        || opts
            .cwd
            .as_ref()
            .is_some_and(|s| s.is_empty() || s.contains('\0'))
        || opts.timeout_ms.is_some_and(|ms| ms == 0 || ms > 86_400_000)
        || opts.env.iter().any(|(name, value)| {
            name.is_empty() || name.contains(['=', '\0']) || value.contains('\0')
        })
    {
        return Err(invalid());
    }
    if ssh {
        if !opts.args.is_empty()
            || opts.cwd.is_some()
            || opts
                .host
                .as_ref()
                .is_none_or(|s| s.is_empty() || s.chars().any(char::is_control))
            || opts
                .username
                .as_ref()
                .is_none_or(|s| s.is_empty() || s.chars().any(char::is_control))
            || opts.port == Some(0)
            || opts.auth.is_none()
            || (!opts.insecure_accept_host_key
                && opts.known_hosts.as_ref().is_none_or(|s| s.is_empty()))
        {
            return Err(invalid());
        }
    } else if opts.host.is_some()
        || opts.auth.is_some()
        || opts.port.is_some()
        || opts.username.is_some()
        || opts.known_hosts.is_some()
        || opts.insecure_accept_host_key
    {
        return Err(invalid());
    }
    // Used above for authorization, never passed to a transport.
    let _ = opts.read_only;
    Ok(())
}

fn timed_out() -> HostError {
    HostError::with_code(
        "RUNNER_TIMEOUT",
        "runner deadline exceeded; effects may have occurred",
    )
}

fn failed() -> HostError {
    // Do not echo commands, paths, peer diagnostics, or credential-bearing input.
    HostError::with_code(
        "RUNNER_FAILED",
        "runner transport or process failed; effects may have occurred",
    )
}

fn output_limit() -> HostError {
    HostError::with_code(
        "RUNNER_OUTPUT_LIMIT",
        "runner output exceeded 4 MiB per stream",
    )
}

async fn bounded_read(reader: impl tokio::io::AsyncRead + Unpin) -> Result<Vec<u8>, HostError> {
    let mut output = Vec::new();
    reader
        .take((MAX_OUTPUT + 1) as u64)
        .read_to_end(&mut output)
        .await
        .map_err(|_| failed())?;
    if output.len() > MAX_OUTPUT {
        return Err(output_limit());
    }
    Ok(output)
}

async fn run_local(opts: Options, timeout: Duration) -> Result<(i64, Vec<u8>, Vec<u8>), HostError> {
    let mut command = tokio::process::Command::new(opts.cmd);
    command
        .args(opts.args)
        .envs(opts.env)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    if let Some(cwd) = opts.cwd {
        command.current_dir(cwd);
    }
    let mut child = command.spawn().map_err(|_| failed())?;
    let stdout = child.stdout.take().ok_or_else(failed)?;
    let stderr = child.stderr.take().ok_or_else(failed)?;
    let result = tokio::time::timeout(timeout, async {
        tokio::try_join!(
            async { child.wait().await.map_err(|_| failed()) },
            bounded_read(stdout),
            bounded_read(stderr)
        )
    })
    .await;
    match result {
        Ok(Ok((status, stdout, stderr))) => {
            Ok((i64::from(status.code().unwrap_or(-1)), stdout, stderr))
        }
        other => {
            let _ = child.kill().await;
            match other {
                Err(_) => Err(timed_out()),
                Ok(Err(error)) => Err(error),
                Ok(Ok(_)) => unreachable!(),
            }
        }
    }
}

struct DeadlineStream {
    stream: std::net::TcpStream,
    deadline: Instant,
}

impl DeadlineStream {
    fn remaining(&self) -> std::io::Result<Duration> {
        self.deadline
            .checked_duration_since(Instant::now())
            .filter(|d| !d.is_zero())
            .ok_or_else(|| std::io::Error::from(std::io::ErrorKind::TimedOut))
    }
}

impl Read for DeadlineStream {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.stream.set_read_timeout(Some(self.remaining()?))?;
        self.stream.read(buf)
    }
}

impl Write for DeadlineStream {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.stream.set_write_timeout(Some(self.remaining()?))?;
        self.stream.write(buf)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.stream.flush()
    }
}

fn run_ssh(opts: Options, stream: DeadlineStream) -> Result<(i64, Vec<u8>, Vec<u8>), HostError> {
    let config = ClientConfig::new();
    let mut transport = if let Some(text) = opts.known_hosts {
        let hosts = KnownHosts::parse(&text).map_err(|_| invalid())?;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|_| failed())?
            .as_secs();
        config.connect_with_known_hosts(
            stream,
            &hosts,
            opts.host.as_deref().ok_or_else(invalid)?,
            opts.port.unwrap_or(22),
            now,
        )
    } else {
        // Explicit downgrade only; no trust-on-first-use or ambient trust file.
        config.connect_with_host_keys(stream, |_| Ok::<(), ()>(()))
    }
    .map_err(|_| failed())?;
    let method = match opts.auth.ok_or_else(invalid)? {
        Auth::Password { password } => ClientAuthMethod::password(password),
        Auth::Key {
            private_key,
            passphrase,
        } => {
            let mut passphrase =
                neotales_ssh::Zeroizing::new(passphrase.unwrap_or_default().into_bytes());
            let body = private_key
                .trim()
                .strip_prefix("-----BEGIN OPENSSH PRIVATE KEY-----")
                .and_then(|s| s.trim().strip_suffix("-----END OPENSSH PRIVATE KEY-----"))
                .ok_or_else(invalid)?;
            let encoded: String = body.chars().filter(|c| !c.is_ascii_whitespace()).collect();
            let decoded = neotales_ssh::Zeroizing::new(
                neotales_ssh::known_hosts::decode_base64(&encoded).map_err(|_| invalid())?,
            );
            let signer = neotales_ssh::private_key::import_openssh(&decoded, &mut passphrase)
                .map_err(|_| {
                    HostError::with_code("RUNNER_KEY", "invalid SSH private key or passphrase")
                })?;
            ClientAuthMethod::public_key(signer)
        }
    };
    neotales_ssh::auth::ClientAuthenticator::new(
        &mut transport,
        opts.username.as_deref().ok_or_else(invalid)?,
        2,
    )
    .map_err(|_| failed())?
    .authenticate(&[method])
    .map_err(|_| failed())?;
    let mut sessions = ClientSessions::new(transport);
    let session = sessions.open_session().map_err(|_| failed())?;
    if !matches!(sessions.dispatch_one().map_err(|_| failed())?, SessionEvent::Opened { session: id } if id == session)
    {
        return Err(failed());
    }
    for (name, value) in opts.env {
        sessions
            .request_env(session, name.as_bytes(), value.as_bytes(), true)
            .map_err(|_| failed())?;
        if !matches!(sessions.dispatch_one().map_err(|_| failed())?, SessionEvent::RequestSucceeded { session: id } if id == session)
        {
            return Err(HostError::with_code(
                "RUNNER_ENV",
                "SSH server rejected environment request",
            ));
        }
    }
    sessions
        .request_exec(session, opts.cmd.as_bytes(), true)
        .map_err(|_| failed())?;
    sessions.send_eof(session).map_err(|_| failed())?;
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    let mut code = None;
    loop {
        match sessions.dispatch_one().map_err(|_| failed())? {
            SessionEvent::Data { session: id, .. }
            | SessionEvent::ExtendedData { session: id, .. }
                if id != session =>
            {
                return Err(failed());
            }
            SessionEvent::Data { data, .. } => {
                append_output(&mut stdout, &data)?;
                sessions
                    .increase_local_window(
                        session,
                        u32::try_from(data.len()).map_err(|_| output_limit())?,
                    )
                    .map_err(|_| failed())?;
            }
            SessionEvent::ExtendedData { data, .. } => {
                append_output(&mut stderr, &data)?;
                sessions
                    .increase_local_window(
                        session,
                        u32::try_from(data.len()).map_err(|_| output_limit())?,
                    )
                    .map_err(|_| failed())?;
            }
            SessionEvent::ExitStatus { status, .. } => code = Some(i64::from(status)),
            SessionEvent::Close { .. } => {
                sessions.send_close(session).map_err(|_| failed())?;
                return Ok((code.ok_or_else(failed)?, stdout, stderr));
            }
            SessionEvent::RequestSucceeded { .. }
            | SessionEvent::WindowAdjusted { .. }
            | SessionEvent::Eof { .. } => {}
            _ => return Err(failed()),
        }
    }
}

fn append_output(output: &mut Vec<u8>, data: &[u8]) -> Result<(), HostError> {
    if data.len() > MAX_OUTPUT.saturating_sub(output.len()) {
        return Err(output_limit());
    }
    output.extend_from_slice(data);
    Ok(())
}
