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
//! nobody else's; `rmcp` matches each answer to its call. Only a test run is alone with its Studio
//! ([`Held`]): it starts once every call to that one has ended, and later ones wait for its end.
//!
//! **A server that let a call run out of time is given up on:** nothing new is sent to it, and the
//! next request starts another one. The calls still waiting on it keep it until the last of them
//! has ended, so nobody is cut off by somebody else's timeout ([`Process`], [`GivenUp`]).
//!
//! **Stopping a server never holds an answer up past its deadline.** A task of its own ends each
//! server that is to go, and stays until the process has exited ([`Connection::end`]). Whoever had
//! it stopped waits for that only while its operation has time; a server that takes longer counts
//! as running until it has gone, and answers say so ([`Connection::slow_to_exit`]).
//!
//! **Answers are judged by when they were asked for.** One can be handled after a later one, or
//! come from a server that a Studio hadn't attached to yet, so it takes [`Answer::may_have_missed`]
//! to say whether a Studio that it doesn't know is gone.
//!
//! [`Connection::call`] is the only place in the adapter that sends `tools/call`, and it takes a
//! [`StudioTool`], so only allowlisted tools can be named (0007 rule 4).

pub mod deadline;
pub mod launch;
#[cfg(feature = "test-support")]
pub(crate) mod test_hooks;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use betterstudio_toolkit::process::one_at_a_time;
use rmcp::model::{CallToolRequestParams, ClientCapabilities, ClientConfig, Implementation};
use rmcp::service::{NotificationContext, RunningService, ServiceError};
use rmcp::{ClientHandler, RoleClient, ServiceExt};
use schemars::JsonSchema;
use serde::Serialize;
use serde_json::{Map, Value};
use tokio::process::{Child, Command};
use tokio::sync::{Mutex, MutexGuard, OwnedRwLockWriteGuard, RwLock, watch};

use crate::contract::{self, ContractReport, ToolEntry};
use crate::errors::ReplyKind;
use crate::probe::parse_studios;
use crate::tools::StudioTool;
pub use launch::{LaunchCommand, LaunchPlan, TargetOs};

/// How often one call waits for its Studio to attach to a new server, at most: when the first one
/// is lost or replaced meanwhile, the next may do better. A server that dies whenever it is asked
/// would otherwise be started for as long as the operation has time.
const ATTACH_WAITS: usize = 2;

/// How long, at most, anyone waits for a server that was killed to exit.
const EXIT_WAIT: Duration = Duration::from_secs(5);

/// How long an operation waits for that when its time is up. A killed process usually goes within
/// milliseconds, so this tells the usual exit from a slow one, and is too short to matter to the
/// deadline.
const EXIT_MOMENT: Duration = Duration::from_millis(100);

/// How long a killed server may take before answers say that it hasn't gone, when no operation
/// waited for it.
const EXIT_USUAL: Duration = Duration::from_secs(1);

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
    /// The time `studio.run_tests` keeps back to stop the playtest it started (decision 0013 rule
    /// 4: 12 s).
    pub playtest_stop_budget: Duration,
}

impl ConnectionConfig {
    /// 0007's and 0010's defaults: 10 s for `initialize` and `tools/list`, 30 s per call, 5 s to
    /// exit, 1 s left to send a call, a 20 s recovery budget, a second readback 3 s after the
    /// first, `not_landed` only from 5 s after a cut-off, and up to 5 s, asking every 250 ms,
    /// for a Studio to attach to a new server; and 0013's 12 s to stop a playtest. Tests shorten
    /// them; nothing in a shipped build reads them from the environment.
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
            playtest_stop_budget: Duration::from_secs(12),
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

/// A picture in a reply, as it came: nothing in it is checked yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RawPicture {
    /// The bytes, as base64 text.
    pub(crate) data: String,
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
    /// No answer within the cap. The server was given up on: the next call starts a new one, and
    /// the old one goes as soon as no other call waits on it (decision 0014 rule 2).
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
    /// The server answered with something `rmcp` can't read: a kind of content it doesn't know, or
    /// more than it takes. The connection stays.
    Unreadable {
        /// Which request.
        stage: Stage,
        /// What `rmcp` said, for people.
        detail: String,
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
    /// The process IDs of servers stopped earlier that still hadn't exited.
    pub left_running: Vec<u32>,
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
    /// Since when this process has been seen attached to each Studio, by `studio_id`. From then
    /// on, a "No Roblox Studio instances are connected" reply means that Studio is really gone.
    attached: std::sync::Mutex<HashMap<String, Instant>>,
    calls: watch::Sender<Calls>,
    /// Its process ID.
    pid: Option<u32>,
    shared: Arc<Shared>,
}

#[derive(Debug, Default)]
struct Calls {
    /// How many calls are waiting for an answer.
    waiting: usize,
    /// A call ran out of time, or the connection broke: nothing new is sent to this process.
    given_up: bool,
    /// It has been told to go, or will be as soon as no call waits ([`Connection::end`]).
    ending: bool,
    /// The process has exited.
    ended: bool,
}

impl Process {
    fn new(shared: &Arc<Shared>, pid: Option<u32>) -> Self {
        Self {
            started: Instant::now(),
            attached: std::sync::Mutex::default(),
            calls: watch::Sender::default(),
            pid,
            shared: Arc::clone(shared),
        }
    }

    /// Notes that the process is attached to `studio_id`.
    fn attached(&self, studio_id: &str) {
        let mut attached = self.attached.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        attached.entry(studio_id.to_string()).or_insert(now);
    }

