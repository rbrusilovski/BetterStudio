//! A client for the BetterStudio daemon's channel (decision 0006 rules 2 and 4): connect to its
//! address, send a `hello`, get a `welcome` or a refusal, then send requests and read results,
//! with a timeout on every read.
//!
//! Before it sends anything, the client checks that it reached its own user's daemon (decision
//! 0006 rule 3): on macOS and Linux the socket's folder must be a real folder owned by this user
//! with mode 0700, and the process that accepted the connection must run as this user (its peer
//! credentials). On Windows the process serving the pipe must run as this user: its token's
//! user SID, found through `GetNamedPipeServerProcessId`, must be this user's SID. Otherwise it
//! refuses with [`ClientError::Untrusted`].
//!
//! Two kinds of connection (decision 0006 rules 4 and 8):
//!
//! - [`Client::connect`] sends a `hello` and opens a project session. This is what agents use,
//!   through the MCP server (1.5) or the CLI (1.4).
//! - [`Client::connect_control`] sends a `control_hello` and opens a [`ControlClient`]: no
//!   project, no session, only `daemon.*` operations, and it may always send `daemon.shutdown`.
//!   It is for the CLI's `daemon stop` (1.4), run by the person. **The MCP server (1.5) must
//!   never open one:** an agent that wants to stop the daemon does it from its own `read_write`
//!   session, which the daemon allows only while no other session is open. This guards against
//!   accidents, not attacks: any process of the same user can kill the daemon.
//!
//! This is what the CLI (1.4) and the MCP server (1.5) build on. It depends on
//! `betterstudio-protocol`, tokio and, on Windows, `windows-sys` (through
//! [`crate::windows`]), never on `betterstudio-core`: clients reach the daemon only through the
//! channel.
//!
//! ```no_run
//! # async fn example() -> Result<(), betterstudio_sdk::client::ClientError> {
//! use betterstudio_protocol::AccessLevel;
//! use betterstudio_protocol::channel::{ClientName, Hello};
//! use betterstudio_sdk::client::{Client, DEFAULT_TIMEOUT, default_address};
//!
//! let client_name = ClientName { name: "example".into(), version: "0.1.0".into() };
//! let hello = Hello::new(client_name, "/work/my-game", AccessLevel::ReadOnly);
//! let mut client = Client::connect(&default_address().await?, &hello, DEFAULT_TIMEOUT).await?;
//! let request = client.request("project.info", 1, serde_json::json!({}));
//! let result = client.call(&request).await?;
//! println!("{:?}", result.status);
//! # Ok(())
//! # }
//! ```

use std::fmt;
use std::io;
use std::pin::Pin;
use std::time::Duration;

use betterstudio_protocol::channel::{
    Address, AddressEnv, AddressError, AddressOs, AddressUser, CONTROL_PROJECT, Cancel, ClientName,
    ControlHello, ControlWelcome, FrameDecoder, Hello, HelloReply, MAX_FRAME_BYTES,
    UNREADABLE_OPERATION, Welcome, encode_frame, resolve_address,
};
use betterstudio_protocol::{
    ENVELOPE_VERSION, EnvelopeError, Operation, OperationError, OperationName, OperationResult,
    OperationVersion, ProjectId, Request, SessionId,
};
use serde_json::Value;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

/// How long a read waits for the daemon unless the caller says otherwise.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);

/// How many bytes one read takes from the connection.
const READ_CHUNK: usize = 64 * 1024;

/// Why a client call failed.
#[derive(Debug)]
pub enum ClientError {
    /// No address could be worked out.
    Address(AddressError),
    /// Connecting, reading or writing failed. Connecting fails this way when no daemon runs.
    Io(io::Error),
    /// The daemon didn't answer in time.
    Timeout,
    /// The daemon closed the connection, or an earlier timeout, channel failure, frame over the
    /// cap or out-of-step result left this connection unusable. Reconnect to go on.
    Closed,
    /// The daemon sent a frame longer than the cap.
    FrameTooLong,
    /// The daemon refused the handshake; no session was opened.
    Refused(OperationError),
    /// The address isn't safe, or what answered there isn't this user's daemon, so nothing was
    /// sent (decision 0006 rule 3).
    Untrusted(String),
    /// The daemon sent something that isn't a valid frame of the kind expected.
    Malformed(String),
    /// The daemon answered a request with a result for another operation, so the connection is
    /// out of step and is closed.
    WrongResult {
        /// The operation the request named.
        expected: Operation,
        /// The operation the result named.
        got: Operation,
    },
}

impl fmt::Display for ClientError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ClientError::Address(err) => write!(f, "{err}"),
            ClientError::Io(err) => write!(f, "the daemon's channel failed: {err}"),
            ClientError::Timeout => write!(f, "the daemon didn't answer in time"),
            ClientError::Closed => write!(f, "the daemon closed the connection"),
            ClientError::FrameTooLong => write!(f, "the daemon sent a frame over the cap"),
            ClientError::Refused(err) => {
                let code = serde_json::to_value(err.code).unwrap_or(Value::Null);
                write!(
                    f,
                    "the daemon refused the connection ({}): {}",
                    code.as_str().unwrap_or("unknown"),
                    err.message
                )
            }
            ClientError::Malformed(reason) => write!(f, "the daemon sent a bad frame: {reason}"),
            ClientError::Untrusted(reason) => write!(
                f,
                "refusing the daemon's address, which may not be this user's daemon: {reason}"
            ),
            ClientError::WrongResult { expected, got } => write!(
                f,
                "the daemon answered {} version {} with a result for {} version {}; the \
                 connection is closed",
                expected.name.as_str(),
                expected.version.get(),
                got.name.as_str(),
                got.version.get()
            ),
        }
    }
}

