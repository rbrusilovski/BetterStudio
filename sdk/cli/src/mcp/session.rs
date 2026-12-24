//! The MCP server's one daemon session (decision 0008 rule 12, as decisions 0010 rule 19 and 0013
//! rules 8 and 10 amend it): opened once `initialize` is answered, in the agent client's name,
//! starting the daemon if none answers, and opened again on the next call after the connection
//! broke. A new session has a new session ID and baseline.
//!
//! **Sending again.** A read-only call or a dry run whose connection broke before any answer is
//! sent once more on a new session. A changing call is sent with an idempotency key (the
//! agent's, or one this server makes) through [`Daemon::call`]'s one changing path, which is the
//! only place a changing request is ever sent: after a broken connection or no answer within its
//! deadline plus 10 s, it opens a new session and compares the `welcome`'s `daemon_run`. The same
//! run still holds the key (decision 0006 rule 10), so the same request with the same key gets
//! the first result and can't run twice; any other run (or none) knows nothing of it, so the
//! request is **never** sent again, and the error carries a read of what is there now
//! (`details.readback`).

use std::path::PathBuf;
use std::time::{Duration, Instant};

use betterstudio_protocol::channel::{Address, ClientName, KEY_STILL_RUNNING};
use betterstudio_protocol::{
    AccessLevel, ErrorCode, IdempotencyKey, OperationDescriptor, OperationList, SideEffects, Status,
};
use betterstudio_sdk::client::{Client, ClientError, RawResult};
use betterstudio_sdk::frontdoor::running::{PROGRESS_EVERY, Progress, call_tool};
use betterstudio_sdk::frontdoor::{
    FrontDoorError, Invocation, asked_descriptor, exit, read_timeout, readback,
};
use rmcp::RoleServer;
use rmcp::model::{Implementation, ProgressNotificationParam};
use rmcp::service::RequestContext;
use serde_json::{Value, json};
use tokio::sync::{Mutex, MutexGuard, watch};

use super::{note, tools};
use crate::daemon::{address, ensure_session};
use crate::op::{find, list_in_session};

/// The most new sessions one changing call opens to find out what happened to it (decision
/// 0010 rule 19).
const MAX_RECONNECTS: usize = 3;
/// How many times a reconnect after a broken change tries to open a new session, and how long
/// it waits between tries. Connecting never sends the change; it only finds which daemon run
/// answers.
const CONNECT_TRIES: usize = 10;
const CONNECT_RETRY_WAIT: Duration = Duration::from_millis(500);

/// How long to wait before asking again while the daemon says the key is still running.
const STILL_RUNNING_WAIT: Duration = Duration::from_secs(1);

/// The agent client's request that a call is for.
pub struct Waiter {
    context: RequestContext<RoleServer>,
    /// Whether the client closed its side. `rmcp` tells a running request only 5 s later.
    gone: watch::Receiver<bool>,
    since: Instant,
}

impl Waiter {
    /// The waiter for the request `context` belongs to.
    pub fn new(context: RequestContext<RoleServer>, gone: watch::Receiver<bool>) -> Self {
        Self {
            context,
            gone,
            since: Instant::now(),
        }
    }

    /// Whether the client cancelled the request or went away.
    fn is_cancelled(&self) -> bool {
        self.context.ct.is_cancelled() || *self.gone.borrow()
    }

    /// Returns once [`Self::is_cancelled`].
    pub async fn cancelled(&self) {
        let mut gone = self.gone.clone();
        let gone = async {
            if gone.wait_for(|gone| *gone).await.is_err() {
                std::future::pending::<()>().await;
            }
        };
        tokio::select! {
            () = self.context.ct.cancelled() => {}
            () = gone => {}
        }
    }

    /// The daemon connection, once the client's earlier calls are done with it, or `None` if the
    /// request is cancelled before that. Until then the client hears that it waits.
    pub async fn turn<'a>(&self, daemon: &'a Mutex<Daemon>) -> Option<MutexGuard<'a, Daemon>> {
        let telling = async {
            let mut seconds = 0;
            loop {
                tokio::time::sleep(PROGRESS_EVERY).await;
                seconds += PROGRESS_EVERY.as_secs() as u32;
                let waits = "the tool hasn't started: it waits for this client's earlier calls";
                self.notify(seconds, format!("{waits}, {seconds} s so far"))
                    .await;
            }
        };
        tokio::select! {
            biased;
            () = self.cancelled() => None,
            daemon = daemon.lock() => Some(daemon),
            () = telling => unreachable!("it goes on until its turn comes"),
        }
    }

    /// Tells the client that its tool still runs.
    async fn tell(&self, progress: Progress) {
        let since = self.since.elapsed().as_secs() as u32;
        let since = since.max(progress.seconds);
        let mut message = progress.to_string();
        // It waited for its turn, or an earlier try was lost with the daemon.
        if since > progress.seconds {
            message.push_str(&format!(", {since} s after it was asked for"));
        }
        self.notify(since, message).await;
    }

    /// Sends the client a message, if it asked to hear of progress. The number is the seconds since
    /// its request came, which only ever goes up, as MCP asks. It has no total: how long the tool
    /// will take isn't known, only how long it may.
    async fn notify(&self, seconds: u32, message: String) {
        if let Some(token) = self.context.meta.get_progress_token() {
            let told = ProgressNotificationParam::new(token, seconds.into()).with_message(message);
            // A client that can't be told is gone, which `cancelled` hears.
            let _ = self.context.peer.notify_progress(told).await;
        }
    }
}

