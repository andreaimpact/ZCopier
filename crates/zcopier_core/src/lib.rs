//! Zcopier core: data model, job files, editable queue and (on Windows) the copy engine.

pub mod i18n;
pub mod jobfile;
pub mod model;
pub mod presets;
pub mod queue;

#[cfg(windows)]
pub mod engine;

/// Upstream BetterCopy modules, re-exported unchanged.
#[cfg(windows)]
pub use better_copy_core::{profiler, walker};
