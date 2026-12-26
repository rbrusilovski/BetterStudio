//! The daemon's side of the channel (decision 0006 rules 2–5): a Unix domain socket on macOS and
//! Linux ([`unix`]), a named pipe on Windows ([`windows`]), both open only to the same OS user,
//! and one connection loop shared by both.
//!
//! On each connection: the first frame must be a
//! [`Hello`](betterstudio_protocol::channel::Hello) or a
//! [`ControlHello`](betterstudio_protocol::channel::ControlHello), sent within
//! [`ChannelOptions::hello_timeout`]. For a `hello` the daemon opens the project and a session
//! and answers [`Welcome`]; for a `control_hello` it opens a control connection (no project, no
//! session, only `daemon.*` operations) and answers [`ControlWelcome`]; otherwise, or once the
//! daemon is stopping, it answers `refused` and closes. Then each request line gets
//! one result line, in order, one request at a time. While a tool runs, the connection is still
//! read: a [`Cancel`](betterstudio_protocol::channel::Cancel), or the client going away, stops the
//! tool (decision 0017). A line that isn't a valid request gets an
//! `invalid_request` result and the connection stays open; a frame longer than the cap gets an
//! `invalid_request` result naming `daemon.unreadable_request` and the connection closes, as it
//! does when more requests come during a tool's run than may wait. The session ends when the
//! connection does.
//!
//! [`serve`] runs a bound [`Listener`] until the shutdown flag is set (`daemon.shutdown`, or the
//! binary's Ctrl-C and SIGTERM handlers), then stops accepting, cancels every tool's run, lets
//! other in-flight requests finish for up to [`ChannelOptions::drain_timeout`], ends every session
//! and removes the socket file. A change that still waits for the disk when that time is up is
//! answered with what is true of it then ([`crate::early`]).
//!
//! There is no TCP listener here (decision 0006 rule 2).

use std::collections::VecDeque;
use std::fmt;
use std::io;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use betterstudio_protocol::channel::{
    Address, AddressEnv, AddressOs, AddressUser, Cancel, ClientName, ControlWelcome, FrameDecoder,
    HelloError, HelloReply, MAX_FRAME_BYTES, Opening, PROTOCOL_VERSION, Refusal, Welcome,
    encode_frame, parse_opening, resolve_address,
};
use betterstudio_protocol::{ENVELOPE_VERSION, ErrorCode, OperationError, OperationResult};
use betterstudio_toolkit::process::Stop;
use serde::Serialize;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::watch;
use tokio::task::JoinSet;
use tokio::time::Instant;

use crate::dispatch::{self, Dispatcher, ToolCall};
use crate::early::EarlyAnswer;
use crate::project::Project;
use crate::session::{ClientInfo, ControlConnection, Session, SessionTable, stopping_error};
use crate::state::DAEMON_VERSION;
use crate::tools::{CANCEL_REQUESTED, ChangeGate, DAEMON_STOPPING, STOP_SECONDS};

#[cfg(unix)]
pub mod unix;
#[cfg(windows)]
pub mod windows;

#[cfg(unix)]
pub use unix::Listener;
#[cfg(unix)]
use unix::{Stream, cut_off, delivered};
#[cfg(windows)]
pub use windows::Listener;
#[cfg(windows)]
use windows::{Stream, cut_off, delivered};

/// How long the daemon waits for in-flight requests when it stops (decision 0006 rule 5).
pub const DRAIN_TIMEOUT: Duration = Duration::from_secs(10);

/// How long a connection closed after an error (a refused handshake, a frame over the cap) keeps
/// reading and discarding what the client still sends, so the client reads the last frame
/// before it sees the connection close.
const LINGER: Duration = Duration::from_secs(1);

/// How long a client may take, once the time of in-flight requests is up, to take in what can be told
/// of its own then ([`crate::early`]). One that reads takes it at once.
pub const LAST_WORDS: Duration = Duration::from_millis(500);

/// How many bytes one read takes from a connection.
const READ_CHUNK: usize = 64 * 1024;

/// How long a new connection may take to send its hello before it is refused and closed.
pub const HELLO_TIMEOUT: Duration = Duration::from_secs(10);