impl std::error::Error for ClientError {}

impl From<io::Error> for ClientError {
    fn from(err: io::Error) -> Self {
        ClientError::Io(err)
    }
}

/// The daemon's address for this user (decision 0006 rule 2): `BETTERSTUDIO_DAEMON_ADDR` if
/// set, otherwise the OS default: on Windows `\\.\pipe\betterstudio-<SID>`, from the current
/// user's SID, the same name the daemon computes.
pub async fn default_address() -> Result<Address, ClientError> {
    resolve_default(&AddressEnv::from_process()).await
}

/// This process's effective user ID. std has no safe `geteuid`: the peer credentials of a
/// socket pair this process holds both ends of are its own.
#[cfg(unix)]
pub fn current_uid() -> io::Result<u32> {
    let (ours, _other) = tokio::net::UnixStream::pair()?;
    Ok(ours.peer_cred()?.uid())
}

#[cfg(unix)]
async fn resolve_default(env: &AddressEnv) -> Result<Address, ClientError> {
    let uid = current_uid()?;
    resolve_address(AddressOs::current(), env, AddressUser::Uid(uid)).map_err(ClientError::Address)
}

/// Whether a daemon socket's folder is safe to connect through (decision 0006 rule 3): a real
/// folder (not a link), owned by `own_uid`, with mode 0700, so no other user can have put the
/// socket there or swap it. Checked for the default address and for `BETTERSTUDIO_DAEMON_ADDR`.
#[cfg(unix)]
pub fn check_socket_folder(meta: &std::fs::Metadata, own_uid: u32) -> Result<(), ClientError> {
    use std::os::unix::fs::MetadataExt;
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return Err(ClientError::Untrusted(
            "the socket's folder isn't a real folder (it may be a link)".into(),
        ));
    }
    if meta.uid() != own_uid {
        return Err(ClientError::Untrusted(
            "the socket's folder belongs to another user".into(),
        ));
    }
    let mode = meta.mode() & 0o7777;
    if mode != 0o700 {
        return Err(ClientError::Untrusted(format!(
            "the socket's folder has mode {mode:o}, not 700, so other users may reach it"
        )));
    }
    Ok(())
}

/// Whether the process that accepted the connection runs as this user (decision 0006 rule 3).
#[cfg(unix)]
pub fn check_server_uid(own_uid: u32, server_uid: u32) -> Result<(), ClientError> {
    if own_uid == server_uid {
        Ok(())
    } else {
        Err(ClientError::Untrusted(
            "the process listening there runs as another user".into(),
        ))
    }
}

/// Whether the process serving the pipe runs as this user (decision 0006 rule 3): its user SID,
/// `server_sid`, must be `own_sid`. SID strings from Windows are canonical, so they compare as
/// text.
#[cfg(windows)]
pub fn check_server_sid(own_sid: &str, server_sid: &str) -> Result<(), ClientError> {
    if own_sid == server_sid {
        Ok(())
    } else {
        Err(ClientError::Untrusted(
            "the process serving the pipe runs as another user".into(),
        ))
    }
}

#[cfg(windows)]
async fn resolve_default(env: &AddressEnv) -> Result<Address, ClientError> {
    let sid = crate::windows::current_user_sid()?;
    resolve_address(AddressOs::current(), env, AddressUser::Sid(&sid)).map_err(ClientError::Address)
}

trait Stream: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Stream for T {}

/// A raw connection to the daemon: frames in and out, no handshake. Most callers want
/// [`Client`]; this is for tools and tests that need to send what a [`Client`] wouldn't.
///
/// After a [`ClientError::Timeout`], [`ClientError::Io`], [`ClientError::FrameTooLong`] or
/// [`ClientError::Closed`], the connection is broken: half a frame may be on the wire, or a late
/// answer may still come and be taken for the next one. Every later call returns
/// [`ClientError::Closed`]; reconnect to go on.
pub struct Connection {
    stream: Pin<Box<dyn Stream>>,
    decoder: FrameDecoder,
    chunk: Vec<u8>,
    timeout: Duration,
    broken: bool,
}

impl fmt::Debug for Connection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Connection")
            .field("timeout", &self.timeout)
            .field("broken", &self.broken)
            .finish_non_exhaustive()
    }
}

impl Connection {
    /// Connects to `address`, waiting at most `timeout`.
    pub async fn open(address: &Address, timeout: Duration) -> Result<Self, ClientError> {
        let stream = tokio::time::timeout(timeout, open_stream(address))
            .await
            .map_err(|_| ClientError::Timeout)??;
        Ok(Self {
            stream,
            decoder: FrameDecoder::new(MAX_FRAME_BYTES),
            chunk: vec![0; READ_CHUNK],
            timeout,
            broken: false,
        })
    }

    /// Whether an earlier error left this connection unusable; every call then returns
    /// [`ClientError::Closed`].
    pub fn is_broken(&self) -> bool {
        self.broken
    }

    /// Marks the connection unusable: later calls return [`ClientError::Closed`].
    fn break_off(&mut self) {
        self.broken = true;
    }

