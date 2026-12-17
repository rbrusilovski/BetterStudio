//! What both front doors share (decision 0008 rule 1): the `betterstudio` CLI (1.4), its MCP
//! server (1.5), and any later client (1.9) without `betterstudio-core`.
//!
//! - [`Invocation`]: an operation to run, turned into a [`Request`] through the client's own
//!   [`Client::request`].
//! - [`studio`]: the remembered Studio, `.betterstudio/studio.json`, and filling its `studio_id`
//!   into a request whose operation's input requires one and leaves it out (0008 rule 8).
//! - [`exit`]: the exit-code table (0008 rule 6).
//! - [`open_session`] and [`open_control`]: the two kinds of connection (decision 0006 rule 4).
//! - [`reports`]: the documented JSON objects the CLI prints with `--json` (0008 rule 5).
//! - [`summarize`]: the short human text for a result, which the CLI prints and the MCP server
//!   returns as a tool result's text (0008 rule 14).
//! - [`mcp_family`]: which MCP tool family an operation belongs to, if any (0008 rule 13).
//!
//! Nothing here depends on `betterstudio-core`: front doors reach the daemon only through the
//! channel, and logic that needs the daemon's state is a daemon operation.

pub mod exit;
pub mod reports;
pub mod studio;
mod summary;

use std::path::{Path, PathBuf};

use betterstudio_protocol::channel::{Address, ClientName, Hello};
use betterstudio_protocol::{
    AccessLevel, ErrorCode, IdempotencyKey, OperationDescriptor, OperationName, OperationVersion,
    Request, ResourceRef, Revision, SideEffects,
};
use serde_json::Value;

use crate::client::{Client, ClientError, ControlClient};
pub use summary::summarize;

/// Why a front door couldn't do what it was asked, before or around talking to the daemon. It
/// carries the 0005 code its JSON error shows and the exit code it ends with (decision 0008
/// rules 5 and 6), which don't always follow from each other: a daemon that can't be reached is
/// `not_connected` and exit 3, not 7.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrontDoorError {
    /// The code the JSON error shows.
    pub code: ErrorCode,
    /// What went wrong, for people. Paths in it are relative to the project folder.
    pub message: String,
    /// The exit code (decision 0008 rule 6).
    pub exit: u8,
}

impl FrontDoorError {
    /// The request is wrong: `invalid_request`, exit 2.
    pub fn invalid(message: impl Into<String>) -> Self {
        Self {
            code: ErrorCode::InvalidRequest,
            message: message.into(),
            exit: exit::INVALID,
        }
    }

    /// A local failure, such as a file that couldn't be written: `internal`, exit 1.
    pub fn local(message: impl Into<String>) -> Self {
        Self {
            code: ErrorCode::Internal,
            message: message.into(),
            exit: exit::FAILED,
        }
    }

    /// The daemon couldn't be reached, refused, or sent something unreadable.
    pub fn client(err: &ClientError) -> Self {
        let message = match err {
            ClientError::Io(io)
                if matches!(
                    io.kind(),
                    std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused
                ) =>
            {
                format!(
                    "the BetterStudio daemon isn't running ({err}); run `betterstudio connect` or \
                 `betterstudio daemon start`"
                )
            }
            _ => err.to_string(),
        };
        Self {
            code: exit::error_code_for(err),
            message,
            exit: exit::exit_code_for(err),
        }
    }

    /// A client failure after `operation`'s request was sent. A changing request (`changing`)
    /// whose connection broke or timed out may have applied: that is `not_connected` with exit 4
    /// (needs a readback, Rik's call 2026-12-16) and a message saying the outcome is unknown and
    /// to read back before trying again. Anything else is [`Self::client`].
    pub fn after_sending(err: &ClientError, operation: &str, changing: bool) -> Self {
        let mut front = Self::client(err);
        if changing && exit::outcome_unknown(err) {
            front.exit = exit::exit_code_after_sending(err, changing);
            front.message = format!(
                "the connection to the BetterStudio daemon broke after {operation} was sent \
                 ({err}); its outcome is unknown: the change may have applied. Read back what it \
                 changes (for example with studio.read) before trying it again."
            );
        }
        front
    }

    /// The JSON error object (decision 0008 rule 5).
    pub fn report(&self) -> reports::ErrorReport {
        reports::ErrorReport {
            error: reports::ErrorBody {
                code: self.code,
                message: self.message.clone(),
            },
        }
    }
}

impl std::fmt::Display for FrontDoorError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for FrontDoorError {}

