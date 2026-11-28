//! Zcopier core: data model, job files, editable queue and (on Windows) the copy engine.

pub mod jobfile;
pub mod model;
pub mod queue;

#[cfg(windows)]
pub mod engine;
#[cfg(windows)]
pub mod profiler;
#[cfg(windows)]
pub mod walker;