/// Settings for [`serve`].
#[derive(Debug, Clone, Copy)]
pub struct ChannelOptions {
    /// The most bytes one frame may hold, not counting its `\n`: [`MAX_FRAME_BYTES`].
    pub max_frame_bytes: usize,
    /// How long in-flight requests may run once the daemon is stopping: [`DRAIN_TIMEOUT`].
    pub drain_timeout: Duration,
    /// How long a client may take to read what it is told after that: [`LAST_WORDS`].
    pub last_words: Duration,
    /// How long a new connection may take to send its hello: [`HELLO_TIMEOUT`].
    pub hello_timeout: Duration,
}

impl Default for ChannelOptions {
    fn default() -> Self {
        Self {
            max_frame_bytes: MAX_FRAME_BYTES,
            drain_timeout: DRAIN_TIMEOUT,
            last_words: LAST_WORDS,
            hello_timeout: HELLO_TIMEOUT,
        }
    }
}

/// Whether a connecting peer may use the daemon: only the daemon's own user (decision 0006 rule
/// 3). `U` is a UID on Unix; on Windows, where the pipe's security descriptor keeps other users
/// out, it compares SID strings to tell whether a pipe name the daemon couldn't take is held by
/// its own user's daemon. A pure function, so the other-user case has a unit test where no
/// second user exists.
pub fn peer_allowed<U: PartialEq + ?Sized>(own: &U, peer: &U) -> bool {
    own == peer
}

/// Why the daemon couldn't start listening.
#[derive(Debug)]
pub enum BindError {
    /// Something already answers at the address: another daemon (decision 0006 rule 5).
    AlreadyRunning,
    /// The address, or the folder it is in, belongs to another OS user, who may be posing as
    /// the daemon (decision 0006 rules 3 and 5). Not "already running": this user's daemon isn't.
    HeldByAnotherUser(String),
    /// The address or its folder isn't safe to use, for example a socket folder owned by
    /// another user or open to others (decision 0006 rule 3).
    Unsafe(String),
    /// The OS refused.
    Io {
        /// What was being done.
        action: &'static str,
        /// What the OS said.
        source: io::Error,
    },
}

impl BindError {
    /// The daemon's exit code for this: `3` when another daemon of this user answers, `1`
    /// otherwise, including an address held by another user (decision 0006 rule 5).
    pub fn exit_code(&self) -> u8 {
        match self {
            BindError::AlreadyRunning => 3,
            BindError::HeldByAnotherUser(_) | BindError::Unsafe(_) | BindError::Io { .. } => 1,
        }
    }

    pub(crate) fn io(action: &'static str) -> impl FnOnce(io::Error) -> BindError {
        move |source| BindError::Io { action, source }
    }
}

impl fmt::Display for BindError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BindError::AlreadyRunning => {
                write!(f, "a daemon is already running at this address")
            }
            BindError::HeldByAnotherUser(reason) => {
                write!(f, "the daemon's address is held by another user: {reason}")
            }
            BindError::Unsafe(reason) => write!(f, "{reason}"),
            BindError::Io { action, source } => write!(f, "couldn't {action}: {source}"),
        }
    }
}

impl std::error::Error for BindError {}

/// The daemon's address for this user and OS (decision 0006 rule 2): `BETTERSTUDIO_DAEMON_ADDR`
/// if set, otherwise the OS default. A socket path that doesn't fit `sun_path` is refused. On
/// Unix this needs a tokio runtime (it reads the user ID through a socket pair).
pub fn daemon_address() -> Result<Address, BindError> {
    let env = AddressEnv::from_process();
    #[cfg(unix)]
    let user = unix::current_uid().map_err(BindError::io("read this process's user ID"))?;
    #[cfg(unix)]
    let user = AddressUser::Uid(user);
    #[cfg(windows)]
    let sid = windows::current_user_sid().map_err(BindError::io("read the current user's SID"))?;
    #[cfg(windows)]
    let user = AddressUser::Sid(&sid);
    resolve_address(AddressOs::current(), &env, user)
        .map_err(|err| BindError::Unsafe(err.to_string()))
}