    /// Passes `result` through, marking the connection broken if it is an error after which
    /// the stream can't be trusted to be in step.
    fn check<T>(&mut self, result: Result<T, ClientError>) -> Result<T, ClientError> {
        if let Err(
            ClientError::Timeout
            | ClientError::Io(_)
            | ClientError::FrameTooLong
            | ClientError::Closed,
        ) = &result
        {
            self.break_off();
        }
        result
    }

    /// Sends `bytes` and a `\n` as one frame. The bytes must not hold a `\n`.
    pub async fn send_frame(&mut self, bytes: &[u8]) -> Result<(), ClientError> {
        self.send_bytes(bytes).await?;
        self.send_bytes(b"\n").await
    }

    /// Sends `bytes` exactly as given, with no `\n` added, for a caller that frames them itself.
    pub async fn send_bytes(&mut self, bytes: &[u8]) -> Result<(), ClientError> {
        if self.broken {
            return Err(ClientError::Closed);
        }
        let sent = tokio::time::timeout(self.timeout, async {
            self.stream.write_all(bytes).await?;
            self.stream.flush().await
        })
        .await;
        let sent = match sent {
            Ok(Ok(())) => Ok(()),
            Ok(Err(err)) => Err(ClientError::Io(err)),
            Err(_) => Err(ClientError::Timeout),
        };
        self.check(sent)
    }

    /// Reads the next frame, without its `\n`, waiting at most the timeout.
    pub async fn read_frame(&mut self) -> Result<Vec<u8>, ClientError> {
        self.read_frame_within(self.timeout).await
    }

    /// Reads the next frame, without its `\n`, waiting at most `timeout` instead of the
    /// connection's own.
    pub async fn read_frame_within(&mut self, timeout: Duration) -> Result<Vec<u8>, ClientError> {
        if self.broken {
            return Err(ClientError::Closed);
        }
        let read = self.read_frame_inner(timeout).await;
        self.check(read)
    }

    async fn read_frame_inner(&mut self, timeout: Duration) -> Result<Vec<u8>, ClientError> {
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            match self.decoder.next_frame() {
                Ok(Some(frame)) => return Ok(frame),
                Ok(None) => {}
                Err(_) => return Err(ClientError::FrameTooLong),
            }
            let read = tokio::time::timeout_at(deadline, self.stream.read(&mut self.chunk))
                .await
                .map_err(|_| ClientError::Timeout)?;
            match read {
                Ok(0) => return Err(ClientError::Closed),
                Ok(n) => self.decoder.feed(&self.chunk[..n]),
                Err(err) => return Err(ClientError::Io(err)),
            }
        }
    }

    /// Reads the next frame as a result envelope, checked with `OperationResult::from_json`.
    pub async fn read_result(&mut self) -> Result<OperationResult, ClientError> {
        let frame = self.read_frame().await?;
        let text = std::str::from_utf8(&frame)
            .map_err(|_| ClientError::Malformed("a result isn't UTF-8".into()))?;
        OperationResult::from_json(text).map_err(|err: EnvelopeError| {
            ClientError::Malformed(format!("an invalid result: {err}"))
        })
    }

    /// Sends `hello` and reads the daemon's answer: a [`Client`] with its session, or
    /// [`ClientError::Refused`].
    pub async fn handshake(mut self, hello: &Hello) -> Result<Client, ClientError> {
        let bytes = encode_frame(hello).map_err(|err| ClientError::Malformed(err.to_string()))?;
        match self.send_opening(&bytes).await? {
            HelloReply::Welcome(welcome) => Ok(Client {
                connection: self,
                welcome,
            }),
            HelloReply::Refused(refusal) => Err(ClientError::Refused(refusal.error)),
            HelloReply::ControlWelcome(_) => Err(ClientError::Malformed(
                "the daemon answered a hello with a control_welcome".into(),
            )),
        }
    }

    /// Sends `hello` and reads the daemon's answer: a [`ControlClient`], or
    /// [`ClientError::Refused`]. Only for a tool the person runs (the CLI); never for the MCP
    /// server or another agent front door (see the module documentation).
    pub async fn control_handshake(
        mut self,
        hello: &ControlHello,
    ) -> Result<ControlClient, ClientError> {
        let bytes = encode_frame(hello).map_err(|err| ClientError::Malformed(err.to_string()))?;
        match self.send_opening(&bytes).await? {
            HelloReply::ControlWelcome(welcome) => Ok(ControlClient {
                connection: self,
                welcome,
            }),
            HelloReply::Refused(refusal) => Err(ClientError::Refused(refusal.error)),
            HelloReply::Welcome(_) => Err(ClientError::Malformed(
                "the daemon answered a control_hello with a welcome".into(),
            )),
        }
    }

    /// Sends an encoded first frame and reads the reply.
    async fn send_opening(&mut self, bytes: &[u8]) -> Result<HelloReply, ClientError> {
        self.send_bytes(bytes).await?;
        let frame = self.read_frame().await?;
        let text = std::str::from_utf8(&frame)
            .map_err(|_| ClientError::Malformed("the hello reply isn't UTF-8".into()))?;
        HelloReply::from_json(text)
            .map_err(|err| ClientError::Malformed(format!("an invalid hello reply: {err}")))
    }

    /// Sends `request` and reads its result, checked with `OperationResult::from_json`. The
    /// result must name the request's operation and version, or `daemon.unreadable_request`
    /// version 1; anything else breaks the connection.
    async fn call(&mut self, request: &Request) -> Result<OperationResult, ClientError> {
        self.call_raw(request).await.map(|raw| raw.result)
    }

    /// As [`Connection::call`], also keeping the result's frame exactly as the daemon sent it.
    async fn call_raw(&mut self, request: &Request) -> Result<RawResult, ClientError> {
        self.call_raw_within(request, self.timeout).await
    }

    /// As [`Connection::call_raw`], waiting at most `timeout` for the result.
    async fn call_raw_within(
        &mut self,
        request: &Request,
        timeout: Duration,
    ) -> Result<RawResult, ClientError> {
        self.call_raw_until(request, timeout, std::future::pending())
            .await
    }

    /// As [`Connection::call_raw_within`], sending a [`Cancel`] once `cancel` is done.
    async fn call_raw_until(
        &mut self,
        request: &Request,
        timeout: Duration,
        cancel: impl Future<Output = ()>,
    ) -> Result<RawResult, ClientError> {
        let bytes = encode_frame(request).map_err(|err| ClientError::Malformed(err.to_string()))?;
        self.send_bytes(&bytes).await?;
        let until = tokio::time::Instant::now() + timeout;
        // Reading can be dropped halfway: what has come is kept in the decoder.
        let answered = tokio::select! {
            biased;
            frame = self.read_frame_within(timeout) => Some(frame?),
            () = cancel => None,
        };
        let frame = match answered {
            Some(frame) => frame,
            None => {
                let bytes = encode_frame(&Cancel::default()).expect("a cancel always serializes");
                // Whether it arrived shows in the answer. A daemon that has just closed the
                // connection may have left its answer there, so a failure here isn't the end.
                let _ = tokio::time::timeout(self.timeout, async {
                    self.stream.write_all(&bytes).await?;
                    self.stream.flush().await
                })
                .await;
                let left = until.saturating_duration_since(tokio::time::Instant::now());
                self.read_frame_within(left).await?
            }
        };
        let text = String::from_utf8(frame)
            .map_err(|_| ClientError::Malformed("a result isn't UTF-8".into()))?;
        let result = OperationResult::from_json(&text).map_err(|err: EnvelopeError| {
            ClientError::Malformed(format!("an invalid result: {err}"))
        })?;
        let unreadable = result.operation.name.as_str() == UNREADABLE_OPERATION
            && result.operation.version.get() == 1;
        if result.operation != request.operation && !unreadable {
            self.break_off();
            return Err(ClientError::WrongResult {
                expected: request.operation.clone(),
                got: result.operation,
            });
        }
        Ok(RawResult { result, text })
    }
}