impl From<&ClientError> for FrontDoorError {
    fn from(err: &ClientError) -> Self {
        Self::client(err)
    }
}

/// One operation to run, as a front door was asked for it (decision 0008 rule 3, `op run`).
#[derive(Debug, Clone, PartialEq)]
pub struct Invocation {
    /// The operation's name.
    pub operation: OperationName,
    /// Which version of its input and output to speak.
    pub version: OperationVersion,
    /// The operation's input, a JSON object.
    pub input: Value,
    /// Plan only.
    pub dry_run: bool,
    /// Stop with `stale_revision` if the current revision differs.
    pub expected_revision: Option<Revision>,
    /// Apply at most once per project.
    pub idempotency_key: Option<IdempotencyKey>,
    /// Resources the operation may touch; empty means the session's whole scope.
    pub scope: Vec<ResourceRef>,
}

impl Invocation {
    /// An invocation of `operation` at `version` with `input`, checking each: the name must be
    /// a valid operation name, the version above 0 and the input a JSON object. Anything else is
    /// `invalid_request`, exit 2.
    pub fn new(operation: &str, version: u32, input: Value) -> Result<Self, FrontDoorError> {
        let name = OperationName::parse(operation)
            .map_err(|err| FrontDoorError::invalid(format!("operation {operation:?}: {err}")))?;
        let version = OperationVersion::new(version).map_err(|err| {
            FrontDoorError::invalid(format!("operation version {version}: {err}"))
        })?;
        if !input.is_object() {
            return Err(FrontDoorError::invalid(
                "the operation's input must be a JSON object",
            ));
        }
        Ok(Self {
            operation: name,
            version,
            input,
            dry_run: false,
            expected_revision: None,
            idempotency_key: None,
            scope: Vec::new(),
        })
    }

    /// Sets `expected_revision` from text, checking it is a valid revision.
    pub fn with_expected_revision(
        mut self,
        revision: Option<&str>,
    ) -> Result<Self, FrontDoorError> {
        self.expected_revision = revision
            .map(|text| {
                Revision::parse(text)
                    .map_err(|err| FrontDoorError::invalid(format!("expected revision: {err}")))
            })
            .transpose()?;
        Ok(self)
    }

    /// Sets `idempotency_key` from text, checking it is a valid key.
    pub fn with_idempotency_key(mut self, key: Option<&str>) -> Result<Self, FrontDoorError> {
        self.idempotency_key = key
            .map(|text| {
                IdempotencyKey::parse(text)
                    .map_err(|err| FrontDoorError::invalid(format!("idempotency key: {err}")))
            })
            .transpose()?;
        Ok(self)
    }

    /// The request for this invocation on `client`'s session, built with [`Client::request`].
    pub fn to_request(&self, client: &Client) -> Request {
        self.fill(client.request(self.operation.as_str(), self.version.get(), Value::Null))
    }

    /// The request for this invocation on a control connection (only `daemon.*` operations).
    pub fn to_control_request(&self, client: &ControlClient) -> Request {
        self.fill(client.request(self.operation.as_str(), self.version.get(), Value::Null))
    }

    fn fill(&self, mut request: Request) -> Request {
        request.input = self.input.clone();
        request.dry_run = self.dry_run;
        request.expected_revision = self.expected_revision.clone();
        request.idempotency_key = self.idempotency_key.clone();
        request.scope = self.scope.clone();
        request
    }

    /// Whether the invocation's input names a `studio_id`.
    pub fn names_studio(&self) -> bool {
        self.input.get("studio_id").is_some()
    }
}

/// The project folder a front door works on: `given`, or the current folder, made absolute
/// (decision 0008 rule 4). It isn't checked to exist here; the daemon's `hello` does that.
pub fn project_folder(given: Option<&Path>) -> Result<PathBuf, FrontDoorError> {
    let folder = match given {
        Some(path) => path.to_path_buf(),
        None => std::env::current_dir().map_err(|err| {
            FrontDoorError::local(format!("couldn't read the current folder: {err}"))
        })?,
    };
    std::path::absolute(&folder)
        .map_err(|err| FrontDoorError::invalid(format!("the project folder: {err}")))
}

/// Opens a project session on `folder` asking for `access` (decision 0006 rule 4, 0008 rule 4).
/// The daemon grants the lower of `access` and the project's `max_access`.
pub async fn open_session(
    address: &Address,
    folder: &Path,
    access: AccessLevel,
    client: ClientName,
) -> Result<Client, FrontDoorError> {
    let hello = hello_for(folder, access, client)?;
    Client::connect(address, &hello, crate::client::DEFAULT_TIMEOUT)
        .await
        .map_err(|err| session_error(&err))
}

