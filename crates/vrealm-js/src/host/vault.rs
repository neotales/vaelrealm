//! The `vael:realm/vault` host module.
//!
//! Backed by `neotales-vaults`. Every operation returns an opaque secret handle;
//! plaintext never crosses back into JavaScript. A vault URI is resolved through
//! a `Registry` the embedder can populate with `register_driver`.

use std::sync::Arc;

use neotales_vaults::aws::AwsCredential;
use neotales_vaults::azure::AzureCredential;
use neotales_vaults::{Driver, Registry, Resource};
use vaeljs_lite_core::{HostError, HostModule, HostValue};

use crate::convert::host_object;
use crate::host::{EPHEMERAL_SECRET_KEY, RealmHostState, SECRET_KEY};

const NATIVE: &str = "vael:realm/vault";

/// A pool of configured vault drivers.
#[derive(Default)]
pub(crate) struct VaultRuntime {
    registry: Registry,
}

impl VaultRuntime {
    /// An empty registry.
    pub(crate) fn new() -> Self {
        Self {
            registry: Registry::new(),
        }
    }

    /// Registers a shared vault driver under `name`.
    #[allow(dead_code)]
    pub(crate) fn register_driver(
        &mut self,
        name: &str,
        driver: Arc<dyn Driver>,
    ) -> Result<(), String> {
        self.registry
            .register_driver(name, driver)
            .map_err(|error| error.to_string())
    }

    /// Resolves one `nv://` URI.
    fn get_uri(&self, uri: &str) -> Result<Resource, String> {
        self.registry
            .get_uri(uri)
            .map_err(|error| error.to_string())
    }
}

/// Builds the `vael:realm/vault` module.
pub(crate) fn module(state: Arc<RealmHostState>) -> HostModule {
    let get_uri_state = Arc::clone(&state);
    let from_env_state = Arc::clone(&state);
    let aws_state = Arc::clone(&state);
    let azure_state = Arc::clone(&state);

    HostModule::new(NATIVE)
        .with_sync_fn("getUri", move |_ctx, args| {
            let uri = string_arg(&get_uri_state, &args, "getUri(uri)")?;
            let vault = get_uri_state.vault.lock().expect("vault registry poisoned");
            let resource = vault.get_uri(&uri).map_err(|message| {
                HostError::with_code("VAULT_ERROR", get_uri_state.scrub(&message))
            })?;
            let Resource::Secret(response) = resource else {
                return Err(HostError::with_code(
                    "VAULT_KIND",
                    "only secrets resolve to a secret handle",
                ));
            };
            Ok(secret_handle(
                get_uri_state.as_ref(),
                response.value.expose(),
                false,
            ))
        })
        .with_sync_fn("fromEnv", move |_ctx, args| {
            let name = string_arg(&from_env_state, &args, "fromEnv(varName)")?;
            let value = std::env::var_os(&name).ok_or_else(|| {
                HostError::with_code("VAULT_ENV", "environment variable is not set")
            })?;
            Ok(secret_handle(
                from_env_state.as_ref(),
                value.as_encoded_bytes(),
                false,
            ))
        })
        .with_sync_fn("awsFromEnv", move |_ctx, _args| {
            let credential = AwsCredential::from_env().ok_or_else(|| {
                HostError::with_code("VAULT_ENV", "AWS credential environment is incomplete")
            })?;
            let AwsCredential::Static {
                access_key_id,
                secret_access_key,
                session_token,
            } = credential
            else {
                return Err(HostError::with_code(
                    "VAULT_ENV",
                    "AWS environment did not yield static credentials",
                ));
            };
            let secret = secret_handle(aws_state.as_ref(), secret_access_key.expose(), false);
            let session = session_token
                .as_ref()
                .map(|token| secret_handle(aws_state.as_ref(), token.expose(), true));
            Ok(host_object([
                ("accessKeyId", HostValue::String(access_key_id)),
                ("secretAccessKey", secret),
                ("sessionToken", session.unwrap_or(HostValue::Null)),
            ]))
        })
        .with_sync_fn("azureFromEnv", move |_ctx, _args| {
            let credential = AzureCredential::from_env_client_secret().ok_or_else(|| {
                HostError::with_code("VAULT_ENV", "Azure credential environment is incomplete")
            })?;
            let AzureCredential::ClientSecret {
                tenant_id,
                client_id,
                client_secret,
                ..
            } = credential
            else {
                return Err(HostError::with_code(
                    "VAULT_ENV",
                    "Azure environment did not yield a client secret",
                ));
            };
            let secret = secret_handle(azure_state.as_ref(), client_secret.expose(), false);
            Ok(host_object([
                ("tenantId", HostValue::String(tenant_id)),
                ("clientId", HostValue::String(client_id)),
                ("clientSecret", secret),
            ]))
        })
        .with_esm_wrapper(ESM_WRAPPER)
}

fn secret_handle(state: &RealmHostState, bytes: &[u8], ephemeral: bool) -> HostValue {
    let plaintext = String::from_utf8_lossy(bytes).into_owned();
    let id = state.insert_secret(&plaintext, ephemeral);
    let key = if ephemeral {
        EPHEMERAL_SECRET_KEY
    } else {
        SECRET_KEY
    };
    host_object([(key, HostValue::String(id))])
}

fn string_arg(
    state: &RealmHostState,
    args: &[HostValue],
    operation: &str,
) -> Result<String, HostError> {
    match args.first() {
        Some(HostValue::String(text)) if !text.trim().is_empty() => Ok(text.clone()),
        _ => Err(HostError::type_error(
            state.scrub(&format!("{operation} requires a non-empty string")),
        )),
    }
}

const ESM_WRAPPER: &str = r#"
import * as native from "vael-host-native:vael:realm/vault";

export const vault = {
    getUri: (uri) => native.getUri(uri),
    fromEnv: (name) => native.fromEnv(name),
    awsFromEnv: () => native.awsFromEnv(),
    azureFromEnv: () => native.azureFromEnv(),
};
"#;