    /// Whether `studio_id` may not have been attached to this process yet when a call was `asked`,
    /// so that an answer without it doesn't mean it is gone (decision 0010 rule 11): within the
    /// time that may take after the process started, and before it was first seen attached to that
    /// Studio. Answers can come late (decision 0014 rule 1), so what is known by now doesn't count.
    fn may_not_be_attached(&self, studio_id: &str, asked: Instant) -> bool {
        let attached = self.attached.lock().unwrap_or_else(|e| e.into_inner());
        let known = attached.get(studio_id).is_some_and(|since| *since <= asked);
        !known && asked.saturating_duration_since(self.started) < self.shared.attach_wait
    }

    /// Gives up on this process: nothing new is sent to it.
    fn give_up(&self) {
        // Counted under the same lock as `ended` takes it off again, and never once it has ended.
        let mut given_up = self.shared.given_up();
        let news = self.calls.send_if_modified(|calls| {
            let news = !calls.given_up && !calls.ended;
            calls.given_up = true;
            news
        });
        given_up.running += usize::from(news);
    }

    fn is_given_up(&self) -> bool {
        self.calls.borrow().given_up
    }

    /// Whether nothing new is sent to it and no call waits on it, so that nobody needs it.
    fn is_done_with(&self) -> bool {
        let calls = self.calls.borrow();
        calls.given_up && calls.waiting == 0
    }

    /// Waits until the process has exited, for `wait` at most, and says whether it has.
    async fn ends_within(&self, wait: Duration) -> bool {
        let mut calls = self.calls.subscribe();
        let ended = tokio::time::timeout(wait, calls.wait_for(|calls| calls.ended));
        matches!(ended.await, Ok(Ok(_)))
    }

    /// Notes that the process should have exited by now, unless it has.
    fn is_slow_to_exit(&self) {
        // Under the same lock as `ended` takes it off again.
        let mut given_up = self.shared.given_up();
        if !self.calls.borrow().ended {
            given_up.slow.extend(self.pid);
        }
    }

    /// Notes that the process has exited.
    fn ended(&self) {
        let mut given_up = self.shared.given_up();
        given_up.slow.retain(|pid| Some(*pid) != self.pid);
        if self.is_given_up() {
            given_up.running -= 1;
            given_up.quiet_since = Instant::now();
        }
        self.calls.send_modify(|calls| calls.ended = true);
    }
}

/// One call waiting for its answer, counted on its [`Process`] from before it is sent until this
/// is dropped.
struct Waiting(Arc<Process>);

impl Waiting {
    /// `None` when the process has been given up on. Asked and counted in one step, so no call goes
    /// out on a process that another call is just giving up on.
    fn on(process: &Arc<Process>) -> Option<Self> {
        let counted = process.calls.send_if_modified(|calls| {
            calls.waiting += usize::from(!calls.given_up);
            !calls.given_up
        });
        counted.then(|| Self(Arc::clone(process)))
    }
}

impl Drop for Waiting {
    fn drop(&mut self) {
        self.0.calls.send_modify(|calls| calls.waiting -= 1);
    }
}

/// What the connection knows apart from the server it uses now; every [`Process`] has a share.
#[derive(Debug)]
struct Shared {
    /// [`ConnectionConfig::attach_wait`].
    attach_wait: Duration,
    /// When each Studio was last heard from, by `studio_id`, through whichever server.
    heard: std::sync::Mutex<HashMap<String, Instant>>,
    given_up: std::sync::Mutex<GivenUp>,
}

/// The servers given up on, for as long as they run (decision 0014 rule 2).
#[derive(Debug)]
struct GivenUp {
    /// How many are still running.
    running: usize,
    /// When the last of them ended; when the connection was made, if there never was one.
    quiet_since: Instant,
    /// Every server that is being ended and hasn't gone, also those that never finished starting.
    endings: Vec<Arc<Process>>,
    /// The process IDs of those that nobody needs and that take longer to exit than they should.
    slow: BTreeSet<u32>,
}

impl Shared {
    fn new(attach_wait: Duration) -> Self {
        Self {
            attach_wait,
            heard: std::sync::Mutex::default(),
            given_up: std::sync::Mutex::new(GivenUp {
                running: 0,
                quiet_since: Instant::now(),
                endings: Vec::new(),
                slow: BTreeSet::new(),
            }),
        }
    }

    fn given_up(&self) -> std::sync::MutexGuard<'_, GivenUp> {
        self.given_up.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Notes that `studio_id` has just been heard from: it answered, or a server listed it.
    fn heard_from(&self, studio_id: &str) {
        let mut heard = self.heard.lock().unwrap_or_else(|e| e.into_inner());
        heard.insert(studio_id.to_string(), Instant::now());
    }

    fn heard_since(&self, studio_id: &str, then: Instant) -> bool {
        let heard = self.heard.lock().unwrap_or_else(|e| e.into_inner());
        heard.get(studio_id).is_some_and(|at| *at > then)
    }
}

/// A tool's reply, the process that gave it, and when it was asked.
pub(crate) struct Answer {
    pub(crate) reply: ToolReply,
    /// The pictures in it, which only `screen_capture` sends.
    pub(crate) pictures: Vec<RawPicture>,
    pub(crate) asked: Instant,
    process: Arc<Process>,
}

impl Answer {
    /// Whether this is a list of the open Studios with `studio_id` in it.
    fn lists(&self, studio_id: &str) -> bool {
        parse_studios(&self.reply.text)
            .is_some_and(|list| list.iter().any(|s| s.studio_id == studio_id))
    }

