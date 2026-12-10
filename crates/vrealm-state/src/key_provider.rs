//! Pluggable scope-DEK envelopes. Credentials are read only at resolution time.
//! Adding an envelope never changes the DEK or any resource document.

#![forbid(unsafe_code)]

mod cloud;

use std::{collections::BTreeMap, fmt, path::Path, str::FromStr};

use aes_gcm::{Aes256Gcm, Nonce};
use argon2::{Algorithm, Argon2, Block, Params, Version};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use chacha20poly1305::{
    XChaCha20Poly1305, XNonce,
    aead::{Aead, KeyInit, Payload},
};
use neotales_age::{AgeFile, AgeIdentity, AgeRecipient};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::{LocalFsBackend, ScopeDek, StateBackend, StateError, error::io_error};

const SCHEMA: &str = "vaelrealm.keys.v1";
const ORDER: [KeyProviderKind; 6] = [
    KeyProviderKind::Password,
    KeyProviderKind::Gcm,
    KeyProviderKind::AwsKms,
    KeyProviderKind::AzureKv,
    KeyProviderKind::GcpKms,
    KeyProviderKind::Age,
];

/// Stable wire names and discovery order for built-in providers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum KeyProviderKind {
    Age,
    Password,
    Gcm,
    AwsKms,
    AzureKv,
    GcpKms,
}

impl KeyProviderKind {
    /// Environment variables needed to unlock this provider.
    pub fn unlock_help(self) -> &'static str {
        match self {
            Self::Age => "VREALM_AGE_IDENTITY or .vrealm/identity.age",
            Self::Password => "VREALM_KEY_PASSWORD or VREALM_KEY_PASSWORD_FILE",
            Self::Gcm => "VREALM_KEY_GCM or VREALM_KEY_GCM_FILE",
            Self::AwsKms => {
                "VREALM_AWS_KMS_KEY_ID, AWS_ACCESS_KEY_ID, AWS_SECRET_ACCESS_KEY (or loopback AWS_ENDPOINT_URL)"
            }
            Self::AzureKv => "VREALM_AZURE_KV_KEY_URL, VREALM_AZURE_KV_TOKEN",
            Self::GcpKms => "VREALM_GCP_KMS_KEY_NAME, VREALM_GCP_KMS_TOKEN",
        }
    }
}

impl fmt::Display for KeyProviderKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Age => "age",
            Self::Password => "password",
            Self::Gcm => "gcm",
            Self::AwsKms => "aws-kms",
            Self::AzureKv => "azure-kv",
            Self::GcpKms => "gcp-kms",
        })
    }
}

impl FromStr for KeyProviderKind {
    type Err = StateError;
    fn from_str(value: &str) -> Result<Self, Self::Err> {
        ORDER.into_iter().find(|kind| kind.to_string() == value)
            .ok_or(StateError::KeyProvider("unknown VREALM_KEY_PROVIDER; expected age, password, gcm, aws-kms, azure-kv, or gcp-kms"))
    }
}

/// One wrapped copy of a scope's DEK. Metadata must never contain credentials.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WrappedDekEntry {
    pub provider: KeyProviderKind,
    pub id: String,
    pub metadata: BTreeMap<String, String>,
    /// Standard base64 ciphertext (including an authentication tag where applicable).
    pub wrapped: String,
}

/// Versioned envelope keyring persisted as `scope.keys.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScopeKeyring {
    pub schema: String,
    pub entries: Vec<WrappedDekEntry>,
}

impl Default for ScopeKeyring {
    fn default() -> Self {
        Self {
            schema: SCHEMA.into(),
            entries: Vec::new(),
        }
    }
}

