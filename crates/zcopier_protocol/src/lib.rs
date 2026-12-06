//! What the Zcopier app and its File Explorer extension (`zcopier_shell.dll`)
//! tell each other, defined once for both:
//!
//! * the settings the app writes to `HKCU\Software\Zcopier` and the extension
//!   reads at every right-click ([`registry`], on Windows);
//! * the format of a preset in that key ([`preset`]);
//! * the job file the extension writes and the app reads ([`jobfile`]);
//! * the language rule ([`language`]);
//! * the words those formats use ([`JobKind`], [`Position`], [`ConflictPolicy`]).
//!
//! The extension runs inside File Explorer, so this crate has no dependencies
//! (serde only with the `serde` feature, which the extension leaves off).

pub mod jobfile;
pub mod language;
pub mod preset;
#[cfg(windows)]
pub mod registry;

mod words;

pub use words::{clean_name, ConflictPolicy, JobKind, Position, NAME_MAX};
