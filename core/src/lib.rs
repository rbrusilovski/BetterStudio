//! BetterStudio core: the local service, registry, permissions and project identity (spec §26,
//! decision 0006).
//!
//! - [`project`]: project identity, `.betterstudio/project.json` (0006 rule 6).
//! - [`paths`]: a project's roots and path scoping (0006 rule 7).
//! - [`session`] and [`permissions`]: sessions, access levels and the checks before any handler
//!   runs (0006 rule 8).
//! - [`registry`] and [`ops`]: the operation registry and the built-in operations (0006 rule 9).
//! - [`dispatch`]: the one entry point from request bytes to a valid result (0006 rules 4 and 10).
//! - [`evidence`]: the record the dispatcher saves for every change, and the check that a
//!   `verified` change has a passing one (decision 0012 rules 4 to 7).
//! - [`channel`]: the daemon's side of the channel: socket or named pipe, handshake, frames
//!   (0006 rules 2–5).
//! - [`state`]: daemon-wide state, including the shutdown flag (0006 rule 5).
//! - [`tools`]: how a tool describes itself, and the checks and limits around each run (roadmap
//!   2A).
//! - [`turns`]: whose turn it is, for live edits in one Studio and writes to one script file (0014
//!   rules 4, 5 and 9).
//! - [`daemon`]: the daemon's entry point, shared by `betterstudio-daemon` and the CLI (0008
//!   rule 2).

// Decision 0003: on Windows, only the MSVC toolchain is supported.
#[cfg(all(windows, not(target_env = "msvc")))]
compile_error!("BetterStudio needs an MSVC Rust toolchain on Windows; see docs/setup.md");

pub mod channel;
pub mod daemon;
pub mod deadline;
pub mod dispatch;
mod early;
pub mod evidence;
pub mod ops;
pub mod paths;
pub mod permissions;
pub mod project;
pub mod registry;
pub mod session;
pub mod state;
pub mod tools;
pub mod turns;
