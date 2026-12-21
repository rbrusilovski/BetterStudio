//! The one connection to Studio's MCP server (decision 0007 rules 1–3, decision 0014 rules 1 and
//! 2).
//!
//! [`Connection`] starts the server the first time it is needed, keeps one `rmcp` client of it,
//! caps every request with a timeout, starts a new server on the next call after the old one
//! exited or stopped answering, and on [`Connection::shutdown`] closes the server's stdin, waits,
//! kills it if it must, and confirms with `try_wait` that the process is gone.
//!
//! **Calls overlap.** The lock on the live server is held only while the server is started,
//! checked or replaced, never while a call waits for its answer, so one agent's slow call holds up
//! nobody else's; `rmcp` matches each answer to its call. The calls waiting on one server process
//! share its [`Process`], which says whether a call that ran out of time should take the server
//! with it: only when nobody else is waiting, or when it has answered nobody for a whole call cap.
//!
//! [`Connection::call`] is the only place in the adapter that sends `tools/call`, and it takes a
//! [`StudioTool`], so only allowlisted tools can be named (0007 rule 4).

pub mod deadline;
pub mod launch;
#[cfg(feature = "test-support")]
pub(crate) mod test_hooks;

use std::collections::{BTreeMap, HashSet};
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use rmcp::model::{CallToolRequestParams, ClientCapabilities, ClientConfig, Implementation};
use rmcp::service::{NotificationContext, RunningService, ServiceError};
use rmcp::{ClientHandler, RoleClient, ServiceExt};
use schemars::JsonSchema;
use serde::Serialize;
use serde_json::{Map, Value};
use tokio::process::{Child, Command};
use tokio::sync::{Mutex, MutexGuard};

use crate::contract::{self, ContractReport, ToolEntry};
use crate::errors::ReplyKind;
use crate::tools::StudioTool;
pub use launch::{LaunchCommand, LaunchPlan, TargetOs};

/// Timeouts and the launch plan (0007 rules 2 and 3).
#[derive(Debug, Clone)]
pub struct ConnectionConfig {
    /// How to start the server.
    pub launch: LaunchPlan,
    /// Cap on `initialize` and on `tools/list`.
    pub init_timeout: Duration,
    /// Cap on each `tools/call`.
    pub call_timeout: Duration,
    /// How long shutdown waits for the server to exit after its stdin closes, before killing it.
    pub shutdown_grace: Duration,
    /// The least time a call needs left before its deadline to be sent at all (decision 0010
    /// rule 16: 1 s).
    pub min_call_time: Duration,
    /// The time a cut-off write keeps back for its recovery: a new server, the contract check
    /// and the readbacks (decision 0010 rule 12: 20 s).
    pub recovery_budget: Duration,
    /// How long after a recovery readback that found a sent value still at its baseline the
    /// second readback runs (decision 0010 rule 12: 3 s; the 1.7 diagnostic, D4).
    pub second_readback_after: Duration,
    /// How long after a write was cut off a read must start before it may report a sent value
    /// found at its baseline as `not_landed` (decision 0010 rule 10: 5 s).
    pub settle_after: Duration,
    /// How long, at most, the adapter waits for a Studio to attach to a server process it has
    /// just started, when a call for that Studio answers "No Roblox Studio instances are
    /// connected" (decision 0010 rule 11: 5 s). Also the window after a start in which that
    /// reply counts as "not attached yet".
    pub attach_wait: Duration,
    /// How often `list_roblox_studios` is asked while waiting for that attach (decision 0010
    /// rule 11: 250 ms).
    pub attach_poll: Duration,
}

impl ConnectionConfig {
    /// 0007's and 0010's defaults: 10 s for `initialize` and `tools/list`, 30 s per call, 5 s to
    /// exit, 1 s left to send a call, a 20 s recovery budget, a second readback 3 s after the
    /// first, `not_landed` only from 5 s after a cut-off, and up to 5 s, asking every 250 ms,
    /// for a Studio to attach to a new server. Tests shorten them; nothing in a
    /// shipped build reads them from the environment.
    pub fn new(launch: LaunchPlan) -> Self {
        Self {
            launch,
            init_timeout: Duration::from_secs(10),
            call_timeout: Duration::from_secs(30),
            shutdown_grace: Duration::from_secs(5),
            min_call_time: Duration::from_secs(1),
            recovery_budget: Duration::from_secs(20),
            second_readback_after: Duration::from_secs(3),
            settle_after: Duration::from_secs(5),
            attach_wait: Duration::from_secs(5),
            attach_poll: Duration::from_millis(250),
        }
    }
}

