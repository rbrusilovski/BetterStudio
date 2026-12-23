//! What crosses the daemon's channel besides the request and result envelopes (decision 0006
//! rules 2 and 4): the handshake frames, the frame format and cap, and the daemon's address.
//!
//! - [`Hello`]: the first frame a client sends to open a project session.
//! - [`ControlHello`]: the first frame a client sends to open a control connection instead: no
//!   project, only `daemon.*` operations (decision 0006 rules 4 and 8).
//! - [`Opening`] and [`parse_opening`]: the daemon's reading of a first frame, either kind.
//! - [`HelloReply`]: the daemon's answer, a [`Welcome`], a [`ControlWelcome`] or a [`Refusal`].
//! - [`Cancel`]: the frame that cancels a tool's run (decision 0017).
//! - [`FrameDecoder`] and [`encode_frame`]: newline-delimited JSON, one frame per line, at most
//!   [`MAX_FRAME_BYTES`] bytes before the `\n`.
//! - [`resolve_address`]: where the daemon listens, for each OS.
//!
//! Everything here is std only, so this crate keeps decision 0005 rule 1's dependency list; the
//! daemon (`betterstudio-core`) and the client (`betterstudio_sdk::client`) do the I/O.

use std::ffi::{OsStr, OsString};
use std::fmt;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::envelope::{OperationError, ResourceRef};
use crate::ids::{ProjectId, SessionId};
use crate::service::AccessLevel;
use crate::text::shown;

/// The channel protocol version this crate speaks: the handshake and the frame format. Separate
/// from `envelope_version` (decision 0006 rule 4).
pub const PROTOCOL_VERSION: u32 = 1;

/// The most bytes one frame may hold, not counting its `\n`: 16 MiB (decision 0006 rule 4).
pub const MAX_FRAME_BYTES: usize = 16 * 1024 * 1024;

/// The operation a result names when the daemon couldn't read the request's own `operation`
/// (a frame over the cap, a malformed line), or when the request stopped unexpectedly, version 1
/// (decision 0006 rule 4).
pub const UNREADABLE_OPERATION: &str = "daemon.unreadable_request";

/// The `details.reason` of the daemon's answer to a request whose idempotency key belongs to a
/// request that is still running (decision 0006 rule 10): a retriable `invalid_request` with
/// `{"reason": "idempotency_key_running"}`. A client waiting for the first result by its key
/// (decision 0010 rule 19) recognises it by this, not by the message's text.
pub const KEY_STILL_RUNNING: &str = "idempotency_key_running";

/// The environment variable that replaces the daemon's address, read by the daemon and by
/// clients: a socket path on Unix, a full pipe name (`\\.\pipe\…`) on Windows (decision 0006
/// rule 2).
pub const ADDRESS_ENV: &str = "BETTERSTUDIO_DAEMON_ADDR";

/// Every Windows pipe name starts with this.
pub const PIPE_PREFIX: &str = r"\\.\pipe\";

/// `sun_path`'s size on macOS: a socket path must be shorter, to leave room for its NUL.
pub const MACOS_SUN_PATH: usize = 104;

/// `sun_path`'s size on Linux.
pub const LINUX_SUN_PATH: usize = 108;

/// The `project` every request on a control connection carries, since a control connection has
/// no project and the request envelope (decision 0005) needs one: `daemon`. On a control
/// connection the daemon refuses a request naming anything else.
pub const CONTROL_PROJECT: &str = "daemon";

/// The only operations a control connection may run are named with this prefix: `daemon.*`
/// (decision 0006 rule 8). Any other gets `permission_denied`.
pub const CONTROL_OPERATION_PREFIX: &str = "daemon.";

/// Whether a control connection may run the operation named `name`: a `daemon.*` operation.
pub fn is_control_operation(name: &str) -> bool {
    name.starts_with(CONTROL_OPERATION_PREFIX)
}

/// The `type` of a [`Hello`]: always `hello`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum HelloType {
    /// `hello`.
    #[default]
    Hello,
}

/// The first frame on a connection, from the client (decision 0006 rule 4). Unknown fields are
/// refused.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Hello {
    /// Always `hello`.
    #[serde(rename = "type")]
    pub frame_type: HelloType,
    /// The channel protocol version the client speaks; `1` today.
    #[schemars(range(min = 1, max = 4_294_967_295u32))]
    pub protocol_version: u32,
    /// Who is connecting.
    pub client: ClientName,
    /// The project folder the session works on. An absolute path.
    pub project_root: String,
    /// The access the client asks for. It gets the lower of this and the project's `max_access`.
    pub access: AccessLevel,
    /// The resources the session may touch; empty means the whole project. No duplicates.
    #[serde(default)]
    #[schemars(extend("uniqueItems" = true))]
    pub scope: Vec<ResourceRef>,
    /// The session replaces one whose connection broke (decision 0014 rule 11). What the agent had
    /// read in that one is gone with it, so in this one its edits that name no revision are refused
    /// until it has read the instance again.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reopened: bool,
}

impl Hello {
    /// A hello for `project_root` at this crate's protocol version, with no scope.
    pub fn new(client: ClientName, project_root: impl Into<String>, access: AccessLevel) -> Self {
        Self {
            frame_type: HelloType::Hello,
            protocol_version: PROTOCOL_VERSION,
            client,
            project_root: project_root.into(),
            access,
            scope: Vec::new(),
            reopened: false,
        }
    }