impl ScopeKeyring {
    /// Opens an age entry using an explicitly supplied identity (embedding API).
    pub fn open_with_age(&self, party: &crate::AgeParty) -> Result<ScopeDek, StateError> {
        self.validate()?;
        for entry in self
            .entries
            .iter()
            .filter(|e| e.provider == KeyProviderKind::Age)
        {
            let bytes = STANDARD.decode(&entry.wrapped).map_err(|_| auth_error())?;
            if let Ok(dek) = ScopeDek::open_for(&bytes, party) {
                return Ok(dek);
            }
        }
        Err(StateError::AgeRejected)
    }
    /// Reads the authoritative keyring, falling back to a legacy age file only
    /// when the JSON keyring is absent. Malformed keyrings never downgrade.
    pub fn read(
        backend: &LocalFsBackend,
        project: &str,
        stage: &str,
    ) -> Result<Option<Self>, StateError> {
        if let Some(ring) = backend.read_scope_keyring(project, stage)? {
            ring.validate()?;
            return Ok(Some(ring));
        }
        Ok(backend.read_scope_key(project, stage)?.map(|bytes| Self {
            entries: vec![WrappedDekEntry {
                provider: KeyProviderKind::Age,
                id: "legacy-age".into(),
                metadata: BTreeMap::new(),
                wrapped: STANDARD.encode(bytes),
            }],
            ..Self::default()
        }))
    }

    pub(crate) fn validate(&self) -> Result<(), StateError> {
        if self.schema != SCHEMA || self.entries.is_empty() || self.entries.len() > 64 {
            return Err(StateError::KeyProvider(
                "invalid scope keyring schema or entry count",
            ));
        }
        let mut ids = std::collections::BTreeSet::new();
        for entry in &self.entries {
            if entry.id.is_empty()
                || !ids.insert(&entry.id)
                || entry.wrapped.is_empty()
                || entry.wrapped.len() > 65536
                || STANDARD.decode(&entry.wrapped).is_err()
            {
                return Err(StateError::KeyProvider("invalid scope keyring entry"));
            }
        }
        Ok(())
    }
}

/// Public, non-secret context. Changing it requires rewrapping AEAD/KMS entries.
#[derive(Debug, Clone, Copy)]
pub struct ScopeKeyContext<'a> {
    pub project: &'a str,
    pub stage: &'a str,
    pub state_id: Option<&'a str>,
}

impl ScopeKeyContext<'_> {
    /// Canonical length-framed AAD; absent state IDs differ from present IDs.
    pub fn aad(&self) -> Vec<u8> {
        let mut out = Vec::new();
        for value in [SCHEMA, self.project, self.stage] {
            out.extend_from_slice(&(value.len() as u64).to_be_bytes());
            out.extend_from_slice(value.as_bytes());
        }
        if let Some(id) = self.state_id {
            out.extend_from_slice(&(id.len() as u64).to_be_bytes());
            out.extend_from_slice(id.as_bytes());
        }
        out
    }

    pub fn encryption_context(&self) -> BTreeMap<String, String> {
        let mut context = BTreeMap::from([
            ("project".into(), self.project.into()),
            ("stage".into(), self.stage.into()),
        ]);
        if let Some(id) = self.state_id {
            context.insert("state_id".into(), id.into());
        }
        context
    }
}

/// A single configuration snapshot. Debug deliberately never exposes values.
#[derive(Default, Clone)]
pub struct ProviderEnvironment(BTreeMap<String, Zeroizing<String>>);

impl fmt::Debug for ProviderEnvironment {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ProviderEnvironment([REDACTED])")
    }
}