/// The `hello` that opens a project session on `folder` asking for `access`.
pub fn hello_for(
    folder: &Path,
    access: AccessLevel,
    client: ClientName,
) -> Result<Hello, FrontDoorError> {
    let root = folder
        .to_str()
        .ok_or_else(|| FrontDoorError::invalid("the project folder's path isn't valid Unicode"))?;
    Ok(Hello::new(client, root, access))
}

/// A failure to open a project session, as a front door reports it: a refused `hello`
/// (`invalid_request`: no project file, or a clashing project) says to run `betterstudio doctor`.
pub fn session_error(err: &ClientError) -> FrontDoorError {
    let mut front = FrontDoorError::client(err);
    if front.code == ErrorCode::InvalidRequest {
        front
            .message
            .push_str("; run `betterstudio doctor` to see what to do next");
    }
    front
}

/// Opens a control connection (decision 0006 rules 4 and 8): no project, only `daemon.*`
/// operations. Only for commands a person runs from the CLI; the MCP server must never call this.
pub async fn open_control(
    address: &Address,
    client: ClientName,
) -> Result<ControlClient, ClientError> {
    Client::connect_control(address, client, crate::client::DEFAULT_TIMEOUT).await
}

/// The most seconds `sync.write_script` waits for Studio (decision 0009 rule 9): the daemon
/// refuses a larger `wait_seconds`. Core's `MAX_WAIT_SECONDS` is the same number (the sdk can't
/// depend on core); a test in `betterstudio-cli` checks they agree.
pub const MAX_SCRIPT_WAIT_SECONDS: u64 = 30;

/// How long a front door waits for `request`'s result (PR 16 review, must-fix 2). Every
/// operation gets the client's [`DEFAULT_TIMEOUT`](crate::client::DEFAULT_TIMEOUT). A
/// `sync.write_script` that isn't a dry run also waits up to `wait_seconds` for Studio after its
/// readback and write, then reads Studio back once more, so it gets that usual budget **plus**
/// its wait: at the 30-second maximum it answers `partially_applied` with `timeout` well before
/// the client gives up, instead of the client reporting an unknown outcome. A `wait_seconds`
/// left out or not a whole number counts as the maximum (the front doors don't copy the daemon's
/// default; a longer allowance only matters if the daemon hangs), and one over the maximum
/// counts as the maximum too (the daemon refuses it at once).
pub fn read_timeout(request: &Request) -> std::time::Duration {
    let usual = crate::client::DEFAULT_TIMEOUT;
    if request.operation.name.as_str() != "sync.write_script" || request.dry_run {
        return usual;
    }
    let wait = request
        .input
        .get("wait_seconds")
        .and_then(Value::as_u64)
        .map_or(MAX_SCRIPT_WAIT_SECONDS, |w| w.min(MAX_SCRIPT_WAIT_SECONDS));
    usual + std::time::Duration::from_secs(wait)
}