    /// Parses a first frame that must be a `hello`, checking in this order: the protocol
    /// version (if the frame names one it can read), that it is a `hello`, then every field.
    pub fn from_json(text: &str) -> Result<Self, HelloError> {
        match parse_opening(text)? {
            Opening::Project(hello) => Ok(hello),
            Opening::Control(_) => Err(HelloError::NotHello),
        }
    }

    /// The field checks, once the version and `type` are known to be right.
    fn from_value(raw: Value) -> Result<Self, HelloError> {
        let hello: Hello =
            serde_json::from_value(raw).map_err(|err| HelloError::Malformed(err.to_string()))?;
        let mut seen = std::collections::HashSet::new();
        if let Some(entry) = hello.scope.iter().find(|entry| !seen.insert(*entry)) {
            return Err(HelloError::Malformed(format!(
                "scope lists {}:{} twice",
                entry.kind.as_str(),
                entry.id.as_str()
            )));
        }
        Ok(hello)
    }
}

/// The `type` of a `ControlHello`: always `control_hello`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ControlHelloType {
    /// `control_hello`.
    #[default]
    ControlHello,
}

/// The first frame of a control connection, from the client (decision 0006 rules 4 and 8): a
/// connection that names no project, opens no session and may run only `daemon.*` operations,
/// such as `daemon.shutdown` for the CLI's `daemon stop`. Unknown fields are refused.
///
/// Only a tool acting for the person at the keyboard opens one (the CLI, 1.4). The MCP server
/// (1.5) and other agent front doors never do: agents work through project sessions.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ControlHello {
    /// Always `control_hello`.
    #[serde(rename = "type")]
    pub frame_type: ControlHelloType,
    /// The channel protocol version the client speaks; `1` today.
    #[schemars(range(min = 1, max = 4_294_967_295u32))]
    pub protocol_version: u32,
    /// Who is connecting.
    pub client: ClientName,
}

impl ControlHello {
    /// A control hello at this crate's protocol version.
    pub fn new(client: ClientName) -> Self {
        Self {
            frame_type: ControlHelloType::ControlHello,
            protocol_version: PROTOCOL_VERSION,
            client,
        }
    }

    /// Parses a first frame that must be a `control_hello`, checking in the same order as
    /// [`Hello::from_json`].
    pub fn from_json(text: &str) -> Result<Self, HelloError> {
        match parse_opening(text)? {
            Opening::Control(hello) => Ok(hello),
            Opening::Project(_) => Err(HelloError::NotHello),
        }
    }
}

/// The `type` of a [`Cancel`]: always `cancel`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CancelType {
    /// `cancel`.
    #[default]
    Cancel,
}

/// The one frame besides requests that a client may send once its session is open: it cancels
/// every tool run sent before it on the same connection and not yet answered (decision 0017 rule
/// 1). It has no answer of its own: the run's one result says how it ended. With no tool run to
/// cancel, it does nothing. Unknown fields are refused.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Cancel {
    /// Always `cancel`.
    #[serde(rename = "type")]
    pub frame_type: CancelType,
}

impl Cancel {
    /// Whether `frame` is a `cancel`. A request never is: it has no `type`.
    pub fn is(frame: &[u8]) -> bool {
        serde_json::from_slice::<Self>(frame).is_ok()
    }
}

/// A first frame the daemon accepted as one of the two kinds.
#[derive(Debug, Clone, PartialEq)]
pub enum Opening {
    /// A `hello`: open a project session.
    Project(Hello),
    /// A `control_hello`: open a control connection.
    Control(ControlHello),
}

/// Parses the first frame of a connection as a `hello` or a `control_hello`, checking in this
/// order: the protocol version (if the frame names one it can read), that it is one of the two
/// kinds, then every field.
pub fn parse_opening(text: &str) -> Result<Opening, HelloError> {
    let raw: Value =
        serde_json::from_str(text).map_err(|err| HelloError::Malformed(err.to_string()))?;
    let Value::Object(fields) = &raw else {
        return Err(HelloError::Malformed(
            "the frame isn't a JSON object".into(),
        ));
    };
    if let Some(version) = fields.get("protocol_version")
        && version.is_number()
        && version.as_u64() != Some(u64::from(PROTOCOL_VERSION))
    {
        return Err(HelloError::UnsupportedVersion(version.clone()));
    }
    match fields.get("type").and_then(Value::as_str) {
        Some("hello") => Hello::from_value(raw).map(Opening::Project),
        Some("control_hello") => serde_json::from_value(raw)
            .map(Opening::Control)
            .map_err(|err| HelloError::Malformed(err.to_string())),
        _ => Err(HelloError::NotHello),
    }
}

/// Why a first frame isn't a usable [`Hello`] or [`ControlHello`].
#[derive(Debug, Clone, PartialEq)]
pub enum HelloError {
    /// It names a protocol version this crate doesn't speak.
    UnsupportedVersion(Value),
    /// It isn't a `hello` or `control_hello` (or not the kind asked for), for example a request
    /// sent before the handshake.
    NotHello,
    /// It is a `hello` or `control_hello` with a syntax error or a missing, unknown, mistyped or duplicate field.
    Malformed(String),
}

impl fmt::Display for HelloError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            HelloError::UnsupportedVersion(found) => write!(
                f,
                "protocol_version {found} isn't supported; this side speaks {PROTOCOL_VERSION}"
            ),
            HelloError::NotHello => {
                write!(
                    f,
                    "the first frame on a connection must be a hello (or a control_hello)"
                )
            }
            HelloError::Malformed(reason) => write!(f, "the hello is malformed: {reason}"),
        }
    }
}

impl std::error::Error for HelloError {}