/// The session and what the daemon listed when it opened.
pub struct Daemon {
    folder: PathBuf,
    access: AccessLevel,
    /// Who the session's `hello` says is connecting: the agent client (decision 0013 rule 8).
    agent: ClientName,
    client: Option<Client>,
    /// Whether a session was open before: the next one replaces it.
    opened: bool,
    operations: Vec<OperationDescriptor>,
    /// The same, for whoever must not wait for a call to end ([`Daemon::listed`]).
    listed: watch::Sender<Vec<OperationDescriptor>>,
    /// Tests only: a scripted daemon's address, used instead of the user's.
    #[cfg(test)]
    address: Option<Address>,
    /// Tests only: how long a change waits for its answer, instead of its deadline plus 10 s.
    #[cfg(test)]
    wait: Option<Duration>,
}

impl Daemon {
    /// No session yet, for the project in `folder`, asking for `access`.
    pub fn new(folder: PathBuf, access: AccessLevel) -> Self {
        Self {
            folder,
            access,
            agent: agent_name(None),
            client: None,
            opened: false,
            operations: Vec::new(),
            listed: watch::Sender::new(Vec::new()),
            #[cfg(test)]
            address: None,
            #[cfg(test)]
            wait: None,
        }
    }

    /// Names the agent client for the next session's `hello`. An open session keeps its name.
    pub fn set_agent(&mut self, agent: ClientName) {
        self.agent = agent;
    }

    /// The operations `daemon.operations` listed when the session last opened (or was
    /// refreshed); empty before any session opened.
    pub fn operations(&self) -> &[OperationDescriptor] {
        &self.operations
    }

    /// [`Self::operations`], to read without holding this session.
    pub fn listed(&self) -> watch::Receiver<Vec<OperationDescriptor>> {
        self.listed.subscribe()
    }

    fn keep(&mut self, operations: Vec<OperationDescriptor>) {
        self.listed.send_replace(operations.clone());
        self.operations = operations;
    }

    /// The open session, opening one if there is none or the old one's connection broke: starts
    /// the daemon if nothing answers (decision 0008 rules 7 and 12), sends the `hello` (which says
    /// so when the session replaces one, decision 0014 rule 11) and lists the operations.
    pub async fn connect(&mut self) -> Result<&mut Client, FrontDoorError> {
        if self
            .client
            .as_mut()
            .is_some_and(|client| client.connection().is_broken())
        {
            self.client = None;
        }
        if self.client.is_none() {
            let address = self.address().await?;
            let open = |reopened| {
                let agent = self.agent.clone();
                ensure_session(&address, &self.folder, self.access, agent, reopened)
            };
            let opened = match open(self.opened).await {
                // A daemon from before decision 0014 doesn't know the word. It keeps nothing for
                // each agent either, so nothing is lost by not saying it.
                Err(err) if self.opened && err.message.contains("`reopened`") => open(false).await,
                opened => opened,
            };
            let (mut client, started) = opened?;
            self.opened = true;
            if started.is_some() {
                note("started the BetterStudio daemon; stop it with `betterstudio daemon stop`");
            }
            let list = list_in_session(&mut client).await?;
            let granted = client.welcome().access;
            note(&format!(
                "session open ({}), {} operations listed",
                access_name(granted),
                list.operations.len()
            ));
            for family in tools::missing(&list.operations) {
                note(&tools::older_daemon(family));
            }
            self.keep(list.operations);
            self.client = Some(client);
        }
        Ok(self.client.as_mut().expect("just opened"))
    }

    /// The daemon's address: the user's (decision 0006 rule 2), or in tests a scripted one.
    fn address(&self) -> impl Future<Output = Result<Address, FrontDoorError>> + use<> {
        #[cfg(test)]
        let scripted = self.address.clone();
        #[cfg(not(test))]
        let scripted: Option<Address> = None;
        async move {
            match scripted {
                Some(address) => Ok(address),
                None => address().await,
            }
        }
    }

    /// How long a changing call waits for its answer before it opens a new session: the
    /// operation's deadline plus 10 s (decision 0010 rule 18), or in tests a shorter time.
    fn change_wait(&self, descriptor: &OperationDescriptor) -> Duration {
        #[cfg(test)]
        if let Some(wait) = self.wait {
            return wait;
        }
        read_timeout(Some(descriptor))
    }

    /// The `daemon_run` of the open session's daemon, if a session is open and its `welcome`
    /// named one (decision 0010 rule 17).
    fn daemon_run(&self) -> Option<String> {
        self.client
            .as_ref()
            .and_then(|client| client.welcome().daemon_run.clone())
    }

    /// Lists the operations again in the open session, keeping the new list.
    pub async fn refresh_operations(&mut self) -> Result<OperationList, FrontDoorError> {
        let client = self.connect().await?;
        match list_in_session(client).await {
            Ok(list) => {
                self.keep(list.operations.clone());
                Ok(list)
            }
            Err(err) => {
                self.drop_if_broken();
                Err(err)
            }
        }
    }

    /// What describes the tool that `invocation` runs in the end.
    fn asked(
        &self,
        invocation: &Invocation,
        descriptor: &OperationDescriptor,
    ) -> OperationDescriptor {
        let asked = asked_descriptor(invocation, Some(descriptor), &self.operations);
        asked.unwrap_or(descriptor).clone()
    }