/// Starts listening at `address`: [`unix::Listener::bind`] for a socket path,
/// [`windows::Listener::bind`] for a pipe name.
pub async fn bind(address: &Address) -> Result<Listener, BindError> {
    match address {
        #[cfg(unix)]
        Address::Socket(path) => Listener::bind(Path::new(path)).await,
        #[cfg(windows)]
        Address::Pipe(name) => Listener::bind(name).await,
        #[allow(unreachable_patterns)]
        _ => Err(BindError::Unsafe(
            "the address is of a kind this OS doesn't use".into(),
        )),
    }
}

/// Runs the daemon on `listener` until the dispatcher's shutdown flag is set, then stops as
/// decision 0006 rule 5 says: stop accepting, let in-flight requests finish for up to
/// `options.drain_timeout`, end every session, remove the socket file.
///
/// Clients that are told something once that time is up ([`time_is_up`]) hold none of this up. Only
/// at the end is one that hasn't read it yet waited for, for `options.last_words` at most. Returns
/// how long that took, so that whoever then waits for work that still goes on can wait that much
/// less: work that goes on for that long anyway makes a stop as long as without such a client.
pub async fn serve(
    mut listener: Listener,
    dispatcher: Arc<Dispatcher>,
    options: ChannelOptions,
) -> Duration {
    let (stop_tx, mut stop_rx) = watch::channel(None);
    let stop_tx = Arc::new(stop_tx);
    let notify = Arc::clone(&stop_tx);
    dispatcher.state().shutdown().on_request(move || {
        notify.send_replace(Some(Instant::now()));
    });

    let mut connections = JoinSet::new();
    loop {
        tokio::select! {
            biased;
            _ = stopped(&mut stop_rx) => break,
            Some(_) = connections.join_next(), if !connections.is_empty() => {}
            accepted = listener.accept() => match accepted {
                Ok(Some(stream)) => {
                    connections.spawn(connection(
                        stream,
                        Arc::clone(&dispatcher),
                        stop_tx.subscribe(),
                        options,
                    ));
                }
                // A peer of another user: closed without a reply.
                Ok(None) => {}
                Err(err) => {
                    eprintln!("betterstudio-daemon: a connection failed: {err}");
                    // Don't spin if accepting fails over and over.
                    tokio::time::sleep(Duration::from_millis(50)).await;
                }
            },
        }
    }

    // Stop accepting first, then give in-flight requests their time.
    listener.stop_accepting();
    let drained = tokio::time::timeout(options.drain_timeout, async {
        while connections.join_next().await.is_some() {}
    })
    .await;
    // Every connection closes its own session; this doesn't wait for one that is about to, and catches
    // any left by a bug.
    close_all(dispatcher.state().sessions());
    // Studio's MCP server, if one was started: stdin closed, killed if it doesn't exit, and the
    // exit confirmed before the socket goes (decision 0003 rule 4, 0007 rule 1). A studio call
    // still in flight is cut short, but a playtest BetterStudio started is stopped first.
    let adapter = dispatcher.state().studio().adapter();
    let studio = adapter.shutdown().await;
    if adapter.may_have_left_a_playtest() {
        eprintln!(
            "betterstudio-daemon: a playtest BetterStudio started may still be running: press \
             Stop in Studio"
        );
    }
    for pid in studio.left_running {
        eprintln!(
            "betterstudio-daemon: an earlier Studio MCP server (pid {pid}) may still be running; \
             its exit couldn't be confirmed"
        );
    }
    if let Some(pid) = studio.pid {
        let how = if studio.killed { "killed" } else { "exited" };
        if studio.exited {
            eprintln!("betterstudio-daemon: Studio's MCP server (pid {pid}) {how}");
        } else {
            eprintln!(
                "betterstudio-daemon: Studio's MCP server (pid {pid}) may still be running; \
                 its exit couldn't be confirmed"
            );
        }
    }
    drop(listener);
    if drained.is_ok() {
        return Duration::ZERO;
    }
    // Every connection ends by itself when the time is up, unless it has something left to say.
    let all_else_done = Instant::now();
    let _ = tokio::time::timeout(options.last_words, async {
        while connections.join_next().await.is_some() {}
    })
    .await;
    connections.shutdown().await;
    all_else_done.elapsed()
}

/// When the daemon was told to stop, once it was.
type StopSignal = watch::Receiver<Option<Instant>>;

/// Returns once the daemon is stopping.
async fn stopped(stop: &mut StopSignal) {
    // An error means the sender is gone, which only happens as the daemon stops.
    let _ = stop.wait_for(Option::is_some).await;
}