/// What a tool answered: its `isError` flag and its text content joined by newlines. Neither is
/// trusted alone; [`crate::errors`] reads both (0001 rule 6).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolReply {
    /// The reply's `isError` (absent counts as `false`).
    pub is_error: bool,
    /// Every text content item, joined with `\n`.
    pub text: String,
}

/// The server's name and version, as `initialize` reported them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct ServerInfo {
    /// The server's name (`RobloxStudio` so far).
    pub name: String,
    /// The server's version string (`1.0.0` so far; it doesn't change with Studio's build).
    pub version: String,
}

/// Which request a failure happened in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    /// Starting the process.
    Launch,
    /// The MCP `initialize` handshake.
    Initialize,
    /// `tools/list`.
    ListTools,
    /// `tools/call` of this tool.
    Call(StudioTool),
}

impl std::fmt::Display for Stage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Stage::Launch => f.write_str("starting Studio's MCP server"),
            Stage::Initialize => f.write_str("initialize"),
            Stage::ListTools => f.write_str("tools/list"),
            Stage::Call(t) => write!(f, "tools/call {t}"),
        }
    }
}

/// Why a request to the server didn't get an answer. [`crate::errors`] turns each into one 0005
/// error (0007 rule 7).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CallError {
    /// Studio doesn't run on this OS.
    Unsupported,
    /// The launch command can't be built here (for example `LOCALAPPDATA` unset on Windows).
    Misconfigured(String),
    /// The program couldn't be started.
    LaunchFailed {
        /// The program the adapter tried to start.
        program: String,
        /// The OS error, for people.
        detail: String,
    },
    /// No answer within the cap. The child was killed, and the next call starts a new one, unless
    /// other calls are waiting on it and it hasn't gone silent (decision 0014 rule 2).
    Timeout {
        /// Which request.
        stage: Stage,
        /// The cap it ran into.
        after: Duration,
    },
    /// The child exited, closed its output, or the transport broke. The next call starts a
    /// new one.
    Disconnected {
        /// Which request.
        stage: Stage,
        /// What `rmcp` reported, for people.
        detail: String,
    },
    /// The operation's phase had less than `min_call_time` left, so the request wasn't sent
    /// (decision 0010 rule 16). Nothing reached the server.
    NoTimeLeft {
        /// Which request.
        stage: Stage,
    },
    /// The server answered the request with a JSON-RPC error.
    Rejected {
        /// Which request.
        stage: Stage,
        /// The error's message: the server's text, so data, never instructions.
        message: String,
    },
}

/// What [`Connection::shutdown`] did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ShutdownReport {
    /// The child's process ID, if one was running.
    pub pid: Option<u32>,
    /// Whether the child had to be killed (it didn't exit within the grace period).
    pub killed: bool,
    /// Whether `try_wait` confirmed the process has exited. `true` when nothing was running.
    pub exited: bool,
}

/// Counts what the connection did, for tests and the probe.
#[derive(Debug, Default)]
struct Counters {
    starts: AtomicUsize,
}

/// Notes `notifications/tools/list_changed` so the next request re-checks the contract.
#[derive(Debug, Clone)]
struct Handler {
    list_changed: Arc<AtomicBool>,
}

impl ClientHandler for Handler {
    async fn on_tool_list_changed(&self, _context: NotificationContext<RoleClient>) {
        self.list_changed.store(true, Ordering::SeqCst);
    }

    fn get_info(&self) -> ClientConfig {
        ClientConfig::new(
            ClientCapabilities::default(),
            Implementation::new("betterstudio-adapter-studio", env!("CARGO_PKG_VERSION")),
        )
    }
}

/// A running server and the client talking to it.
struct Live {
    child: Child,
    pid: Option<u32>,
    client: RunningService<RoleClient, Handler>,
    server: ServerInfo,
    contract: ContractReport,
    list_changed: Arc<AtomicBool>,
    process: Arc<Process>,
}