    /// Sends `invocation` (of `descriptor`'s operation) in the session and returns the result
    /// as the daemon sent it. If the connection broke, the session is dropped so the next call
    /// opens a new one.
    ///
    /// - A read-only call, or a dry run, that never got an answer at all is sent once more on a
    ///   new session; otherwise a broken read fails with `not_connected` (exit 3's meaning).
    /// - A changing call in a `read_write` session goes through [`Self::change`]: the only path
    ///   that sends a changing request, and it sends one again only to the same `daemon_run`
    ///   with the same idempotency key (decision 0010 rule 19).
    ///
    /// A tool's run is cancelled when `waiter` no longer wants it, and `waiter` hears that it still
    /// runs (decision 0017). Nothing else can be cancelled.
    pub async fn call(
        &mut self,
        invocation: &Invocation,
        descriptor: &OperationDescriptor,
        waiter: Option<&Waiter>,
    ) -> Result<RawResult, FrontDoorError> {
        let changing = descriptor.side_effects != SideEffects::ReadOnly && !invocation.dry_run;
        if changing && self.connect().await?.welcome().access == AccessLevel::ReadWrite {
            return self.change(invocation, descriptor, waiter).await;
        }
        let tool = self.asked(invocation, descriptor);
        // A read, a dry run, or a change in a read_only session (which the daemon refuses
        // before running anything): none can have applied, so one more send is safe.
        let mut retried = false;
        loop {
            let client = self.connect().await?;
            let request = invocation.to_request(client);
            // Wait as long as the daemon may take: the deadline plus 10 s (0010 rule 18).
            let answer = match waiter.filter(|_| descriptor.tool.is_some()) {
                Some(waiter) => {
                    let tell = |progress| waiter.tell(progress);
                    call_tool(
                        client,
                        &request,
                        descriptor,
                        &tool,
                        waiter.cancelled(),
                        tell,
                    )
                    .await
                }
                None => {
                    let wait = read_timeout(Some(descriptor));
                    client.call_raw_within(&request, wait).await
                }
            };
            match answer {
                Ok(raw) => return Ok(raw),
                Err(err) => {
                    let broke = self.drop_if_broken();
                    let unanswered = matches!(err, ClientError::Io(_) | ClientError::Closed);
                    let wanted = waiter.is_none_or(|waiter| !waiter.is_cancelled());
                    if broke && unanswered && !retried && wanted {
                        note("the daemon connection broke; opening a new session");
                        retried = true;
                        continue;
                    }
                    let operation = invocation.operation.as_str();
                    let mut front =
                        FrontDoorError::after_sending(&err, operation, &invocation.input, false);
                    if broke {
                        front.message = format!(
                            "the connection to the BetterStudio daemon broke ({err}); whether this \
                             request ran is unknown. The next call opens a new session."
                        );
                    }
                    return Err(front);
                }
            }
        }
    }

    /// A changing call (decision 0010 rule 19): sent with an idempotency key; after a broken
    /// connection or no answer within its deadline plus 10 s, a new session, and the same
    /// request with the same key only if the daemon's run is the same. Otherwise never sent
    /// again: `not_connected`, outcome unknown, with a readback when a daemon answers.
    async fn change(
        &mut self,
        invocation: &Invocation,
        descriptor: &OperationDescriptor,
        waiter: Option<&Waiter>,
    ) -> Result<RawResult, FrontDoorError> {
        let tool = self.asked(invocation, descriptor);
        let mut invocation = invocation.clone();
        if invocation.idempotency_key.is_none() {
            invocation.idempotency_key = Some(Self::new_key());
        }
        let operation = invocation.operation.as_str().to_string();
        let wait = self.change_wait(descriptor);
        let first_run = self.daemon_run();
        // Set at the first broken connection: the time the same run has to give the answer.
        let mut resend_until: Option<Instant> = None;
        let mut reconnects = 0;
        loop {
            // Whether the daemon ran it isn't known, and asking again could start it.
            if resend_until.is_some() && waiter.is_some_and(Waiter::is_cancelled) {
                let why = "it was cancelled, and the connection broke before the answer came";
                return Err(self.unknown(&invocation, why, None));
            }
            let client = self.connect().await?;
            let request = invocation.to_request(client);
            let answer = match waiter.filter(|_| descriptor.tool.is_some()) {
                Some(waiter) => {
                    let tell = |progress| waiter.tell(progress);
                    call_tool(
                        client,
                        &request,
                        descriptor,
                        &tool,
                        waiter.cancelled(),
                        tell,
                    )
                    .await
                }
                None => client.call_raw_within(&request, wait).await,
            };
            let err = match answer {
                Ok(raw) if resend_until.is_some() && still_running(&raw) => {
                    // The first send is still running in the same daemon: ask again shortly,
                    // with the same key, until it answers or the time is up.
                    if resend_until.is_some_and(|until| Instant::now() >= until) {
                        return Err(self.unknown(
                            &invocation,
                            "it was still running when \
                            the wait ran out",
                            None,
                        ));
                    }
                    tokio::time::sleep(STILL_RUNNING_WAIT).await;
                    continue;
                }
                Ok(raw) => return Ok(raw),
                Err(err) => err,
            };
            self.drop_if_broken();
            if !exit::outcome_unknown(&err) {
                // A frame this client can't read: not a broken connection; nothing is resent.
                return Err(FrontDoorError::after_sending(
                    &err,
                    &operation,
                    &invocation.input,
                    true,
                ));
            }
            // The connection broke, or no answer came in time: drop it and open a new session.
            self.client = None;
            let until = *resend_until.get_or_insert_with(|| Instant::now() + wait);
            if reconnects >= MAX_RECONNECTS || Instant::now() >= until {
                return Err(self.unknown(
                    &invocation,
                    &format!("no answer came after {reconnects} new session(s) ({err})"),
                    None,
                ));
            }
            reconnects += 1;
            note("the daemon connection broke during a change; opening a new session");
            // On Windows a killed daemon's pipe can still accept a connection for a moment and
            // then close it, before a new daemon is listening (CI, F2): try again briefly.
            let mut tries = 0;
            loop {
                match self.connect().await {
                    Ok(_) => break,
                    Err(open) => {
                        self.client = None;
                        tries += 1;
                        if tries >= CONNECT_TRIES || Instant::now() >= until {
                            return Err(self.unknown(
                                &invocation,
                                &format!("no daemon answers ({})", open.message),
                                None,
                            ));
                        }
                        tokio::time::sleep(CONNECT_RETRY_WAIT).await;
                    }
                }
            }
            let run = self.daemon_run();
            if first_run.is_some() && run == first_run {
                // The same daemon run: it ran (or is running) the request to the end and keeps
                // its key, so sending it again with the same key returns the first result.
                note("the same daemon answers; asking for the change's result by its key");
                continue;
            }
            // Another run (or one that doesn't say): the keys are gone, so the request is never
            // sent again. Read what is there now instead, on the new session.
            let readback = self.readback(&invocation).await;
            let why = if readback::is_test_run(&operation) {
                "the daemon restarted while the tests were running; they were not started again"
            } else {
                "the daemon restarted while this change was running; it was not sent again"
            };
            return Err(self.unknown(&invocation, why, readback));
        }
    }

