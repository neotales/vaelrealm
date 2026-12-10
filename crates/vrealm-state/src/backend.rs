//! Local filesystem state backend.
//!
//! Layout, relative to the backend root:
//!
//! ```text
//! state/<project>/<stage>/{scope.meta.json,scope.keys.json,scope.key.age,exports.json,resources/<scope_hash>__<fqn_hash>__<hint>.json}
//! .vrealm/locks/<project>__<stage>.lock
//! ```
//!
//! Resource writes use a temp file in the same directory, `sync_all`, then rename.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use crate::error::io_error;
use crate::{ScopeKeyring, StateError};

/// A lease recorded in `.vrealm/locks`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LockLease {
    /// Caller-supplied owner, typically a user or CI identity.
    pub owner: String,
    /// Process that created the lock.
    pub pid: u32,
    /// Operation in progress, such as `apply` or `destroy`.
    pub operation: String,
    /// RFC3339 timestamp when the lock was created.
    pub acquired_at: String,
    /// RFC3339 timestamp after which a new acquire may replace the lock.
    pub expires_at: String,
}

/// Persistence operations for one state root.
pub trait StateBackend {
    /// Locates a scope by immutable ID. Backends without discovery fail explicitly.
    fn find_scope_by_id(&self, _state_id: &str) -> Result<Option<(String, String)>, StateError> {
        Err(StateError::InvalidScope)
    }
    /// Creates the scope lock exclusively.
    ///
    /// # Errors
    ///
    /// Returns [`StateError::LockHeld`] with the current owner, pid, and
    /// operation when a live lock already exists.
    fn acquire_lock(
        &self,
        project: &str,
        stage: &str,
        owner: &str,
        operation: &str,
        ttl: Duration,
    ) -> Result<LockLease, StateError>;

    /// Deletes a lock previously acquired by the same owner and pid.
    ///
    /// # Errors
    ///
    /// Returns [`StateError::LockNotHeld`] when the lease does not match.
    fn release_lock(&self, project: &str, stage: &str, lease: &LockLease)
    -> Result<(), StateError>;

    /// Deletes the scope lock regardless of owner.
    ///
    /// # Errors
    ///
    /// Returns [`StateError::Io`] when the lock file cannot be removed.
    fn force_unlock(&self, project: &str, stage: &str) -> Result<(), StateError>;

    /// Reads `scope.meta.json`, if it exists.
    ///
    /// # Errors
    ///
    /// Returns [`StateError::InvalidDocument`] for malformed JSON.
    fn read_scope_meta(&self, project: &str, stage: &str) -> Result<Option<Value>, StateError>;

    /// Atomically writes `scope.meta.json`.
    ///
    /// # Errors
    ///
    /// Returns [`StateError::Io`] or [`StateError::InvalidScope`].
    fn write_scope_meta(&self, project: &str, stage: &str, meta: &Value) -> Result<(), StateError>;

    /// Reads `scope.key.age` bytes, if the file exists.
    ///
    /// # Errors
    ///
    /// Returns [`StateError::Io`] on a read failure.
    fn read_scope_key(&self, project: &str, stage: &str) -> Result<Option<Vec<u8>>, StateError>;

    /// Atomically writes `scope.key.age`.
    ///
    /// # Errors
    ///
    /// Returns [`StateError::Io`] or [`StateError::InvalidScope`].
    fn write_scope_key(
        &self,
        project: &str,
        stage: &str,
        key_bytes: &[u8],
    ) -> Result<(), StateError>;

    /// Reads one resource document.
    ///
    /// # Errors
    ///
    /// Returns [`StateError::InvalidDocument`] when the file is not JSON.
    fn read_resource(
        &self,
        project: &str,
        stage: &str,
        fqn: &str,
    ) -> Result<Option<Value>, StateError>;

