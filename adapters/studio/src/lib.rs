//! BetterStudio Studio adapter: supported Studio operations and capability probing (spec §26,
//! decisions 0001 and 0007).
//!
//! Everything that speaks to Roblox Studio's built-in MCP server (`StudioMCP`) lives here:
//!
//! - [`connection`]: launching the server, the one `rmcp` client of it, timeouts, restart and
//!   shutdown (0007 rules 1–3).
//! - [`tools`]: the allowlist, the only tool names the adapter can send (0007 rule 4).
//! - [`contract`]: the checked-in snapshot and the check run on every connect (0007 rule 5).
//! - [`errors`]: every failure as one 0005 error (0007 rule 7).

#![warn(missing_docs)]
#![forbid(unsafe_code)]

// Decision 0003: on Windows, only the MSVC toolchain is supported.
#[cfg(all(windows, not(target_env = "msvc")))]
compile_error!("BetterStudio needs an MSVC Rust toolchain on Windows; see docs/setup.md");

pub mod connection;
pub mod contract;
pub mod errors;
pub mod tools;

pub use connection::{CallError, Connection, ConnectionConfig, ToolReply};
pub use tools::StudioTool;