/// Who is connecting, as the client says. Only for people to read: anything can call itself
/// anything, so it must never decide what a client may do (decision 0013 rule 8).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ClientName {
    /// The client's name, such as `betterstudio-cli`, or for a session `betterstudio mcp` opens,
    /// the agent client's own, such as `codex-mcp-client`. People are shown only its letters,
    /// digits, printable ASCII and spaces, 64 characters at most.
    pub name: String,
    /// The client's version, shown the same way.
    pub version: String,
}

/// The most characters of a client's name, and of its version, that [`ClientName::cleaned`] keeps.
pub const MAX_CLIENT_TEXT: usize = 64;

impl ClientName {
    /// This name and version as a person may be shown them ([`shown`]), cut to
    /// [`MAX_CLIENT_TEXT`] characters each.
    pub fn cleaned(&self) -> Self {
        Self {
            name: shown(&self.name, MAX_CLIENT_TEXT),
            version: shown(&self.version, MAX_CLIENT_TEXT),
        }
    }
}

/// The daemon's answer to a first frame (decision 0006 rule 4): `welcome` to a [`Hello`],
/// `control_welcome` to a [`ControlHello`], or `refused` to either. Unknown fields are ignored,
/// so an older client can read a newer daemon's reply (as decision 0005 rule 7 does for
/// results).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum HelloReply {
    /// `welcome`: the project session is open.
    Welcome(Welcome),
    /// `control_welcome`: the control connection is open. It has no project and no session.
    ControlWelcome(ControlWelcome),
    /// `refused`: no session; the daemon closes the connection.
    Refused(Refusal),
}

impl HelloReply {
    /// Parses a reply frame.
    pub fn from_json(text: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(text)
    }
}

/// A `welcome`: the session the daemon opened for this connection.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Welcome {
    /// The channel protocol version the daemon speaks.
    #[schemars(range(min = 1, max = 4_294_967_295u32))]
    pub protocol_version: u32,
    /// The new session's ID. Every request on this connection carries it.
    pub session: SessionId,
    /// The project's ID. Every request on this connection carries it.
    pub project: ProjectId,
    /// The access granted: the lower of what was asked for and the project's `max_access`.
    pub access: AccessLevel,
    /// The envelope version the daemon reads and writes.
    #[schemars(range(min = 1, max = 4_294_967_295u32))]
    pub envelope_version: u32,
    /// The daemon's version.
    pub daemon_version: String,
    /// The most bytes one frame may hold, not counting its `\n`.
    pub max_frame_bytes: u64,
    /// The project's extra roots that lie outside the project folder, as paths for people to
    /// read, in the project file's order; empty when every root is inside the folder. The
    /// project file can come from anyone's repository, so a client shows these to the person,
    /// who can see where agents may reach (decision 0006 rule 6).
    pub roots_outside_project: Vec<String>,
    /// The daemon's run: a v4 UUID as 32 lowercase hex digits, made when the daemon starts and
    /// never reused. It is also the `<run>` of every Studio revision the daemon issues
    /// (`studio:<run>:<n>`), and evidence records and running notes keep it, to say which run
    /// made them (decision 0012 rules 2 and 12). A client compares it across reconnects to tell a
    /// broken connection (the same run, whose idempotency keys still hold) from a restarted
    /// daemon (a new run, which knows nothing from before except the project's saved evidence),
    /// decision 0010 rules 17 and 19. Left out by a daemon older than 1.7; a client that reads a
    /// `welcome` without it treats every reconnect as a new run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub daemon_run: Option<String>,
}

/// A `control_welcome`: the daemon opened a control connection (decision 0006 rules 4 and 8). It
/// is not a session: it has no project, isn't counted among the open sessions, and may run only
/// `daemon.*` operations; anything else gets `permission_denied`.
///
/// Every request on it carries `project` `daemon` (`CONTROL_PROJECT`) and `session` set to this
/// reply's `connection`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ControlWelcome {
    /// The channel protocol version the daemon speaks.
    #[schemars(range(min = 1, max = 4_294_967_295u32))]
    pub protocol_version: u32,
    /// This control connection's ID. Not a session: every request on this connection carries it
    /// as `session`, with `project` set to `daemon`.
    pub connection: SessionId,
    /// The envelope version the daemon reads and writes.
    #[schemars(range(min = 1, max = 4_294_967_295u32))]
    pub envelope_version: u32,
    /// The daemon's version.
    pub daemon_version: String,
    /// The most bytes one frame may hold, not counting its `\n`.
    pub max_frame_bytes: u64,
}

/// A `refused`: why no session or control connection was opened.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Refusal {
    /// What went wrong: `unsupported_version`, `invalid_request` or another 0005 error code.
    pub error: OperationError,
}

/// Serializes `value` as one frame: compact JSON and a `\n`. Compact JSON never holds a raw
/// newline, since strings escape it.
pub fn encode_frame<T: Serialize>(value: &T) -> Result<Vec<u8>, serde_json::Error> {
    let mut bytes = serde_json::to_vec(value)?;
    bytes.push(b'\n');
    Ok(bytes)
}

/// A frame longer than the cap: the reader can't find where the next frame starts, so the
/// connection must close (decision 0006 rule 4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameTooLong {
    /// The cap it broke.
    pub cap: usize,
}

impl fmt::Display for FrameTooLong {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "a frame is longer than {} bytes", self.cap)
    }
}

impl std::error::Error for FrameTooLong {}

