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
//! - [`agent`]: what each agent was last told, its own baseline (0014 rules 6–8).
//! - [`read`]: `studio.read` (0007 rules 8 and 12), and `still_at`, the look `evidence.inspect`
//!   takes (decision 0012 rule 11).
//! - [`write`]: `studio.set_properties` (0007 rules 9–11).
//! - [`playtest`]: `studio.run_tests`, a fixture place's unit tests in a playtest (decision 0013).
//! - [`capture`]: `studio.capture`, a picture of the 3D view and where it was taken from.
//! - [`rig`]: `rig.inspect`, what can make an instance a rig, read for the toolkit to judge.
//! - [`scripts`]: script readback for script sync (0009 rule 7).
//! - [`luau`]: the write template and its parameters, the only route from input to Luau (0007
//!   rule 10).

#![warn(missing_docs)]
#![forbid(unsafe_code)]

// Decision 0003: on Windows, only the MSVC toolchain is supported.
#[cfg(all(windows, not(target_env = "msvc")))]
compile_error!("BetterStudio needs an MSVC Rust toolchain on Windows; see docs/setup.md");

pub mod agent;
pub mod capture;
pub mod connection;
pub mod contract;
pub mod diff;
pub mod errors;
pub mod import;
pub mod luau;
pub mod playtest;
pub mod probe;
pub mod read;
mod recover;
pub mod revisions;
pub mod rig;
pub mod scripts;
#[cfg(feature = "test-support")]
#[doc(hidden)]
pub mod test_support;
pub mod tools;
pub mod write;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use betterstudio_protocol::OperationError;
use tokio::sync::watch;

pub use agent::{AgentRevisions, Arrival};
pub use capture::{CameraView, CaptureRequest, Captured};
pub use connection::{CallError, Connection, ConnectionConfig, ShutdownReport, ToolReply};
pub use playtest::{RunTestsOutput, RunTestsRequest, TestsRun};
pub use probe::ProbeReport;
pub use read::{ReadOutput, ReadRequest, StillAt};
pub use revisions::Revisions;
pub use scripts::ScriptSource;
pub use tools::StudioTool;
pub use write::{ReadbackCheck, SetPropertiesOutput, SetPropertiesRequest, WriteOutcome};

/// The Studio adapter: one per daemon (0007 rule 1). It owns the connection to Studio's MCP
/// server and every baseline and revision, in memory.
pub struct StudioAdapter {
    connection: Connection,
    revisions: Mutex<Revisions>,
    /// The Studios this adapter is running tests in now (decision 0013 rule 4).
    playtests: watch::Sender<BTreeSet<String>>,
    /// The Studios whose playtest it couldn't confirm it stopped, and since when, until one is seen
    /// in Edit again.
    left_running: Mutex<BTreeMap<String, Instant>>,
    /// When the daemon was asked to stop: a test run then ends its tests and stops its playtest, and
    /// a script read gets [`TIME_AFTER_STOP`] more.
    winding_down: watch::Sender<Option<Instant>>,
    /// The imports whose add call was cut off and that no read has settled yet.
    imports: Mutex<Vec<import::InDoubtImport>>,
    /// Test-only: skip the value comparison before sending a write, so the template's own
    /// check (0007 rule 10 step 2) is the one that finds a conflict. See `test_support`.
    #[cfg(feature = "test-support")]
    skip_value_precheck: std::sync::atomic::AtomicBool,
}

/// How long a read or an edit may still wait for Studio once the daemon has been asked to stop. The
/// daemon gives its requests 10 s then (decision 0006 rule 5), so its caller still gets an answer.
pub(crate) const TIME_AFTER_STOP: Duration = Duration::from_secs(8);

/// How long the checks before an edit may still take then. An edit that hasn't passed them by that
/// time isn't sent; for one that has, Studio has the rest of [`TIME_AFTER_STOP`] to answer.
pub(crate) const SEND_AFTER_STOP: Duration = Duration::from_secs(5);

impl StudioAdapter {
    /// An adapter with this connection configuration. Starts nothing.
    pub fn new(config: ConnectionConfig) -> Self {
        Self {
            connection: Connection::new(config),
            revisions: Mutex::new(Revisions::new()),
            playtests: watch::Sender::new(BTreeSet::new()),
            left_running: Mutex::default(),
            winding_down: watch::Sender::new(None),
            imports: Mutex::default(),
            #[cfg(feature = "test-support")]
            skip_value_precheck: std::sync::atomic::AtomicBool::new(false),
        }
    }

    /// An adapter launching the server as 0007 rule 2 says for this machine: this OS's command,
    /// or `BETTERSTUDIO_STUDIO_MCP`.
    pub fn from_env() -> Self {
        Self::new(ConnectionConfig::new(connection::launch::plan_from_env()))
    }

