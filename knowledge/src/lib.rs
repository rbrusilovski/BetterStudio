//! BetterStudio knowledge (spec §16, roadmap 2D): a copy of the outside sources decision 0016
//! accepts, which each computer fetches for itself.
//!
//! - [`sources`]: which files, at which commits. The data is in `knowledge/sources.json`.
//! - [`fetch`]: downloads them, checks their terms and builds a snapshot.
//! - [`place`]: where the snapshots live, and how one replaces another.
//! - [`update`]: using a fetched one, throwing it away and going back.
//! - [`compare`]: what a fetched one would change.
//! - [`worse`]: whether it would make answers worse. Then it is never used.
//! - [`store`]: the snapshot itself, and reading it.
//! - [`lookup`]: what the engine reference says about an exact name.
//! - [`check`]: which uses of Roblox's API in a script are mistakes, by that reference.
//! - [`search`]: what the sources and our own findings say about a plain question.
//! - [`leaks`]: looks for text from the snapshot in places it must never reach.
//!
//! **The repository is public.** No fetched text, and nothing built from it, may be committed or
//! printed by a test. Tests use made-up classes and pages.

#![warn(missing_docs)]
#![forbid(unsafe_code)]

// Decision 0003: on Windows, only the MSVC toolchain is supported.
#[cfg(all(windows, not(target_env = "msvc")))]
compile_error!("BetterStudio needs an MSVC Rust toolchain on Windows; see docs/setup.md");

pub mod archive;
pub mod check;
pub mod compare;
pub mod download;
pub mod error;
mod exact;
pub mod fetch;
pub mod import;
pub mod leaks;
mod limits;
pub mod lines;
pub mod lookup;
pub mod place;
pub mod search;
pub mod sources;
pub mod store;
pub mod terms;
#[cfg(any(test, feature = "test-support"))]
pub mod testing;
pub mod update;
pub mod worse;
pub mod yaml;
