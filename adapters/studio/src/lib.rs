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
//! - [`revisions`]: baselines, revisions and revision histories per `(studio_id, uniqueId)` (0007
//!   rule 9, decision 0011 rules 1–3).
//! - [`diff`]: the one diff helper for property maps (decision 0011 rule 4).
//! - [`probe`]: `studio.probe` (0007 rule 12).
//! - [`read`]: `studio.read` (0007 rules 8 and 12).
//! - [`write`]: `studio.set_properties` (0007 rules 9–11).
//! - [`playtest`]: `studio.run_tests`, a fixture place's unit tests in a playtest (decision 0013).
//! - [`scripts`]: script readback for script sync (0009 rule 7).
//! - [`luau`]: the write template and its parameters, the only route from input to Luau (0007
//!   rule 10).

#![warn(missing_docs)]
#![forbid(unsafe_code)]

// Decision 0003: on Windows, only the MSVC toolchain is supported.
#[cfg(all(windows, not(target_env = "msvc")))]
compile_error!("BetterStudio needs an MSVC Rust toolchain on Windows; see docs/setup.md");

pub mod connection;
pub mod contract;
pub mod diff;
pub mod errors;
pub mod luau;
pub mod playtest;
pub mod probe;
pub mod read;
mod recover;
pub mod revisions;
pub mod scripts;
#[cfg(feature = "test-support")]
#[doc(hidden)]
pub mod test_support;
pub mod tools;
pub mod write;

use std::collections::HashSet;
use std::sync::{Mutex, MutexGuard};

pub use connection::{CallError, Connection, ConnectionConfig, ShutdownReport, ToolReply};
pub use playtest::{RunTestsOutput, RunTestsRequest, TestsRun};
pub use probe::ProbeReport;
pub use read::{ReadOutput, ReadRequest};
pub use revisions::Revisions;
pub use scripts::ScriptSource;
pub use tools::StudioTool;
pub use write::{SetPropertiesOutput, SetPropertiesRequest, WriteOutcome};

/// The Studio adapter: one per daemon (0007 rule 1). It owns the connection to Studio's MCP
/// server and every baseline and revision, in memory.
pub struct StudioAdapter {
    connection: Connection,
    revisions: Mutex<Revisions>,
    /// The Studios this adapter is running tests in now (decision 0013 rule 4).
    playtests: Mutex<HashSet<String>>,
    /// Test-only: skip the value comparison before sending a write, so the template's own
    /// check (0007 rule 10 step 2) is the one that finds a conflict. See `test_support`.
    #[cfg(feature = "test-support")]
    skip_value_precheck: std::sync::atomic::AtomicBool,
}

impl StudioAdapter {
    /// An adapter with this connection configuration. Starts nothing.
    pub fn new(config: ConnectionConfig) -> Self {
        Self {
            connection: Connection::new(config),
            revisions: Mutex::new(Revisions::new()),
            playtests: Mutex::new(HashSet::new()),
            #[cfg(feature = "test-support")]
            skip_value_precheck: std::sync::atomic::AtomicBool::new(false),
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

    /// The Studios this adapter is running tests in now. Never held across an `.await`.
    pub(crate) fn playtests(&self) -> MutexGuard<'_, HashSet<String>> {
        self.playtests.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Whether a write skips its value comparison before sending: only ever with the
    /// `test-support` feature, when a test asked for it; always `false` in the daemon.
    pub(crate) fn skips_value_precheck(&self) -> bool {
        #[cfg(feature = "test-support")]
        {
            self.skip_value_precheck
                .load(std::sync::atomic::Ordering::SeqCst)
        }
        #[cfg(not(feature = "test-support"))]
        {
            false
        }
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