/// Returns when the time that a stopping daemon's requests have, `drain`, is up.
async fn time_is_up(mut stop: StopSignal, drain: Duration) {
    let since = stop.wait_for(Option::is_some).await.map(|since| *since);
    if let Ok(Some(since)) = since {
        tokio::time::sleep_until(since + drain).await;
    }
}

/// A connection's request that runs right now, if one does: what can be said of it early, and its
/// gate.
#[derive(Default)]
struct Running(Mutex<Option<(EarlyAnswer, ChangeGate)>>);

impl Running {
    fn set(&self, request: Option<(EarlyAnswer, ChangeGate)>) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = request;
    }

    fn take(&self) -> Option<(EarlyAnswer, ChangeGate)> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).take()
    }
}

fn close_all(sessions: &SessionTable) {
    for id in sessions.ids() {
        sessions.close(&id);
    }
}

/// Ends a session when its connection ends, however it ends (a closed connection, an error, or
/// the task being stopped at shutdown).
struct SessionGuard {
    session: Arc<Session>,
    dispatcher: Arc<Dispatcher>,
}

impl Drop for SessionGuard {
    fn drop(&mut self) {
        self.dispatcher.state().sessions().close(self.session.id());
    }
}

/// What a connection's first frame opened.
enum Opened {
    /// A project session.
    Session(Arc<Session>),
    /// A control connection.
    Control(Arc<ControlConnection>),
}

/// Who a connection is, once its hello is accepted. Dropping it ends the session, if any.
enum Peer {
    Session(SessionGuard),
    Control(Arc<ControlConnection>),
}

/// Why no frame came.
enum ReadError {
    /// The frame is longer than the cap; the connection must close.
    TooLong,
    /// More requests came while a tool ran than may wait; the connection must close.
    TooManyWaiting,
    /// The connection failed.
    Io,
}

/// Reads newline-delimited frames from a connection, at most the cap each.
struct FrameReader {
    decoder: FrameDecoder,
    chunk: Vec<u8>,
}

impl FrameReader {
    fn new(cap: usize) -> Self {
        Self {
            decoder: FrameDecoder::new(cap),
            chunk: vec![0; READ_CHUNK],
        }
    }

    /// The next frame, or `None` at the end of the connection. Cancel-safe: bytes read are
    /// kept in the decoder.
    async fn next<S: AsyncRead + Unpin>(
        &mut self,
        stream: &mut S,
    ) -> Result<Option<Vec<u8>>, ReadError> {
        loop {
            match self.decoder.next_frame() {
                Ok(Some(frame)) => return Ok(Some(frame)),
                Ok(None) => {}
                Err(_) => return Err(ReadError::TooLong),
            }
            match stream.read(&mut self.chunk).await {
                // A partial frame at the end of the connection is dropped: nobody will read
                // an answer to it.
                Ok(0) => return Ok(None),
                Ok(n) => self.decoder.feed(&self.chunk[..n]),
                Err(_) => return Err(ReadError::Io),
            }
        }
    }
}

/// The most requests that may wait while a tool runs on their connection.
const MOST_WAITING: usize = 1000;

/// A request that waits for its turn.
struct Waiting {
    frame: Vec<u8>,
    /// Asked to stop once a `cancel` came after it, or the connection is over.
    stop: Stop,
}

/// The requests of a connection, in the order they came, which can be read while one runs.
struct Inbox {
    reader: FrameReader,
    waiting: VecDeque<Waiting>,
    /// How many bytes `waiting` holds.
    bytes: usize,
    /// The [`Waiting::stop`] of every request since the last `cancel`: one for all of them, so that
    /// a `cancel` costs the same however many wait.
    stop: Stop,
    /// Why nothing more is read, once that is so.
    ended: Option<Result<(), ReadError>>,
    /// The most bytes that may wait.
    most_bytes: usize,
}

impl Inbox {
    fn new(reader: FrameReader, most_bytes: usize) -> Self {
        Self {
            reader,
            waiting: VecDeque::new(),
            bytes: 0,
            stop: Stop::default(),
            ended: None,
            most_bytes,
        }
    }