/// A result as the daemon sent it: checked and parsed, and the frame's text unchanged, so a
/// front door can print exactly what the daemon said (decision 0008 rule 5).
#[derive(Debug, Clone)]
pub struct RawResult {
    /// The result, checked with `OperationResult::from_json`.
    pub result: OperationResult,
    /// The result's frame as received, without its `\n`.
    pub text: String,
}

/// A request for `name` at `version` with `input`, carrying `project` and `session`.
pub(crate) fn new_request(
    project: ProjectId,
    session: SessionId,
    name: &str,
    version: u32,
    input: Value,
) -> Request {
    Request {
        envelope_version: ENVELOPE_VERSION,
        project,
        session,
        operation: Operation {
            name: OperationName::parse(name).expect("a valid operation name"),
            version: OperationVersion::new(version).expect("a version above 0"),
        },
        input,
        expected_revision: None,
        scope: Vec::new(),
        dry_run: false,
        idempotency_key: None,
    }
}

#[cfg(unix)]
async fn open_stream(address: &Address) -> Result<Pin<Box<dyn Stream>>, ClientError> {
    match address {
        Address::Socket(path) => {
            let own_uid = current_uid()?;
            let path = std::path::Path::new(path);
            let folder = path
                .parent()
                .filter(|folder| !folder.as_os_str().is_empty())
                .ok_or_else(|| ClientError::Untrusted("the socket path has no folder".into()))?;
            // A missing folder means no daemon: report it as connecting would.
            let meta = std::fs::symlink_metadata(folder)?;
            check_socket_folder(&meta, own_uid)?;
            let stream = tokio::net::UnixStream::connect(path).await?;
            check_server_uid(own_uid, stream.peer_cred()?.uid())?;
            Ok(Box::pin(stream))
        }
        Address::Pipe(_) => Err(ClientError::Io(io::Error::new(
            io::ErrorKind::InvalidInput,
            "a named pipe address on Unix",
        ))),
    }
}