impl ProviderEnvironment {
    /// Reads only provider-related environment variables, never the whole process environment.
    pub fn capture() -> Self {
        const NAMES: &[&str] = &[
            "VREALM_KEY_PROVIDER",
            "VREALM_AGE_IDENTITY",
            "VREALM_AGE_RECIPIENTS",
            "VREALM_KEY_PASSWORD",
            "VREALM_KEY_PASSWORD_FILE",
            "VREALM_KEY_GCM",
            "VREALM_KEY_GCM_FILE",
            "VREALM_AWS_KMS_KEY_ID",
            "AWS_REGION",
            "AWS_ENDPOINT_URL",
            "AWS_ACCESS_KEY_ID",
            "AWS_SECRET_ACCESS_KEY",
            "AWS_SESSION_TOKEN",
            "VREALM_AZURE_KV_KEY_URL",
            "VREALM_AZURE_KV_TOKEN",
            "VREALM_AZURE_KV_ALG",
            "VREALM_GCP_KMS_KEY_NAME",
            "VREALM_GCP_KMS_TOKEN",
            "VREALM_GCP_KMS_ENDPOINT",
        ];
        Self(
            NAMES
                .iter()
                .filter_map(|name| {
                    std::env::var(name)
                        .ok()
                        .map(|value| ((*name).into(), Zeroizing::new(value)))
                })
                .collect(),
        )
    }

    /// Explicit configuration injection, primarily for embedding and isolated tests.
    pub fn from_pairs(pairs: impl IntoIterator<Item = (String, String)>) -> Self {
        Self(
            pairs
                .into_iter()
                .map(|(name, value)| (name, Zeroizing::new(value)))
                .collect(),
        )
    }

    fn optional(&self, key: &str) -> Option<&str> {
        self.0
            .get(key)
            .map(|value| value.as_str())
            .filter(|value| !value.is_empty())
    }

    pub fn explicit_provider(&self) -> Result<Option<KeyProviderKind>, StateError> {
        self.0
            .get("VREALM_KEY_PROVIDER")
            .map(|s| s.parse())
            .transpose()
    }

    /// Returns a snapshot with an explicit caller choice overriding the environment.
    pub fn with_provider(mut self, kind: KeyProviderKind) -> Self {
        self.0.insert(
            "VREALM_KEY_PROVIDER".into(),
            Zeroizing::new(kind.to_string()),
        );
        self
    }

    /// For new scopes only: explicit selection, then discovery order, then age.
    /// Any requested but incomplete provider configuration fails closed, even
    /// when another provider could otherwise be selected.
    pub fn creation_provider(&self) -> Result<KeyProviderKind, StateError> {
        let explicit = self.explicit_provider()?;
        for kind in ORDER {
            let names: &[&str] = match kind {
                KeyProviderKind::Age => &["VREALM_AGE_IDENTITY", "VREALM_AGE_RECIPIENTS"],
                KeyProviderKind::Password => &["VREALM_KEY_PASSWORD", "VREALM_KEY_PASSWORD_FILE"],
                KeyProviderKind::Gcm => &["VREALM_KEY_GCM", "VREALM_KEY_GCM_FILE"],
                KeyProviderKind::AwsKms => &[
                    "VREALM_AWS_KMS_KEY_ID",
                    "AWS_REGION",
                    "AWS_ENDPOINT_URL",
                    "AWS_ACCESS_KEY_ID",
                    "AWS_SECRET_ACCESS_KEY",
                    "AWS_SESSION_TOKEN",
                ],
                KeyProviderKind::AzureKv => &[
                    "VREALM_AZURE_KV_KEY_URL",
                    "VREALM_AZURE_KV_TOKEN",
                    "VREALM_AZURE_KV_ALG",
                ],
                KeyProviderKind::GcpKms => &[
                    "VREALM_GCP_KMS_KEY_NAME",
                    "VREALM_GCP_KMS_TOKEN",
                    "VREALM_GCP_KMS_ENDPOINT",
                ],
            };
            let requested = names.iter().any(|name| self.0.contains_key(*name));
            if !requested && (explicit != Some(kind) || kind == KeyProviderKind::Age) {
                continue;
            }
            let complete = match kind {
                KeyProviderKind::Age => {
                    self.optional("VREALM_AGE_IDENTITY").is_some()
                        || self.optional("VREALM_AGE_RECIPIENTS").is_some()
                }
                KeyProviderKind::AwsKms => cloud::aws_creation_complete(self)?,
                _ => self.configured(kind),
            };
            if !complete {
                return Err(StateError::NoKeyProvider(format!(
                    "incomplete {kind} creation configuration; set {}",
                    kind.unlock_help(),
                )));
            }
        }
        Ok(explicit.unwrap_or_else(|| {
            ORDER
                .into_iter()
                .find(|kind| self.configured(*kind))
                .unwrap_or(KeyProviderKind::Age)
        }))
    }