    /// The next request, or `None` at the end of the connection. Cancel-safe. A `cancel` that comes
    /// now has nothing to cancel.
    async fn next<S: AsyncRead + Unpin>(
        &mut self,
        stream: &mut S,
    ) -> Result<Option<Waiting>, ReadError> {
        loop {
            if let Some(next) = self.waiting.pop_front() {
                self.bytes -= next.frame.len();
                return Ok(Some(next));
            }
            if let Some(ended) = self.ended.take() {
                return ended.map(|()| None);
            }
            self.read(stream).await;
        }
    }

    /// Reads one frame. A `cancel` asks every request before it to stop, and so does the end of the
    /// connection, since nobody is left to hear how they end. More requests than may wait end it
    /// too: a `cancel` behind them could only be found by keeping them all. Cancel-safe.
    async fn read<S: AsyncRead + Unpin>(&mut self, stream: &mut S) {
        match self.reader.next(stream).await {
            Ok(Some(frame)) if Cancel::is(&frame) => {
                std::mem::take(&mut self.stop).ask(CANCEL_REQUESTED);
            }
            Ok(Some(frame)) => {
                let bytes = self.bytes + frame.len();
                if self.waiting.len() == MOST_WAITING || bytes > self.most_bytes {
                    self.ended = Some(Err(ReadError::TooManyWaiting));
                } else {
                    self.bytes = bytes;
                    let stop = self.stop.clone();
                    self.waiting.push_back(Waiting { frame, stop });
                }
            }
            Ok(None) | Err(ReadError::Io) => self.ended = Some(Ok(())),
            Err(err) => self.ended = Some(Err(err)),
        }
        if self.ended.is_some() {
            self.stop.ask(CANCEL_REQUESTED);
        }
    }
}

/// Runs a request that runs a tool, reading the connection meanwhile (decision 0017 rules 5 to 7).
/// Its result comes at most [`STOP_SECONDS`] after it is asked to stop, and otherwise by its
/// deadline, or by that of the tool it runs for a skill: if the tool's own work goes on after that, it does so by itself, and its result is
/// dropped. Once a tool starts to send its change it is waited
/// for, since only it can say what is there now, or that nobody can.
async fn run_tool<S: AsyncRead + Unpin>(
    stream: &mut S,
    inbox: &mut Inbox,
    daemon_stop: &mut StopSignal,
    dispatcher: &Dispatcher,
    call: ToolCall,
    stop: &Stop,
    mut run: tokio::task::JoinHandle<OperationResult>,
) -> Result<OperationResult, tokio::task::JoinError> {
    let mut give_up = tokio::time::Instant::now() + call.deadline;
    let mut asked = false;
    let mut may_give_up = true;
    let gate = call.gate.clone();
    loop {
        if !asked && stop.asked().is_some() {
            asked = true;
            let soon = Duration::from_secs(STOP_SECONDS.into());
            give_up = give_up.min(tokio::time::Instant::now() + soon);
        }
        tokio::select! {
            biased;
            ran = &mut run => return ran,
            () = tokio::time::sleep_until(give_up), if may_give_up => {
                may_give_up = call.gate.give_up();
                if may_give_up {
                    return Ok(dispatcher.given_up(call, stop));
                }
            }
            () = gate.until_started() => {
                if let Some(tool) = gate.started() {
                    give_up = give_up.min(tool.give_up_at);
                }
            }
            () = stopped(daemon_stop), if !asked => stop.ask(DAEMON_STOPPING),
            () = inbox.read(stream), if inbox.ended.is_none() => {}
        }
    }
}

async fn write_frame<S: AsyncWrite + Unpin, T: Serialize>(stream: &mut S, value: &T) -> bool {
    let Ok(bytes) = encode_frame(value) else {
        return false;
    };
    stream.write_all(&bytes).await.is_ok() && stream.flush().await.is_ok()
}

/// Sends `value` as the last frame, then closes with [`linger`].
async fn write_last<S: AsyncRead + AsyncWrite + Unpin, T: Serialize>(mut stream: S, value: &T) {
    if write_frame(&mut stream, value).await {
        linger(stream).await;
    }
}

