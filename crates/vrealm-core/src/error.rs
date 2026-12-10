//! Failures produced by planning and secret resolution.

/// A planning or vault error.
///
/// Messages name the resource and the failure. They never include secret
/// plaintext or filesystem paths.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CoreError {
    /// Two specs used the same fully-qualified name.
    #[error("duplicate resource `{fqn}`")]
    DuplicateResource {
        /// The repeated fully-qualified name.
        fqn: String,
    },

    /// `depends_on` or a `$vaelRef` names a resource that is not in the graph.
    #[error("unknown dependency `{dependency}` referenced by `{fqn}`")]
    UnknownDependency {
        /// The resource that declared the edge.
        fqn: String,
        /// The missing dependency.
        dependency: String,
    },

    /// A `$vaelRef` object did not carry a string target.
    #[error("invalid $vaelRef in `{fqn}`")]
    InvalidRef {
        /// The resource whose inputs contained the bad marker.
        fqn: String,
    },

    /// The dependency graph contains a cycle.
    ///
    /// `cycle` is a ` -> ` joined path that starts and ends on the same node.
    #[error("cycle detected: {cycle}")]
    Cycle {
        /// The cycle path, including the repeated closing node.
        cycle: String,
    },

    /// A secret handle was not present in the arena.
    #[error("secret `{id}` is not in the vault")]
    UnknownSecret {
        /// The opaque handle id.
        id: String,
    },
}