    fn configured(&self, kind: KeyProviderKind) -> bool {
        let has = |key| self.optional(key).is_some();
        match kind {
            KeyProviderKind::Age => has("VREALM_AGE_IDENTITY"),
            KeyProviderKind::Password => {
                has("VREALM_KEY_PASSWORD") || has("VREALM_KEY_PASSWORD_FILE")
            }
            KeyProviderKind::Gcm => has("VREALM_KEY_GCM") || has("VREALM_KEY_GCM_FILE"),
            KeyProviderKind::AwsKms => has("VREALM_AWS_KMS_KEY_ID"),
            KeyProviderKind::AzureKv => {
                has("VREALM_AZURE_KV_KEY_URL") && has("VREALM_AZURE_KV_TOKEN")
            }
            KeyProviderKind::GcpKms => {
                has("VREALM_GCP_KMS_KEY_NAME") && has("VREALM_GCP_KMS_TOKEN")
            }
        }
    }
}

/// Resolved built-in provider. All owned credentials are zeroized on drop.
pub struct KeyProvider {
    kind: KeyProviderKind,
    config: ProviderEnvironment,
}

impl fmt::Debug for KeyProvider {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("KeyProvider")
            .field("kind", &self.kind)
            .finish_non_exhaustive()
    }
}

impl KeyProvider {
    /// Resolves a provider from a snapshot. Direct secrets beat `_FILE`; an
    /// explicit CLI identity beats the environment. Files are never logged.
    pub fn new(
        kind: KeyProviderKind,
        env: &ProviderEnvironment,
        root: &Path,
        identity: Option<&Path>,
    ) -> Result<Self, StateError> {
        let mut config = env.clone();
        if let Some(path) = identity {
            config.0.insert(
                "VREALM_AGE_IDENTITY".into(),
                Zeroizing::new(path.to_string_lossy().into_owned()),
            );
        }
        for (direct, file) in [
            ("VREALM_KEY_PASSWORD", "VREALM_KEY_PASSWORD_FILE"),
            ("VREALM_KEY_GCM", "VREALM_KEY_GCM_FILE"),
        ] {
            if ((kind == KeyProviderKind::Password && direct == "VREALM_KEY_PASSWORD")
                || (kind == KeyProviderKind::Gcm && direct == "VREALM_KEY_GCM"))
                && config.optional(direct).is_none()
                && let Some(path) = config.optional(file)
            {
                let text =
                    Zeroizing::new(std::fs::read_to_string(root.join(path)).map_err(io_error)?);
                // File credentials conventionally end with a single newline.
                config.0.insert(
                    direct.into(),
                    Zeroizing::new(text.trim_end_matches(['\r', '\n']).into()),
                );
            }
        }
        if kind == KeyProviderKind::Age {
            let source = config
                .optional("VREALM_AGE_IDENTITY")
                .map(|s| Zeroizing::new(s.to_owned()));
            if let Some(source) = source.as_ref().filter(|s| s.starts_with("AGE-SECRET-KEY-")) {
                config
                    .0
                    .insert("VREALM_AGE_IDENTITY".into(), source.clone());
            } else {
                let path = source.as_ref().map_or_else(
                    || root.join(".vrealm/identity.age"),
                    |s| root.join(s.as_str()),
                );
                if path.exists() || source.is_some() {
                    let text = Zeroizing::new(std::fs::read_to_string(path).map_err(io_error)?);
                    let private = text
                        .lines()
                        .map(str::trim)
                        .find(|line| !line.is_empty() && !line.starts_with('#'))
                        .ok_or(StateError::KeyProvider(
                            "age identity file has no private key",
                        ))?;
                    config
                        .0
                        .insert("VREALM_AGE_IDENTITY".into(), Zeroizing::new(private.into()));
                }
            }
        }
        Ok(Self { kind, config })
    }