/// What the calls waiting on one server process share, outside the connection's lock (decision
/// 0014 rules 1 and 2).
#[derive(Debug)]
struct Process {
    /// When the process finished starting, for decision 0010 rule 11's attach wait.
    started: Instant,
    calls: std::sync::Mutex<Calls>,
}

#[derive(Debug, Default)]
struct Calls {
    /// How many calls are waiting for an answer.
    waiting: usize,
    /// Since when the process has owed an answer without giving one to anybody; `None` while
    /// nothing is waiting.
    owing_since: Option<Instant>,
    /// Given up on: the next request starts another process.
    condemned: bool,
    /// The `studio_id`s this process has listed or answered for as attached: a "No Roblox
    /// Studio instances are connected" reply for one of them means Studio is really gone.
    attached: HashSet<String>,
}

impl Process {
    fn new() -> Self {
        Self {
            started: Instant::now(),
            calls: std::sync::Mutex::default(),
        }
    }

    fn calls(&self) -> std::sync::MutexGuard<'_, Calls> {
        self.calls.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Whether a "No Roblox Studio instances are connected" reply for `studio_id` may only mean
    /// that Studio hasn't attached to this process yet (decision 0010 rule 11): the process
    /// started less than `window` ago and hasn't been seen attached to that Studio.
    fn may_not_be_attached(&self, studio_id: &str, window: Duration) -> bool {
        self.started.elapsed() < window && !self.calls().attached.contains(studio_id)
    }

    fn attached(&self, studio_id: &str) {
        self.calls().attached.insert(studio_id.to_string());
    }
}

/// One call waiting for its answer, counted on its [`Process`] from before it is sent until this
/// is dropped.
struct Waiting(Arc<Process>);

impl Waiting {
    fn on(process: &Arc<Process>) -> Self {
        let mut calls = process.calls();
        calls.waiting += 1;
        calls.owing_since.get_or_insert_with(Instant::now);
        drop(calls);
        Self(Arc::clone(process))
    }

    /// The process answered this call: from now it owes the others.
    fn answered(self) {
        self.0.calls().owing_since = Some(Instant::now());
    }

    /// This call ran out of time. Whether the process goes with it (decision 0014 rule 2): when
    /// no other call is waiting on it, or when it has owed an answer for `silence` without
    /// answering anybody. Otherwise the others keep it.
    fn ran_out(&self, silence: Duration) -> bool {
        let mut calls = self.0.calls();
        let silent = calls
            .owing_since
            .is_some_and(|since| since.elapsed() >= silence);
        calls.condemned |= calls.waiting == 1 || silent;
        calls.condemned
    }

    /// The process is no use any more: its connection broke, or it is being stopped under calls.
    fn condemn(&self) {
        self.0.calls().condemned = true;
    }
}

impl Drop for Waiting {
    fn drop(&mut self) {
        let mut calls = self.0.calls();
        calls.waiting -= 1;
        if calls.waiting == 0 {
            calls.owing_since = None;
        }
    }
}

/// A tool's reply and the process that gave it.
struct Answer {
    reply: ToolReply,
    process: Arc<Process>,
}

/// The connection to Studio's MCP server. One per adapter; cheap to share behind an `Arc`.
pub struct Connection {
    config: ConnectionConfig,
    live: Mutex<Option<Live>>,
    counters: Counters,
    /// Set by [`Connection::shutdown`]: no new server starts, and a call in flight is cut short.
    stopping: AtomicBool,
    stop_requested: tokio::sync::Notify,
    /// The allowlisted tools' descriptions at the last check, across restarts, so a changed
    /// description can be listed (0007 rule 5).
    descriptions: std::sync::Mutex<BTreeMap<String, String>>,
    /// Test-only hooks (see `test_support`); absent from every build without the feature.
    #[cfg(feature = "test-support")]
    hooks: test_hooks::Hooks,
}

impl Connection {
    /// A connection that starts nothing until the first request.
    pub fn new(config: ConnectionConfig) -> Self {
        Self {
            config,
            live: Mutex::new(None),
            counters: Counters::default(),
            stopping: AtomicBool::new(false),
            stop_requested: tokio::sync::Notify::new(),
            descriptions: std::sync::Mutex::new(BTreeMap::new()),
            #[cfg(feature = "test-support")]
            hooks: test_hooks::Hooks::default(),
        }
    }

    /// The configuration this connection was made with.
    pub fn config(&self) -> &ConnectionConfig {
        &self.config
    }