    /// Atomically writes one resource document.
    ///
    /// The document must be an object whose `fqn` matches `fqn`.
    ///
    /// # Errors
    ///
    /// Returns [`StateError::FqnMismatch`] when the document names another resource.
    fn write_resource(
        &self,
        project: &str,
        stage: &str,
        fqn: &str,
        body: &Value,
    ) -> Result<(), StateError>;

    /// Deletes one resource document. Missing files are not an error.
    ///
    /// # Errors
    ///
    /// Returns [`StateError::Io`] when an existing file cannot be removed.
    fn delete_resource(&self, project: &str, stage: &str, fqn: &str) -> Result<(), StateError>;

    /// Fully-qualified names stored in this scope, sorted.
    ///
    /// # Errors
    ///
    /// Returns [`StateError::InvalidDocument`] when a resource file is not JSON.
    fn list_resources(&self, project: &str, stage: &str) -> Result<Vec<String>, StateError>;

    /// Reads `exports.json`, if it exists.
    ///
    /// # Errors
    ///
    /// Returns [`StateError::InvalidDocument`] for malformed JSON.
    fn read_exports(&self, project: &str, stage: &str) -> Result<Option<Value>, StateError>;

    /// Atomically writes `exports.json`.
    ///
    /// # Errors
    ///
    /// Returns [`StateError::Io`] or [`StateError::InvalidScope`].
    fn write_exports(&self, project: &str, stage: &str, body: &Value) -> Result<(), StateError>;

    /// Relative path of a resource file, from the backend root.
    ///
    /// # Errors
    ///
    /// Returns [`StateError::InvalidScope`] or [`StateError::InvalidFqn`].
    fn resource_rel_path(
        &self,
        project: &str,
        stage: &str,
        fqn: &str,
    ) -> Result<String, StateError>;
}

/// Filesystem backend rooted at a directory the caller owns.
pub struct LocalFsBackend {
    root: PathBuf,
}

impl std::fmt::Debug for LocalFsBackend {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("LocalFsBackend")
    }
}

impl LocalFsBackend {
    /// Stores state under `root`. The directory is created on first write.
    #[must_use]
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub(crate) fn root(&self) -> &Path {
        &self.root
    }

    /// Reads the JSON envelope keyring without legacy fallback.
    pub fn read_scope_keyring(
        &self,
        project: &str,
        stage: &str,
    ) -> Result<Option<ScopeKeyring>, StateError> {
        read_json_optional(&self.scope_file(project, stage, "scope.keys.json")?)?
            .map(|value| {
                let ring: ScopeKeyring =
                    serde_json::from_value(value).map_err(|_| StateError::InvalidDocument)?;
                ring.validate()?;
                Ok(ring)
            })
            .transpose()
    }

    /// Atomically replaces the keyring. The first age entry is mirrored into
    /// `scope.key.age` for old readers; the JSON file is authoritative.
    /// Removing the final age entry while its legacy mirror exists is rejected;
    /// this API does not silently leave a retired credential usable by old readers.
    /// Caller must hold the scope lock for read/modify/write operations.
    pub fn write_scope_keyring(
        &self,
        project: &str,
        stage: &str,
        ring: &ScopeKeyring,
    ) -> Result<(), StateError> {
        use base64::Engine as _;
        ring.validate()?;
        let value = serde_json::to_value(ring).map_err(|_| StateError::InvalidDocument)?;
        if let Some(age) = ring
            .entries
            .iter()
            .find(|e| e.provider == crate::KeyProviderKind::Age)
        {
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(&age.wrapped)
                .map_err(|_| StateError::InvalidDocument)?;
            self.write_scope_key(project, stage, &bytes)?;
        } else if self.read_scope_key(project, stage)?.is_some() {
            return Err(StateError::KeyProvider(
                "cannot remove the final age entry while scope.key.age is mirrored; explicit mirror retirement is required",
            ));
        }
        atomic_write(
            &self.scope_file(project, stage, "scope.keys.json")?,
            &to_pretty(&value)?,
        )
    }