    pub fn kind(&self) -> KeyProviderKind {
        self.kind
    }
    fn optional(&self, key: &str) -> Option<&str> {
        self.config.optional(key)
    }
    fn get(&self, key: &str) -> Result<&str, StateError> {
        self.optional(key).ok_or(StateError::KeyProvider(
            "required provider environment variable is absent",
        ))
    }

    /// Wraps a DEK with fresh salt/nonce; cloud calls have finite deadlines.
    pub async fn wrap(
        &self,
        scope: &ScopeKeyContext<'_>,
        dek: &ScopeDek,
    ) -> Result<WrappedDekEntry, StateError> {
        let mut entry = WrappedDekEntry {
            provider: self.kind,
            id: uuid::Uuid::now_v7().to_string(),
            metadata: BTreeMap::new(),
            wrapped: String::new(),
        };
        let aad = scope.aad();
        let ciphertext = match self.kind {
            KeyProviderKind::Age => {
                let recipients = if let Some(public) = self.optional("VREALM_AGE_RECIPIENTS") {
                    public
                        .split(',')
                        .map(|s| {
                            AgeRecipient::from_public_key(s.trim())
                                .map_err(|_| StateError::AgeRejected)
                        })
                        .collect::<Result<Vec<_>, _>>()?
                } else {
                    vec![
                        AgeIdentity::from_private_key(self.get("VREALM_AGE_IDENTITY")?)
                            .and_then(|identity| identity.recipient())
                            .map_err(|_| StateError::AgeRejected)?,
                    ]
                };
                AgeFile::encrypt(dek.as_bytes(), &recipients)
                    .map_err(|_| StateError::AgeRejected)?
            }
            KeyProviderKind::Password => {
                let salt = random::<16>()?;
                entry.metadata = BTreeMap::from([
                    ("kdf".into(), "argon2id".into()),
                    ("version".into(), "19".into()),
                    ("memory".into(), "19456".into()),
                    ("iterations".into(), "2".into()),
                    ("parallelism".into(), "1".into()),
                    ("salt".into(), STANDARD.encode(salt)),
                ]);
                let key = self.password_key(&entry.metadata)?;
                let nonce = random::<24>()?;
                entry
                    .metadata
                    .insert("nonce".into(), STANDARD.encode(nonce));
                XChaCha20Poly1305::new_from_slice(key.as_ref())
                    .map_err(|_| StateError::Kdf)?
                    .encrypt(
                        &XNonce::from(nonce),
                        Payload {
                            msg: dek.as_bytes(),
                            aad: &aad,
                        },
                    )
                    .map_err(|_| auth_error())?
            }
            KeyProviderKind::Gcm => {
                let key = self.gcm_key()?;
                let nonce = random::<12>()?;
                entry
                    .metadata
                    .insert("nonce".into(), STANDARD.encode(nonce));
                Aes256Gcm::new_from_slice(key.as_ref())
                    .map_err(|_| StateError::Kdf)?
                    .encrypt(
                        &Nonce::from(nonce),
                        Payload {
                            msg: dek.as_bytes(),
                            aad: &aad,
                        },
                    )
                    .map_err(|_| auth_error())?
            }
            _ => return cloud::wrap(self, scope, dek).await,
        };
        entry.wrapped = STANDARD.encode(ciphertext);
        Ok(entry)
    }

