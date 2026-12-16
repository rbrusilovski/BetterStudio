//! BetterStudio SDK: CLI, MCP, client integration and the generated JSON Schemas (spec §26).

// Decision 0003: on Windows, only the MSVC toolchain is supported.
#[cfg(all(windows, not(target_env = "msvc")))]
compile_error!("BetterStudio needs an MSVC Rust toolchain on Windows; see docs/setup.md");

pub mod client;
pub mod frontdoor;
pub mod schemas;
#[cfg(windows)]
pub mod windows;