    /// The process IDs of Studio's MCP servers that BetterStudio no longer uses and that should have
    /// exited by now, but haven't ([`Connection::slow_to_exit`]).
    pub fn servers_slow_to_exit(&self) -> Vec<u32> {
        self.connection.slow_to_exit()
    }

    /// `work`, unless `cut_short` is done first ([`Connection::unless`]). Work with this adapter is
    /// cut short only so: the answer then still names every server that may be running.
    pub fn unless<T>(
        &self,
        cut_short: impl Future<Output = T>,
        work: impl Future<Output = T>,
    ) -> impl Future<Output = T> {
        self.connection.unless(cut_short, work)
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

    /// Notes that a test run is going in `studio_id`; `false` if one already is.
    pub(crate) fn hold_playtest(&self, studio_id: &str) -> bool {
        self.playtests
            .send_if_modified(|held| held.insert(studio_id.to_string()))
    }

    /// Notes that the test run in `studio_id` is over.
    pub(crate) fn release_playtest(&self, studio_id: &str) {
        self.playtests
            .send_if_modified(|held| held.remove(studio_id));
    }

    fn left_running(&self) -> MutexGuard<'_, BTreeMap<String, Instant>> {
        self.left_running.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Notes that BetterStudio's playtest in `studio_id` may still be going.
    pub(crate) fn note_left_running(&self, studio_id: &str) {
        let since = Instant::now();
        self.left_running().insert(studio_id.to_string(), since);
    }

    /// Notes that a list `asked` for then had `studio_id` in Edit mode, so nothing of BetterStudio's
    /// plays there. An older one says nothing: a start Studio hasn't finished shows Edit too.
    pub(crate) fn forget_left_running(&self, studio_id: &str, asked: Instant) {
        self.left_running()
            .retain(|left, since| left != studio_id || *since > asked);
    }

    /// Whether the playtest in `studio_id` may be one BetterStudio left running.
    pub(crate) fn was_left_running(&self, studio_id: &str) -> bool {
        self.left_running().contains_key(studio_id)
    }

    /// Whether a playtest BetterStudio started may be going, in any Studio: what a stopping daemon
    /// tells a person.
    pub fn may_have_left_a_playtest(&self) -> bool {
        !self.left_running().is_empty() || !self.playtests.borrow().is_empty()
    }

    /// What to call when the daemon is asked to stop: a test run that is going then ends its tests
    /// and stops its playtest, and no new one starts.
    pub fn wind_down_handle(&self) -> impl Fn() + Send + Sync + 'static {
        let winding_down = self.winding_down.clone();
        move || {
            // The first call counts: `shutdown` calls it again.
            winding_down.send_if_modified(|since| {
                let first = since.is_none();
                since.get_or_insert_with(Instant::now);
                first
            });
        }
    }

    pub(crate) fn is_winding_down(&self) -> bool {
        self.winding_down.borrow().is_some()
    }

    /// Returns once the daemon is stopping.
    pub(crate) async fn winding_down(&self) {
        // An error would mean the sender is gone, but this adapter owns it.
        let _ = self
            .winding_down
            .subscribe()
            .wait_for(Option::is_some)
            .await;
    }

    /// Returns once the daemon has been stopping for `long`.
    pub(crate) async fn stopping_for(&self, long: Duration) {
        let mut stopping = self.winding_down.subscribe();
        // An error would mean the sender is gone, but this adapter owns it.
        let since = stopping.wait_for(Option::is_some).await.map(|since| *since);
        if let Ok(Some(since)) = since {
            tokio::time::sleep_until((since + long).into()).await;
        }
    }

    /// `read`, which changes nothing in Studio, ended once the daemon has been stopping for
    /// [`TIME_AFTER_STOP`]: `capability_unavailable`, `daemon_stopping`.
    pub fn read_before_the_daemon_stops<T>(
        &self,
        studio_id: Option<&str>,
        read: impl Future<Output = Result<T, OperationError>>,
    ) -> impl Future<Output = Result<T, OperationError>> {
        self.unless(
            async move {
                self.stopping_for(TIME_AFTER_STOP).await;
                Err(errors::read_cut_short(studio_id))
            },
            read,
        )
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

    /// Stops the server, if one is running, and confirms it exited (0003 rule 4). A test run that
    /// is still going stops its playtest first, in the time it keeps for that (decision 0013 rule
    /// 4): afterwards nothing can.
    pub async fn shutdown(&self) -> ShutdownReport {
        self.wind_down_handle()();
        let mut playtests = self.playtests.subscribe();
        let budget = self.connection.config().playtest_stop_budget;
        let _ = tokio::time::timeout(budget, playtests.wait_for(BTreeSet::is_empty)).await;
        self.connection.shutdown().await
    }
}