#[cfg(windows)]
async fn open_stream(address: &Address) -> Result<Pin<Box<dyn Stream>>, ClientError> {
    use tokio::net::windows::named_pipe::ClientOptions;
    /// `ERROR_PIPE_BUSY`: every instance is taken; the daemon makes another at once.
    const ERROR_PIPE_BUSY: i32 = 231;
    let Address::Pipe(name) = address else {
        return Err(ClientError::Io(io::Error::new(
            io::ErrorKind::InvalidInput,
            "a socket address on Windows",
        )));
    };
    let own_sid = crate::windows::current_user_sid()?;
    loop {
        match ClientOptions::new().open(name) {
            Ok(pipe) => {
                let server_sid = crate::windows::pipe_server_user_sid(&pipe).map_err(|err| {
                    ClientError::Untrusted(format!(
                        "couldn't tell which user serves the pipe ({err})"
                    ))
                })?;
                check_server_sid(&own_sid, &server_sid)?;
                return Ok(Box::pin(pipe));
            }
            Err(err) if err.raw_os_error() == Some(ERROR_PIPE_BUSY) => {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            Err(err) => return Err(ClientError::Io(err)),
        }
    }
}

/// A connection with an open session: the daemon answered `welcome`.
#[derive(Debug)]
pub struct Client {
    connection: Connection,
    welcome: Welcome,
}

impl Client {
    /// Connects to `address` and sends `hello`. Every read waits at most `timeout`.
    pub async fn connect(
        address: &Address,
        hello: &Hello,
        timeout: Duration,
    ) -> Result<Self, ClientError> {
        Connection::open(address, timeout)
            .await?
            .handshake(hello)
            .await
    }

    /// Connects to `address` and opens a control connection (decision 0006 rules 4 and 8): no
    /// project, no session, only `daemon.*` operations, and `daemon.shutdown` always allowed.
    /// Every read waits at most `timeout`.
    ///
    /// For the CLI's `daemon stop` (1.4) and other tools the person runs. The MCP server (1.5)
    /// must never call this: agents stop the daemon only from a `read_write` session that is
    /// the only one open.
    pub async fn connect_control(
        address: &Address,
        client: ClientName,
        timeout: Duration,
    ) -> Result<ControlClient, ClientError> {
        Connection::open(address, timeout)
            .await?
            .control_handshake(&ControlHello::new(client))
            .await
    }

    /// The daemon's welcome: session, project, access granted, versions and frame cap.
    pub fn welcome(&self) -> &Welcome {
        &self.welcome
    }

    /// The session's ID.
    pub fn session(&self) -> &SessionId {
        &self.welcome.session
    }

    /// The project's ID.
    pub fn project(&self) -> &ProjectId {
        &self.welcome.project
    }

    /// A request for operation `name` at `version` with `input`, carrying this session and
    /// project. Panics if `name` isn't a valid operation name or `version` is 0: both are
    /// written by the caller, not read from outside.
    pub fn request(&self, name: &str, version: u32, input: Value) -> Request {
        new_request(
            self.welcome.project.clone(),
            self.welcome.session.clone(),
            name,
            version,
            input,
        )
    }

    /// Sends `request` and reads its result, checked with `OperationResult::from_json`.
    ///
    /// The result must name the request's operation and version, or
    /// `daemon.unreadable_request` version 1 (the daemon couldn't read it, decision 0006 rule
    /// 4); anything else means the connection is out of step, so it is broken and this returns
    /// [`ClientError::WrongResult`]. After a timeout the connection is broken too, so a late
    /// answer is never taken for the next request's.
    pub async fn call(&mut self, request: &Request) -> Result<OperationResult, ClientError> {
        self.connection.call(request).await
    }

    /// As [`Self::call`], also keeping the result's frame exactly as the daemon sent it.
    pub async fn call_raw(&mut self, request: &Request) -> Result<RawResult, ClientError> {
        self.connection.call_raw(request).await
    }

    /// As [`Self::call_raw`], waiting at most `timeout` for this one result instead of the
    /// connection's own timeout: the operation's deadline plus 10 s, which the front doors pick
    /// with `frontdoor::read_timeout` (decision 0010 rule 18). The connection's own timeout is
    /// unchanged for later calls.
    pub async fn call_raw_within(
        &mut self,
        request: &Request,
        timeout: Duration,
    ) -> Result<RawResult, ClientError> {
        self.connection.call_raw_within(request, timeout).await
    }

    /// As [`Self::call_raw_within`], for a request that runs a tool: once `cancel` is done, asks
    /// the daemon to stop the run (decision 0017). The result still comes, and says how it ended.
    pub async fn call_raw_until(
        &mut self,
        request: &Request,
        timeout: Duration,
        cancel: impl Future<Output = ()>,
    ) -> Result<RawResult, ClientError> {
        self.connection
            .call_raw_until(request, timeout, cancel)
            .await
    }

    /// The raw connection, to send frames a [`Request`] can't hold.
    pub fn connection(&mut self) -> &mut Connection {
        &mut self.connection
    }
}

/// A control connection: the daemon answered `control_welcome` (decision 0006 rules 4 and 8). It
/// has no project and no session and may run only `daemon.*` operations; anything else gets
/// `permission_denied`. Opened with [`Client::connect_control`].
#[derive(Debug)]
pub struct ControlClient {
    connection: Connection,
    welcome: ControlWelcome,
}

impl ControlClient {
    /// The daemon's control welcome: the connection's ID, versions and frame cap.
    pub fn welcome(&self) -> &ControlWelcome {
        &self.welcome
    }

    /// The connection's ID, which its requests carry as `session`.
    pub fn connection_id(&self) -> &SessionId {
        &self.welcome.connection
    }

    /// A request for operation `name` at `version` with `input`, carrying `project` `daemon`
    /// and this connection's ID as `session`. Panics if `name` isn't a valid operation name or
    /// `version` is 0.
    pub fn request(&self, name: &str, version: u32, input: Value) -> Request {
        let project = ProjectId::parse(CONTROL_PROJECT).expect("a valid project ID");
        new_request(
            project,
            self.welcome.connection.clone(),
            name,
            version,
            input,
        )
    }

    /// Sends `request` and reads its result, as [`Client::call`] does.
    pub async fn call(&mut self, request: &Request) -> Result<OperationResult, ClientError> {
        self.connection.call(request).await
    }

    /// As [`Self::call`], also keeping the result's frame exactly as the daemon sent it.
    pub async fn call_raw(&mut self, request: &Request) -> Result<RawResult, ClientError> {
        self.connection.call_raw(request).await
    }

    /// As [`Client::call_raw_within`]: waits at most `timeout` for this one result.
    pub async fn call_raw_within(
        &mut self,
        request: &Request,
        timeout: Duration,
    ) -> Result<RawResult, ClientError> {
        self.connection.call_raw_within(request, timeout).await
    }

    /// The raw connection, to send frames a [`Request`] can't hold.
    pub fn connection(&mut self) -> &mut Connection {
        &mut self.connection
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use betterstudio_protocol::AccessLevel;
    use betterstudio_protocol::channel::ClientName;
    use tokio::net::UnixListener;

    fn hello() -> Hello {
        let client = ClientName {
            name: "client-test".into(),
            version: "0.0.0".into(),
        };
        Hello::new(client, "/work/game", AccessLevel::ReadOnly)
    }

    /// A socket path in a fresh mode-0700 folder under `/tmp` (short enough for macOS), removed
    /// with its folder on drop.
    struct TempSocket(std::path::PathBuf);

    impl TempSocket {
        fn new() -> Self {
            Self::with_folder_mode(0o700)
        }

        fn with_folder_mode(mode: u32) -> Self {
            use std::os::unix::fs::PermissionsExt;
            static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
            let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let folder =
                std::path::PathBuf::from(format!("/tmp/bs-client-{}-{n}", std::process::id()));
            let _ = std::fs::remove_dir_all(&folder);
            std::fs::create_dir(&folder).unwrap();
            std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(mode)).unwrap();
            Self(folder.join("s.sock"))
        }

        fn address(&self) -> Address {
            Address::Socket(self.0.clone().into_os_string())
        }
    }

    impl Drop for TempSocket {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(self.0.parent().unwrap());
        }
    }

    #[tokio::test]
    async fn a_socket_folder_open_to_others_is_refused_before_connecting() {
        let socket = TempSocket::with_folder_mode(0o755);
        let listener = UnixListener::bind(&socket.0).unwrap();
        let err = Client::connect(&socket.address(), &hello(), DEFAULT_TIMEOUT)
            .await
            .unwrap_err();
        assert!(
            matches!(&err, ClientError::Untrusted(reason) if reason.contains("mode 755")),
            "{err}"
        );
        // Nothing reached the listener.
        let accepted = tokio::time::timeout(Duration::from_millis(100), listener.accept()).await;
        assert!(accepted.is_err(), "the client connected anyway");
    }

    #[tokio::test]
    async fn a_socket_folder_that_is_a_link_is_refused() {
        let real = TempSocket::new();
        let _listener = UnixListener::bind(&real.0).unwrap();
        let link = std::path::PathBuf::from(format!("{}-link", real.0.parent().unwrap().display()));
        let _ = std::fs::remove_file(&link);
        std::os::unix::fs::symlink(real.0.parent().unwrap(), &link).unwrap();
        let address = Address::Socket(link.join("s.sock").into_os_string());
        let err = Client::connect(&address, &hello(), DEFAULT_TIMEOUT)
            .await
            .unwrap_err();
        let _ = std::fs::remove_file(&link);
        assert!(
            matches!(&err, ClientError::Untrusted(reason) if reason.contains("link")),
            "{err}"
        );
    }

    #[tokio::test]
    async fn a_folder_or_server_of_another_user_is_refused() {
        // A second user can't be set up on a test machine; check the functions instead.
        let socket = TempSocket::new();
        let own = current_uid().unwrap();
        let meta = std::fs::symlink_metadata(socket.0.parent().unwrap()).unwrap();
        assert!(check_socket_folder(&meta, own).is_ok());
        let err = check_socket_folder(&meta, own.wrapping_add(1)).unwrap_err();
        assert!(
            matches!(&err, ClientError::Untrusted(reason) if reason.contains("another user")),
            "{err}"
        );
        assert!(check_server_uid(own, own).is_ok());
        let err = check_server_uid(own, own.wrapping_add(1)).unwrap_err();
        assert!(err.to_string().contains("another user"), "{err}");
        assert!(
            check_server_uid(own, 0).is_err() || own == 0,
            "not even root"
        );
    }

    /// A fake daemon that reads one frame, answers `reply` (if any) and keeps the connection
    /// open until the test ends.
    async fn fake_daemon(reply: Option<&'static str>) -> (TempSocket, Address) {
        let socket = TempSocket::new();
        let listener = UnixListener::bind(&socket.0).unwrap();
        let address = socket.address();
        tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut buffer = vec![0; 1024];
            let _ = stream.read(&mut buffer).await;
            if let Some(reply) = reply {
                stream.write_all(reply.as_bytes()).await.unwrap();
            }
            std::future::pending::<()>().await;
        });
        (socket, address)
    }

    const WELCOME: &str = "{\"type\":\"welcome\",\"protocol_version\":1,\"session\":\"s1\",\
        \"project\":\"p1\",\"access\":\"read_only\",\"envelope_version\":1,\
        \"daemon_version\":\"0.0.0\",\"max_frame_bytes\":16777216,\"roots_outside_project\":[]}\n";

    /// A succeeded result for operation `name`, version 1, as one frame.
    fn result_frame(name: &str) -> String {
        let status = if name == UNREADABLE_OPERATION {
            "\"status\":\"failed\",\"errors\":[{\"code\":\"invalid_request\",\"message\":\"x\"}]"
        } else {
            "\"status\":\"succeeded\""
        };
        format!(
            "{{\"envelope_version\":1,\"operation\":{{\"name\":\"{name}\",\"version\":1}},\
             \"dry_run\":false,{status},\"acknowledgement\":\"none\"}}\n"
        )
    }

    /// A fake daemon that answers the hello with a welcome, then answers each request line,
    /// in order, with the next of `replies` after waiting its delay. Keeps the connection open
    /// until the test ends.
    async fn scripted_daemon(replies: Vec<(Duration, String)>) -> (TempSocket, Address) {
        use tokio::io::AsyncBufReadExt;
        let socket = TempSocket::new();
        let listener = UnixListener::bind(&socket.0).unwrap();
        let address = socket.address();
        tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let (read, mut write) = stream.into_split();
            let mut lines = tokio::io::BufReader::new(read).lines();
            let _hello = lines.next_line().await;
            write.write_all(WELCOME.as_bytes()).await.unwrap();
            for (delay, reply) in replies {
                if !matches!(lines.next_line().await, Ok(Some(_))) {
                    break;
                }
                tokio::time::sleep(delay).await;
                if write.write_all(reply.as_bytes()).await.is_err() {
                    break;
                }
            }
            std::future::pending::<()>().await;
        });
        (socket, address)
    }

    #[tokio::test]
    async fn a_late_answer_breaks_the_connection_instead_of_answering_the_next_call() {
        // The first answer comes after the client gave up; the second would be on time.
        let (_dir, address) = scripted_daemon(vec![
            (Duration::from_millis(600), result_frame("project.info")),
            (Duration::ZERO, result_frame("daemon.status")),
        ])
        .await;
        let mut client = Client::connect(&address, &hello(), Duration::from_millis(200))
            .await
            .unwrap();
        let first = client.request("project.info", 1, serde_json::json!({}));
        let err = client.call(&first).await.unwrap_err();
        assert!(matches!(err, ClientError::Timeout), "{err}");
        assert!(client.connection().is_broken());

        // Wait until the late answer has surely arrived: it must not become this call's result.
        tokio::time::sleep(Duration::from_millis(800)).await;
        let second = client.request("daemon.status", 1, serde_json::json!({}));
        let err = client.call(&second).await.unwrap_err();
        assert!(matches!(err, ClientError::Closed), "{err}");
        let err = client.connection().read_frame().await.unwrap_err();
        assert!(matches!(err, ClientError::Closed), "{err}");
    }

    #[tokio::test]
    async fn a_result_for_another_operation_breaks_the_connection() {
        let (_dir, address) = scripted_daemon(vec![
            (Duration::ZERO, result_frame("daemon.status")),
            (Duration::ZERO, result_frame("project.info")),
        ])
        .await;
        let mut client = Client::connect(&address, &hello(), DEFAULT_TIMEOUT)
            .await
            .unwrap();
        let request = client.request("project.info", 1, serde_json::json!({}));
        let err = client.call(&request).await.unwrap_err();
        let ClientError::WrongResult { expected, got } = &err else {
            panic!("expected WrongResult, got {err}");
        };
        assert_eq!(expected.name.as_str(), "project.info");
        assert_eq!(got.name.as_str(), "daemon.status");
        let err = client.call(&request).await.unwrap_err();
        assert!(matches!(err, ClientError::Closed), "{err}");
    }

    #[tokio::test]
    async fn an_unreadable_request_result_answers_any_call() {
        let (_dir, address) = scripted_daemon(vec![
            (Duration::ZERO, result_frame(UNREADABLE_OPERATION)),
            (Duration::ZERO, result_frame("project.info")),
        ])
        .await;
        let mut client = Client::connect(&address, &hello(), DEFAULT_TIMEOUT)
            .await
            .unwrap();
        let request = client.request("project.info", 1, serde_json::json!({}));
        let result = client.call(&request).await.unwrap();
        assert_eq!(result.operation.name.as_str(), UNREADABLE_OPERATION);
        assert!(!client.connection().is_broken());
        let result = client.call(&request).await.unwrap();
        assert_eq!(result.operation.name.as_str(), "project.info");
    }

    #[tokio::test]
    async fn no_daemon_is_an_io_error() {
        let socket = TempSocket::new();
        let address = socket.address();
        let err = Client::connect(&address, &hello(), DEFAULT_TIMEOUT)
            .await
            .unwrap_err();
        assert!(matches!(err, ClientError::Io(_)), "{err}");
    }

    #[tokio::test]
    async fn a_refusal_is_returned_with_its_error() {
        let (_dir, address) = fake_daemon(Some(
            "{\"type\":\"refused\",\"error\":{\"code\":\"invalid_request\",\"message\":\"no\"}}\n",
        ))
        .await;
        let err = Client::connect(&address, &hello(), DEFAULT_TIMEOUT)
            .await
            .unwrap_err();
        let ClientError::Refused(error) = &err else {
            panic!("expected a refusal, got {err}");
        };
        assert_eq!(error.message, "no");
        assert!(err.to_string().contains("invalid_request"), "{err}");
    }

    const CONTROL_WELCOME: &str = "{\"type\":\"control_welcome\",\"protocol_version\":1,\
        \"connection\":\"c1\",\"envelope_version\":1,\"daemon_version\":\"0.0.0\",\
        \"max_frame_bytes\":16777216}\n";

    fn client_name() -> ClientName {
        ClientName {
            name: "client-test".into(),
            version: "0.0.0".into(),
        }
    }

    #[tokio::test]
    async fn a_control_connection_sends_control_hello_and_requests_for_project_daemon() {
        use tokio::io::AsyncBufReadExt;
        let socket = TempSocket::new();
        let listener = UnixListener::bind(&socket.0).unwrap();
        let address = socket.address();
        let seen = std::sync::Arc::new(std::sync::Mutex::new(None));
        let record = std::sync::Arc::clone(&seen);
        tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let (read, mut write) = stream.into_split();
            let mut lines = tokio::io::BufReader::new(read).lines();
            let hello = lines.next_line().await.unwrap().unwrap();
            write.write_all(CONTROL_WELCOME.as_bytes()).await.unwrap();
            let request = lines.next_line().await.unwrap().unwrap();
            *record.lock().unwrap() = Some((hello, request));
            write
                .write_all(result_frame("daemon.shutdown").as_bytes())
                .await
                .unwrap();
            std::future::pending::<()>().await;
        });
        let mut control = Client::connect_control(&address, client_name(), DEFAULT_TIMEOUT)
            .await
            .unwrap();
        assert_eq!(control.connection_id().as_str(), "c1");
        let request = control.request("daemon.shutdown", 1, serde_json::json!({}));
        assert_eq!(request.project.as_str(), CONTROL_PROJECT);
        assert_eq!(request.session.as_str(), "c1");
        control.call(&request).await.unwrap();
        let (hello, sent) = seen
            .lock()
            .unwrap()
            .take()
            .expect("the daemon saw both frames");
        let hello: Value = serde_json::from_str(&hello).unwrap();
        assert_eq!(hello["type"], "control_hello");
        assert!(hello.get("project_root").is_none());
        let sent: Value = serde_json::from_str(&sent).unwrap();
        assert_eq!(sent["project"], "daemon");
    }

    #[tokio::test]
    async fn a_reply_of_the_other_kind_is_malformed() {
        let (_dir, address) = fake_daemon(Some(CONTROL_WELCOME)).await;
        let err = Client::connect(&address, &hello(), DEFAULT_TIMEOUT)
            .await
            .unwrap_err();
        assert!(
            matches!(&err, ClientError::Malformed(reason) if reason.contains("control_welcome")),
            "{err}"
        );
        let (_dir, address) = fake_daemon(Some(WELCOME)).await;
        let err = Client::connect_control(&address, client_name(), DEFAULT_TIMEOUT)
            .await
            .unwrap_err();
        assert!(matches!(err, ClientError::Malformed(_)), "{err}");
    }

    #[tokio::test]
    async fn a_silent_daemon_times_out() {
        let (_dir, address) = fake_daemon(None).await;
        let err = Client::connect(&address, &hello(), Duration::from_millis(200))
            .await
            .unwrap_err();
        assert!(matches!(err, ClientError::Timeout), "{err}");
    }

    #[tokio::test]
    async fn a_bad_reply_is_malformed() {
        let (_dir, address) = fake_daemon(Some("{\"type\":\"welcome\"}\n")).await;
        let err = Client::connect(&address, &hello(), DEFAULT_TIMEOUT)
            .await
            .unwrap_err();
        assert!(matches!(err, ClientError::Malformed(_)), "{err}");
    }
}