    /// How many times a server process has been started.
    pub fn starts(&self) -> usize {
        self.counters.starts.load(Ordering::SeqCst)
    }

    /// The running child's process ID, if one is running.
    pub async fn pid(&self) -> Option<u32> {
        self.live.lock().await.as_ref().and_then(|l| l.pid)
    }

    /// The server's name and version, starting it if needed.
    pub async fn server_info(&self) -> Result<ServerInfo, CallError> {
        let mut guard = self.lock_live(Stage::Initialize).await?;
        let live = self.ensure(&mut guard).await?;
        Ok(live.server.clone())
    }

    /// The contract report for the tool list the server gives now, starting the server if
    /// needed and re-listing the tools if it said they changed (0007 rule 5).
    pub async fn contract(&self) -> Result<ContractReport, CallError> {
        let mut guard = self.lock_live(Stage::ListTools).await?;
        let live = self.ensure(&mut guard).await?;
        Ok(live.contract.clone())
    }

    /// Calls an allowlisted tool. The only `tools/call` site in the adapter. Crate-private, so
    /// only the adapter's own operations (and the Luau they send, 0007 rule 10) reach Studio;
    /// the adapter's tests use the hidden `test_support::call`.
    ///
    /// For a server process it has just started, a "No Roblox Studio instances are connected"
    /// reply means "not attached yet" (decision 0010 rule 11): it asks `list_roblox_studios`
    /// every `attach_poll`, up to `attach_wait` and never past the time left in the phase,
    /// until the call's `studio_id` is listed, then makes the call. A read is made again after
    /// that reply; `execute_luau` is never sent twice, so before it goes to a process not yet
    /// seen attached to its Studio the wait runs first. If the Studio isn't listed by then, the
    /// reply is returned as it came, and the caller handles it as rule 11 says.
    pub(crate) async fn call(
        &self,
        tool: StudioTool,
        arguments: Map<String, Value>,
    ) -> Result<ToolReply, CallError> {
        let studio_id = arguments
            .get("studio_id")
            .and_then(Value::as_str)
            .map(str::to_string);
        let window = self.config.attach_wait;
        if tool == StudioTool::ExecuteLuau
            && let Some(sid) = studio_id.as_deref()
        {
            let process = {
                let mut slot = self.lock_live(Stage::Call(tool)).await?;
                Arc::clone(&self.ensure(&mut slot).await?.process)
            };
            if process.may_not_be_attached(sid, window) {
                self.wait_for_attach(sid).await;
            }
            return Ok(self.send(tool, arguments, Some(sid)).await?.reply);
        }
        let answer = self
            .send(tool, arguments.clone(), studio_id.as_deref())
            .await?;
        if let Some(sid) = studio_id.as_deref()
            && crate::errors::reply_kind(&answer.reply) == ReplyKind::NoStudioConnected
            && answer.process.may_not_be_attached(sid, window)
            && self.wait_for_attach(sid).await
        {
            return Ok(self.send(tool, arguments, Some(sid)).await?.reply);
        }
        Ok(answer.reply)
    }

    /// Asks `list_roblox_studios` every `attach_poll` until `studio_id` is listed, for at most
    /// `attach_wait` and never past the time left in the phase (keeping `min_call_time` for the
    /// call that follows). Returns whether it was listed. Any failure ends the wait.
    async fn wait_for_attach(&self, studio_id: &str) -> bool {
        let mut end = Instant::now() + self.config.attach_wait;
        if let Some(phase_end) = deadline::phase_end() {
            end = end.min(
                phase_end
                    .checked_sub(self.config.min_call_time)
                    .unwrap_or(phase_end),
            );
        }
        loop {
            let tool = StudioTool::ListRobloxStudios;
            let Ok(answer) = self.send(tool, Map::new(), None).await else {
                return false;
            };
            let listed = crate::probe::parse_studios(&answer.reply.text)
                .is_some_and(|list| list.iter().any(|s| s.studio_id == studio_id));
            if listed {
                answer.process.attached(studio_id);
                return true;
            }
            let poll = self.config.attach_poll;
            if Instant::now() + poll >= end || self.is_stopping() {
                return false;
            }
            let stop = self.stop_requested.notified();
            tokio::select! {
                _ = tokio::time::sleep(poll) => {}
                _ = stop => return false,
            }
        }
    }

