//! Planning core for Vaelrealm.
//!
//! This crate is pure: it builds a resource graph, hashes inputs, and decides
//! a [`PlanAction`]. It does not read the network or the filesystem. Secret
//! plaintext stays in a [`SecretVaultArena`] and is scrubbed before it can
//! reach a log line.

#![forbid(unsafe_code)]

mod dag;
mod error;
mod secrets;
mod telemetry;
mod types;

pub use dag::{ResourceGraph, compute_input_hash, diff_resource};
pub use error::CoreError;
pub use secrets::{SecretRedactor, SecretRef, SecretVaultArena};
pub use telemetry::{
    InMemoryTelemetrySink, LogLevel, NoopTelemetrySink, RedactingTelemetrySink, TelemetryEvent,
    TelemetrySink,
};
pub use types::{
    DriftPolicy, ExecutionMode, OnDrift, PlanAction, RESOURCE_SCHEMA, ResourceRecord, ResourceSpec,
    needs_remote_read,
};
