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
//! - [`readback`]: the read that settles a change whose outcome is unknown or that conflicted
//!   (decision 0010 rules 19 and 20).
//! - [`running`]: waiting for a tool's run, with its progress and cancelling it (decision 0017).
//!
//! Nothing here depends on `betterstudio-core`: front doors reach the daemon only through the
//! channel, and logic that needs the daemon's state is a daemon operation.

pub mod exit;
pub mod readback;
pub mod reports;
pub mod running;
pub mod studio;
mod summary;

use std::path::{Path, PathBuf};

use betterstudio_protocol::channel::{Address, ClientName, Hello};
use betterstudio_protocol::{
    AccessLevel, ErrorCode, IdempotencyKey, OperationDescriptor, OperationName, OperationVersion,
    Request, ResourceRef, Revision, SKILLS_RUN, SKILLS_RUN_CHANGE, SideEffects,
};
use serde_json::Value;

use crate::client::{Client, ClientError, ControlClient};
pub use summary::{summarize, summarize_for};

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
    /// More for programs, shown as the JSON error's `details`: the MCP server's readback after
    /// a change whose daemon restarted (`{"readback": …}`, decision 0010 rule 19). Usually none.
    pub details: Option<Value>,
}

impl FrontDoorError {
    /// The request is wrong: `invalid_request`, exit 2.
    pub fn invalid(message: impl Into<String>) -> Self {
        Self {
            code: ErrorCode::InvalidRequest,
            message: message.into(),
            exit: exit::INVALID,
            details: None,
        }
    }

    /// A local failure, such as a file that couldn't be written: `internal`, exit 1.
    pub fn local(message: impl Into<String>) -> Self {
        Self {
            code: ErrorCode::Internal,
            message: message.into(),
            exit: exit::FAILED,
            details: None,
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
            details: None,
        }
    }