    /// A key for a changing call the agent sent without one: `mcp-` and a v4 UUID's 32 hex
    /// digits, new for each call (decision 0010 rule 19).
    fn new_key() -> IdempotencyKey {
        IdempotencyKey::parse(format!("mcp-{}", uuid::Uuid::new_v4().simple()))
            .expect("mcp- and hex digits make a valid key")
    }

    /// The read that shows what `invocation`'s change left behind, run read-only on the open
    /// session (decision 0010 rule 19): `{"readback": <its result envelope>}`, or
    /// `{"readback": {"error": …}}` if it couldn't run, or `None` for an operation with no
    /// settling read.
    async fn readback(&mut self, invocation: &Invocation) -> Option<Value> {
        let (read, input) =
            readback::settling_read(invocation.operation.as_str(), &invocation.input)?;
        let descriptor = find(
            &OperationList {
                operations: self.operations.clone(),
            },
            read,
            None,
        )
        .cloned();
        let version = descriptor.as_ref().map_or(1, |d| d.version.get());
        let outcome = match Invocation::new(read, version, input) {
            Ok(read_invocation) => match self.connect().await {
                Ok(client) => {
                    let request = read_invocation.to_request(client);
                    match client
                        .call_raw_within(&request, read_timeout(descriptor.as_ref()))
                        .await
                    {
                        Ok(raw) => Ok(serde_json::from_str::<Value>(&raw.text).unwrap_or_default()),
                        Err(err) => {
                            self.drop_if_broken();
                            Err(FrontDoorError::client(&err))
                        }
                    }
                }
                Err(err) => Err(err),
            },
            Err(err) => Err(err),
        };
        Some(match outcome {
            Ok(envelope) => json!({ "readback": envelope }),
            Err(err) => json!({ "readback": err.report() }),
        })
    }

    /// The error for a change whose outcome is unknown (exit 4's meaning): `not_connected`,
    /// saying why and which read settles it, with `readback` attached as `details`.
    fn unknown(
        &self,
        invocation: &Invocation,
        why: &str,
        readback: Option<Value>,
    ) -> FrontDoorError {
        let operation = invocation.operation.as_str();
        let read = match readback::settling_read(operation, &invocation.input) {
            Some(("studio.read", _)) => "scene_read (studio.read)",
            Some(("studio.probe", _)) => "scene_read (studio.probe: each Studio's mode)",
            Some(("asset.check", _)) => "tools (asset.check, with the same input)",
            Some(("skills.list", _)) => "skills (skills.list)",
            Some(_) => "project's sync.check",
            None => "a read",
        };
        let attached = if readback.is_some() {
            " What is there now is attached as details.readback."
        } else {
            ""
        };
        FrontDoorError {
            code: ErrorCode::NotConnected,
            message: format!(
                "the outcome of {operation} is unknown, and {}: {why}. Read back with {read} \
                 before trying it again.{attached} The next call opens a new session.",
                readback::what_may_be(operation)
            ),
            exit: exit::NEEDS_READBACK,
            details: readback,
        }
    }

    /// Drops the session if its connection broke; says whether it did.
    fn drop_if_broken(&mut self) -> bool {
        let broken = self
            .client
            .as_mut()
            .is_none_or(|client| client.connection().is_broken());
        if broken {
            self.client = None;
        }
        broken
    }

    /// Closes the session's connection, ending the session.
    pub fn close(&mut self) {
        self.client = None;
    }
}

/// Who a session is opened for (decision 0013 rule 8): the name and version the MCP client gives
/// (in `initialize`, or with each request since protocol 2026-07-28), cleaned for people to read,
/// or `betterstudio-mcp` when it gives none that is left.
pub fn agent_name(given: Option<Implementation>) -> ClientName {
    let named = given.map(|client| {
        let given = ClientName {
            name: client.name,
            version: client.version,
        };
        given.cleaned()
    });
    named
        .filter(|client| !client.name.is_empty())
        .unwrap_or_else(|| ClientName {
            name: "betterstudio-mcp".into(),
            version: env!("CARGO_PKG_VERSION").into(),
        })
}

