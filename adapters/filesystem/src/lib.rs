//! BetterStudio filesystem adapter: which Studio script each script file becomes, file
//! revisions, safe writes inside the project's roots, and read-only Git status (spec §26,
//! decision 0009).
//!
//! - [`roots`]: [`RootCheck`], how the crate asks core to check a path against the project's
//!   roots; the checks themselves live once, in core (decision 0006 rule 7).
//! - [`mapping`]: which Studio script each script file becomes, for Rojo or a declared Script
//!   Sync mapping, and back (0009 rules 3–5).
//! - [`revision`]: file revisions and the one comparison rule (0009 rule 6).
//! - [`git`]: each file's Git state and `HEAD`, through read-only `git` commands (0009 rule 10).
//! - [`write`]: the atomic script write that refuses stale or out-of-root paths (0009 rule 9).
//!
//! It depends on `betterstudio-protocol` only, never on core or the Studio adapter, and never
//! runs Rojo, Script Sync or any program a mapping names.

#![warn(missing_docs)]
#![forbid(unsafe_code)]

// Decision 0003: on Windows, only the MSVC toolchain is supported.
#[cfg(all(windows, not(target_env = "msvc")))]
compile_error!("BetterStudio needs an MSVC Rust toolchain on Windows; see docs/setup.md");

pub mod git;
pub mod mapping;
pub mod revision;
pub mod roots;
pub mod write;

pub use git::{Git, GitReport, GitState, GitUnavailable};
pub use mapping::{
    FileEntry, FileMapping, MappedScript, Mapping, MappingError, MappingWarning, RunContext,
    ScriptClass, SyncMappingProblem, SyncMappingRule, SyncTool, UnmappedReason, WarningReason,
    same_sync_dir, validate_sync_file,
};
pub use revision::{
    Comparison, compare, file_revision, normalise_for_compare, studio_text_revision,
};
pub use roots::{PathRefusal, Resolved, RootCheck};
pub use write::{PreparedWrite, WriteError, WriteOutcome, prepare_write, write_script};