/// Splits bytes read from a connection into frames, without doing any I/O. Feed it what was
/// read with [`FrameDecoder::feed`], then take frames with [`FrameDecoder::next_frame`] until it
/// returns `None`. Holds at most the cap plus one read's worth of bytes.
#[derive(Debug)]
pub struct FrameDecoder {
    buffer: Vec<u8>,
    /// How much of `buffer` is known to hold no `\n`.
    scanned: usize,
    cap: usize,
    broken: bool,
}

impl FrameDecoder {
    /// A decoder for frames of at most `cap` bytes ([`MAX_FRAME_BYTES`] on the channel).
    pub fn new(cap: usize) -> Self {
        Self {
            buffer: Vec::new(),
            scanned: 0,
            cap,
            broken: false,
        }
    }

    /// Adds bytes read from the connection.
    pub fn feed(&mut self, bytes: &[u8]) {
        if !self.broken {
            self.buffer.extend_from_slice(bytes);
        }
    }

    /// The next whole frame, without its `\n`; `Ok(None)` if more bytes are needed. Once a frame
    /// is too long, every later call says so too.
    pub fn next_frame(&mut self) -> Result<Option<Vec<u8>>, FrameTooLong> {
        let too_long = FrameTooLong { cap: self.cap };
        if self.broken {
            return Err(too_long);
        }
        match self.buffer[self.scanned..].iter().position(|&b| b == b'\n') {
            Some(offset) => {
                let end = self.scanned + offset;
                if end > self.cap {
                    return self.fail();
                }
                let mut frame: Vec<u8> = self.buffer.drain(..=end).collect();
                frame.pop();
                self.scanned = 0;
                Ok(Some(frame))
            }
            None if self.buffer.len() > self.cap => self.fail(),
            None => {
                self.scanned = self.buffer.len();
                Ok(None)
            }
        }
    }

    /// Whether bytes of an unfinished frame are waiting.
    pub fn has_partial_frame(&self) -> bool {
        !self.buffer.is_empty()
    }

    fn fail(&mut self) -> Result<Option<Vec<u8>>, FrameTooLong> {
        self.broken = true;
        self.buffer = Vec::new();
        self.scanned = 0;
        Err(FrameTooLong { cap: self.cap })
    }
}

/// A place the daemon listens on.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Address {
    /// A Unix domain socket's path (macOS, Linux).
    Socket(OsString),
    /// A named pipe's full name, `\\.\pipe\…` (Windows).
    Pipe(String),
}

impl fmt::Display for Address {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Address::Socket(path) => write!(f, "{}", path.to_string_lossy()),
            Address::Pipe(name) => write!(f, "{name}"),
        }
    }
}

/// Which OS's address rules apply.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddressOs {
    /// Linux and other Unix systems but macOS.
    Linux,
    /// macOS.
    MacOs,
    /// Windows.
    Windows,
}

impl AddressOs {
    /// The OS this was built for.
    pub fn current() -> Self {
        if cfg!(windows) {
            AddressOs::Windows
        } else if cfg!(target_os = "macos") {
            AddressOs::MacOs
        } else {
            AddressOs::Linux
        }
    }
}

/// The current user, as the address needs them: a UID on Unix, a SID string on Windows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddressUser<'a> {
    /// A Unix user ID.
    Uid(u32),
    /// A Windows SID in string form, such as `S-1-5-21-…`.
    Sid(&'a str),
}

/// The environment variables the address depends on.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AddressEnv {
    /// [`ADDRESS_ENV`].
    pub override_address: Option<OsString>,
    /// `XDG_RUNTIME_DIR` (Linux).
    pub xdg_runtime_dir: Option<OsString>,
    /// `TMPDIR` (macOS).
    pub tmpdir: Option<OsString>,
}

impl AddressEnv {
    /// Reads them from this process's environment. An empty value counts as unset.
    pub fn from_process() -> Self {
        let read = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty());
        Self {
            override_address: read(ADDRESS_ENV),
            xdg_runtime_dir: read("XDG_RUNTIME_DIR"),
            tmpdir: read("TMPDIR"),
        }
    }
}

/// Why no address could be worked out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AddressError {
    /// The socket path doesn't fit `sun_path`.
    SocketPathTooLong {
        /// Its length in bytes.
        len: usize,
        /// The most bytes this OS allows.
        max: usize,
    },
    /// [`ADDRESS_ENV`] holds something that isn't an address for this OS.
    BadOverride(String),
    /// The user given doesn't fit the OS (a SID on Unix, a UID on Windows) or isn't a valid SID.
    BadUser(String),
}

impl fmt::Display for AddressError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AddressError::SocketPathTooLong { len, max } => write!(
                f,
                "the daemon's socket path is {len} bytes, longer than this OS allows ({max}); \
                 set {ADDRESS_ENV} to a shorter path"
            ),
            AddressError::BadOverride(reason) => write!(f, "{ADDRESS_ENV}: {reason}"),
            AddressError::BadUser(reason) => write!(f, "{reason}"),
        }
    }
}

impl std::error::Error for AddressError {}