/// Whether the daemon answered that a request with this key is still running (decision 0006
/// rule 10): `failed`, nothing changed, one retriable `invalid_request` whose `details.reason` is
/// [`KEY_STILL_RUNNING`]. Any other answer is the result.
fn still_running(raw: &RawResult) -> bool {
    let result = &raw.result;
    result.status == Status::Failed
        && result.changes.is_empty()
        && result.errors.len() == 1
        && result.errors[0].code == ErrorCode::InvalidRequest
        && result.errors[0].retriable
        && result.errors[0]
            .details
            .as_ref()
            .and_then(|details| details.get("reason"))
            .and_then(Value::as_str)
            == Some(KEY_STILL_RUNNING)
}

fn access_name(access: AccessLevel) -> &'static str {
    match access {
        AccessLevel::ReadOnly => "read_only",
        AccessLevel::ReadWrite => "read_write",
    }
}

/// [`Daemon::change`]'s branches that decide whether a change is sent again (decision 0010 rule
/// 19), against a scripted fake daemon on a socket (a named pipe on Windows) in this process:
/// it speaks the channel protocol, answers `daemon.operations` with the built-in list, and
/// answers each other request as the test's script says (an answer, a closed connection, or no
/// answer at all). Every request it reads is logged with its session and key.
#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    use betterstudio_core::registry::Registry;
    use betterstudio_protocol::channel::{
        Hello, HelloReply, MAX_FRAME_BYTES, PROTOCOL_VERSION, Refusal, Welcome, encode_frame,
    };
    use betterstudio_protocol::{ENVELOPE_VERSION, ProjectId, SessionId};
    use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};

    const SET: &str = "studio.set_properties";
    const READ: &str = "studio.read";
    const RUN_A: &str = "0123456789abcdef0123456789abcdef";
    const RUN_B: &str = "fedcba9876543210fedcba9876543210";

    /// A request the fake daemon read (other than `daemon.operations`).
    #[derive(Debug, Clone)]
    struct Seen {
        /// The session it came on, counted from 0 in the order the fake opened them.
        session: usize,
        operation: String,
        key: Option<String>,
        input: Value,
    }

    /// What the fake does with a request.
    enum Reply {
        /// Sends a result: these fields, with `envelope_version` and the request's `operation`.
        Answer(Value),
        /// Closes the connection without a word.
        Close,
        /// Never answers; reads on until the client goes.
        Hang,
    }

    /// A test's script: the request, and every request before it.
    type Script = dyn Fn(&Seen, &[Seen]) -> Reply + Send + Sync;

    struct Shared {
        /// The `daemon_run` of each session's `welcome`, by session; the last one for the rest.
        runs: Vec<Option<&'static str>>,
        sessions: Mutex<usize>,
        /// Whether each `hello` said that its session replaces a broken one.
        reopened: Mutex<Vec<bool>>,
        /// This daemon is from before decision 0014: it refuses a `hello` that says so.
        old: bool,
        seen: Mutex<Vec<Seen>>,
        script: Box<Script>,
    }

    struct Fake {
        address: Address,
        shared: Arc<Shared>,
        task: tokio::task::JoinHandle<()>,
        #[cfg(unix)]
        folder: std::path::PathBuf,
    }

    impl Fake {
        async fn start(
            runs: &[Option<&'static str>],
            script: impl Fn(&Seen, &[Seen]) -> Reply + Send + Sync + 'static,
        ) -> Self {
            Self::start_with(false, runs, script).await
        }

        async fn start_with(
            old: bool,
            runs: &[Option<&'static str>],
            script: impl Fn(&Seen, &[Seen]) -> Reply + Send + Sync + 'static,
        ) -> Self {
            static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
            let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            // A short path under /tmp (macOS's socket paths are short), its folder made 0700 by
            // the listener.
            #[cfg(unix)]
            let folder =
                std::path::PathBuf::from(format!("/tmp/bs-mcp-{}-{n}", std::process::id()));
            #[cfg(unix)]
            let address = {
                let _ = std::fs::remove_dir_all(&folder);
                Address::Socket(folder.join("d.sock").into_os_string())
            };
            #[cfg(windows)]
            let address = Address::Pipe(format!(
                r"\\.\pipe\betterstudio-mcp-session-test-{}-{n}",
                std::process::id()
            ));
            let mut listener = betterstudio_core::channel::bind(&address)
                .await
                .expect("the fake daemon binds");
            let shared = Arc::new(Shared {
                runs: runs.to_vec(),
                sessions: Mutex::new(0),
                reopened: Mutex::default(),
                old,
                seen: Mutex::new(Vec::new()),
                script: Box::new(script),
            });
            let serving = Arc::clone(&shared);
            let task = tokio::spawn(async move {
                loop {
                    if let Ok(Some(stream)) = listener.accept().await {
                        tokio::spawn(serve(stream, Arc::clone(&serving)));
                    }
                }
            });
            Self {
                address,
                shared,
                task,
                #[cfg(unix)]
                folder,
            }
        }

        /// A daemon session for a project, reaching this fake, whose changes wait `wait`.
        fn daemon(&self, wait: Duration) -> Daemon {
            let mut daemon = Daemon::new(std::env::temp_dir(), AccessLevel::ReadWrite);
            daemon.address = Some(self.address.clone());
            daemon.wait = Some(wait);
            daemon
        }

        /// The requests for `operation` the fake read.
        fn seen(&self, operation: &str) -> Vec<Seen> {
            let seen = self.shared.seen.lock().unwrap();
            seen.iter()
                .filter(|s| s.operation == operation)
                .cloned()
                .collect()
        }

        /// How many sessions the fake opened.
        fn sessions(&self) -> usize {
            *self.shared.sessions.lock().unwrap()
        }
    }

    impl Drop for Fake {
        fn drop(&mut self) {
            self.task.abort();
            #[cfg(unix)]
            let _ = std::fs::remove_dir_all(&self.folder);
        }
    }

    /// One connection: the `hello`, a `welcome`, then requests until the client goes.
    async fn serve<S: AsyncRead + AsyncWrite + Unpin>(stream: S, shared: Arc<Shared>) {
        let (read, mut write) = tokio::io::split(stream);
        let mut lines = BufReader::new(read).lines();
        let Ok(Some(hello)) = lines.next_line().await else {
            return;
        };
        let hello = Hello::from_json(&hello).unwrap();
        shared.reopened.lock().unwrap().push(hello.reopened);
        if shared.old && hello.reopened {
            // What `main`'s daemon answered before 1.10.
            let error = betterstudio_protocol::OperationError {
                code: ErrorCode::InvalidRequest,
                message:
                    "the hello is malformed: unknown field `reopened`, expected one of `type`, \
                          `protocol_version`, `client`, `project_root`, `access`, `scope`"
                        .into(),
                resource: None,
                details: None,
                retriable: false,
            };
            let refused = HelloReply::Refused(Refusal { error });
            let _ = write.write_all(&encode_frame(&refused).unwrap()).await;
            return;
        }
        let session = {
            let mut sessions = shared.sessions.lock().unwrap();
            *sessions += 1;
            *sessions - 1
        };
        let run = shared
            .runs
            .get(session)
            .or(shared.runs.last())
            .copied()
            .flatten();
        let welcome = HelloReply::Welcome(Welcome {
            protocol_version: PROTOCOL_VERSION,
            session: SessionId::parse(uuid::Uuid::new_v4().to_string()).unwrap(),
            project: ProjectId::parse("7d3c1e9a-4b2f-4c8e-9a1d-5e6f7a8b9c0d").unwrap(),
            access: AccessLevel::ReadWrite,
            envelope_version: ENVELOPE_VERSION,
            daemon_version: "0.0.0-fake".into(),
            max_frame_bytes: MAX_FRAME_BYTES as u64,
            roots_outside_project: Vec::new(),
            daemon_run: run.map(String::from),
        });
        if write
            .write_all(&encode_frame(&welcome).unwrap())
            .await
            .is_err()
        {
            return;
        }
        while let Ok(Some(line)) = lines.next_line().await {
            let request: Value = serde_json::from_str(&line).unwrap();
            let operation = request["operation"]["name"].as_str().unwrap().to_string();
            let reply = if operation == "daemon.operations" {
                Reply::Answer(json!({
                    "status": "succeeded",
                    "output": { "operations": Registry::builtin().list() },
                }))
            } else {
                let seen = Seen {
                    session,
                    operation,
                    key: request["idempotency_key"].as_str().map(String::from),
                    input: request["input"].clone(),
                };
                let mut log = shared.seen.lock().unwrap();
                let reply = (shared.script)(&seen, &log);
                log.push(seen);
                reply
            };
            match reply {
                Reply::Answer(fields) => {
                    let mut result = json!({
                        "envelope_version": ENVELOPE_VERSION,
                        "operation": request["operation"],
                    });
                    result
                        .as_object_mut()
                        .unwrap()
                        .extend(fields.as_object().unwrap().clone());
                    if write
                        .write_all(&encode_frame(&result).unwrap())
                        .await
                        .is_err()
                    {
                        return;
                    }
                }
                Reply::Close => return,
                Reply::Hang => {}
            }
        }
    }

    /// A succeeded result with `output`.
    fn succeeded(output: Value) -> Reply {
        Reply::Answer(json!({ "status": "succeeded", "output": output }))
    }

    /// The daemon's answer to a key whose request is still running (decision 0006 rule 10).
    fn still_running_answer() -> Reply {
        Reply::Answer(json!({
            "status": "failed",
            "errors": [{
                "code": "invalid_request",
                "message": "a request with this idempotency key is still running",
                "details": { "reason": KEY_STILL_RUNNING },
                "retriable": true,
            }],
        }))
    }

    /// The first request for `operation` before this one, if any.
    fn first<'a>(earlier: &'a [Seen], operation: &str) -> Option<&'a Seen> {
        earlier.iter().find(|s| s.operation == operation)
    }

    /// A `studio.set_properties` of RoundTrip's Transparency with no key of the agent's, and its
    /// built-in descriptor.
    fn set_transparency() -> (Invocation, OperationDescriptor) {
        let list = OperationList {
            operations: Registry::builtin().list(),
        };
        let descriptor = find(&list, SET, None).expect("a built-in").clone();
        let invocation = Invocation::new(
            SET,
            descriptor.version.get(),
            json!({ "path": "Workspace.RoundTrip", "properties": { "Transparency": 0.5 } }),
        )
        .unwrap();
        (invocation, descriptor)
    }

    /// Every request in `seen` carried the same key, one this server made: `mcp-` and a v4
    /// UUID's 32 lowercase hex digits (decision 0010 rule 19).
    fn one_key_made_here(seen: &[Seen]) {
        let key = seen[0].key.as_deref().expect("a key");
        let digits = key.strip_prefix("mcp-").expect("mcp-");
        let uuid = uuid::Uuid::try_parse(digits).expect("a UUID");
        assert_eq!(uuid.get_version_num(), 4, "{key}");
        assert_eq!(uuid.simple().to_string(), digits, "32 lowercase hex digits");
        assert!(
            seen.iter().all(|s| s.key.as_deref() == Some(key)),
            "{seen:#?}"
        );
    }

    /// (a) No answer within the wait: a new session, the same run, the same request with the
    /// same key, and the first result (which the daemon keeps by its key) is the call's result.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn change_no_answer_in_time_asks_the_same_run_by_its_key_for_the_first_result() {
        let fake = Fake::start(&[Some(RUN_A)], |seen, earlier| {
            match first(earlier, SET) {
                // The first send runs (and its result is kept by its key), but no answer comes.
                None => Reply::Hang,
                Some(f) if f.key == seen.key => succeeded(json!({ "ran": "first" })),
                Some(_) => succeeded(json!({ "ran": "again, under another key" })),
            }
        })
        .await;
        let mut daemon = fake.daemon(Duration::from_millis(300));
        let (invocation, descriptor) = set_transparency();
        let raw = daemon.call(&invocation, &descriptor, None).await.unwrap();
        assert_eq!(raw.result.status, Status::Succeeded, "{}", raw.text);
        assert_eq!(raw.result.output, Some(json!({ "ran": "first" })));
        let sent = fake.seen(SET);
        assert_eq!(sent.len(), 2, "sent, then asked once by its key: {sent:#?}");
        assert_eq!(
            (sent[0].session, sent[1].session),
            (0, 1),
            "on a new session"
        );
        // Which says that it replaces one (decision 0014 rule 11).
        assert_eq!(*fake.shared.reopened.lock().unwrap(), [false, true]);
        one_key_made_here(&sent);
        assert!(fake.seen(READ).is_empty(), "no readback: the result came");
    }

    /// The same with a daemon from before decision 0014, which doesn't know `reopened` and refuses
    /// the `hello`: it keeps nothing for each agent, so the session is opened without saying so.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn change_reopens_on_a_daemon_from_before_reopened() {
        let fake = Fake::start_with(true, &[Some(RUN_A)], |_, earlier| {
            match first(earlier, SET) {
                None => Reply::Hang,
                Some(_) => succeeded(json!({ "ran": "first" })),
            }
        })
        .await;
        let mut daemon = fake.daemon(Duration::from_millis(300));
        let (invocation, descriptor) = set_transparency();
        let raw = daemon.call(&invocation, &descriptor, None).await.unwrap();
        assert_eq!(raw.result.output, Some(json!({ "ran": "first" })));
        assert_eq!(*fake.shared.reopened.lock().unwrap(), [false, true, false]);
    }

    /// (b) The same run keeps saying the key is still running: asked again every second until
    /// the wait (counted from the first missing answer) runs out, then outcome unknown, with no
    /// readback (the same run may still finish it) and nothing else sent.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn change_still_running_when_the_wait_runs_out_is_outcome_unknown() {
        let fake = Fake::start(&[Some(RUN_A)], |_, earlier| match first(earlier, SET) {
            None => Reply::Hang,
            Some(_) => still_running_answer(),
        })
        .await;
        let wait = Duration::from_millis(800);
        let mut daemon = fake.daemon(wait);
        let (invocation, descriptor) = set_transparency();
        let started = Instant::now();
        let err = daemon
            .call(&invocation, &descriptor, None)
            .await
            .unwrap_err();
        assert!(started.elapsed() >= wait * 2, "it waited the wait twice");
        assert_eq!(err.code, ErrorCode::NotConnected, "{err:?}");
        assert_eq!(err.exit, exit::NEEDS_READBACK);
        assert!(
            err.message.contains("still running when the wait ran out"),
            "{}",
            err.message
        );
        assert!(
            err.message.contains("scene_read (studio.read)"),
            "{}",
            err.message
        );
        assert_eq!(
            err.details, None,
            "no readback while the same run may finish it"
        );
        // Sent once (no answer by 0.8 s), asked at once on the new session, then once more a
        // second later, past the wait's end at 1.6 s.
        let sent = fake.seen(SET);
        assert_eq!(sent.len(), 3, "{sent:#?}");
        assert_eq!(
            sent.iter().map(|s| s.session).collect::<Vec<_>>(),
            [0, 1, 1]
        );
        one_key_made_here(&sent);
        assert!(fake.seen(READ).is_empty());
    }

    /// A retriable `invalid_request` without the still-running reason is the daemon's answer,
    /// returned as it is, never waited on.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn change_a_retriable_invalid_request_without_the_reason_is_the_result() {
        let fake = Fake::start(&[Some(RUN_A)], |_, earlier| match first(earlier, SET) {
            None => Reply::Close,
            Some(_) => Reply::Answer(json!({
                "status": "failed",
                "errors": [{
                    "code": "invalid_request",
                    "message": "something else the daemon says may pass if sent again",
                    "retriable": true,
                }],
            })),
        })
        .await;
        let mut daemon = fake.daemon(Duration::from_secs(10));
        let (invocation, descriptor) = set_transparency();
        let raw = daemon.call(&invocation, &descriptor, None).await.unwrap();
        assert_eq!(raw.result.status, Status::Failed, "{}", raw.text);
        assert!(raw.text.contains("something else"), "{}", raw.text);
        assert_eq!(fake.seen(SET).len(), 2, "sent, then asked once by its key");
    }

    /// (c) The connection breaks every time: the same run is asked by the key at most
    /// `MAX_RECONNECTS` times, on a new session each time, then outcome unknown, no readback.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn change_gives_up_after_max_reconnects() {
        let fake = Fake::start(&[Some(RUN_A)], |_, _| Reply::Close).await;
        let mut daemon = fake.daemon(Duration::from_secs(10));
        let (invocation, descriptor) = set_transparency();
        let err = daemon
            .call(&invocation, &descriptor, None)
            .await
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::NotConnected, "{err:?}");
        assert_eq!(err.exit, exit::NEEDS_READBACK);
        assert!(
            err.message.contains(&format!(
                "no answer came after {MAX_RECONNECTS} new session(s)"
            )),
            "{}",
            err.message
        );
        assert_eq!(err.details, None);
        let sent = fake.seen(SET);
        assert_eq!(sent.len(), MAX_RECONNECTS + 1, "{sent:#?}");
        assert_eq!(
            sent.iter().map(|s| s.session).collect::<Vec<_>>(),
            (0..=MAX_RECONNECTS).collect::<Vec<_>>(),
            "each on its own session"
        );
        assert_eq!(fake.sessions(), MAX_RECONNECTS + 1);
        one_key_made_here(&sent);
        assert!(fake.seen(READ).is_empty());
    }

    /// (d) A `welcome` without `daemon_run`, before the break or after it: the run can't be
    /// shown to be the same, so the change is never sent again; a `studio.read` of the written
    /// property, on the new session, is attached.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn change_a_welcome_without_daemon_run_is_never_resent_and_gets_a_readback() {
        for runs in [[None, None], [Some(RUN_A), None], [None, Some(RUN_A)]] {
            let fake = Fake::start(&runs, |seen, _| match seen.operation.as_str() {
                SET => Reply::Close,
                _ => succeeded(json!({ "properties": { "Transparency": 0.5 } })),
            })
            .await;
            let mut daemon = fake.daemon(Duration::from_secs(10));
            let (invocation, descriptor) = set_transparency();
            let err = daemon
                .call(&invocation, &descriptor, None)
                .await
                .unwrap_err();
            assert_eq!(err.code, ErrorCode::NotConnected, "{runs:?}: {err:?}");
            assert_eq!(err.exit, exit::NEEDS_READBACK);
            assert!(
                err.message.contains("the daemon restarted")
                    && err.message.contains("it was not sent again")
                    && err.message.contains("attached as details.readback"),
                "{runs:?}: {}",
                err.message
            );
            assert_eq!(fake.seen(SET).len(), 1, "{runs:?}: never sent again");
            let reads = fake.seen(READ);
            assert_eq!(reads.len(), 1, "{runs:?}");
            assert_eq!(reads[0].session, 1, "on the new session");
            assert_eq!(
                reads[0].input,
                json!({ "path": "Workspace.RoundTrip", "properties": ["Transparency"] })
            );
            assert_eq!(reads[0].key, None, "a read sends no key");
            let readback = &err.details.as_ref().expect("details")["readback"];
            assert_eq!(readback["operation"]["name"], READ, "{readback}");
            assert_eq!(readback["status"], "succeeded", "{readback}");
            assert_eq!(readback["output"]["properties"]["Transparency"], 0.5);
        }
    }

    /// Decision 0013: a test run whose daemon restarted is never run again; what is attached says
    /// whether a playtest is still going.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn change_a_test_run_after_a_restart_gets_a_probe() {
        const TESTS: &str = "studio.run_tests";
        let fake = Fake::start(&[Some(RUN_A), Some(RUN_B)], |seen, _| {
            match seen.operation.as_str() {
                TESTS => Reply::Close,
                _ => succeeded(json!({ "instances": { "value": [{ "mode": "Play" }] } })),
            }
        })
        .await;
        let mut daemon = fake.daemon(Duration::from_secs(10));
        let list = OperationList {
            operations: Registry::builtin().list(),
        };
        let descriptor = find(&list, TESTS, None).expect("a built-in").clone();
        let invocation = Invocation::new(TESTS, 1, json!({ "studio_id": "s1" })).unwrap();
        let err = daemon
            .call(&invocation, &descriptor, None)
            .await
            .unwrap_err();
        assert_eq!(err.exit, exit::NEEDS_READBACK);
        assert!(
            err.message.contains("the playtest may still be running")
                && err.message.contains("they were not started again")
                && !err.message.contains("change")
                && err.message.contains("scene_read (studio.probe"),
            "{}",
            err.message
        );
        assert_eq!(fake.seen(TESTS).len(), 1, "never run again");
        let probes = fake.seen("studio.probe");
        assert_eq!(probes.len(), 1);
        assert_eq!(probes[0].input, json!({ "studio_id": "s1" }));
        let readback = &err.details.as_ref().expect("details")["readback"];
        assert_eq!(readback["output"]["instances"]["value"][0]["mode"], "Play");
    }

    /// (e) Another run answers, and the readback fails too: the change is never sent again, and
    /// the readback's own error is attached in its place.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn change_a_failed_readback_attaches_its_error() {
        let fake = Fake::start(&[Some(RUN_A), Some(RUN_B)], |_, _| Reply::Close).await;
        let mut daemon = fake.daemon(Duration::from_secs(10));
        let (invocation, descriptor) = set_transparency();
        let err = daemon
            .call(&invocation, &descriptor, None)
            .await
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::NotConnected, "{err:?}");
        assert_eq!(err.exit, exit::NEEDS_READBACK);
        assert!(
            err.message.contains("the daemon restarted")
                && err.message.contains("it was not sent again"),
            "{}",
            err.message
        );
        assert_eq!(fake.seen(SET).len(), 1, "never sent again");
        assert_eq!(fake.seen(READ).len(), 1, "the readback was tried once");
        let readback = &err.details.as_ref().expect("details")["readback"];
        assert!(readback.get("status").is_none(), "no result: {readback}");
        let error = &readback["error"];
        assert!(error["code"].is_string(), "{readback}");
        assert!(error["message"].is_string(), "{readback}");
    }
}
