//! Encrypted, git-friendly state for Vaelrealm.
//!
//! The scope key lives in `scope.key.age`. Secret fields are individual
//! XChaCha20-Poly1305 envelopes. The SQLite file under `.vrealm/` is a cache
//! and can be rebuilt from `state/`.

#![forbid(unsafe_code)]

mod backend;
mod crypto;
mod error;
mod index;

pub use backend::{LocalFsBackend, LockLease, StateBackend, logical_id, scope_hash};
pub use crypto::{AgeParty, FieldCipher, SECRET_ALG, SECRET_VERSION, ScopeDek};
pub use error::StateError;
pub use index::{IndexedResource, ResourceIndex};