    /// Whether this answer, which says that `studio_id` isn't there or leaves it out of a list,
    /// may be so although that Studio is open: it has been heard from since this was asked, or the
    /// server may not have attached to it by then. (One that says that it doesn't know that Studio
    /// has attached to Studio.) Then what is known of it stays (decision 0014 rule 2).
    pub(crate) fn may_have_missed(&self, studio_id: &str) -> bool {
        let knows_studio = matches!(
            crate::errors::reply_kind(&self.reply),
            ReplyKind::StudioIdNotConnected | ReplyKind::PlaceNotOpen
        );
        self.process.shared.heard_since(studio_id, self.asked)
            || !knows_studio && self.process.may_not_be_attached(studio_id, self.asked)
    }
}

/// What came of [`Connection::send`].
enum Sent {
    Answered(Answer),
    /// Nothing was sent: `execute_luau`, on a server that its Studio may not have attached to.
    NotAttached(Arc<Process>),
}

/// A Studio, taken for several calls in a row: no other operation's call to it is out, and until
/// this is dropped none reaches it. A test run holds it for as long as its playtest may be on
/// (decision 0013 rule 4).
pub(crate) struct Held<'a> {
    connection: &'a Connection,
    studio_id: String,
    _whole: OwnedRwLockWriteGuard<()>,
}

impl Held<'_> {
    /// As [`Connection::call`], for whoever needs only the reply.
    pub(crate) async fn call(
        &self,
        tool: StudioTool,
        arguments: Map<String, Value>,
    ) -> Result<ToolReply, CallError> {
        let answer = self.connection.call_as(Some(self), tool, arguments).await?;
        Ok(answer.reply)
    }
}

/// The connection to Studio's MCP server. One per adapter; cheap to share behind an `Arc`.
pub struct Connection {
    config: ConnectionConfig,
    /// A gate for each Studio, by `studio_id`. Every call that names one has a share of its gate
    /// until it is answered or fails; [`Held`] has it whole. First come, first served, so new calls
    /// can't keep a waiting test run out.
    gates: std::sync::Mutex<HashMap<String, Arc<RwLock<()>>>>,
    live: Mutex<Option<Live>>,
    counters: Counters,
    /// `true` once [`Connection::shutdown`] is called: no new server starts, and every call in
    /// flight is cut short.
    stopping: watch::Sender<bool>,
    shared: Arc<Shared>,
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
            shared: Arc::new(Shared::new(config.attach_wait)),
            config,
            gates: std::sync::Mutex::default(),
            live: Mutex::new(None),
            counters: Counters::default(),
            stopping: watch::Sender::new(false),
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

    fn gate(&self, studio_id: &str) -> Arc<RwLock<()>> {
        let mut gates = self.gates.lock().unwrap_or_else(|e| e.into_inner());
        Arc::clone(gates.entry(studio_id.to_string()).or_default())
    }

