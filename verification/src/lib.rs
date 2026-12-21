//! BetterStudio verification (spec §24, §26): for now, the evidence store.
//!
//! - [`store`]: [`EvidenceStore`], the append-only SQLite file `.betterstudio/evidence.db` that
//!   holds a project's evidence records and their stale marks (decision 0012 rules 1, 8 and 9),
//!   and a note of each change while it runs (rule 12).
//!
//! The scenario runner and evaluators that will also live here come in later phases.

#![warn(missing_docs)]
#![forbid(unsafe_code)]

// Decision 0003: on Windows, only the MSVC toolchain is supported.
#[cfg(all(windows, not(target_env = "msvc")))]
compile_error!("BetterStudio needs an MSVC Rust toolchain on Windows; see docs/setup.md");

pub mod store;

pub use store::{
    Batch, CUT_OFF_PAGE, CutOff, EVIDENCE_FILE, EvidenceStore, Filter, Page, RunningNote,
    StoreError, Stored, Touched, Unconfirmed, fold_file,
};