    /// Locates one immutable ID. Duplicate IDs fail closed rather than choosing
    /// a directory enumeration winner. Symlinked scope directories are ignored.
    pub fn find_scope_by_id(&self, state_id: &str) -> Result<Option<(String, String)>, StateError> {
        validate_state_id(state_id)?;
        let projects = match fs::read_dir(self.root.join("state")) {
            Ok(entries) => entries,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(io_error(e)),
        };
        let mut found = None;
        for project in projects {
            let project = project.map_err(io_error)?;
            if !project.file_type().map_err(io_error)?.is_dir() {
                continue;
            }
            let Some(project_name) = project.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            for stage in fs::read_dir(project.path()).map_err(io_error)? {
                let stage = stage.map_err(io_error)?;
                if !stage.file_type().map_err(io_error)?.is_dir() {
                    continue;
                }
                let Some(stage_name) = stage.file_name().to_str().map(str::to_owned) else {
                    continue;
                };
                if validate_scope(&project_name, &stage_name).is_err() {
                    continue;
                }
                if self
                    .read_scope_meta(&project_name, &stage_name)?
                    .as_ref()
                    .and_then(|m| m["stateId"].as_str())
                    == Some(state_id)
                {
                    if found.is_some() {
                        return Err(StateError::KeyProvider("duplicate immutable stateId"));
                    }
                    found = Some((project_name.clone(), stage_name));
                }
            }
        }
        Ok(found)
    }
}