/// The daemon's address on `os` for `user`, given `env` (decision 0006 rule 2):
///
/// - [`ADDRESS_ENV`], if set, replaces it: a socket path on Unix, a pipe name on Windows.
/// - Linux: `$XDG_RUNTIME_DIR/betterstudio/daemon.sock` when that is an absolute path, else
///   `/tmp/betterstudio-<uid>/daemon.sock`.
/// - macOS: `$TMPDIR/betterstudio/daemon.sock` when that is an absolute path, else
///   `/tmp/betterstudio-<uid>/daemon.sock`.
/// - Windows: `\\.\pipe\betterstudio-<SID>`.
///
/// A socket path that doesn't fit `sun_path` (with its NUL) is refused.
pub fn resolve_address(
    os: AddressOs,
    env: &AddressEnv,
    user: AddressUser<'_>,
) -> Result<Address, AddressError> {
    match os {
        AddressOs::Windows => {
            if let Some(name) = &env.override_address {
                let name = name.to_str().ok_or_else(|| {
                    AddressError::BadOverride("a pipe name must be valid Unicode".into())
                })?;
                return pipe_override(name);
            }
            let AddressUser::Sid(sid) = user else {
                return Err(AddressError::BadUser(
                    "a Windows address needs the user's SID".into(),
                ));
            };
            windows_pipe_name(sid).map(Address::Pipe)
        }
        AddressOs::Linux | AddressOs::MacOs => {
            let max = if os == AddressOs::MacOs {
                MACOS_SUN_PATH
            } else {
                LINUX_SUN_PATH
            } - 1;
            let path = match &env.override_address {
                Some(path) => {
                    if !path.as_encoded_bytes().starts_with(b"/") {
                        return Err(AddressError::BadOverride(
                            "a socket path must be absolute".into(),
                        ));
                    }
                    path.clone()
                }
                None => {
                    let AddressUser::Uid(uid) = user else {
                        return Err(AddressError::BadUser(
                            "a Unix address needs the user's UID".into(),
                        ));
                    };
                    let base = if os == AddressOs::MacOs {
                        &env.tmpdir
                    } else {
                        &env.xdg_runtime_dir
                    };
                    match base.as_deref().filter(|dir| is_absolute_unix(dir)) {
                        Some(dir) => join_unix(dir, "betterstudio/daemon.sock"),
                        None => OsString::from(format!("/tmp/betterstudio-{uid}/daemon.sock")),
                    }
                }
            };
            let len = path.as_encoded_bytes().len();
            if len > max {
                return Err(AddressError::SocketPathTooLong { len, max });
            }
            Ok(Address::Socket(path))
        }
    }
}

/// `\\.\pipe\betterstudio-<SID>`, checking that `sid` looks like a SID string (`S-` then digits
/// and hyphens), so nothing else can end up in the pipe name.
pub fn windows_pipe_name(sid: &str) -> Result<String, AddressError> {
    let valid = sid.strip_prefix("S-").is_some_and(|rest| {
        !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit() || b == b'-')
    });
    if !valid {
        return Err(AddressError::BadUser(format!(
            "{sid:?} isn't a SID in string form"
        )));
    }
    Ok(format!("{PIPE_PREFIX}betterstudio-{sid}"))
}

fn pipe_override(name: &str) -> Result<Address, AddressError> {
    let rest = name.strip_prefix(PIPE_PREFIX).ok_or_else(|| {
        AddressError::BadOverride(format!("a pipe name starts with {PIPE_PREFIX}"))
    })?;
    // A pipe name may hold any character but `\`, and at most 256 characters in all.
    if rest.is_empty() || rest.contains('\\') || name.chars().count() > 256 {
        return Err(AddressError::BadOverride(format!(
            "a pipe name is {PIPE_PREFIX} then 1 to 247 characters, none of them \\"
        )));
    }
    Ok(Address::Pipe(name.to_string()))
}

fn is_absolute_unix(path: &OsStr) -> bool {
    path.as_encoded_bytes().starts_with(b"/")
}

