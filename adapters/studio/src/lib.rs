//! BetterStudio Studio adapter: supported Studio operations and capability probing (spec §26,
//! decisions 0001 and 0007).
//!
//! Everything that speaks to Roblox Studio's built-in MCP server (`StudioMCP`) lives here. The
//! daemon holds one [`StudioAdapter`]; nothing starts until its first call.
//!
//! - [`connection`]: launching the server, the one `rmcp` client of it, timeouts, restart and
//!   shutdown (0007 rules 1–3).
//! - [`tools`]: the allowlist, the only tool names the adapter can send (0007 rule 4).
//! - [`contract`]: the checked-in snapshot and the check run on every connect (0007 rule 5).
//! - [`errors`]: every failure as one 0005 error (0007 rule 7).
//! - [`revisions`]: baselines and revisions per `(studio_id, uniqueId)` (0007 rule 9).
//! - [`probe`]: `studio.probe` (0007 rule 12).
//! - [`read`]: `studio.read` (0007 rules 8 and 12).
//! - [`write`]: `studio.set_properties` (0007 rules 9–11).
//! - [`luau`]: the write template and its parameters, the only route from input to Luau (0007
//!   rule 10).

#![warn(missing_docs)]
#![forbid(unsafe_code)]

// Decision 0003: on Windows, only the MSVC toolchain is supported.
#[cfg(all(windows, not(target_env = "msvc")))]
compile_error!("BetterStudio needs an MSVC Rust toolchain on Windows; see docs/setup.md");

pub mod connection;
pub mod contract;
pub mod errors;
pub mod luau;
pub mod probe;
pub mod read;
pub mod revisions;
#[cfg(feature = "test-support")]
#[doc(hidden)]
pub mod test_support;
pub mod tools;
pub mod write;

use std::sync::{Mutex, MutexGuard};

pub use connection::{CallError, Connection, ConnectionConfig, ShutdownReport, ToolReply};
pub use probe::ProbeReport;
pub use read::{ReadOutput, ReadRequest};
pub use revisions::Revisions;
pub use tools::StudioTool;
pub use write::{SetPropertiesOutput, SetPropertiesRequest, WriteOutcome};

/// The Studio adapter: one per daemon (0007 rule 1). It owns the connection to Studio's MCP
/// server and every baseline and revision, in memory.
pub struct StudioAdapter {
    connection: Connection,
    revisions: Mutex<Revisions>,
}

impl StudioAdapter {
    /// An adapter with this connection configuration. Starts nothing.
    pub fn new(config: ConnectionConfig) -> Self {
        Self {
            connection: Connection::new(config),
            revisions: Mutex::new(Revisions::new()),
        }
    }

    /// An adapter launching the server as 0007 rule 2 says for this machine: this OS's command,
    /// or `BETTERSTUDIO_STUDIO_MCP`.
    pub fn from_env() -> Self {
        Self::new(ConnectionConfig::new(connection::launch::plan_from_env()))
    }

    /// The connection to Studio's MCP server. Crate-private: nothing outside the adapter may
    /// send a tool call (0007 rules 4 and 10).
    pub(crate) fn connection(&self) -> &Connection {
        &self.connection
    }

    /// How many times this adapter has started Studio's MCP server (0 until a `studio.*` call
    /// needs it).
    pub fn server_starts(&self) -> usize {
        self.connection.starts()
    }

    /// The baselines and revisions. Never held across an `.await`.
    pub fn revisions(&self) -> MutexGuard<'_, Revisions> {
        self.revisions.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// This run's ID, the middle part of every revision this adapter issues.
    pub fn run_id(&self) -> String {
        self.revisions().run().to_string()
    }

    /// Stops the server, if one is running, and confirms it exited (0003 rule 4).
    pub async fn shutdown(&self) -> ShutdownReport {
        self.connection.shutdown().await
    }
}
