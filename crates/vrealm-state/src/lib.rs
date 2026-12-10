//! Encrypted, git-friendly state for Vaelrealm.
//!
//! The scope key lives in a multi-provider `scope.keys.json` keyring, with
//! full legacy `scope.key.age` read compatibility. Secret fields are individual
//! XChaCha20-Poly1305 envelopes. The SQLite file under `.vrealm/` is a cache
//! and can be rebuilt from `state/`.

#![forbid(unsafe_code)]

mod backend;
mod crypto;
mod error;
mod index;
pub mod key_provider;

pub use backend::{
    LocalFsBackend, LockLease, StateBackend, StateLockGuard, logical_id, scope_hash,
};
pub use crypto::{AgeParty, FieldCipher, SECRET_ALG, SECRET_VERSION, ScopeDek};
pub use error::StateError;
pub use index::{IndexedResource, ResourceIndex};
pub use key_provider::{
    KeyProvider, KeyProviderKind, ProviderEnvironment, ScopeKeyContext, ScopeKeyring,
    WrappedDekEntry, resolve_from_env,
};