impl StateBackend for LocalFsBackend {
    fn find_scope_by_id(&self, state_id: &str) -> Result<Option<(String, String)>, StateError> {
        LocalFsBackend::find_scope_by_id(self, state_id)
    }
    fn acquire_lock(
        &self,
        project: &str,
        stage: &str,
        owner: &str,
        operation: &str,
        ttl: Duration,
    ) -> Result<LockLease, StateError> {
        validate_scope(project, stage)?;
        if owner.is_empty() || operation.is_empty() {
            return Err(StateError::InvalidScope);
        }
        let path = self.lock_path(project, stage)?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(io_error)?;
        }
        match create_lock(&path, owner, operation, ttl) {
            Ok(lease) => Ok(lease),
            Err(StateError::LockHeld { .. }) => {
                if let Some(existing) = read_lock(&path)? {
                    if lock_expired(&existing) {
                        let _ = fs::remove_file(&path);
                        return create_lock(&path, owner, operation, ttl);
                    }
                    return Err(StateError::LockHeld {
                        owner: existing.owner,
                        pid: existing.pid,
                        operation: existing.operation,
                    });
                }
                Err(StateError::LockHeld {
                    owner: "unknown".to_owned(),
                    pid: 0,
                    operation: "unknown".to_owned(),
                })
            }
            Err(error) => Err(error),
        }
    }

    fn release_lock(
        &self,
        project: &str,
        stage: &str,
        lease: &LockLease,
    ) -> Result<(), StateError> {
        validate_scope(project, stage)?;
        let path = self.lock_path(project, stage)?;
        let Some(existing) = read_lock(&path)? else {
            return Err(StateError::LockNotHeld);
        };
        if existing.owner != lease.owner || existing.pid != lease.pid {
            return Err(StateError::LockNotHeld);
        }
        fs::remove_file(&path).map_err(io_error)
    }

    fn force_unlock(&self, project: &str, stage: &str) -> Result<(), StateError> {
        validate_scope(project, stage)?;
        let path = self.lock_path(project, stage)?;
        match fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(io_error(error)),
        }
    }

    fn read_scope_meta(&self, project: &str, stage: &str) -> Result<Option<Value>, StateError> {
        let meta = read_json_optional(&self.scope_file(project, stage, "scope.meta.json")?)?;
        if let Some(meta) = &meta {
            validate_scope_meta(meta)?;
        }
        Ok(meta)
    }

    fn write_scope_meta(&self, project: &str, stage: &str, meta: &Value) -> Result<(), StateError> {
        validate_scope_meta(meta)?;
        if let Some(existing) = self.read_scope_meta(project, stage)?
            && let Some(id) = existing.get("stateId")
            && meta.get("stateId") != Some(id)
        {
            return Err(StateError::KeyProvider("stateId is immutable"));
        }
        atomic_write(
            &self.scope_file(project, stage, "scope.meta.json")?,
            &to_pretty(meta)?,
        )
    }

    fn read_scope_key(&self, project: &str, stage: &str) -> Result<Option<Vec<u8>>, StateError> {
        let path = self.scope_file(project, stage, "scope.key.age")?;
        match fs::read(&path) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(io_error(error)),
        }
    }

    fn write_scope_key(
        &self,
        project: &str,
        stage: &str,
        key_bytes: &[u8],
    ) -> Result<(), StateError> {
        atomic_write(
            &self.scope_file(project, stage, "scope.key.age")?,
            key_bytes,
        )
    }

    fn read_resource(
        &self,
        project: &str,
        stage: &str,
        fqn: &str,
    ) -> Result<Option<Value>, StateError> {
        self.reject_legacy_path(project, stage, fqn)?;
        let body = read_json_optional(&self.resource_path(project, stage, fqn)?)?;
        if let Some(body) = &body
            && body.get("fqn").and_then(Value::as_str) != Some(fqn)
        {
            return Err(StateError::FqnMismatch);
        }
        Ok(body)
    }

    fn write_resource(
        &self,
        project: &str,
        stage: &str,
        fqn: &str,
        body: &Value,
    ) -> Result<(), StateError> {
        validate_fqn(fqn)?;
        self.reject_legacy_path(project, stage, fqn)?;
        if body.get("fqn").and_then(Value::as_str) != Some(fqn) {
            return Err(StateError::FqnMismatch);
        }
        let path = self.resource_path(project, stage, fqn)?;
        if let Some(existing) = read_json_optional(&path)?
            && existing.get("fqn").and_then(Value::as_str) != Some(fqn)
        {
            return Err(StateError::FqnMismatch);
        }
        atomic_write(&path, &to_pretty(body)?)
    }

    fn delete_resource(&self, project: &str, stage: &str, fqn: &str) -> Result<(), StateError> {
        self.read_resource(project, stage, fqn)?;
        let path = self.resource_path(project, stage, fqn)?;
        match fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(io_error(error)),
        }
    }

    fn list_resources(&self, project: &str, stage: &str) -> Result<Vec<String>, StateError> {
        validate_scope(project, stage)?;
        let dir = self.scope_dir(project, stage)?.join("resources");
        let entries = match fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Vec::new());
            }
            Err(error) => return Err(io_error(error)),
        };
        let mut names = Vec::new();
        for entry in entries {
            let entry = entry.map_err(io_error)?;
            let path = entry.path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("json") {
                continue;
            }
            let Some(body) = read_json_optional(&path)? else {
                continue;
            };
            let fqn = body
                .get("fqn")
                .and_then(Value::as_str)
                .ok_or(StateError::InvalidDocument)?;
            self.reject_legacy_path(project, stage, fqn)?;
            if path != self.resource_path(project, stage, fqn)? {
                return Err(StateError::FqnMismatch);
            }
            names.push(fqn.to_owned());
        }
        names.sort();
        Ok(names)
    }

    fn read_exports(&self, project: &str, stage: &str) -> Result<Option<Value>, StateError> {
        let mut body = read_json_optional(&self.scope_file(project, stage, "exports.json")?)?;
        if let Some(map) = body.as_mut().and_then(Value::as_object_mut)
            && let Some(id) = self
                .read_scope_meta(project, stage)?
                .as_ref()
                .and_then(|m| m.get("stateId"))
            && let Some(stored) = map.get("$stateId")
        {
            if stored != id {
                return Err(StateError::InvalidDocument);
            }
            map.remove("$stateId");
        }
        Ok(body)
    }

    fn write_exports(&self, project: &str, stage: &str, body: &Value) -> Result<(), StateError> {
        let mut body = body.clone();
        if let Some(id) = self
            .read_scope_meta(project, stage)?
            .as_ref()
            .and_then(|m| m.get("stateId"))
        {
            let map = body.as_object_mut().ok_or(StateError::InvalidDocument)?;
            if map.contains_key("$stateId") {
                return Err(StateError::InvalidDocument);
            }
            map.insert("$stateId".into(), id.clone());
        }
        atomic_write(
            &self.scope_file(project, stage, "exports.json")?,
            &to_pretty(&body)?,
        )
    }

    fn resource_rel_path(
        &self,
        project: &str,
        stage: &str,
        fqn: &str,
    ) -> Result<String, StateError> {
        let path = self.resource_path(project, stage, fqn)?;
        path.strip_prefix(&self.root)
            .map(|relative| relative.to_string_lossy().replace('\\', "/"))
            .map_err(|_| StateError::InvalidScope)
    }
}