/// Closes a connection gently: stops writing, then reads and drops what the client still sends
/// until it closes, for at most [`LINGER`]. Closing a socket with unread bytes can reset it and
/// lose the last frame sent, and a named pipe's last write finishes in the background, so
/// this gives the client time to read it.
async fn linger<S: AsyncRead + AsyncWrite + Unpin>(mut stream: S) {
    let _ = stream.shutdown().await;
    let mut sink = vec![0; READ_CHUNK];
    let _ = tokio::time::timeout(LINGER, async {
        while let Ok(n) = stream.read(&mut sink).await {
            if n == 0 {
                break;
            }
        }
    })
    .await;
}

/// One connection, until it closes or the daemon stops. Once the time of a stopping daemon's requests
/// is up it ends wherever it is: its client then hears what can be said of its running request
/// ([`crate::early`]), or nothing if the operation itself still works, since only it can say what it
/// did.
async fn connection(
    mut stream: Stream,
    dispatcher: Arc<Dispatcher>,
    stop: StopSignal,
    options: ChannelOptions,
) {
    let running = Running::default();
    let over = time_is_up(stop.clone(), options.drain_timeout);
    tokio::select! {
        biased;
        () = converse(&mut stream, &dispatcher, stop, options, &running) => return,
        () = over => {}
    }
    let Some((early, gate)) = running.take() else {
        return;
    };
    let Some(result) = early.take() else {
        eprintln!(
            "betterstudio-daemon: requests still running after {} s were stopped",
            options.drain_timeout.as_secs()
        );
        return;
    };
    let result = dispatcher.given_early(result, &gate);
    // The daemon may exit next, so this doesn't leave the answer to the background, nor does it wait
    // for the client to close: that would hold the stop up for as long as the client stays.
    let told = tokio::time::timeout(options.last_words, async {
        if write_frame(&mut stream, &result).await {
            delivered(&stream).await;
        }
    })
    .await;
    if told.is_err() {
        cut_off(&stream);
    }
}

