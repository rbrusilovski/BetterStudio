//! Scores answers to Roblox questions, with and without BetterStudio's lookup, for the same model
//! (roadmap 2D, spec §16.2). `README.md` describes the question format and how to run it.
//!
//! - [`set`]: the question set's format, and the check that a set follows it.
//! - [`rules`]: what the model is asked, what the marker is asked, and how a mark is decided.
//! - [`source`]: which page a link names.
//! - [`model`]: one call to Claude Code, or to a stand-in in tests.
//! - [`run`]: the run folder. Asks every question, then has every answer marked.
//! - [`marker`]: tries the marker on answers whose right marks are known.
//! - [`score`]: the counts and the pass mark.
//!
//! A question set and its answers can hold text that must stay out of this public repository
//! (decision 0016), so nothing here prints them: messages and scores name questions by ID only.

#![warn(missing_docs)]
#![forbid(unsafe_code)]

// Decision 0003: on Windows, only the MSVC toolchain is supported.
#[cfg(all(windows, not(target_env = "msvc")))]
compile_error!("BetterStudio needs an MSVC Rust toolchain on Windows; see docs/setup.md");

pub mod marker;
pub mod model;
pub mod rules;
pub mod run;
pub mod score;
pub mod set;
pub mod source;