fn validate_state_id(id: &str) -> Result<(), StateError> {
    let parsed = uuid::Uuid::parse_str(id).map_err(|_| StateError::InvalidDocument)?;
    if parsed.get_version_num() != 7
        || parsed.get_variant() != uuid::Variant::RFC4122
        || parsed.to_string() != id
    {
        return Err(StateError::InvalidDocument);
    }
    Ok(())
}

fn validate_scope_meta(meta: &Value) -> Result<(), StateError> {
    if !meta.is_object() {
        return Err(StateError::InvalidDocument);
    }
    if let Some(id) = meta.get("stateId") {
        validate_state_id(id.as_str().ok_or(StateError::InvalidDocument)?)?;
    }
    Ok(())
}

impl LocalFsBackend {
    // Never treat an old, lossy filename as an absent resource and recreate it.
    fn reject_legacy_path(&self, project: &str, stage: &str, fqn: &str) -> Result<(), StateError> {
        validate_fqn(fqn)?;
        let name = format!("{}__{}.json", scope_hash(project, stage), logical_id(fqn));
        // Longer legacy names could not exist on supported local filesystems.
        if name.len() <= 255
            && self
                .scope_dir(project, stage)?
                .join("resources")
                .join(name)
                .try_exists()
                .map_err(io_error)?
        {
            return Err(StateError::LegacyLayout);
        }
        Ok(())
    }

    fn scope_dir(&self, project: &str, stage: &str) -> Result<PathBuf, StateError> {
        validate_scope(project, stage)?;
        Ok(self.root.join("state").join(project).join(stage))
    }

    fn scope_file(&self, project: &str, stage: &str, name: &str) -> Result<PathBuf, StateError> {
        Ok(self.scope_dir(project, stage)?.join(name))
    }

    fn resource_path(&self, project: &str, stage: &str, fqn: &str) -> Result<PathBuf, StateError> {
        validate_fqn(fqn)?;
        let digest = blake3::hash(fqn.as_bytes()).to_hex();
        let hint: String = logical_id(fqn).chars().take(80).collect();
        let file_name = format!("{}__{}__{hint}.json", scope_hash(project, stage), digest);
        Ok(self
            .scope_dir(project, stage)?
            .join("resources")
            .join(file_name))
    }

    fn lock_path(&self, project: &str, stage: &str) -> Result<PathBuf, StateError> {
        validate_scope(project, stage)?;
        Ok(self
            .root
            .join(".vrealm")
            .join("locks")
            .join(format!("{project}__{stage}.lock")))
    }
}

/// First 16 hex characters of `blake3(project || 0 || stage)`.
#[must_use]
pub fn scope_hash(project: &str, stage: &str) -> String {
    let mut hasher = blake3::Hasher::new();
    hasher.update(project.as_bytes());
    hasher.update(&[0]);
    hasher.update(stage.as_bytes());
    hasher.finalize().to_hex()[..16].to_owned()
}