/// A connection's handshake, then its requests until it closes or the daemon stops.
async fn converse<S: AsyncRead + AsyncWrite + Unpin>(
    stream: &mut S,
    dispatcher: &Arc<Dispatcher>,
    mut stop: StopSignal,
    options: ChannelOptions,
    running: &Running,
) {
    let mut reader = FrameReader::new(options.max_frame_bytes);
    let first = tokio::select! {
        biased;
        _ = stopped(&mut stop) => return,
        frame = tokio::time::timeout(options.hello_timeout, reader.next(stream)) => frame,
    };
    let Ok(first) = first else {
        let refusal = refused(error(
            ErrorCode::InvalidRequest,
            &format!(
                "no hello within {} s of connecting",
                options.hello_timeout.as_secs_f64()
            ),
        ));
        write_last(stream, &refusal).await;
        return;
    };
    let frame = match first {
        Ok(Some(frame)) => frame,
        Ok(None) | Err(ReadError::Io | ReadError::TooManyWaiting) => return,
        Err(ReadError::TooLong) => {
            let refusal = refused(error(
                ErrorCode::InvalidRequest,
                &format!("the hello is longer than {} bytes", options.max_frame_bytes),
            ));
            write_last(stream, &refusal).await;
            return;
        }
    };

    let opened = {
        let dispatcher = Arc::clone(dispatcher);
        tokio::task::spawn_blocking(move || handshake(&dispatcher, &frame)).await
    };
    let opened = match opened {
        Ok(Ok(opened)) => opened,
        Ok(Err(err)) => {
            write_last(stream, &refused(err)).await;
            return;
        }
        Err(_) => {
            let err = error(
                ErrorCode::Internal,
                "opening the session failed unexpectedly",
            );
            write_last(stream, &refused(err)).await;
            return;
        }
    };
    let (peer, welcome) = match opened {
        Opened::Session(session) => {
            let welcome = HelloReply::Welcome(Welcome {
                protocol_version: PROTOCOL_VERSION,
                session: session.id().clone(),
                project: session.project_id().clone(),
                access: session.access(),
                envelope_version: ENVELOPE_VERSION,
                daemon_version: DAEMON_VERSION.to_string(),
                max_frame_bytes: options.max_frame_bytes as u64,
                roots_outside_project: session.project().roots_outside_folder(),
                daemon_run: Some(dispatcher.state().daemon_run().to_string()),
            });
            let guard = SessionGuard {
                session,
                dispatcher: Arc::clone(dispatcher),
            };
            (Peer::Session(guard), welcome)
        }
        Opened::Control(control) => {
            let welcome = HelloReply::ControlWelcome(ControlWelcome {
                protocol_version: PROTOCOL_VERSION,
                connection: control.id().clone(),
                envelope_version: ENVELOPE_VERSION,
                daemon_version: DAEMON_VERSION.to_string(),
                max_frame_bytes: options.max_frame_bytes as u64,
            });
            (Peer::Control(control), welcome)
        }
    };
    if !write_frame(stream, &welcome).await {
        return;
    }

    let mut inbox = Inbox::new(reader, options.max_frame_bytes);
    loop {
        // A request that was running when the daemon began to stop has had its answer; stop
        // before reading another.
        if stop.borrow().is_some() {
            drop(peer);
            linger(stream).await;
            return;
        }
        let next = tokio::select! {
            biased;
            _ = stopped(&mut stop) => None,
            frame = inbox.next(stream) => Some(frame),
        };
        let Some(next) = next else {
            drop(peer);
            linger(stream).await;
            return;
        };
        match next {
            Ok(Some(Waiting { frame, stop: halt })) => {
                #[cfg(feature = "test-support")]
                let cut = test_cut::cut_for(&peer, &frame);
                #[cfg(feature = "test-support")]
                if cut == Some(test_cut::Cut::During)
                    && let Peer::Session(guard) = &peer
                {
                    // Run the request to its end without waiting, and close the connection now.
                    let dispatcher = Arc::clone(dispatcher);
                    let session = Arc::clone(&guard.session);
                    tokio::task::spawn_blocking(move || dispatcher.handle(&session, &frame));
                    return;
                }
                let ran = {
                    let dispatcher = Arc::clone(dispatcher);
                    match &peer {
                        Peer::Session(guard) => {
                            let session = Arc::clone(&guard.session);
                            let tool = dispatcher.tool_run(&frame);
                            let asked = halt.clone();
                            let gate = tool.as_ref().map(|t| t.gate.clone()).unwrap_or_default();
                            let early = EarlyAnswer::default();
                            running.set(Some((early.clone(), gate.clone())));
                            let runner = Arc::clone(&dispatcher);
                            let run = tokio::task::spawn_blocking(move || {
                                runner.handle_tool(&session, &frame, &asked, &gate, &early)
                            });
                            let ran = match tool {
                                Some(call) => {
                                    run_tool(
                                        stream,
                                        &mut inbox,
                                        &mut stop,
                                        &dispatcher,
                                        call,
                                        &halt,
                                        run,
                                    )
                                    .await
                                }
                                None => run.await,
                            };
                            // It has its own answer now, and the client may already hear it.
                            running.set(None);
                            ran
                        }
                        Peer::Control(control) => {
                            let control = Arc::clone(control);
                            tokio::task::spawn_blocking(move || {
                                dispatcher.handle_control(&control, &frame)
                            })
                            .await
                        }
                    }
                };
                let result = ran.unwrap_or_else(|_| {
                    dispatch::unreadable_request(
                        ErrorCode::Internal,
                        "the request stopped unexpectedly (a bug in BetterStudio); it may have \
                         made changes, so read back before retrying",
                    )
                });
                #[cfg(feature = "test-support")]
                if cut == Some(test_cut::Cut::After) {
                    // The request ran to its end and its key holds the result; the answer is
                    // never written.
                    return;
                }
                if !write_frame(stream, &result).await {
                    return;
                }
            }
            Ok(None) | Err(ReadError::Io) => return,
            Err(err @ (ReadError::TooLong | ReadError::TooManyWaiting)) => {
                let most = options.max_frame_bytes;
                let why = if matches!(err, ReadError::TooLong) {
                    format!(
                        "a frame is longer than {most} bytes; the connection closes because the \
                         next frame's start can't be found"
                    )
                } else {
                    format!(
                        "more than {MOST_WAITING} requests or {most} bytes came while a tool ran; \
                         the tool was cancelled, and the connection closes because the rest wasn't \
                         read"
                    )
                };
                let result = dispatch::unreadable_request(ErrorCode::InvalidRequest, &why);
                drop(peer);
                write_last(stream, &result).await;
                return;
            }
        }
    }
}