#[cfg(all(test, windows))]
mod windows_tests {
    use super::*;
    use crate::windows::current_user_sid;

    #[test]
    fn a_pipe_server_of_another_user_is_refused() {
        // A second user can't be set up on a test machine; check the comparison instead.
        let own = "S-1-5-21-3623811015-3361044348-30300820-1013";
        assert!(check_server_sid(own, own).is_ok());
        for other in [
            "S-1-5-21-3623811015-3361044348-30300820-1014",
            "S-1-5-18",
            "S-1-1-0",
            "",
        ] {
            let err = check_server_sid(own, other).unwrap_err();
            assert!(
                matches!(&err, ClientError::Untrusted(reason) if reason.contains("another user")),
                "{other:?}: {err}"
            );
        }
    }

    #[tokio::test]
    async fn the_default_address_is_this_users_sid_pipe() {
        // Only meaningful without the override, which CI doesn't set.
        if std::env::var_os(betterstudio_protocol::channel::ADDRESS_ENV).is_some() {
            return;
        }
        let address = default_address().await.unwrap();
        let sid = current_user_sid().unwrap();
        assert_eq!(
            address,
            Address::Pipe(format!(r"\\.\pipe\betterstudio-{sid}"))
        );
    }

    #[tokio::test]
    async fn a_pipe_served_by_this_user_is_accepted() {
        use tokio::net::windows::named_pipe::ServerOptions;
        let name = format!(r"\\.\pipe\betterstudio-client-test-{}", std::process::id());
        let server = ServerOptions::new()
            .first_pipe_instance(true)
            .create(&name)
            .unwrap();
        let connection = Connection::open(&Address::Pipe(name), DEFAULT_TIMEOUT).await;
        assert!(connection.is_ok(), "{:?}", connection.err());
        drop(server);
    }
}