/// Filename-safe form of a fully-qualified name.
#[must_use]
pub fn logical_id(fqn: &str) -> String {
    fqn.chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '.' || ch == '-' || ch == '_' {
                ch
            } else {
                '_'
            }
        })
        .collect()
}

fn validate_scope(project: &str, stage: &str) -> Result<(), StateError> {
    if is_scope_component(project) && is_scope_component(stage) {
        Ok(())
    } else {
        Err(StateError::InvalidScope)
    }
}

fn is_scope_component(value: &str) -> bool {
    !value.is_empty()
        && value != "."
        && value != ".."
        && value
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' || ch == '.')
}

fn validate_fqn(fqn: &str) -> Result<(), StateError> {
    if fqn.is_empty() || fqn.contains(['\0', '\\']) {
        Err(StateError::InvalidFqn)
    } else {
        Ok(())
    }
}

fn create_lock(
    path: &Path,
    owner: &str,
    operation: &str,
    ttl: Duration,
) -> Result<LockLease, StateError> {
    let mut file = match OpenOptions::new().write(true).create_new(true).open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            return Err(StateError::LockHeld {
                owner: String::new(),
                pid: 0,
                operation: String::new(),
            });
        }
        Err(error) => return Err(io_error(error)),
    };
    let lease = lease_now(owner, operation, ttl)?;
    let bytes = serde_json::to_vec_pretty(&lease).map_err(|_| StateError::InvalidDocument)?;
    file.write_all(&bytes).map_err(io_error)?;
    file.sync_all().map_err(io_error)?;
    Ok(lease)
}

fn lease_now(owner: &str, operation: &str, ttl: Duration) -> Result<LockLease, StateError> {
    let now = OffsetDateTime::now_utc();
    let expires = now + time::Duration::seconds(i64::try_from(ttl.as_secs()).unwrap_or(i64::MAX));
    Ok(LockLease {
        owner: owner.to_owned(),
        pid: std::process::id(),
        operation: operation.to_owned(),
        acquired_at: now.format(&Rfc3339).map_err(|_| StateError::Clock)?,
        expires_at: expires.format(&Rfc3339).map_err(|_| StateError::Clock)?,
    })
}

fn read_lock(path: &Path) -> Result<Option<LockLease>, StateError> {
    match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|_| StateError::InvalidDocument),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(io_error(error)),
    }
}

fn lock_expired(lease: &LockLease) -> bool {
    let Ok(expires) = OffsetDateTime::parse(&lease.expires_at, &Rfc3339) else {
        return false;
    };
    OffsetDateTime::now_utc() >= expires
}

fn read_json_optional(path: &Path) -> Result<Option<Value>, StateError> {
    match fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .map_err(|_| StateError::InvalidDocument),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(io_error(error)),
    }
}

fn to_pretty(value: &Value) -> Result<Vec<u8>, StateError> {
    let mut bytes = serde_json::to_vec_pretty(value).map_err(|_| StateError::InvalidDocument)?;
    bytes.push(b'\n');
    Ok(bytes)
}

fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), StateError> {
    let parent = path.parent().ok_or(StateError::InvalidScope)?;
    fs::create_dir_all(parent).map_err(io_error)?;
    let file_name = path.file_name().ok_or(StateError::InvalidScope)?;
    let mut tmp_name = file_name.to_os_string();
    tmp_name.push(format!(".{}.tmp", std::process::id()));
    let tmp = parent.join(tmp_name);
    let write_result = (|| {
        let mut file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .open(&tmp)
            .map_err(io_error)?;
        file.write_all(bytes).map_err(io_error)?;
        file.sync_all().map_err(io_error)?;
        fs::rename(&tmp, path).map_err(io_error)
    })();
    if write_result.is_err() {
        let _ = fs::remove_file(&tmp);
    } else if let Ok(dir) = File::open(parent) {
        let _ = dir.sync_all();
    }
    write_result
}