    /// A client failure after `operation`'s request, with `input`, was sent. A changing request
    /// (`changing`) whose connection broke or timed out may have applied: that is
    /// `not_connected` with exit 4 (needs a readback, Rik's call 2026-12-16) and a message
    /// saying the outcome is unknown and what may be so ([`readback::what_may_be`]), that it wasn't
    /// sent again, and which read settles it, built from the request's own input (decision 0010
    /// rule 20). Anything else is [`Self::client`].
    pub fn after_sending(
        err: &ClientError,
        operation: &str,
        input: &Value,
        changing: bool,
    ) -> Self {
        let mut front = Self::client(err);
        if changing && exit::outcome_unknown(err) {
            front.exit = exit::exit_code_after_sending(err, changing);
            front.message = format!(
                "the connection to the BetterStudio daemon broke after {operation} was sent \
                 ({err}); its outcome is unknown: {}, and it was not sent again. Before trying it \
                 again, {}.",
                readback::what_may_be(operation),
                readback::unknown_outcome_hint(operation, input)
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
                details: self.details.clone(),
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

    /// Sets `expected_revision` from text, checking it is a valid revision. A test run takes none:
    /// it has nothing to compare it with (decision 0013 rule 5).
    pub fn with_expected_revision(
        mut self,
        revision: Option<&str>,
    ) -> Result<Self, FrontDoorError> {
        if revision.is_some() && self.runs_tests() {
            return Err(FrontDoorError::invalid(
                "studio.run_tests takes no expected revision: it tests what Studio holds now. Look \
                 at a script's state with sync.check first",
            ));
        }
        self.expected_revision = revision
            .map(|text| {
                Revision::parse(text)
                    .map_err(|err| FrontDoorError::invalid(format!("expected revision: {err}")))
            })
            .transpose()?;
        Ok(self)
    }

    /// Whether this is a test run.
    fn runs_tests(&self) -> bool {
        readback::is_test_run(self.operation.as_str())
    }

    /// Sets `idempotency_key` from text, checking it is a valid key. A test run takes none: its
    /// request is the same every time, so a key used again would answer with an earlier run's
    /// result, even after the script changed (decision 0013 rule 5).
    pub fn with_idempotency_key(mut self, key: Option<&str>) -> Result<Self, FrontDoorError> {
        if key.is_some() && self.runs_tests() {
            return Err(FrontDoorError::invalid(
                "studio.run_tests takes no idempotency key: a repeat would give an earlier run's \
                 result without running the tests",
            ));
        }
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

    /// Whether the invocation's input names a `studio_id`. For a run of a skill's tool, that is the
    /// tool's input.
    pub fn names_studio(&self) -> bool {
        let (_, input) = asked_for(self.operation.as_str(), &self.input);
        input.get("studio_id").is_some()
    }
}

/// What a request asks for in the end, and the input for it: the tool, if it runs one for a skill,
/// and otherwise the operation itself.
pub fn asked_for<'a>(operation: &'a str, input: &'a Value) -> (&'a str, &'a Value) {
    if [SKILLS_RUN, SKILLS_RUN_CHANGE].contains(&operation)
        && let (Some(Value::String(tool)), Some(input)) = (input.get("tool"), input.get("input"))
    {
        return (tool, input);
    }
    (operation, input)
}

/// What describes the operation that `invocation` asks for in the end ([`asked_for`]): `own`, which
/// describes its operation, or the tool that it runs for a skill, from `all`.
pub fn asked_descriptor<'a>(
    invocation: &Invocation,
    own: Option<&'a OperationDescriptor>,
    all: &'a [OperationDescriptor],
) -> Option<&'a OperationDescriptor> {
    let operation = invocation.operation.as_str();
    match asked_for(operation, &invocation.input).0 {
        asked if asked == operation => own,
        tool => {
            let tools = all.iter().filter(|d| d.name.as_str() == tool);
            tools.max_by_key(|d| d.version.get())
        }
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

/// How much longer than an operation's `deadline_seconds` a front door waits for its result
/// (decision 0010 rule 18): the daemon answers by the deadline, so a front door that gives up
/// means the daemon itself is gone or stuck, not that Studio was slow.
pub const DEADLINE_MARGIN: std::time::Duration = std::time::Duration::from_secs(10);

/// How long a front door waits for the result of a request to `descriptor`'s operation
/// (decision 0010 rule 18): its `deadline_seconds` plus [`DEADLINE_MARGIN`], or the client's
/// usual [`DEFAULT_TIMEOUT`](crate::client::DEFAULT_TIMEOUT) for an operation with no deadline
/// or one the daemon didn't list. The same for a dry run: the daemon answers it by the same
/// deadline.
pub fn read_timeout(descriptor: Option<&OperationDescriptor>) -> std::time::Duration {
    match descriptor.and_then(|d| d.deadline_seconds) {
        Some(seconds) => std::time::Duration::from_secs(u64::from(seconds)) + DEADLINE_MARGIN,
        None => crate::client::DEFAULT_TIMEOUT,
    }
}

/// The MCP tool family an operation belongs to (decision 0008 rule 13), or `None` when the MCP
/// server doesn't expose it: `daemon.shutdown`, any `external` or `irreversible` operation, and
/// any operation whose name falls in no family. `sync.write_script` is `script_change` (decision
/// 0009 rule 14); any other changing `sync.*` operation stays out until a decision names its
/// family. `studio.run_tests` is `test_run` (decision 0013 rule 6): in `scene_change` it would be
/// called destructive, which it isn't. `knowledge.*` that only reads is `knowledge`, and `skills.*`
/// is `skills` or `skills_change` (decision 0019 rule 11). A tool is in `tools`, whatever its name, if
/// it only reads. `asset.import` changes the place, so it is in `scene_change`; any other tool that
/// changes something stays out until a family for it is named here. `skills.run_change` is where the
/// tools that it runs are: a person who always allows changes of the project's skills hasn't allowed
/// changes of the place.
pub fn mcp_family(descriptor: &OperationDescriptor) -> Option<&'static str> {
    let name = descriptor.name.as_str();
    if descriptor.side_effects.needs_approval() {
        return None;
    }
    if ["asset.import", SKILLS_RUN_CHANGE].contains(&name)
        && descriptor.side_effects == SideEffects::ChangesProject
    {
        return Some("scene_change");
    }
    if name.starts_with("skills.") {
        return Some(if descriptor.side_effects == SideEffects::ReadOnly {
            "skills"
        } else {
            "skills_change"
        });
    }
    if name.starts_with("knowledge.") {
        return (descriptor.side_effects == SideEffects::ReadOnly).then_some("knowledge");
    }
    if descriptor.tool.is_some() {
        return (descriptor.side_effects == SideEffects::ReadOnly).then_some("tools");
    }
    if name == "daemon.operations" {
        return Some("describe_operation");
    }
    if name == "sync.write_script" && descriptor.side_effects == SideEffects::ChangesProject {
        return Some("script_change");
    }
    if name.starts_with("evidence.") {
        return (descriptor.side_effects == SideEffects::ReadOnly).then_some("evidence");
    }
    if name.starts_with("project.") || name.starts_with("sync.") || name == "daemon.status" {
        return (descriptor.side_effects == SideEffects::ReadOnly).then_some("project");
    }
    if name == "studio.run_tests" {
        return Some("test_run");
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
    fn read_timeout_is_the_descriptors_deadline_plus_ten_seconds() {
        use std::time::Duration;
        let mut d = descriptor("sync.write_script", SideEffects::ChangesProject);
        d.deadline_seconds = Some(55);
        assert_eq!(read_timeout(Some(&d)), Duration::from_secs(65));
        d.deadline_seconds = Some(10);
        assert_eq!(read_timeout(Some(&d)), Duration::from_secs(20));
        d.deadline_seconds = None;
        assert_eq!(read_timeout(Some(&d)), crate::client::DEFAULT_TIMEOUT);
        assert_eq!(read_timeout(None), crate::client::DEFAULT_TIMEOUT);
    }

    #[test]
    fn a_broken_change_says_its_outcome_is_unknown_and_to_read_back() {
        let input = json!({ "studio_id": "s1", "path": "W.P", "properties": { "X": 1 } });
        let changed = FrontDoorError::after_sending(
            &ClientError::Closed,
            "studio.set_properties",
            &input,
            true,
        );
        assert_eq!(changed.exit, exit::NEEDS_READBACK);
        assert_eq!(changed.code, ErrorCode::NotConnected);
        assert!(changed.message.contains("outcome is unknown"), "{changed}");
        assert!(
            changed
                .message
                .contains("betterstudio op run studio.read --input"),
            "{changed}"
        );
        let script = json!({ "path": "src/a.luau", "content": "x" });
        let changed = FrontDoorError::after_sending(
            &ClientError::Timeout,
            "sync.write_script",
            &script,
            true,
        );
        assert_eq!(changed.exit, exit::NEEDS_READBACK);
        assert!(
            changed
                .message
                .contains(r#"betterstudio op run sync.check --input '{"paths":["src/a.luau"]}'"#),
            "{changed}"
        );
        let read =
            FrontDoorError::after_sending(&ClientError::Closed, "studio.read", &input, false);
        assert_eq!(read, FrontDoorError::client(&ClientError::Closed));
        assert_eq!(read.exit, exit::DAEMON_UNREACHABLE);
        let malformed = ClientError::Malformed("x".into());
        assert_eq!(
            FrontDoorError::after_sending(&malformed, "studio.set_properties", &input, true),
            FrontDoorError::client(&malformed)
        );
    }

    #[test]
    fn a_run_for_a_skill_asks_for_the_tool() {
        let tool = json!({ "file": "a.glb", "studio_id": "s" });
        let input = json!({ "use": "u", "tool": "asset.import", "input": tool });
        for name in ["skills.run", "skills.run_change"] {
            assert_eq!(asked_for(name, &input), ("asset.import", &tool));
            assert!(
                Invocation::new(name, 1, input.clone())
                    .unwrap()
                    .names_studio()
            );
        }
        assert_eq!(asked_for("skills.use", &input), ("skills.use", &input));
        // Without a tool or its input, the daemon refuses it.
        for input in [
            json!({ "tool": "asset.import" }),
            json!({ "input": {} }),
            json!(1),
        ] {
            assert_eq!(asked_for("skills.run", &input), ("skills.run", &input));
        }
    }

    #[test]
    fn an_invocation_checks_its_name_version_and_input() {
        assert!(Invocation::new("studio.read", 2, json!({})).is_ok());
        let bad = Invocation::new("Studio Read", 1, json!({})).unwrap_err();
        assert_eq!((bad.code, bad.exit), (ErrorCode::InvalidRequest, 2));
        assert_eq!(
            Invocation::new("studio.read", 0, json!({}))
                .unwrap_err()
                .exit,
            2
        );
        assert_eq!(
            Invocation::new("studio.read", 2, json!([1]))
                .unwrap_err()
                .exit,
            2
        );
        let inv = Invocation::new("studio.read", 2, json!({}))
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
            tool: None,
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
            ("evidence.list", ReadOnly, Some("evidence")),
            ("knowledge.check", ReadOnly, Some("knowledge")),
            ("knowledge.lookup", ReadOnly, Some("knowledge")),
            ("knowledge.search", ReadOnly, Some("knowledge")),
            ("knowledge.fetch", ChangesDaemon, None),
            ("evidence.inspect", ReadOnly, Some("evidence")),
            ("evidence.prune", ChangesProject, None),
            ("studio.probe", ReadOnly, Some("scene_read")),
            ("studio.read", ReadOnly, Some("scene_read")),
            (
                "studio.set_properties",
                ChangesProject,
                Some("scene_change"),
            ),
            ("studio.run_tests", ChangesProject, Some("test_run")),
            ("daemon.operations", ReadOnly, Some("describe_operation")),
            ("daemon.shutdown", ChangesDaemon, None),
            ("studio.publish", Irreversible, None),
            ("assets.upload", External, None),
            ("skills.list", ReadOnly, Some("skills")),
            ("skills.use", ReadOnly, Some("skills")),
            ("skills.install", ChangesProject, Some("skills_change")),
            ("skills.update", ChangesProject, Some("skills_change")),
            ("skills.rollback", ChangesProject, Some("skills_change")),
            ("skills.run", ReadOnly, Some("skills")),
            ("skills.run_change", ChangesProject, Some("scene_change")),
        ];
        for (name, effects, family) in cases {
            assert_eq!(mcp_family(&descriptor(name, effects)), family, "{name}");
        }
        // A tool's name doesn't matter: `studio.capture` isn't in scene_read.
        for (name, effects, family) in [
            ("mesh.inspect", ReadOnly, Some("tools")),
            ("studio.capture", ReadOnly, Some("tools")),
            ("asset.check", ReadOnly, Some("tools")),
            ("asset.import", ChangesProject, Some("scene_change")),
            ("studio.import", ChangesProject, None),
            ("mesh.upload", External, None),
            // These have the facts of a tool, for the tool that they run.
            ("skills.run", ReadOnly, Some("skills")),
            ("skills.run_change", ChangesProject, Some("scene_change")),
        ] {
            let mut tool = descriptor(name, effects);
            tool.tool = Some(betterstudio_protocol::ToolFacts {
                needs: vec![],
                changes: vec![],
                limits: betterstudio_protocol::ToolLimits {
                    time_seconds: 1,
                    file_bytes: None,
                    answer_bytes: 1,
                },
            });
            assert_eq!(mcp_family(&tool), family, "{name}");
        }
    }
}
