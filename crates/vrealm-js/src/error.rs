//! Engine and host-module failures.
//!
//! Messages name the resource and the failure. They never include secret
//! plaintext; anything derived from a remote or local error is scrubbed with a
//! [`SecretRedactor`](vrealm_core::SecretRedactor) first.

use std::fmt;

use vrealm_core::CoreError;
use vrealm_state::StateError;

/// A resource that blocked an apply because drift remained.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DriftBlock {
    /// One entry per resource with unresolved drift.
    pub entries: Vec<DriftEntry>,
}

/// One blocked resource and the field paths that drifted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DriftEntry {
    /// Fully-qualified resource name.
    pub fqn: String,
    /// Dotted field paths that still differ from the last observation.
    pub fields: Vec<String>,
}

impl fmt::Display for DriftBlock {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let names: Vec<&str> = self
            .entries
            .iter()
            .map(|entry| entry.fqn.as_str())
            .collect();
        write!(
            formatter,
            "{} resource(s) reported drift: {}",
            self.entries.len(),
            names.join(", ")
        )
    }
}

/// A failure from loading, planning, applying, or destroying topology.
#[derive(Debug, Clone, thiserror::Error)]
pub enum EngineError {
    /// Creation failed after successful replacement deletion.
    #[error(
        "replacement create failed for `{fqn}`; prior resource deleted and old state removed: {source}"
    )]
    RecreateFailed {
        /// Fully-qualified resource name.
        fqn: String,
        /// Original creation failure.
        source: Box<EngineError>,
    },
    /// Destroy stopped; only these deletions completed.
    #[error("destroy stopped after completed deletions {completed:?}: {source}")]
    DestroyFailed {
        /// Names whose delete hook and state removal completed.
        completed: Vec<String>,
        /// Original hook failure.
        source: Box<EngineError>,
    },
    /// A planning-core error.
    #[error(transparent)]
    Core(#[from] CoreError),

    /// A state backend or crypto error.
    #[error(transparent)]
    State(#[from] StateError),

    /// The QuickJS runtime returned an error.
    #[error("javascript runtime error: {0}")]
    Js(String),

    /// A JavaScript hook failed.
    #[error("resource `{fqn}` failed: {message}")]
    Hook {
        /// Fully-qualified resource name.
        fqn: String,
        /// Scrubbed failure text.
        message: String,
    },

    /// A resource definition was malformed.
    #[error("invalid resource `{fqn}`: {message}")]
    InvalidResource {
        /// Fully-qualified resource name.
        fqn: String,
        /// Why the definition was rejected.
        message: String,
    },

    /// The plan found drift that the run's policy refuses to reconcile.
    #[error("drift blocked the run: {0}")]
    DriftBlocked(DriftBlock),

    /// The engine has no loaded module; `load` must run first.
    #[error("engine is not loaded; call load() first")]
    NotLoaded,

    /// An entry module failed to evaluate.
    #[error("load failed: {0}")]
    Load(String),

    /// A host operation rejected its arguments.
    #[error("invalid argument: {0}")]
    InvalidArgument(String),
}