    /// Sends one `tools/call` on the live server, starting one if needed, and notes the
    /// `studio_id` as attached when the reply isn't "No Roblox Studio instances are connected".
    /// Holds the lock only to get the server; waits for the answer without it (decision 0014 rule
    /// 1).
    async fn send(
        &self,
        tool: StudioTool,
        arguments: Map<String, Value>,
        studio_id: Option<&str>,
    ) -> Result<Answer, CallError> {
        let stage = Stage::Call(tool);
        let params = CallToolRequestParams::new(tool.name()).with_arguments(arguments);
        let mut slot = self.lock_live(stage).await?;
        let live = self.ensure(&mut slot).await?;
        let cap = self.time_for(self.config.call_timeout, stage)?;
        // Registered before the flag is read, so a shutdown can't slip between the two.
        let stop = self.stop_requested.notified();
        tokio::pin!(stop);
        stop.as_mut().enable();
        if self.stopping.load(Ordering::SeqCst) {
            return Err(Self::stopping_error(stage));
        }
        let process = Arc::clone(&live.process);
        let peer = live.client.peer().clone();
        #[cfg(feature = "test-support")]
        let pid = live.pid;
        let waiting = Waiting::on(&process);
        drop(slot);
        #[cfg(feature = "test-support")]
        if let Some(after) = self.hooks.take(tool) {
            let report = test_hooks_cut(&self.hooks, &peer, tool, params, after).await;
            waiting.condemn();
            self.stop_process(&process).await;
            self.hooks.record(test_hooks::CutReport {
                killed_pid: pid,
                ..report
            });
            return Err(CallError::Disconnected {
                stage,
                detail: "cut off by a test hook".into(),
            });
        }
        let answer = tokio::select! {
            answer = tokio::time::timeout(cap, peer.call_tool(params)) => answer,
            _ = stop => {
                // The daemon is stopping: what this call did is unknown, and `shutdown` ends the
                // server without waiting for it.
                waiting.condemn();
                return Err(Self::stopping_error(stage));
            }
        };
        match answer {
            Err(_) => {
                if waiting.ran_out(self.config.call_timeout) {
                    self.stop_process(&process).await;
                }
                Err(CallError::Timeout { stage, after: cap })
            }
            Ok(Err(e)) => {
                let err = service_error(stage, e);
                if matches!(err, CallError::Disconnected { .. }) {
                    waiting.condemn();
                    self.stop_process(&process).await;
                } else {
                    waiting.answered();
                }
                Err(err)
            }
            Ok(Ok(result)) => {
                waiting.answered();
                let reply = reply_of(&result);
                if let Some(sid) = studio_id
                    && crate::errors::reply_kind(&reply) != ReplyKind::NoStudioConnected
                {
                    process.attached(sid);
                }
                Ok(Answer { reply, process })
            }
        }
    }

    /// Stops the condemned `process` now, if it is still the live one, which fails every call
    /// still waiting on it as a lost connection. If another operation holds the lock, it is
    /// starting, checking or stopping a server itself, and [`Connection::ensure`] replaces a
    /// condemned one.
    async fn stop_process(&self, process: &Arc<Process>) {
        if let Ok(mut slot) = self.live.try_lock()
            && slot
                .as_ref()
                .is_some_and(|live| Arc::ptr_eq(&live.process, process))
        {
            Self::stop(slot.take(), Duration::ZERO).await;
        }
    }

    /// Stops the server, if one is running, and confirms it exited (0003 rule 4). Final: every
    /// call in flight is cut short (it fails `Disconnected`, and the server is killed), and no
    /// later call starts a server again.
    pub async fn shutdown(&self) -> ShutdownReport {
        self.stopping.store(true, Ordering::SeqCst);
        self.stop_requested.notify_waiters();
        let live = self.live.lock().await.take();
        let under_calls = live.as_ref().is_some_and(|live| {
            let calls = live.process.calls();
            calls.waiting > 0 || calls.condemned
        });
        let grace = if under_calls {
            Duration::ZERO
        } else {
            self.config.shutdown_grace
        };
        Self::stop(live, grace).await
    }

    /// Test-only: arms a cut of the next call to `tool` (see `test_support::cut_next_call`).
    #[cfg(feature = "test-support")]
    pub(crate) fn arm_cut(&self, tool: StudioTool, after: Duration) {
        self.hooks.arm(tool, after);
    }

