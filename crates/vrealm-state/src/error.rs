//! State errors. Messages name the failure, not a filesystem path or a secret.

/// A failure from cryptography, locking, or the state backend.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum StateError {
    /// A provider configuration, transport, or authentication failure.
    #[error("scope key provider: {0}")]
    KeyProvider(&'static str),

    /// No configured entry could be unlocked; contains only public provider help.
    #[error("{0}")]
    NoKeyProvider(String),
    /// No supplied age identity could unwrap `scope.key.age`.
    #[error("age identity rejected the scope key")]
    AgeRejected,

    /// The unwrapped scope key was not 32 bytes.
    #[error("scope key must be 32 bytes")]
    InvalidDek,

    /// The operating system could not supply random bytes.
    #[error("operating system entropy is unavailable")]
    Entropy,

    /// HKDF refused the requested length or info string.
    #[error("key derivation failed")]
    Kdf,

    /// XChaCha20-Poly1305 rejected the ciphertext for this field.
    #[error("field authentication failed for `{field_path}`")]
    FieldAuth {
        /// RFC 6901 JSON Pointer that failed authentication.
        field_path: String,
    },

    /// A `$secret` or `$seal` object was not in the v2 shape.
    #[error("secret envelope is not vael:enc:v2; legacy state requires explicit migration")]
    InvalidEnvelope,

    /// A state document was missing a required field or was not JSON.
    #[error("state document is invalid")]
    InvalidDocument,

    /// An old, lossy resource filename requires explicit migration.
    #[error("legacy resource filename requires explicit migration before use")]
    LegacyLayout,

    /// `project` or `stage` was empty or not a single path segment.
    #[error("invalid project or stage name")]
    InvalidScope,

    /// The resource name was empty.
    #[error("resource name is empty")]
    InvalidFqn,

    /// The document `fqn` did not match the requested resource identity.
    #[error("resource document fqn does not match the requested target")]
    FqnMismatch,

    /// Another run holds the scope lock.
    #[error("lock held by {owner} pid {pid} ({operation})")]
    LockHeld {
        /// Lock owner recorded in the lease.
        owner: String,
        /// Process id recorded in the lease.
        pid: u32,
        /// Operation recorded in the lease, such as `apply`.
        operation: String,
    },

    /// Release was asked to drop a lock this owner does not hold.
    #[error("lock is not held by this owner")]
    LockNotHeld,

    /// A filesystem call failed. `kind` is the `std::io` error kind, not a path.
    #[error("filesystem error ({kind})")]
    Io {
        /// `std::io::ErrorKind` display, which does not include a path.
        kind: String,
    },

    /// SQLite rejected a statement. `kind` is a stable label, not a path.
    #[error("index error ({kind})")]
    Index {
        /// Short sqlite failure label.
        kind: String,
    },

    /// The system clock could not be formatted.
    #[error("clock error")]
    Clock,
}

pub(crate) fn io_error(error: std::io::Error) -> StateError {
    StateError::Io {
        kind: error.kind().to_string(),
    }
}

pub(crate) fn index_error(error: rusqlite::Error) -> StateError {
    let kind = match &error {
        rusqlite::Error::SqliteFailure(_, _) => "sqlite".to_owned(),
        rusqlite::Error::QueryReturnedNoRows => "no rows".to_owned(),
        _ => "sqlite".to_owned(),
    };
    StateError::Index { kind }
}