    /// Takes `studio_id` for several calls in a row ([`Held`]), once every call to it that is out
    /// has ended. `None` if one still hasn't after `wait`. Those that come meanwhile wait too.
    pub(crate) async fn hold(&self, studio_id: &str, wait: Duration) -> Option<Held<'_>> {
        let whole = tokio::time::timeout(wait, self.gate(studio_id).write_owned());
        Some(Held {
            connection: self,
            studio_id: studio_id.to_string(),
            _whole: whole.await.ok()?,
        })
    }

    /// Calls an allowlisted tool. The only `tools/call` site in the adapter. Crate-private, so
    /// only the adapter's own operations (and the Luau they send, 0007 rule 10) reach Studio;
    /// the adapter's tests use the hidden `test_support::call`.
    pub(crate) async fn call(
        &self,
        tool: StudioTool,
        arguments: Map<String, Value>,
    ) -> Result<Answer, CallError> {
        self.call_as(None, tool, arguments).await
    }

    /// [`Self::call`], for whoever may drop it halfway and needs to know then whether Studio may
    /// have it: `sent` is set just before the call itself goes out.
    pub(crate) async fn call_noting(
        &self,
        tool: StudioTool,
        arguments: Map<String, Value>,
        sent: &AtomicBool,
    ) -> Result<Answer, CallError> {
        self.call_with(None, tool, arguments, Some(sent)).await
    }

    /// [`Self::call`], for whoever `held` the Studio, or else beside everyone's calls.
    ///
    /// For a server process that has just started, a "No Roblox Studio instances are connected"
    /// reply means "not attached yet" (decision 0010 rule 11): it waits for the call's `studio_id`
    /// to be listed ([`Self::wait_for_attach`]), then makes the call. A read is made again after
    /// that reply; `execute_luau` is never sent twice, so before it goes to a process not yet seen
    /// attached to its Studio the wait runs first. If the Studio isn't listed by then, a read gets
    /// the reply as it came, and Luau goes out.
    ///
    /// Another call can have the server replaced meanwhile, and a server can die of being asked for
    /// its Studios. A new one is waited for again, but no more than [`ATTACH_WAITS`] times in all.
    pub(crate) async fn call_as(
        &self,
        held: Option<&Held<'_>>,
        tool: StudioTool,
        arguments: Map<String, Value>,
    ) -> Result<Answer, CallError> {
        self.call_with(held, tool, arguments, None).await
    }

    /// [`Self::call_as`] and [`Self::call_noting`].
    async fn call_with(
        &self,
        held: Option<&Held<'_>>,
        tool: StudioTool,
        arguments: Map<String, Value>,
        sent: Option<&AtomicBool>,
    ) -> Result<Answer, CallError> {
        let studio_id = arguments
            .get("studio_id")
            .and_then(Value::as_str)
            .map(str::to_string);
        let sid = studio_id.as_deref();
        let mut waited_on: Option<Arc<Process>> = None;
        let mut waits = 0;
        loop {
            // On the heap, with starting a server in [`Self::ensure`]: an operation holds many calls,
            // and a debug build moves each of them over the stack more than once.
            let send = self.send(held, tool, &arguments, sid, waited_on.as_ref(), sent);
            let outcome = Box::pin(send).await?;
            let sid = sid.unwrap_or_default();
            let (process, answer) = match outcome {
                Sent::NotAttached(process) => (process, None),
                Sent::Answered(answer) => {
                    let waited = |on: &Arc<Process>| Arc::ptr_eq(on, &answer.process);
                    let early = tool != StudioTool::ExecuteLuau
                        && crate::errors::reply_kind(&answer.reply) == ReplyKind::NoStudioConnected
                        && !waited_on.as_ref().is_some_and(waited)
                        && answer.process.may_not_be_attached(sid, answer.asked);
                    if !early || waits == ATTACH_WAITS {
                        return Ok(answer);
                    }
                    (Arc::clone(&answer.process), Some(answer))
                }
            };
            if waits == ATTACH_WAITS {
                return Err(replaced());
            }
            waits += 1;
            match (Box::pin(self.wait_for_attach(sid)).await, answer) {
                // The list says what the answer said, and says it later.
                (Ok(Some(last)), Some(answer)) if !last.lists(sid) => {
                    let reply = answer.reply;
                    return Ok(Answer { reply, ..last });
                }
                (Ok(Some(last)), _) => waited_on = Some(last.process),
                (Ok(None), Some(answer)) => return Ok(answer),
                (Ok(None), None) => waited_on = Some(process),
                // It went away while it was asked, perhaps of another agent's call.
                (Err(e), _) if waits == ATTACH_WAITS => return Err(e),
                (Err(_), _) => {}
            }
        }
    }

    /// Waits for `studio_id` to attach to a server that has just started, as a call that names it
    /// does (decision 0010 rule 11): before a `list_roblox_studios` that is asked about one Studio.
    /// Starts the server if needed.
    pub(crate) async fn attach(&self, studio_id: &str) -> Result<(), CallError> {
        for _ in 0..ATTACH_WAITS {
            let process = {
                let mut slot = self.lock_live(Stage::Initialize).await?;
                Arc::clone(&self.ensure(&mut slot).await?.process)
            };
            if !process.may_not_be_attached(studio_id, Instant::now())
                || self.wait_for_attach(studio_id).await.is_ok()
            {
                break;
            }
        }
        // What is asked next says what is wrong, if anything is.
        Ok(())
    }

    /// Asks `list_roblox_studios` every `attach_poll` until `studio_id` is listed, for at most
    /// `attach_wait` and never past the time left in the phase (keeping `min_call_time` for the
    /// call that follows). Returns the last list: it has the Studio, or the Studio has had its time.
    /// `None` if the wait was cut short, because the phase ends, the list can't be read or
    /// BetterStudio is stopping. An error if the server went away or was replaced meanwhile: the
    /// next one has to be waited for anew.
    async fn wait_for_attach(&self, studio_id: &str) -> Result<Option<Answer>, CallError> {
        let its_time = Instant::now() + self.config.attach_wait;
        let mut asked: Option<Arc<Process>> = None;
        let latest = deadline::phase_end()
            .map(|end| end.checked_sub(self.config.min_call_time).unwrap_or(end));
        loop {
            let tool = StudioTool::ListRobloxStudios;
            let answer = match self.send(None, tool, &Map::new(), None, None, None).await {
                Ok(Sent::Answered(answer)) => answer,
                Err(e) if given_up_for(&e) => return Err(e),
                Ok(Sent::NotAttached(_)) | Err(_) => return Ok(None),
            };
            if answer.lists(studio_id) {
                return Ok(Some(answer));
            }
            let first = asked.get_or_insert_with(|| Arc::clone(&answer.process));
            if !Arc::ptr_eq(first, &answer.process) {
                return Err(replaced());
            }
            if answer.asked >= its_time {
                return Ok(Some(answer));
            }
            let next = its_time.min(Instant::now() + self.config.attach_poll);
            if latest.is_some_and(|latest| next >= latest) {
                return Ok(None);
            }
            tokio::select! {
                _ = tokio::time::sleep_until(next.into()) => {}
                _ = self.stopped() => return Ok(None),
            }
        }
    }

    /// Sends one `tools/call` on the live server, starting one if needed, and notes as attached and
    /// heard from every Studio that a list names, or the `studio_id` when the reply isn't "No Roblox
    /// Studio instances are connected".
    /// Holds the lock only to get the server; waits for the answer without it (decision 0014 rule
    /// 1). Unless its operation `held` the Studio, it has a share of that one's gate all that time.
    ///
    /// `execute_luau` is never sent twice, so it isn't sent at all to a server that its Studio may
    /// not have attached to yet, unless that has been waited for on that very server (`waited_on`):
    /// between the wait and this call, another agent's may have had it replaced.
    async fn send(
        &self,
        held: Option<&Held<'_>>,
        tool: StudioTool,
        arguments: &Map<String, Value>,
        studio_id: Option<&str>,
        waited_on: Option<&Arc<Process>>,
        sent: Option<&AtomicBool>,
    ) -> Result<Sent, CallError> {
        let stage = Stage::Call(tool);
        let params = CallToolRequestParams::new(tool.name()).with_arguments(arguments.clone());
        // Waits here while a test run holds the Studio (decision 0014 rule 4). A list of the
        // open Studios names no Studio, so it doesn't wait.
        let _share = match studio_id {
            Some(sid) if held.is_none_or(|held| held.studio_id != sid) => {
                Some(self.in_time(stage, self.gate(sid).read_owned()).await?)
            }
            _ => None,
        };
        let mut slot = self.lock_live(stage).await?;
        let (peer, process, waiting) = loop {
            let live = self.ensure(&mut slot).await?;
            if tool == StudioTool::ExecuteLuau
                && let Some(sid) = studio_id
                && !waited_on.is_some_and(|waited_on| Arc::ptr_eq(waited_on, &live.process))
                && live.process.may_not_be_attached(sid, Instant::now())
            {
                return Ok(Sent::NotAttached(Arc::clone(&live.process)));
            }
            if let Some(waiting) = Waiting::on(&live.process) {
                break (
                    live.client.peer().clone(),
                    Arc::clone(&live.process),
                    waiting,
                );
            }
        };
        #[cfg(feature = "test-support")]
        let pid = slot.as_ref().and_then(|live| live.pid);
        drop(slot);
        let cap = self.time_for(self.config.call_timeout, stage)?;
        if let Some(sent) = sent {
            sent.store(true, Ordering::SeqCst);
        }
        #[cfg(feature = "test-support")]
        if let Some(after) = self.hooks.take(tool) {
            let report = test_hooks_cut(&self.hooks, &peer, tool, params, after).await;
            drop(waiting);
            self.give_up_on(&process).await;
            self.hooks.record(test_hooks::CutReport {
                killed_pid: pid,
                ..report
            });
            return Err(CallError::Disconnected {
                stage,
                detail: "cut off by a test hook".into(),
            });
        }
        let asked = Instant::now();
        let answer = tokio::select! {
            // First, so nothing is sent once the daemon is stopping. What a call already sent did
            // is unknown, and `shutdown` ends the server without waiting for it.
            biased;
            _ = self.stopped() => {
                process.give_up();
                return Err(Self::stopping_error(stage));
            }
            answer = tokio::time::timeout(cap, peer.call_tool(params)) => answer,
        };
        drop(waiting);
        let error = match answer {
            Ok(Ok(result)) => {
                let (reply, pictures) = reply_of(&result);
                let kind = crate::errors::reply_kind(&reply);
                if tool == StudioTool::ListRobloxStudios {
                    for studio in parse_studios(&reply.text).into_iter().flatten() {
                        process.attached(&studio.studio_id);
                        self.shared.heard_from(&studio.studio_id);
                    }
                } else if let Some(sid) = studio_id
                    && kind != ReplyKind::NoStudioConnected
                {
                    process.attached(sid);
                    if !crate::errors::studio_gone(kind) {
                        self.shared.heard_from(sid);
                    }
                }
                if process.is_done_with() {
                    // Others gave its server up, and it stayed only for this call.
                    self.see_off(&process, EXIT_MOMENT).await;
                }
                return Ok(Sent::Answered(Answer {
                    reply,
                    pictures,
                    process,
                    asked,
                }));
            }
            Ok(Err(e)) => service_error(stage, e),
            Err(_) => CallError::Timeout { stage, after: cap },
        };
        if given_up_for(&error) {
            self.give_up_on(&process).await;
        } else if process.is_done_with() {
            self.see_off(&process, EXIT_MOMENT).await;
        }
        Err(error)
    }

    /// Gives up on `process` (decision 0014 rule 2), and lets it go if it is still the live one. If
    /// another request holds the lock, [`Connection::ensure`] does that for the next one. The last
    /// call that waited on it sees it off, whoever let it go.
    async fn give_up_on(&self, process: &Arc<Process>) {
        process.give_up();
        if let Ok(mut slot) = self.live.try_lock()
            && slot
                .as_ref()
                .is_some_and(|live| Arc::ptr_eq(&live.process, process))
        {
            return self.let_go(&mut slot, false).await;
        }
        if process.is_done_with() {
            // Nobody has told it to go if the request that holds the lock is using it.
            let ending = process.calls.borrow().ending;
            let most = if ending { EXIT_WAIT } else { EXIT_MOMENT };
            self.see_off(process, most).await;
        }
    }

    /// Takes a server that nothing new is sent to out of `slot`, and has it stopped: at once if it
    /// is `broken`, or else as soon as no call waits on it, since each of them ends by itself,
    /// within its own time. Unless it has to wait for one, sees it off ([`Self::see_off`]).
    async fn let_go(&self, slot: &mut Option<Live>, broken: bool) {
        let live = slot.take().expect("the caller has looked");
        let at_once = broken || live.process.calls.borrow().waiting == 0;
        self.end(live.child, Some(live.client), &live.process, at_once);
        if at_once {
            self.see_off(&live.process, EXIT_WAIT).await;
        }
    }

    /// Ends a server: kills it, closes its stdin (on Windows that is what ends the `StudioMCP.exe`
    /// behind the `cmd.exe` killed here, decision 0007 rule 2) and waits until it has exited,
    /// however long that takes. One that isn't to go `at_once` keeps running until no call
    /// waits on it. A task of its own does it, so that the server goes, and counts as running until
    /// it has, even if whoever called this is dropped or answers meanwhile.
    fn end(
        &self,
        mut child: Child,
        client: Option<RunningService<RoleClient, Handler>>,
        process: &Arc<Process>,
        at_once: bool,
    ) {
        {
            let mut given_up = self.shared.given_up();
            given_up.endings.retain(|p| !p.calls.borrow().ended);
            given_up.endings.push(Arc::clone(process));
        }
        process.calls.send_modify(|calls| calls.ending = true);
        let mut stopping = self.stopping.subscribe();
        let process = Arc::clone(process);
        #[cfg(feature = "test-support")]
        let lingers = self.hooks.lingers();
        tokio::spawn(async move {
            if !at_once {
                let mut calls = process.calls.subscribe();
                tokio::select! {
                    _ = calls.wait_for(|calls| calls.waiting == 0) => {}
                    _ = stopping.wait_for(|stop| *stop) => {}
                }
            }
            let exit = async {
                #[cfg(feature = "test-support")]
                lingers.await;
                let _ = child.start_kill();
                drop(client);
                child.wait().await
            };
            tokio::pin!(exit);
            let exited = match tokio::time::timeout(EXIT_USUAL, &mut exit).await {
                Ok(exited) => exited,
                Err(_) => {
                    process.is_slow_to_exit();
                    exit.await
                }
            };
            if has_exited(&exited.map(Some)) {
                process.ended();
            } else {
                // The system can't say whether it exited: it goes on counting as running.
                process.is_slow_to_exit();
            }
        });
    }

    /// Waits for a server that nobody needs any longer to exit, for `most` at most, but never so
    /// long that the operation answers late for it (decision 0010 rule 16), or has no time left for
    /// a call to the next server. One that hasn't gone by then counts as slow
    /// ([`Self::slow_to_exit`]).
    async fn see_off(&self, process: &Process, most: Duration) {
        let wait = deadline::time_left().map_or(most, |left| {
            left.saturating_sub(self.config.min_call_time)
                .clamp(EXIT_MOMENT, most)
        });
        if !process.ends_within(wait).await {
            process.is_slow_to_exit();
        }
    }

    /// `work`, unless `cut_short` is done first. Then `work` is dropped halfway, and with it whatever
    /// it was waiting for, so this sees the servers it leaves behind off: the operation's answer
    /// still says which of them may be running, and only those. Work that calls Studio is cut short
    /// here and nowhere else.
    ///
    /// `work` goes to the heap before the future this returns is made: an operation is many calls
    /// deep, more than a thread's stack holds in a debug build if each level carries it along.
    pub(crate) fn unless<T>(
        &self,
        cut_short: impl Future<Output = T>,
        work: impl Future<Output = T>,
    ) -> impl Future<Output = T> {
        let mut work = Box::pin(work);
        async move {
            let cut = tokio::select! {
                biased;
                cut = cut_short => cut,
                done = &mut work => return done,
            };
            drop(work);
            self.see_off_dropped().await;
            cut
        }
    }

    /// Waits a moment at most, in all, for the servers that nobody needs any longer to exit. Those
    /// that haven't by then count as slow.
    async fn see_off_dropped(&self) {
        let until = Instant::now() + EXIT_MOMENT;
        let endings = self.shared.given_up().endings.clone();
        for process in endings {
            if process.calls.borrow().waiting == 0 {
                let left = until.saturating_duration_since(Instant::now());
                if !process.ends_within(left).await {
                    process.is_slow_to_exit();
                }
            }
        }
    }

    /// Ends a server that didn't finish starting, and sees it off.
    async fn end_unstarted(
        &self,
        child: Child,
        client: Option<RunningService<RoleClient, Handler>>,
    ) {
        let process = Arc::new(Process::new(&self.shared, child.id()));
        self.end(child, client, &process, true);
        self.see_off(&process, EXIT_WAIT).await;
    }

    /// The process IDs of the servers that BetterStudio no longer uses and that should have exited
    /// by now, but haven't. An answer given meanwhile says that they may still be running.
    pub fn slow_to_exit(&self) -> Vec<u32> {
        self.shared.given_up().slow.iter().copied().collect()
    }

    /// Since when no server that was given up on has been running; `None` while one is. Until then
    /// a call that ran out of time there may still be on its way to Studio.
    pub(crate) fn quiet_since(&self) -> Option<Instant> {
        let given_up = self.shared.given_up();
        (given_up.running == 0).then_some(given_up.quiet_since)
    }

    /// Stops the server, if one is running, and confirms it exited (0003 rule 4). Final: every
    /// call in flight is cut short (it fails `Disconnected`, and the server is killed), and no
    /// later call starts a server again. Servers that were stopped earlier are gone too, or named
    /// in the report.
    pub async fn shutdown(&self) -> ShutdownReport {
        self.stopping.send_replace(true);
        // The servers stopped earlier have until then, while the live one is stopped.
        let until = Instant::now() + EXIT_WAIT;
        let live = self.live.lock().await.take();
        let under_calls = live.as_ref().is_some_and(|live| {
            let calls = live.process.calls.borrow();
            calls.waiting > 0 || calls.given_up
        });
        let grace = if under_calls {
            Duration::ZERO
        } else {
            self.config.shutdown_grace
        };
        let mut report = Self::stop(live, grace).await;
        let endings = std::mem::take(&mut self.shared.given_up().endings);
        for process in endings {
            let left = until.saturating_duration_since(Instant::now());
            if !process.ends_within(left.max(EXIT_MOMENT)).await {
                report.left_running.extend(process.pid);
            }
        }
        report
    }

    /// Test-only: arms a cut of the next call to `tool` (see `test_support::cut_next_call`).
    #[cfg(feature = "test-support")]
    pub(crate) fn arm_cut(&self, tool: StudioTool, after: Duration) {
        self.hooks.arm(tool, after);
    }

    /// Test-only: has every server stopped from now on run for `time` more before it is killed.
    #[cfg(feature = "test-support")]
    pub(crate) fn linger(&self, time: Duration) {
        self.hooks.linger(time);
    }

    /// Test-only: ends the time that [`Self::linger`] gave the servers stopped so far.
    #[cfg(feature = "test-support")]
    pub(crate) fn linger_no_more(&self) {
        self.hooks.go();
    }

    /// Test-only: counts `pid` as a server that is slow to exit.
    #[cfg(feature = "test-support")]
    pub(crate) fn note_slow_to_exit(&self, pid: u32) {
        self.shared.given_up().slow.insert(pid);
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
        *self.stopping.borrow()
    }

    /// Ends once [`Connection::shutdown`] has been called.
    async fn stopped(&self) {
        // The sender is this connection's own, so this can't fail.
        let _ = self.stopping.subscribe().wait_for(|stop| *stop).await;
    }

    /// The live slot, which another operation can hold while it starts a server, up to 20 s.
    async fn lock_live(&self, stage: Stage) -> Result<MutexGuard<'_, Option<Live>>, CallError> {
        self.in_time(stage, self.live.lock()).await
    }

    /// Waits for `place` in a line only while the operation's phase leaves time for a request after
    /// it (decision 0010 rules 16 and 18), so that nothing queued answers after the front door gave
    /// up. `NoTimeLeft` (nothing sent) when less than `min_call_time` would be left by then. Outside
    /// any phase it waits as long as it takes.
    async fn in_time<T>(
        &self,
        stage: Stage,
        place: impl Future<Output = T>,
    ) -> Result<T, CallError> {
        let Some(left) = deadline::time_left() else {
            return Ok(place.await);
        };
        let wait = left
            .checked_sub(self.config.min_call_time)
            .ok_or(CallError::NoTimeLeft { stage })?;
        tokio::time::timeout(wait, place)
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
        if self.is_stopping() {
            if slot.is_some() {
                self.let_go(slot, true).await;
            }
            return Err(Self::stopping_error(Stage::Launch));
        }
        if let Some(live) = slot.as_mut() {
            let runs = matches!(live.child.try_wait(), Ok(None));
            let broken = live.client.is_transport_closed() || !runs;
            if broken || live.process.is_given_up() {
                if runs {
                    // What was sent to it may still be on its way until it has gone.
                    live.process.give_up();
                }
                self.let_go(slot, broken).await;
            }
        }
        if slot.is_none() {
            *slot = Some(Box::pin(self.start()).await?);
        }
        let live = slot.as_mut().expect("just started");
        if live.list_changed.load(Ordering::SeqCst) {
            let cap = self.time_for(self.config.init_timeout, Stage::ListTools)?;
            // Cleared before asking, so a change made while the list is on its way is asked about
            // too; set again unless the list came, so that nothing goes out unchecked.
            live.list_changed.store(false, Ordering::SeqCst);
            // Also if whoever asked is dropped meanwhile, as a cancelled capture is.
            let due = StillDue(Some(Arc::clone(&live.list_changed)));
            match list_tools(&live.client, cap).await {
                Ok(tools) => {
                    due.done();
                    live.contract = self.check(&tools);
                }
                Err(e) => {
                    drop(due);
                    if given_up_for(&e) {
                        live.process.give_up();
                        self.let_go(slot, false).await;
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
        let mut starts = Command::new(&command.program);
        starts
            .args(&command.args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        let mut child = one_at_a_time(|| starts.spawn()).map_err(|e| CallError::LaunchFailed {
            program: command.program.display().to_string(),
            detail: e.to_string(),
        })?;
        self.counters.starts.fetch_add(1, Ordering::SeqCst);
        let pid = child.id();
        let (Some(stdout), Some(stdin)) = (child.stdout.take(), child.stdin.take()) else {
            self.end_unstarted(child, None).await;
            return Err(CallError::Disconnected {
                stage: Stage::Launch,
                detail: "the server's stdin or stdout wasn't piped".into(),
            });
        };
        let starting = Starting {
            connection: self,
            child: Some(child),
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
                self.end_unstarted(starting.child(), None).await;
                return Err(CallError::Disconnected {
                    stage: Stage::Initialize,
                    detail: e.to_string(),
                });
            }
            Err(_) => {
                self.end_unstarted(starting.child(), None).await;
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
                self.end_unstarted(starting.child(), Some(client)).await;
                return Err(e);
            }
        };
        Ok(Live {
            child: starting.child(),
            pid,
            client,
            server,
            contract: self.check(&tools),
            list_changed,
            process: Arc::new(Process::new(&self.shared, pid)),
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
                left_running: Vec::new(),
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
        let exited = has_exited(&live.child.try_wait());
        if exited {
            live.process.ended();
        }
        ShutdownReport {
            pid: live.pid,
            killed,
            exited,
            left_running: Vec::new(),
        }
    }

    async fn kill_and_reap(child: &mut Child) {
        let _ = child.start_kill();
        let _ = tokio::time::timeout(EXIT_WAIT, child.wait()).await;
    }
}

/// A server that is starting. If whoever starts it is dropped meanwhile, as a cancelled capture is,
/// it is ended like any other, so that it isn't lost sight of.
struct Starting<'a> {
    connection: &'a Connection,
    child: Option<Child>,
}

impl Starting<'_> {
    fn child(mut self) -> Child {
        self.child.take().expect("taken only here")
    }
}

impl Drop for Starting<'_> {
    fn drop(&mut self) {
        // Without a runtime no task can end it, and dropping it only kills it.
        if let Some(child) = self.child.take()
            && tokio::runtime::Handle::try_current().is_ok()
        {
            let process = Arc::new(Process::new(&self.connection.shared, child.id()));
            self.connection.end(child, None, &process, true);
        }
    }
}

/// Notes again, when dropped, that the tools must be listed again, unless they were.
struct StillDue(Option<Arc<AtomicBool>>);

impl StillDue {
    fn done(mut self) {
        self.0 = None;
    }
}

impl Drop for StillDue {
    fn drop(&mut self) {
        if let Some(list_changed) = &self.0 {
            list_changed.store(true, Ordering::SeqCst);
        }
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
            Some(Ok(result)) => Some(reply_of(&result).0),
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

/// A call that waited for its Studio to attach to one server, and then has another before it.
fn replaced() -> CallError {
    CallError::Disconnected {
        stage: Stage::Initialize,
        detail: "it was replaced while Studio was attaching to it".into(),
    }
}

/// Whether the system's answer about a child says that it has exited. "No such child" does too: the
/// system keeps no exit status when BetterStudio was started with child-exit signals ignored.
fn has_exited(status: &std::io::Result<Option<std::process::ExitStatus>>) -> bool {
    /// `ECHILD`, on Linux and macOS.
    const NO_SUCH_CHILD: i32 = 10;
    match status {
        Ok(status) => status.is_some(),
        Err(e) => cfg!(unix) && e.raw_os_error() == Some(NO_SUCH_CHILD),
    }
}

/// Whether a server that let a request end in `e` is given up on: it didn't answer in time, or it
/// has gone.
fn given_up_for(e: &CallError) -> bool {
    matches!(
        e,
        CallError::Timeout { .. } | CallError::Disconnected { .. }
    )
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
        // It answered, and `rmcp` keeps the connection open after both.
        e @ (ServiceError::UnexpectedResponse | ServiceError::ResponseTooLarge { .. }) => {
            CallError::Unreadable {
                stage,
                detail: e.to_string(),
            }
        }
        other => CallError::Disconnected {
            stage,
            detail: other.to_string(),
        },
    }
}

/// A reply's flag and text, and its pictures.
fn reply_of(result: &rmcp::model::CallToolResult) -> (ToolReply, Vec<RawPicture>) {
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
    let pictures = value["content"].as_array().into_iter().flatten();
    let pictures = pictures
        .filter(|c| c["type"] == "image")
        .map(|c| RawPicture {
            data: c["data"].as_str().unwrap_or_default().to_string(),
        })
        .collect();
    let reply = ToolReply {
        is_error: result.is_error.unwrap_or(false),
        text,
    };
    (reply, pictures)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_child_the_system_no_longer_knows_has_exited() {
        let error = |code| Err(std::io::Error::from_raw_os_error(code));
        assert!(!has_exited(&Ok(None)));
        assert!(has_exited(&Ok(Some(Default::default()))));
        assert_eq!(has_exited(&error(10)), cfg!(unix));
        assert!(!has_exited(&error(4)), "any other error doesn't say so");
    }

    fn reply(result: Value) -> ToolReply {
        let result: rmcp::model::CallToolResult = serde_json::from_value(result).unwrap();
        reply_of(&result).0
    }

    #[test]
    fn a_server_given_up_on_takes_no_more_calls_and_counts_until_it_has_gone() {
        let shared = Arc::new(Shared::new(Duration::ZERO));
        let running = || shared.given_up().running;
        let process = Arc::new(Process::new(&shared, None));
        let waiting = Waiting::on(&process).expect("a call goes out");
        // Two calls can run out of time together.
        process.give_up();
        process.give_up();
        assert!(Waiting::on(&process).is_none());
        assert_eq!((process.calls.borrow().waiting, running()), (1, 1));
        drop(waiting);
        assert_eq!((process.calls.borrow().waiting, running()), (0, 1));
        process.ended();
        assert_eq!(running(), 0);
        // A call can hear that its server has gone after another one has cleared it away.
        let gone = Process::new(&shared, None);
        gone.ended();
        gone.give_up();
        assert_eq!(running(), 0);
    }

    #[test]
    fn an_answer_is_judged_by_when_it_was_asked() {
        let shared = Arc::new(Shared::new(Duration::from_secs(5)));
        let process = Arc::new(Process::new(&shared, None));
        let before = Instant::now();
        assert!(process.may_not_be_attached("s", before));
        std::thread::sleep(Duration::from_millis(2));
        process.attached("s");
        // Asked before the Studio was first seen: it may not have been there yet. Not so later.
        assert!(process.may_not_be_attached("s", before));
        assert!(!process.may_not_be_attached("s", Instant::now()));
        assert!(process.may_not_be_attached("other", Instant::now()));
        // Past its time to attach, a Studio that isn't there is gone.
        let later = process.started + shared.attach_wait;
        assert!(!process.may_not_be_attached("other", later));
    }

    #[test]
    fn a_studio_heard_from_since_an_answer_was_asked_isnt_gone_for_it() {
        let shared = Arc::new(Shared::new(Duration::ZERO));
        let answer = |text: &str, asked| Answer {
            reply: ToolReply {
                is_error: true,
                text: text.into(),
            },
            pictures: Vec::new(),
            process: Arc::new(Process::new(&shared, None)),
            asked,
        };
        let texts = [
            "No Roblox Studio instances are connected.",
            "The requested `studio_id` is not connected.",
        ];
        let before = Instant::now();
        std::thread::sleep(Duration::from_millis(2));
        for text in texts {
            assert!(!answer(text, before).may_have_missed("s"), "{text}");
        }
        // Through whichever server.
        shared.heard_from("s");
        std::thread::sleep(Duration::from_millis(2));
        for text in texts {
            assert!(answer(text, before).may_have_missed("s"), "{text}");
            assert!(!answer(text, Instant::now()).may_have_missed("s"), "{text}");
            assert!(!answer(text, before).may_have_missed("other"), "{text}");
        }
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