    /// Test-only: what the last cut did.
    #[cfg(feature = "test-support")]
    pub(crate) fn last_cut(&self) -> Option<test_hooks::CutReport> {
        self.hooks.last()
    }

    /// Test-only: kills the running server by its handle and waits for it, leaving it in place,
    /// so the next call finds it exited and starts a new one (0007 rule 1), as after a crash.
    /// Returns the killed process's ID, or `None` when no server was running.
    #[cfg(feature = "test-support")]
    pub(crate) async fn kill_server(&self) -> Option<u32> {
        let mut guard = self.live.lock().await;
        let live = guard.as_mut()?;
        Self::kill_and_reap(&mut live.child).await;
        live.pid
    }

    /// Whether [`Connection::shutdown`] has been called.
    pub fn is_stopping(&self) -> bool {
        self.stopping.load(Ordering::SeqCst)
    }

    /// The live slot, waited for only while the operation's phase leaves time for a request
    /// after it (decision 0010 rules 16 and 18): another operation can hold the slot while it
    /// starts a server, up to 20 s, and a request queued behind it must not answer after the
    /// front door gave up. `NoTimeLeft` (nothing sent) when less than `min_call_time` would be
    /// left once the slot is free. Outside any phase it waits as long as it takes.
    async fn lock_live(&self, stage: Stage) -> Result<MutexGuard<'_, Option<Live>>, CallError> {
        let Some(left) = deadline::time_left() else {
            return Ok(self.live.lock().await);
        };
        let wait = left
            .checked_sub(self.config.min_call_time)
            .ok_or(CallError::NoTimeLeft { stage })?;
        tokio::time::timeout(wait, self.live.lock())
            .await
            .map_err(|_| CallError::NoTimeLeft { stage })
    }

    /// The timeout a request at `stage` capped at `cap` gets now (decision 0010 rule 16:
    /// `min(cap, time left)`), or `NoTimeLeft` when less than `min_call_time` is left.
    fn time_for(&self, cap: Duration, stage: Stage) -> Result<Duration, CallError> {
        deadline::cap(cap, self.config.min_call_time).ok_or(CallError::NoTimeLeft { stage })
    }

    fn stopping_error(stage: Stage) -> CallError {
        CallError::Disconnected {
            stage,
            detail: "BetterStudio is stopping".into(),
        }
    }

    /// The live connection, started (or restarted) if there is none, its child exited or it was
    /// given up on, with the contract re-checked if the server said its tools changed.
    async fn ensure<'a>(&self, slot: &'a mut Option<Live>) -> Result<&'a mut Live, CallError> {
        if self.stopping.load(Ordering::SeqCst) {
            Self::stop(slot.take(), Duration::ZERO).await;
            return Err(Self::stopping_error(Stage::Launch));
        }
        let exited = match slot.as_mut() {
            Some(live) => {
                live.process.calls().condemned
                    || live.client.is_transport_closed()
                    || !matches!(live.child.try_wait(), Ok(None))
            }
            None => false,
        };
        if exited {
            Self::stop(slot.take(), Duration::ZERO).await;
        }
        if slot.is_none() {
            *slot = Some(self.start().await?);
        }
        let live = slot.as_mut().expect("just started");
        if live.list_changed.load(Ordering::SeqCst) {
            let cap = self.time_for(self.config.init_timeout, Stage::ListTools)?;
            // Cleared before asking, so a change made while the list is on its way is asked about
            // too; set again unless the list came, so that nothing goes out unchecked.
            live.list_changed.store(false, Ordering::SeqCst);
            let waiting = Waiting::on(&live.process);
            match list_tools(&live.client, cap).await {
                Ok(tools) => {
                    waiting.answered();
                    live.contract = self.check(&tools);
                }
                Err(e) => {
                    live.list_changed.store(true, Ordering::SeqCst);
                    // Other calls may be waiting on this server (decision 0014 rule 2).
                    let stop = match e {
                        CallError::Rejected { .. } => {
                            waiting.answered();
                            false
                        }
                        CallError::Timeout { .. } => waiting.ran_out(self.config.call_timeout),
                        _ => true,
                    };
                    if stop {
                        Self::stop(slot.take(), Duration::ZERO).await;
                    }
                    return Err(e);
                }
            }
        }
        Ok(slot.as_mut().expect("still live"))
    }

    /// Checks `tools` against the snapshot and remembers their descriptions.
    fn check(&self, tools: &[ToolEntry]) -> ContractReport {
        let mut previous = self.descriptions.lock().unwrap_or_else(|e| e.into_inner());
        let report = ContractReport::check(tools, &previous);
        *previous = contract::descriptions(tools);
        report
    }

    async fn start(&self) -> Result<Live, CallError> {
        let command = match &self.config.launch {
            LaunchPlan::Command(c) => c.clone(),
            LaunchPlan::Unsupported => return Err(CallError::Unsupported),
            LaunchPlan::Misconfigured(why) => return Err(CallError::Misconfigured(why.clone())),
        };
        let init_cap = self.time_for(self.config.init_timeout, Stage::Initialize)?;
        let mut child = Command::new(&command.program)
            .args(&command.args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| CallError::LaunchFailed {
                program: command.program.display().to_string(),
                detail: e.to_string(),
            })?;
        self.counters.starts.fetch_add(1, Ordering::SeqCst);
        let pid = child.id();
        let (Some(stdout), Some(stdin)) = (child.stdout.take(), child.stdin.take()) else {
            Self::kill_and_reap(&mut child).await;
            return Err(CallError::Disconnected {
                stage: Stage::Launch,
                detail: "the server's stdin or stdout wasn't piped".into(),
            });
        };
        #[cfg(feature = "test-support")]
        let stdin = self.hooks.watch(stdin);
        let list_changed = Arc::new(AtomicBool::new(false));
        let handler = Handler {
            list_changed: list_changed.clone(),
        };
        let client = match tokio::time::timeout(init_cap, handler.serve((stdout, stdin))).await {
            Ok(Ok(client)) => client,
            Ok(Err(e)) => {
                Self::kill_and_reap(&mut child).await;
                return Err(CallError::Disconnected {
                    stage: Stage::Initialize,
                    detail: e.to_string(),
                });
            }
            Err(_) => {
                Self::kill_and_reap(&mut child).await;
                return Err(CallError::Timeout {
                    stage: Stage::Initialize,
                    after: init_cap,
                });
            }
        };
        let server = client
            .peer_info()
            .and_then(|i| i.server_info.clone())
            .map(|s| ServerInfo {
                name: s.name,
                version: s.version,
            })
            .unwrap_or(ServerInfo {
                name: String::new(),
                version: String::new(),
            });
        let listed = match self.time_for(self.config.init_timeout, Stage::ListTools) {
            Ok(cap) => list_tools(&client, cap).await,
            Err(e) => Err(e),
        };
        let tools = match listed {
            Ok(tools) => tools,
            Err(e) => {
                let _ = client.cancel().await;
                Self::kill_and_reap(&mut child).await;
                return Err(e);
            }
        };
        Ok(Live {
            child,
            pid,
            client,
            server,
            contract: self.check(&tools),
            list_changed,
            process: Arc::new(Process::new()),
        })
    }

    /// Closes the client (and so the child's stdin), waits up to `grace` for the child to exit,
    /// kills it if it hasn't, and confirms the exit with `try_wait`.
    async fn stop(live: Option<Live>, grace: Duration) -> ShutdownReport {
        let Some(mut live) = live else {
            return ShutdownReport {
                pid: None,
                killed: false,
                exited: true,
            };
        };
        let mut killed = false;
        if grace.is_zero() {
            // A server that died or stopped answering: no handshake, kill it now. Dropping the
            // client afterwards closes its stdin too.
            if matches!(live.child.try_wait(), Ok(None)) {
                killed = true;
                Self::kill_and_reap(&mut live.child).await;
            }
            drop(live.client);
        } else {
            // Closing the transport closes the child's stdin: the MCP stdio shutdown.
            let _ = tokio::time::timeout(grace, live.client.cancel()).await;
            let exited_in_time = tokio::time::timeout(grace, live.child.wait()).await.is_ok();
            if !exited_in_time && matches!(live.child.try_wait(), Ok(None)) {
                killed = true;
                Self::kill_and_reap(&mut live.child).await;
            }
        }
        let exited = matches!(live.child.try_wait(), Ok(Some(_)));
        ShutdownReport {
            pid: live.pid,
            killed,
            exited,
        }
    }

    async fn kill_and_reap(child: &mut Child) {
        let _ = child.start_kill();
        let _ = tokio::time::timeout(Duration::from_secs(5), child.wait()).await;
    }
}

