//! BetterStudio filesystem adapter: which Studio script each script file becomes, file
//! revisions, safe writes inside the project's roots, and read-only Git status (spec §26,
//! decision 0009).
//!
//! - [`roots`]: [`RootCheck`], how the crate asks core to check a path against the project's
//!   roots; the checks themselves live once, in core (decision 0006 rule 7).
//! - [`mapping`]: which Studio script each script file becomes, for Rojo or a declared Script
//!   Sync mapping, and back (0009 rules 3–5).
//!
//! It depends on `betterstudio-protocol` only, never on core or the Studio adapter, and never
//! runs Rojo, Script Sync or any program a mapping names.

#![warn(missing_docs)]
#![forbid(unsafe_code)]

// Decision 0003: on Windows, only the MSVC toolchain is supported.
#[cfg(all(windows, not(target_env = "msvc")))]
compile_error!("BetterStudio needs an MSVC Rust toolchain on Windows; see docs/setup.md");

pub mod mapping;
pub mod roots;

pub use mapping::{
    FileEntry, FileMapping, MappedScript, Mapping, MappingError, MappingWarning, RunContext,
    ScriptClass, SyncTool, UnmappedReason, WarningReason,
};
pub use roots::{PathRefusal, Resolved, RootCheck};