    /// Authenticates and unwraps exactly 32 bytes; wrong context/credentials fail closed.
    pub async fn unwrap(
        &self,
        scope: &ScopeKeyContext<'_>,
        entry: &WrappedDekEntry,
    ) -> Result<ScopeDek, StateError> {
        if entry.provider != self.kind {
            return Err(auth_error());
        }
        let ciphertext = STANDARD.decode(&entry.wrapped).map_err(|_| auth_error())?;
        let aad = scope.aad();
        let plain = match self.kind {
            KeyProviderKind::Age => {
                let identity = AgeIdentity::from_private_key(self.get("VREALM_AGE_IDENTITY")?)
                    .map_err(|_| StateError::AgeRejected)?;
                AgeFile::decrypt(&ciphertext, &[identity]).map_err(|_| StateError::AgeRejected)?
            }
            KeyProviderKind::Password => {
                let key = self.password_key(&entry.metadata)?;
                let nonce = metadata_bytes::<24>(&entry.metadata, "nonce")?;
                XChaCha20Poly1305::new_from_slice(key.as_ref())
                    .map_err(|_| StateError::Kdf)?
                    .decrypt(
                        &XNonce::from(nonce),
                        Payload {
                            msg: &ciphertext,
                            aad: &aad,
                        },
                    )
                    .map_err(|_| auth_error())?
            }
            KeyProviderKind::Gcm => {
                let key = self.gcm_key()?;
                let nonce = metadata_bytes::<12>(&entry.metadata, "nonce")?;
                Aes256Gcm::new_from_slice(key.as_ref())
                    .map_err(|_| StateError::Kdf)?
                    .decrypt(
                        &Nonce::from(nonce),
                        Payload {
                            msg: &ciphertext,
                            aad: &aad,
                        },
                    )
                    .map_err(|_| auth_error())?
            }
            _ => return cloud::unwrap(self, scope, entry).await,
        };
        dek_from_plain(Zeroizing::new(plain))
    }

    fn password_key(
        &self,
        meta: &BTreeMap<String, String>,
    ) -> Result<Zeroizing<[u8; 32]>, StateError> {
        let number = |name: &str| {
            meta.get(name)
                .and_then(|s| s.parse::<u32>().ok())
                .ok_or(auth_error())
        };
        let (memory, iterations, parallelism) = (
            number("memory")?,
            number("iterations")?,
            number("parallelism")?,
        );
        // Bound attacker-controlled work and reject downgraded KDF parameters.
        if meta.get("kdf").map(String::as_str) != Some("argon2id")
            || meta.get("version").map(String::as_str) != Some("19")
            || !(19456..=262144).contains(&memory)
            || !(2..=10).contains(&iterations)
            || !(1..=8).contains(&parallelism)
        {
            return Err(auth_error());
        }
        let params =
            Params::new(memory, iterations, parallelism, Some(32)).map_err(|_| StateError::Kdf)?;
        let salt = metadata_bytes::<16>(meta, "salt")?;
        let mut key = Zeroizing::new([0; 32]);
        // Argon2's allocating convenience method does not wipe its workspace.
        // Own that password-derived memory so every return path zeroizes it.
        let mut workspace = Zeroizing::new(vec![Block::default(); params.block_count()]);
        Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
            .hash_password_into_with_memory(
                self.get("VREALM_KEY_PASSWORD")?.as_bytes(),
                &salt,
                key.as_mut(),
                workspace.as_mut_slice(),
            )
            .map_err(|_| StateError::Kdf)?;
        Ok(key)
    }

    fn gcm_key(&self) -> Result<Zeroizing<[u8; 32]>, StateError> {
        let text = self.get("VREALM_KEY_GCM")?;
        let mut key = Zeroizing::new([0u8; 32]);
        if text.len() == 64 {
            for (index, slot) in key.iter_mut().enumerate() {
                *slot =
                    u8::from_str_radix(text.get(index * 2..index * 2 + 2).ok_or(auth_error())?, 16)
                        .map_err(|_| auth_error())?;
            }
        } else {
            let decoded = Zeroizing::new(STANDARD.decode(text).map_err(|_| auth_error())?);
            if decoded.len() != 32 {
                return Err(StateError::InvalidDek);
            }
            key.copy_from_slice(&decoded);
        }
        Ok(key)
    }
}