/// The MCP tool family an operation belongs to (decision 0008 rule 13), or `None` when the MCP
/// server doesn't expose it: `daemon.shutdown`, any `external` or `irreversible` operation, and
/// any operation whose name falls in no family. `sync.write_script` is `script_change` (decision
/// 0009 rule 14); any other changing `sync.*` operation stays out until a decision names its
/// family.
pub fn mcp_family(descriptor: &OperationDescriptor) -> Option<&'static str> {
    let name = descriptor.name.as_str();
    if descriptor.side_effects.needs_approval() {
        return None;
    }
    if name == "daemon.operations" {
        return Some("describe_operation");
    }
    if name == "sync.write_script" && descriptor.side_effects == SideEffects::ChangesProject {
        return Some("script_change");
    }
    if name.starts_with("project.") || name.starts_with("sync.") || name == "daemon.status" {
        return (descriptor.side_effects == SideEffects::ReadOnly).then_some("project");
    }
    if name.starts_with("studio.") {
        return Some(if descriptor.side_effects == SideEffects::ReadOnly {
            "scene_read"
        } else {
            "scene_change"
        });
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_script_write_waits_its_wait_on_top_of_the_usual_timeout() {
        use std::time::Duration;
        let usual = crate::client::DEFAULT_TIMEOUT;
        let request = |name: &str, input: Value, dry_run: bool| {
            let mut request = crate::client::new_request(
                betterstudio_protocol::ProjectId::parse("p").unwrap(),
                betterstudio_protocol::SessionId::parse("s").unwrap(),
                name,
                1,
                input,
            );
            request.dry_run = dry_run;
            request
        };
        let write = |input| read_timeout(&request("sync.write_script", input, false));
        assert_eq!(
            write(json!({ "wait_seconds": 30 })),
            usual + Duration::from_secs(30)
        );
        assert_eq!(write(json!({ "wait_seconds": 0 })), usual);
        assert_eq!(
            write(json!({ "wait_seconds": 5 })),
            usual + Duration::from_secs(5)
        );
        assert_eq!(write(json!({})), usual + Duration::from_secs(30));
        assert_eq!(
            write(json!({ "wait_seconds": 99 })),
            usual + Duration::from_secs(30)
        );
        assert_eq!(
            write(json!({ "wait_seconds": "x" })),
            usual + Duration::from_secs(30)
        );
        let dry = request("sync.write_script", json!({ "wait_seconds": 30 }), true);
        assert_eq!(read_timeout(&dry), usual);
        let check = request("sync.check", json!({ "wait_seconds": 30 }), false);
        assert_eq!(read_timeout(&check), usual);
    }

    #[test]
    fn a_broken_change_says_its_outcome_is_unknown_and_to_read_back() {
        let changed =
            FrontDoorError::after_sending(&ClientError::Closed, "studio.set_properties", true);
        assert_eq!(changed.exit, exit::NEEDS_READBACK);
        assert_eq!(changed.code, ErrorCode::NotConnected);
        assert!(changed.message.contains("outcome is unknown"), "{changed}");
        assert!(changed.message.contains("studio.read"), "{changed}");
        let read = FrontDoorError::after_sending(&ClientError::Closed, "studio.read", false);
        assert_eq!(read, FrontDoorError::client(&ClientError::Closed));
        assert_eq!(read.exit, exit::DAEMON_UNREACHABLE);
        let malformed = ClientError::Malformed("x".into());
        assert_eq!(
            FrontDoorError::after_sending(&malformed, "studio.set_properties", true),
            FrontDoorError::client(&malformed)
        );
    }

    #[test]
    fn an_invocation_checks_its_name_version_and_input() {
        assert!(Invocation::new("studio.read", 1, json!({})).is_ok());
        let bad = Invocation::new("Studio Read", 1, json!({})).unwrap_err();
        assert_eq!((bad.code, bad.exit), (ErrorCode::InvalidRequest, 2));
        assert_eq!(
            Invocation::new("studio.read", 0, json!({}))
                .unwrap_err()
                .exit,
            2
        );
        assert_eq!(
            Invocation::new("studio.read", 1, json!([1]))
                .unwrap_err()
                .exit,
            2
        );
        let inv = Invocation::new("studio.read", 1, json!({}))
            .unwrap()
            .with_expected_revision(Some(""));
        assert_eq!(inv.unwrap_err().exit, 2);
    }

    fn descriptor(name: &str, side_effects: SideEffects) -> OperationDescriptor {
        OperationDescriptor {
            name: OperationName::parse(name).unwrap(),
            version: OperationVersion::new(1).unwrap(),
            description: String::new(),
            side_effects,
            required_access: side_effects.required_access(),
            needs_approval: side_effects.needs_approval(),
            duration: betterstudio_protocol::DurationClass::Instant,
            cost: String::new(),
            needs_editor: false,
            deadline_seconds: None,
            input_schema: json!({}),
            output_schema: json!({}),
        }
    }

    #[test]
    fn families_follow_0008_rule_13() {
        use SideEffects::*;
        let cases = [
            ("project.info", ReadOnly, Some("project")),
            ("daemon.status", ReadOnly, Some("project")),
            ("sync.status", ReadOnly, Some("project")),
            ("sync.check", ReadOnly, Some("project")),
            ("sync.write_script", ChangesProject, Some("script_change")),
            ("sync.delete_script", ChangesProject, None),
            ("studio.probe", ReadOnly, Some("scene_read")),
            ("studio.read", ReadOnly, Some("scene_read")),
            (
                "studio.set_properties",
                ChangesProject,
                Some("scene_change"),
            ),
            ("daemon.operations", ReadOnly, Some("describe_operation")),
            ("daemon.shutdown", ChangesDaemon, None),
            ("studio.publish", Irreversible, None),
            ("assets.upload", External, None),
            ("skills.list", ReadOnly, None),
        ];
        for (name, effects, family) in cases {
            assert_eq!(mcp_family(&descriptor(name, effects)), family, "{name}");
        }
    }
}
