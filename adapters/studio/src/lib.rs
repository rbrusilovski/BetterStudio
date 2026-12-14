//! BetterStudio Studio adapter: supported Studio operations and capability probing (spec §26,
//! decisions 0001 and 0007).
//!
//! Everything that speaks to Roblox Studio's built-in MCP server (`StudioMCP`) lives here:

#![warn(missing_docs)]
#![forbid(unsafe_code)]

// Decision 0003: on Windows, only the MSVC toolchain is supported.
#[cfg(all(windows, not(target_env = "msvc")))]
compile_error!("BetterStudio needs an MSVC Rust toolchain on Windows; see docs/setup.md");