/// `dir/tail`, with one `/` between, built the same way on every host so tests of the Unix rules
/// run anywhere.
fn join_unix(dir: &OsStr, tail: &str) -> OsString {
    let mut path = dir.to_os_string();
    if !dir.as_encoded_bytes().ends_with(b"/") {
        path.push("/");
    }
    path.push(tail);
    path
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn client() -> ClientName {
        ClientName {
            name: "test".into(),
            version: "0.0.0".into(),
        }
    }

    #[test]
    fn a_client_name_and_version_are_cleaned_for_people_to_read() {
        let raw = ClientName {
            name: format!("codex\u{1b}[31m\n{}", "x".repeat(300)),
            version: "\u{202e}1.0\r".into(),
        };
        let cleaned = raw.cleaned();
        assert!(cleaned.name.starts_with("codex[31mxxx"));
        assert_eq!(cleaned.name.chars().count(), MAX_CLIENT_TEXT);
        assert_eq!(cleaned.version, "1.0");
    }

    #[test]
    fn hello_round_trips() {
        let hello = Hello::new(client(), "/work/game", AccessLevel::ReadWrite);
        let text = serde_json::to_string(&hello).unwrap();
        assert!(text.contains(r#""type":"hello""#), "{text}");
        assert!(
            !text.contains("reopened"),
            "only said when it is so: {text}"
        );
        assert_eq!(Hello::from_json(&text).unwrap(), hello);
        let hello = Hello {
            reopened: true,
            ..hello
        };
        let text = serde_json::to_string(&hello).unwrap();
        assert_eq!(Hello::from_json(&text).unwrap(), hello, "{text}");
    }

    #[test]
    fn hello_checks_version_then_type_then_fields() {
        let base = json!({
            "type": "hello",
            "protocol_version": 1,
            "client": { "name": "c", "version": "1" },
            "project_root": "/p",
            "access": "read_only"
        });
        assert!(Hello::from_json(&base.to_string()).is_ok());

        let mut v2 = base.clone();
        v2["protocol_version"] = json!(2);
        v2["extra"] = json!(true);
        assert_eq!(
            Hello::from_json(&v2.to_string()),
            Err(HelloError::UnsupportedVersion(json!(2)))
        );

        let request = json!({ "envelope_version": 1, "operation": { "name": "project.info" } });
        assert_eq!(
            Hello::from_json(&request.to_string()),
            Err(HelloError::NotHello)
        );

        let mut unknown = base.clone();
        unknown["extra"] = json!(true);
        assert!(matches!(
            Hello::from_json(&unknown.to_string()),
            Err(HelloError::Malformed(reason)) if reason.contains("unknown field `extra`")
        ));

        let mut missing = base.clone();
        missing.as_object_mut().unwrap().remove("access");
        assert!(matches!(
            Hello::from_json(&missing.to_string()),
            Err(HelloError::Malformed(_))
        ));

        let mut wrong_type = base.clone();
        wrong_type["protocol_version"] = json!("1");
        assert!(matches!(
            Hello::from_json(&wrong_type.to_string()),
            Err(HelloError::Malformed(_))
        ));

        let mut duplicate = base;
        duplicate["scope"] = json!([
            { "kind": "file", "id": "a" },
            { "kind": "file", "id": "a" }
        ]);
        assert!(matches!(
            Hello::from_json(&duplicate.to_string()),
            Err(HelloError::Malformed(reason)) if reason.contains("twice")
        ));

        assert!(matches!(
            Hello::from_json("[1]"),
            Err(HelloError::Malformed(_))
        ));
        assert!(matches!(
            Hello::from_json("{"),
            Err(HelloError::Malformed(_))
        ));
    }

    #[test]
    fn a_cancel_is_that_and_nothing_else() {
        let cancel = encode_frame(&Cancel::default()).unwrap();
        assert_eq!(cancel, b"{\"type\":\"cancel\"}\n");
        assert!(Cancel::is(&cancel));
        for other in [
            r#"{"type":"cancel","request":1}"#,
            r#"{"type":"hello"}"#,
            "{}",
            r#""cancel""#,
            "",
        ] {
            assert!(!Cancel::is(other.as_bytes()), "{other}");
        }
    }

    #[test]
    fn control_hello_round_trips_and_is_told_apart_from_hello() {
        let control = ControlHello::new(client());
        let text = serde_json::to_string(&control).unwrap();
        assert!(text.contains(r#""type":"control_hello""#), "{text}");
        assert_eq!(ControlHello::from_json(&text).unwrap(), control);
        assert_eq!(
            parse_opening(&text).unwrap(),
            Opening::Control(control.clone())
        );
        // Each kind's own parser refuses the other kind.
        assert_eq!(Hello::from_json(&text), Err(HelloError::NotHello));
        let hello =
            serde_json::to_string(&Hello::new(client(), "/p", AccessLevel::ReadOnly)).unwrap();
        assert_eq!(ControlHello::from_json(&hello), Err(HelloError::NotHello));
        assert!(matches!(parse_opening(&hello), Ok(Opening::Project(_))));
    }

    #[test]
    fn control_hello_checks_version_then_type_then_fields() {
        let base = json!({
            "type": "control_hello",
            "protocol_version": 1,
            "client": { "name": "c", "version": "1" }
        });
        assert!(ControlHello::from_json(&base.to_string()).is_ok());

        let mut v2 = base.clone();
        v2["protocol_version"] = json!(2);
        assert_eq!(
            parse_opening(&v2.to_string()),
            Err(HelloError::UnsupportedVersion(json!(2)))
        );
        // A control hello names no project: a project field is unknown, not ignored.
        for (field, value) in [
            ("project_root", json!("/p")),
            ("access", json!("read_write")),
            ("scope", json!([])),
        ] {
            let mut extra = base.clone();
            extra[field] = value;
            assert!(
                matches!(
                    parse_opening(&extra.to_string()),
                    Err(HelloError::Malformed(reason)) if reason.contains("unknown field")
                ),
                "{field}"
            );
        }
        let mut missing = base;
        missing.as_object_mut().unwrap().remove("client");
        assert!(matches!(
            parse_opening(&missing.to_string()),
            Err(HelloError::Malformed(_))
        ));
        assert_eq!(
            parse_opening(r#"{"type":"control"}"#),
            Err(HelloError::NotHello)
        );
    }

    #[test]
    fn control_welcome_has_a_connection_and_no_project_or_session() {
        let reply = json!({
            "type": "control_welcome",
            "protocol_version": 1,
            "connection": "c1",
            "envelope_version": 1,
            "daemon_version": "0.0.0",
            "max_frame_bytes": MAX_FRAME_BYTES
        });
        let HelloReply::ControlWelcome(parsed) = HelloReply::from_json(&reply.to_string()).unwrap()
        else {
            panic!("expected a control_welcome");
        };
        assert_eq!(parsed.connection.as_str(), "c1");
        let written = serde_json::to_value(HelloReply::ControlWelcome(parsed)).unwrap();
        assert_eq!(written, reply);
        assert!(written.get("project").is_none() && written.get("session").is_none());
        assert!(crate::ProjectId::parse(CONTROL_PROJECT).is_ok());
        assert!(is_control_operation("daemon.shutdown"));
        assert!(!is_control_operation("project.info"));
        assert!(!is_control_operation("daemonx.status"));
    }

    /// Decision 0010 rule 17: `daemon_run` is optional both ways. A 1.6 `welcome` (without it)
    /// still reads, as no run; and a client built on the 1.6 type, which doesn't know the field,
    /// still reads a 1.7 `welcome`.
    #[test]
    fn welcome_daemon_run_is_optional_to_old_and_new_readers() {
        let old_welcome = json!({
            "type": "welcome",
            "protocol_version": 1,
            "session": "s1",
            "project": "p1",
            "access": "read_write",
            "envelope_version": 1,
            "daemon_version": "0.0.0",
            "max_frame_bytes": MAX_FRAME_BYTES,
            "roots_outside_project": []
        });
        let HelloReply::Welcome(parsed) = HelloReply::from_json(&old_welcome.to_string()).unwrap()
        else {
            panic!("expected a welcome");
        };
        assert_eq!(parsed.daemon_run, None);
        let written = serde_json::to_value(HelloReply::Welcome(parsed.clone())).unwrap();
        assert_eq!(
            written, old_welcome,
            "no daemon_run is written when there is none"
        );

        let run = "0123456789abcdef0123456789abcdef";
        let new_welcome = HelloReply::Welcome(Welcome {
            daemon_run: Some(run.to_string()),
            ..parsed
        });
        let text = serde_json::to_string(&new_welcome).unwrap();
        let HelloReply::Welcome(again) = HelloReply::from_json(&text).unwrap() else {
            panic!("expected a welcome");
        };
        assert_eq!(again.daemon_run.as_deref(), Some(run));

        /// The 1.6 `welcome`, field for field, as an older client's copy of the type.
        #[derive(Deserialize)]
        #[serde(tag = "type", rename_all = "snake_case")]
        enum OldReply {
            Welcome {
                session: crate::SessionId,
                max_frame_bytes: u64,
                roots_outside_project: Vec<String>,
            },
        }
        let OldReply::Welcome {
            session,
            max_frame_bytes,
            roots_outside_project,
        } = serde_json::from_str(&text).unwrap();
        assert_eq!(session.as_str(), "s1");
        assert_eq!(max_frame_bytes, MAX_FRAME_BYTES as u64);
        assert!(roots_outside_project.is_empty());
    }

    #[test]
    fn reply_is_tagged_and_ignores_unknown_fields() {
        let welcome = json!({
            "type": "welcome",
            "protocol_version": 1,
            "session": "s1",
            "project": "p1",
            "access": "read_only",
            "envelope_version": 1,
            "daemon_version": "0.0.0",
            "max_frame_bytes": MAX_FRAME_BYTES,
            "roots_outside_project": ["/work/shared-art"],
            "from_the_future": true
        });
        let HelloReply::Welcome(parsed) = HelloReply::from_json(&welcome.to_string()).unwrap()
        else {
            panic!("expected a welcome");
        };
        assert_eq!(parsed.session.as_str(), "s1");
        assert_eq!(parsed.max_frame_bytes, MAX_FRAME_BYTES as u64);
        assert_eq!(parsed.roots_outside_project, ["/work/shared-art"]);

        let refused = json!({
            "type": "refused",
            "error": { "code": "invalid_request", "message": "no project file" }
        });
        assert!(matches!(
            HelloReply::from_json(&refused.to_string()).unwrap(),
            HelloReply::Refused(_)
        ));
        assert!(HelloReply::from_json(r#"{"type":"hello"}"#).is_err());
    }

    #[test]
    fn frame_cap_is_sixteen_mebibytes() {
        assert_eq!(MAX_FRAME_BYTES, 16_777_216);
    }

    #[test]
    fn encode_frame_is_one_line() {
        let bytes = encode_frame(&json!({ "text": "a\nb" })).unwrap();
        assert_eq!(bytes, b"{\"text\":\"a\\nb\"}\n");
    }

    #[test]
    fn decoder_splits_frames_across_reads() {
        let mut decoder = FrameDecoder::new(16);
        decoder.feed(b"{\"a\":1}\n{\"b\"");
        assert_eq!(decoder.next_frame(), Ok(Some(b"{\"a\":1}".to_vec())));
        assert_eq!(decoder.next_frame(), Ok(None));
        assert!(decoder.has_partial_frame());
        decoder.feed(b":2}\n\n");
        assert_eq!(decoder.next_frame(), Ok(Some(b"{\"b\":2}".to_vec())));
        assert_eq!(decoder.next_frame(), Ok(Some(Vec::new())));
        assert_eq!(decoder.next_frame(), Ok(None));
        assert!(!decoder.has_partial_frame());
    }

    #[test]
    fn decoder_reads_a_frame_of_exactly_the_cap() {
        let mut decoder = FrameDecoder::new(8);
        decoder.feed(&[b'x'; 8]);
        assert_eq!(decoder.next_frame(), Ok(None));
        decoder.feed(b"\n");
        assert_eq!(decoder.next_frame(), Ok(Some(vec![b'x'; 8])));
    }

    #[test]
    fn decoder_refuses_cap_plus_one_with_or_without_newline() {
        let mut ended = FrameDecoder::new(8);
        ended.feed(&[b'x'; 9]);
        ended.feed(b"\n{}\n");
        assert_eq!(ended.next_frame(), Err(FrameTooLong { cap: 8 }));
        assert_eq!(
            ended.next_frame(),
            Err(FrameTooLong { cap: 8 }),
            "stays broken"
        );

        let mut open = FrameDecoder::new(8);
        open.feed(&[b'x'; 9]);
        assert_eq!(open.next_frame(), Err(FrameTooLong { cap: 8 }));
    }

    fn env(override_address: Option<&str>, xdg: Option<&str>, tmpdir: Option<&str>) -> AddressEnv {
        AddressEnv {
            override_address: override_address.map(OsString::from),
            xdg_runtime_dir: xdg.map(OsString::from),
            tmpdir: tmpdir.map(OsString::from),
        }
    }

    fn socket(path: &str) -> Address {
        Address::Socket(OsString::from(path))
    }

    #[test]
    fn linux_address_uses_xdg_runtime_dir_or_tmp() {
        let uid = AddressUser::Uid(1000);
        assert_eq!(
            resolve_address(
                AddressOs::Linux,
                &env(None, Some("/run/user/1000"), None),
                uid
            ),
            Ok(socket("/run/user/1000/betterstudio/daemon.sock"))
        );
        assert_eq!(
            resolve_address(
                AddressOs::Linux,
                &env(None, Some("/run/user/1000/"), None),
                uid
            ),
            Ok(socket("/run/user/1000/betterstudio/daemon.sock"))
        );
        for xdg in [None, Some("relative/dir")] {
            assert_eq!(
                resolve_address(AddressOs::Linux, &env(None, xdg, Some("/ignored")), uid),
                Ok(socket("/tmp/betterstudio-1000/daemon.sock"))
            );
        }
    }

    /// A macOS `TMPDIR` as GitHub's runners and most Macs have it: 49 bytes.
    const MACOS_TMPDIR: &str = "/var/folders/x7/k2xw1k3s0bq9c7n8g4tjv1ch0000gn/T/";

    #[test]
    fn macos_address_uses_tmpdir_and_fits_sun_path() {
        let uid = AddressUser::Uid(501);
        let Ok(Address::Socket(path)) =
            resolve_address(AddressOs::MacOs, &env(None, None, Some(MACOS_TMPDIR)), uid)
        else {
            panic!("expected a socket path");
        };
        assert_eq!(
            path,
            OsString::from(format!("{MACOS_TMPDIR}betterstudio/daemon.sock"))
        );
        assert!(path.len() < MACOS_SUN_PATH, "{} bytes", path.len());
        assert_eq!(
            resolve_address(AddressOs::MacOs, &env(None, Some("/run/x"), None), uid),
            Ok(socket("/tmp/betterstudio-501/daemon.sock"))
        );
    }

    #[test]
    fn a_socket_path_that_does_not_fit_is_refused() {
        let uid = AddressUser::Uid(501);
        // 79 + 24 = 103 bytes: the most macOS allows; 80 + 24 = 104 does not fit.
        let fits = format!("/{}/", "t".repeat(77));
        assert!(resolve_address(AddressOs::MacOs, &env(None, None, Some(&fits)), uid).is_ok());
        let long = format!("/{}/", "t".repeat(78));
        let err = resolve_address(AddressOs::MacOs, &env(None, None, Some(&long)), uid)
            .expect_err("104 bytes don't fit");
        assert_eq!(err, AddressError::SocketPathTooLong { len: 104, max: 103 });
        assert!(err.to_string().contains(ADDRESS_ENV), "{err}");
        // Linux allows 107.
        assert!(resolve_address(AddressOs::Linux, &env(None, Some(&long), None), uid).is_ok());
        let longer = format!("/{}/", "t".repeat(82));
        assert!(resolve_address(AddressOs::Linux, &env(None, Some(&longer), None), uid).is_err());
        // An override is checked too.
        let override_path = format!("/{}.sock", "o".repeat(110));
        assert!(matches!(
            resolve_address(
                AddressOs::Linux,
                &env(Some(&override_path), None, None),
                uid
            ),
            Err(AddressError::SocketPathTooLong { .. })
        ));
    }

    #[test]
    fn override_replaces_the_address() {
        assert_eq!(
            resolve_address(
                AddressOs::Linux,
                &env(Some("/tmp/x/d.sock"), Some("/run/user/1"), None),
                AddressUser::Uid(1)
            ),
            Ok(socket("/tmp/x/d.sock"))
        );
        assert!(matches!(
            resolve_address(
                AddressOs::MacOs,
                &env(Some("d.sock"), None, None),
                AddressUser::Uid(1)
            ),
            Err(AddressError::BadOverride(_))
        ));
        assert_eq!(
            resolve_address(
                AddressOs::Windows,
                &env(Some(r"\\.\pipe\bs-test-1"), None, None),
                AddressUser::Sid("S-1-5-18")
            ),
            Ok(Address::Pipe(r"\\.\pipe\bs-test-1".into()))
        );
        for bad in [
            r"\\.\pipe\",
            r"C:\pipe\x",
            r"\\.\pipe\a\b",
            r"\\server\pipe\x",
        ] {
            assert!(
                matches!(
                    resolve_address(
                        AddressOs::Windows,
                        &env(Some(bad), None, None),
                        AddressUser::Sid("S-1-5-18")
                    ),
                    Err(AddressError::BadOverride(_))
                ),
                "{bad}"
            );
        }
    }

    #[test]
    fn windows_address_is_a_pipe_named_after_the_sid() {
        let sid = "S-1-5-21-3623811015-3361044348-30300820-1013";
        let Ok(Address::Pipe(name)) = resolve_address(
            AddressOs::Windows,
            &AddressEnv::default(),
            AddressUser::Sid(sid),
        ) else {
            panic!("expected a pipe name");
        };
        assert!(name.starts_with(r"\\.\pipe\"), "{name}");
        assert_eq!(name, format!(r"\\.\pipe\betterstudio-{sid}"));
        for bad in ["", "S-", "S-1-5\\x", "s-1-5", "S-1-5 x", "S-1-5-21/.."] {
            assert!(windows_pipe_name(bad).is_err(), "{bad:?}");
        }
        assert!(matches!(
            resolve_address(
                AddressOs::Windows,
                &AddressEnv::default(),
                AddressUser::Uid(1)
            ),
            Err(AddressError::BadUser(_))
        ));
    }
}