/// Unlocks using explicit selection, or tries matching entries in documented
/// deterministic order. A broken JSON keyring never falls back to legacy age.
pub async fn resolve_from_env(
    backend: &LocalFsBackend,
    project: &str,
    stage: &str,
    identity: Option<&Path>,
) -> Result<(ScopeDek, KeyProviderKind), StateError> {
    let env = ProviderEnvironment::capture();
    resolve(backend, project, stage, identity, &env).await
}

/// Like [`resolve_from_env`], with an explicit configuration snapshot.
pub async fn resolve(
    backend: &LocalFsBackend,
    project: &str,
    stage: &str,
    identity: Option<&Path>,
    env: &ProviderEnvironment,
) -> Result<(ScopeDek, KeyProviderKind), StateError> {
    let ring = ScopeKeyring::read(backend, project, stage)?.ok_or(StateError::KeyProvider(
        "scope has no keyring; run vrealm init",
    ))?;
    let meta = backend.read_scope_meta(project, stage)?;
    let scope = ScopeKeyContext {
        project,
        stage,
        state_id: meta.as_ref().and_then(|m| m["stateId"].as_str()),
    };
    let explicit = env.explicit_provider()?;
    for kind in ORDER {
        if explicit.is_some_and(|selected| selected != kind) {
            continue;
        }
        if explicit.is_none() && kind != KeyProviderKind::Age && !env.configured(kind) {
            continue;
        }
        let provider = match KeyProvider::new(kind, env, backend.root(), identity) {
            Ok(provider) => provider,
            Err(error) if explicit.is_some() => return Err(error),
            Err(_) => continue,
        };
        for entry in ring.entries.iter().filter(|entry| entry.provider == kind) {
            match provider.unwrap(&scope, entry).await {
                Ok(dek) => return Ok((dek, kind)),
                Err(error)
                    if explicit.is_some()
                        && ring.entries.iter().filter(|e| e.provider == kind).count() == 1 =>
                {
                    return Err(error);
                }
                Err(_) => {}
            }
        }
    }
    let help = ORDER
        .into_iter()
        .filter(|kind| ring.entries.iter().any(|e| e.provider == *kind))
        .map(|kind| format!("{kind}: {}", kind.unlock_help()))
        .collect::<Vec<_>>()
        .join("; ");
    Err(StateError::NoKeyProvider(format!(
        "no scope key entry could be unlocked; available entries: {help}. Set VREALM_KEY_PROVIDER to select explicitly"
    )))
}

fn auth_error() -> StateError {
    StateError::KeyProvider("scope key authentication or envelope validation failed")
}

fn metadata_bytes<const N: usize>(
    meta: &BTreeMap<String, String>,
    name: &str,
) -> Result<[u8; N], StateError> {
    STANDARD
        .decode(meta.get(name).ok_or(auth_error())?)
        .map_err(|_| auth_error())?
        .try_into()
        .map_err(|_| auth_error())
}

fn random<const N: usize>() -> Result<[u8; N], StateError> {
    let mut bytes = [0u8; N];
    getrandom::getrandom(&mut bytes).map_err(|_| StateError::Entropy)?;
    Ok(bytes)
}

fn dek_from_plain(plain: Zeroizing<Vec<u8>>) -> Result<ScopeDek, StateError> {
    if plain.len() != 32 {
        return Err(StateError::InvalidDek);
    }
    let mut key = Zeroizing::new([0u8; 32]);
    key.copy_from_slice(&plain);
    Ok(ScopeDek::from_bytes(*key))
}

#[cfg(test)]
mod tests {
    #[test]
    fn aes_key_schedule_has_zeroizing_drop_enabled() {
        fn assert_zeroizing_drop<T: zeroize::ZeroizeOnDrop>() {}
        assert_zeroizing_drop::<aes::Aes256>();
    }
}
