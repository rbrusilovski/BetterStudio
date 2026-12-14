//! A client for the BetterStudio daemon's channel (decision 0006 rules 2 and 4): connect to its
//! address, send a `hello`, get a `welcome` or a refusal, then send requests and read results,
//! with a timeout on every read.
//!
//! This is what the CLI (1.4) and the MCP server (1.5) build on. It depends on
//! `betterstudio-protocol` and tokio, never on `betterstudio-core`: clients reach the daemon only
//! through the channel.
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

#[cfg(windows)]
use betterstudio_protocol::channel::ADDRESS_ENV;
use betterstudio_protocol::channel::{
    Address, AddressEnv, AddressError, AddressOs, AddressUser, FrameDecoder, Hello, HelloReply,
    MAX_FRAME_BYTES, Welcome, encode_frame, resolve_address,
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
    /// The daemon closed the connection.
    Closed,
    /// The daemon sent a frame longer than the cap.
    FrameTooLong,
    /// The daemon refused the handshake; no session was opened.
    Refused(OperationError),
    /// The daemon sent something that isn't a valid frame of the kind expected.
    Malformed(String),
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
/// set, otherwise the OS default.
///
/// On Windows the default pipe name holds the user's SID, which this crate can't read without a
/// Windows API dependency; there it needs `BETTERSTUDIO_DAEMON_ADDR` for now.
pub async fn default_address() -> Result<Address, ClientError> {
    resolve_default(&AddressEnv::from_process()).await
}

#[cfg(unix)]
async fn resolve_default(env: &AddressEnv) -> Result<Address, ClientError> {
    // std has no safe `geteuid`: the peer credentials of a socket pair this process holds both
    // ends of are its own.
    let (ours, _other) = tokio::net::UnixStream::pair()?;
    let uid = ours.peer_cred()?.uid();
    resolve_address(AddressOs::current(), env, AddressUser::Uid(uid)).map_err(ClientError::Address)
}

#[cfg(windows)]
async fn resolve_default(env: &AddressEnv) -> Result<Address, ClientError> {
    if env.override_address.is_none() {
        return Err(ClientError::Address(AddressError::BadUser(format!(
            "set {ADDRESS_ENV} to the daemon's pipe name; this client can't read the user's SID yet"
        ))));
    }
    // The override replaces the address, so the SID isn't read.
    resolve_address(AddressOs::current(), env, AddressUser::Sid("S-1-0-0"))
        .map_err(ClientError::Address)
}

trait Stream: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Stream for T {}

/// A raw connection to the daemon: frames in and out, no handshake. Most callers want
/// [`Client`]; this is for tools and tests that need to send what a [`Client`] wouldn't.
pub struct Connection {
    stream: Pin<Box<dyn Stream>>,
    decoder: FrameDecoder,
    chunk: Vec<u8>,
    timeout: Duration,
}

impl fmt::Debug for Connection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Connection")
            .field("timeout", &self.timeout)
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
        })
    }

    /// Sends `bytes` and a `\n` as one frame. The bytes must not hold a `\n`.
    pub async fn send_frame(&mut self, bytes: &[u8]) -> Result<(), ClientError> {
        self.send_bytes(bytes).await?;
        self.send_bytes(b"\n").await
    }

    /// Sends `bytes` exactly as given, with no `\n` added, for a caller that frames them itself.
    pub async fn send_bytes(&mut self, bytes: &[u8]) -> Result<(), ClientError> {
        tokio::time::timeout(self.timeout, async {
            self.stream.write_all(bytes).await?;
            self.stream.flush().await
        })
        .await
        .map_err(|_| ClientError::Timeout)??;
        Ok(())
    }

    /// Reads the next frame, without its `\n`, waiting at most the timeout.
    pub async fn read_frame(&mut self) -> Result<Vec<u8>, ClientError> {
        let deadline = tokio::time::Instant::now() + self.timeout;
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
        self.send_bytes(&bytes).await?;
        let frame = self.read_frame().await?;
        let text = std::str::from_utf8(&frame)
            .map_err(|_| ClientError::Malformed("the hello reply isn't UTF-8".into()))?;
        match HelloReply::from_json(text) {
            Ok(HelloReply::Welcome(welcome)) => Ok(Client {
                connection: self,
                welcome,
            }),
            Ok(HelloReply::Refused(refusal)) => Err(ClientError::Refused(refusal.error)),
            Err(err) => Err(ClientError::Malformed(format!(
                "an invalid hello reply: {err}"
            ))),
        }
    }
}

#[cfg(unix)]
async fn open_stream(address: &Address) -> Result<Pin<Box<dyn Stream>>, ClientError> {
    match address {
        Address::Socket(path) => Ok(Box::pin(tokio::net::UnixStream::connect(path).await?)),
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
    loop {
        match ClientOptions::new().open(name) {
            Ok(pipe) => return Ok(Box::pin(pipe)),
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
        Request {
            envelope_version: ENVELOPE_VERSION,
            project: self.welcome.project.clone(),
            session: self.welcome.session.clone(),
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

    /// Sends `request` and reads its result, checked with `OperationResult::from_json`.
    pub async fn call(&mut self, request: &Request) -> Result<OperationResult, ClientError> {
        let bytes = encode_frame(request).map_err(|err| ClientError::Malformed(err.to_string()))?;
        self.connection.send_bytes(&bytes).await?;
        self.connection.read_result().await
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

    /// A socket path under `/tmp` (short enough for macOS), removed on drop.
    struct TempSocket(std::path::PathBuf);

    impl TempSocket {
        fn new() -> Self {
            static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
            let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let path = format!("/tmp/bs-client-{}-{n}.sock", std::process::id());
            let _ = std::fs::remove_file(&path);
            Self(path.into())
        }

        fn address(&self) -> Address {
            Address::Socket(self.0.clone().into_os_string())
        }
    }

    impl Drop for TempSocket {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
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