/// Reads a first frame and opens what it asks for (decision 0006 rules 4, 6 and 8). A `hello`:
/// the protocol version, its fields, an absolute `project_root` holding a project file, and no
/// other open folder with the same project ID, then a session. A `control_hello`: the protocol
/// version and its fields, then a control connection. Either is refused once the daemon is
/// stopping.
fn handshake(dispatcher: &Dispatcher, frame: &[u8]) -> Result<Opened, OperationError> {
    let text = std::str::from_utf8(frame)
        .map_err(|_| error(ErrorCode::InvalidRequest, "the hello isn't UTF-8"))?;
    let opening = parse_opening(text).map_err(|err| {
        let code = match err {
            HelloError::UnsupportedVersion(_) => ErrorCode::UnsupportedVersion,
            HelloError::NotHello | HelloError::Malformed(_) => ErrorCode::InvalidRequest,
        };
        error(code, &err.to_string())
    })?;
    let sessions = dispatcher.state().sessions();
    let hello = match opening {
        Opening::Project(hello) => hello,
        Opening::Control(control) => {
            if sessions.is_stopping() {
                return Err(stopping_error());
            }
            let client = ClientInfo {
                name: control.client.name,
                version: control.client.version,
            };
            return Ok(Opened::Control(Arc::new(ControlConnection::new(client))));
        }
    };
    let root = Path::new(&hello.project_root);
    if !root.is_absolute() {
        return Err(error(
            ErrorCode::InvalidRequest,
            "project_root must be an absolute path",
        ));
    }
    let project = Project::open(root).map_err(|err| err.to_operation_error())?;
    // `daemon.status` shows it to people, so it is cleaned here, whichever client sent it.
    let ClientName { name, version } = hello.client.cleaned();
    let client = ClientInfo { name, version };
    // The session table refuses once the daemon is stopping.
    let session = sessions.open(Arc::new(project), hello.access, hello.scope, client)?;
    if hello.reopened {
        session.revisions().start_over();
    }
    Ok(Opened::Session(session))
}

fn refused(error: OperationError) -> HelloReply {
    HelloReply::Refused(Refusal { error })
}

fn error(code: ErrorCode, message: &str) -> OperationError {
    OperationError {
        code,
        message: message.to_string(),
        resource: None,
        details: None,
        retriable: false,
    }
}

/// Test-only (the `test-support` feature; never in a shipped daemon): cuts a session's
/// connection around one request, as a broken network would, so the front doors' resend rule
/// (decision 0010 rule 19) can be tested against a real daemon. `BETTERSTUDIO_TEST_CUT=<operation>
/// :after` closes the connection once that operation's handler has finished, without writing
/// its result (its idempotency key holds it); `<operation>:during` starts the handler and closes
/// the connection at once, leaving it running. Each acts on the first such request (not a dry
/// run) in the daemon's life, once.
#[cfg(feature = "test-support")]
mod test_cut {
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::Peer;

    /// The environment variable that asks for a cut.
    const VAR: &str = "BETTERSTUDIO_TEST_CUT";

    /// When to cut.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(super) enum Cut {
        After,
        During,
    }

    /// The cut to make for `frame` on `peer`, if this is the request the variable names and no
    /// cut was made yet.
    pub(super) fn cut_for(peer: &Peer, frame: &[u8]) -> Option<Cut> {
        static DONE: AtomicBool = AtomicBool::new(false);
        if !matches!(peer, Peer::Session(_)) || DONE.load(Ordering::SeqCst) {
            return None;
        }
        let wanted = std::env::var(VAR).ok()?;
        let (operation, when) = wanted.split_once(':')?;
        let cut = match when {
            "after" => Cut::After,
            "during" => Cut::During,
            _ => return None,
        };
        let request: serde_json::Value = serde_json::from_slice(frame).ok()?;
        let named = request["operation"]["name"].as_str() == Some(operation);
        let dry_run = request["dry_run"].as_bool().unwrap_or(false);
        if !named || dry_run || DONE.swap(true, Ordering::SeqCst) {
            return None;
        }
        eprintln!("betterstudio-daemon: test cut: closing the connection {when} {operation}");
        Some(cut)
    }
}

#[cfg(test)]
pub(crate) mod tests;
