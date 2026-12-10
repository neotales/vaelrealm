//! QuickJS host modules and the two-phase plan/apply engine for Vaelrealm.
//!
//! [`VrealmEngine::load`] evaluates a TypeScript or JavaScript entry module in
//! `vaeljs-lite-core` and captures the resources it registers through the
//! `vael:realm` host module. Nothing remote is mutated. [`VrealmEngine::plan`],
//! [`VrealmEngine::apply`], [`VrealmEngine::drift`], and
//! [`VrealmEngine::destroy`] then read the encrypted local state, coalesce
//! observations, and act only on what the plan permits.
//!
//! Secret plaintext never crosses into JavaScript as a string: `realm.secret`
//! stores the value in a [`vrealm_core::SecretVaultArena`] and returns an opaque
//! handle. Host operations materialize handles immediately before a wire send.

#![forbid(unsafe_code)]

mod convert;
mod engine;
mod error;
mod host;

pub use engine::{
    AppliedChange, ApplyReport, DestroyReport, EngineConfig, ExecutionPlan, LoadedTopology,
    PlannedAction, UnlockedEngineConfig, VrealmEngine,
};
pub use error::{DriftBlock, DriftEntry, EngineError};
pub use vrealm_core::{DriftPolicy, ExecutionMode, OnDrift, PlanAction, TelemetryEvent};