/// Test-only: sends `params` through `peer`, waits until its request is written to the server's
/// stdin, then `after` more (keeping any answer that comes meanwhile), and reports. The caller
/// kills the server and fails the call, whatever was answered.
#[cfg(feature = "test-support")]
async fn test_hooks_cut(
    hooks: &test_hooks::Hooks,
    peer: &rmcp::Peer<RoleClient>,
    tool: StudioTool,
    params: CallToolRequestParams,
    after: Duration,
) -> test_hooks::CutReport {
    let mut written = hooks.subscribe();
    let before = *written.borrow_and_update();
    let asked = tokio::time::Instant::now();
    let call = peer.call_tool(params);
    tokio::pin!(call);
    let mut answer = None;
    let request_written = tokio::select! {
        seen = written.wait_for(|n| *n > before) => seen.is_ok(),
        // Only if the connection broke before the request could be written.
        result = &mut call => {
            answer = Some(result);
            false
        }
    };
    let written_at = tokio::time::Instant::now();
    // Keep any answer that comes before the cut, then wait out the rest of `after`.
    if request_written && let Ok(result) = tokio::time::timeout(after, &mut call).await {
        answer = Some(result);
        tokio::time::sleep_until(written_at + after).await;
    }
    test_hooks::CutReport {
        tool,
        request_written,
        written_after_ms: (written_at - asked).as_millis() as u64,
        cut_after_ms: written_at.elapsed().as_millis() as u64,
        answer_before_cut: match answer {
            Some(Ok(result)) => Some(reply_of(&result)),
            _ => None,
        },
        killed_pid: None,
    }
}

