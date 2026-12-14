//! BetterStudio core: the local service, registry, permissions and project identity (spec §26,
//! decision 0006).
//!
//! - [`project`]: project identity, `.betterstudio/project.json` (0006 rule 6).
//! - [`paths`]: a project's roots and path scoping (0006 rule 7).

// Decision 0003: on Windows, only the MSVC toolchain is supported.
#[cfg(all(windows, not(target_env = "msvc")))]
compile_error!("BetterStudio needs an MSVC Rust toolchain on Windows; see docs/setup.md");

pub mod paths;
pub mod project;