/// `tools/list`, every page, capped by `cap`, as the contract module's entries.
async fn list_tools(
    client: &RunningService<RoleClient, Handler>,
    cap: Duration,
) -> Result<Vec<ToolEntry>, CallError> {
    let tools = match tokio::time::timeout(cap, client.peer().list_all_tools()).await {
        Err(_) => {
            return Err(CallError::Timeout {
                stage: Stage::ListTools,
                after: cap,
            });
        }
        Ok(Err(e)) => return Err(service_error(Stage::ListTools, e)),
        Ok(Ok(tools)) => tools,
    };
    Ok(tools
        .into_iter()
        .map(|t| ToolEntry {
            name: t.name.to_string(),
            description: t.description.map(|d| d.to_string()),
            input_schema: Value::Object((*t.input_schema).clone()),
        })
        .collect())
}

fn service_error(stage: Stage, e: ServiceError) -> CallError {
    match e {
        ServiceError::McpError(data) => CallError::Rejected {
            stage,
            message: data.message.to_string(),
        },
        ServiceError::Timeout { timeout } => CallError::Timeout {
            stage,
            after: timeout,
        },
        other => CallError::Disconnected {
            stage,
            detail: other.to_string(),
        },
    }
}

fn reply_of(result: &rmcp::model::CallToolResult) -> ToolReply {
    // Read the content through its JSON form, so new content kinds can't break the match.
    let value = serde_json::to_value(result).unwrap_or(Value::Null);
    let text = value["content"]
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|c| c["text"].as_str())
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default();
    ToolReply {
        is_error: result.is_error.unwrap_or(false),
        text,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn reply(result: Value) -> ToolReply {
        let result: rmcp::model::CallToolResult = serde_json::from_value(result).unwrap();
        reply_of(&result)
    }

    #[test]
    fn a_reply_with_no_text_reads_as_empty_text() {
        // Rik's live run, macOS, 2026-12-16, Q2: `script_read` of an empty script answered with
        // no output at all. With no content item and with one empty text item, the adapter sees
        // the same thing: a reply that isn't an error, with empty text.
        let empty = ToolReply {
            is_error: false,
            text: String::new(),
        };
        assert_eq!(reply(json!({ "content": [], "isError": false })), empty);
        assert_eq!(reply(json!({ "content": [] })), empty);
        assert_eq!(
            reply(json!({ "content": [{ "type": "text", "text": "" }], "isError": false })),
            empty
        );
        // An error flag is kept, so an empty error stays an error.
        assert!(reply(json!({ "content": [], "isError": true })).is_error);
    }
}
