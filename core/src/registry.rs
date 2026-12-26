//! The operation registry: every operation registered once, with the descriptor both front doors
//! list and the typed handler the dispatcher calls (spec §13.3, decision 0006 rule 9).

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use betterstudio_protocol::schema::{input_schema, output_schema};
use betterstudio_protocol::{
    Acknowledgement, Change, DurationClass, ErrorCode, Operation, OperationDescriptor,
    OperationError, OperationName, OperationVersion, Request, Revision, SideEffects, ToolFacts,
    Warning,
};
use betterstudio_toolkit::process::Stop;
use schemars::JsonSchema;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::dispatch::schema_mismatch;
use crate::early::EarlyAnswer;
use crate::evidence::EvidenceDraft;
use crate::paths::{ProjectRoots, ScopedPath};
use crate::permissions;
use crate::project::Project;
use crate::session::{ControlConnection, Session};
use crate::state::DaemonState;
use crate::tools::{self, ChangeGate, Runs, STOP_SECONDS, StartedTool, Tool, ToolHandler};
use crate::turns::{NoTurn, Turn};

/// What an operation says about itself; the registry adds the schemas and the derived fields to
/// make its [`OperationDescriptor`].
#[derive(Debug, Clone)]
pub struct OperationInfo {
    /// Two or more dotted lowercase segments, such as `project.info`.
    pub name: &'static str,
    /// The version of its input and output.
    pub version: u32,
    /// What it does, in one line.
    pub description: &'static str,
    /// What running it can change.
    pub side_effects: SideEffects,
    /// How long it is expected to take.
    pub duration: DurationClass,
    /// What it costs to run, for people.
    pub cost: &'static str,
    /// Whether it needs an interactive editor (Studio) open.
    pub needs_editor: bool,
    /// The longest it may take for any input, in seconds, from when its handler starts
    /// (decision 0010 rule 16). Required for an operation that isn't `read_only`; every
    /// built-in operation has one, so a front door never has to guess.
    pub deadline_seconds: Option<u32>,
}

/// One operation: typed input and output, and the code that runs it.
///
/// `Input` must refuse unknown fields (`#[serde(deny_unknown_fields)]`) and be a JSON object;
/// [`Registry::add`] panics otherwise, so a mistake shows at startup, not at request time.
pub trait Handler: Send + Sync + 'static {
    /// What the operation reads from the request's `input`.
    type Input: DeserializeOwned + JsonSchema;
    /// What the operation puts in the result's `output`.
    type Output: Serialize + JsonSchema;

    /// The operation's name, version and other descriptor fields.
    fn info(&self) -> OperationInfo;

    /// Whether this operation can report a change. One that never does gets no running note, which
    /// a crash would turn into the record of a change that was never made (decision 0012 rule 12).
    fn reports_changes(&self) -> bool {
        true
    }

    /// What the operation adds to its descriptor when it is a tool. Tools are written as a
    /// [`Tool`](crate::tools::Tool) and added with [`Registry::add_tool`], which fills this in.
    fn tool(&self) -> Option<ToolFacts> {
        None
    }

    /// Runs the operation, or only plans it when [`Context::dry_run`] is true: then every change
    /// it reports must be `planned`. An `Err` becomes a `failed` result with that error and no
    /// changes.
    fn run(
        &self,
        ctx: &Context<'_>,
        input: Self::Input,
    ) -> Result<Outcome<Self::Output>, OperationError>;
}

/// What a handler reports. The dispatcher derives the status from it: no errors is `succeeded`;
/// errors with at least one applied change is `partially_applied`; otherwise `failed`.
#[derive(Debug, Clone)]
pub struct Outcome<T> {
    /// The operation's output, if it returns data.
    pub output: Option<T>,
    /// Every change planned or made.
    pub changes: Vec<Change>,
    /// Things the agent should know that didn't stop the operation.
    pub warnings: Vec<Warning>,
    /// What went wrong.
    pub errors: Vec<OperationError>,
    /// The revision the operation started from, when known.
    pub revision_before: Option<Revision>,
    /// The new revision, only when the destination acknowledged the change.
    pub revision_after: Option<Revision>,
    /// How the changes were confirmed.
    pub acknowledgement: Acknowledgement,
    /// What the operation checked for each change it applied or left `unknown`: the dispatcher
    /// turns these into evidence records and gives each change its record's ID (decision 0012
    /// rules 4 to 6). A handler never names evidence IDs itself.
    pub evidence: Vec<EvidenceDraft>,
}

impl<T> Outcome<T> {
    /// An outcome with this output and nothing else.
    pub fn output(output: T) -> Self {
        Self {
            output: Some(output),
            ..Self::empty()
        }
    }

    /// An outcome with no output, changes or errors.
    pub fn empty() -> Self {
        Self {
            output: None,
            changes: Vec::new(),
            warnings: Vec::new(),
            errors: Vec::new(),
            revision_before: None,
            revision_after: None,
            acknowledgement: Acknowledgement::None,
            evidence: Vec::new(),
        }
    }

    fn try_map<U, E>(mut self, f: impl FnOnce(T) -> Result<U, E>) -> Result<Outcome<U>, E> {
        let output = self.output.take().map(f).transpose()?;
        Ok(self.with_output(output))
    }

    /// The same with another output.
    pub(crate) fn with_output<U>(self, output: Option<U>) -> Outcome<U> {
        Outcome {
            output,
            changes: self.changes,
            warnings: self.warnings,
            errors: self.errors,
            revision_before: self.revision_before,
            revision_after: self.revision_after,
            acknowledgement: self.acknowledgement,
            evidence: self.evidence,
        }
    }
}

/// Who sent a request: a project session, or a control connection, which has no project and
/// may run only `daemon.*` operations (decision 0006 rules 4 and 8).
#[derive(Debug, Clone, Copy)]
pub enum Caller<'a> {
    /// A project session, opened by a `hello`.
    Session(&'a Session),
    /// A control connection, opened by a `control_hello`.
    Control(&'a ControlConnection),
}

/// What a handler can see: who called (a session and its project, or a control connection), the
/// request, the daemon and its operation registry.
pub struct Context<'a> {
    pub(crate) caller: Caller<'a>,
    pub(crate) request: &'a Request,
    pub(crate) daemon: &'a DaemonState,
    pub(crate) registry: &'a Registry,
    /// Whether to stop before it is done. Only tools look at it (decision 0017 rule 4).
    pub(crate) stop: &'a Stop,
    /// Whether the change of a tool that changes something is on its way.
    pub(crate) gate: &'a ChangeGate,
    /// What a stopping daemon says if this request's own answer doesn't come in time.
    pub(crate) early: &'a EarlyAnswer,
}

impl Context<'_> {
    /// Runs another operation as this one's work: for the same caller, in the same scope, as a dry
    /// run if this is one, and with this one's cancel and change gate. What the dispatcher checks
    /// before it runs an operation is checked here for the other one too. If the other one is a tool
    /// that doesn't end in time, the client hears so by the tool's own limit, with `if_given_up` as
    /// the `output`.
    pub(crate) fn run_another(
        &self,
        operation: Operation,
        input: Value,
        if_given_up: Value,
    ) -> Result<Outcome<Value>, OperationError> {
        let Lookup::Found(found) = self.registry.lookup(&operation) else {
            return Err(OperationError {
                code: ErrorCode::UnknownOperation,
                message: format!(
                    "there is no {} version {}",
                    operation.name, operation.version
                ),
                resource: None,
                details: None,
                retriable: false,
            });
        };
        let request = Request {
            operation,
            input,
            ..self.request.clone()
        };
        permissions::check(self.project_session()?, &request, found.descriptor())?;
        let prepared = found.prepare(request.input.clone())?;
        if let Some(facts) = &found.descriptor().tool {
            let limit_seconds = facts.limits.time_seconds;
            let most = Duration::from_secs((limit_seconds + STOP_SECONDS).into());
            self.gate.starts(StartedTool {
                name: request.operation.name.clone(),
                give_up_at: tokio::time::Instant::now() + most,
                limit_seconds,
                output: if_given_up,
            });
        }
        prepared(&Context {
            caller: self.caller,
            request: &request,
            daemon: self.daemon,
            registry: self.registry,
            stop: self.stop,
            gate: self.gate,
            early: self.early,
        })
    }

    /// A tool that changes something calls this right before it sends its change, and doesn't send it
    /// when this fails: the client was already told that nothing changed.
    pub(crate) fn sends_change(&self) -> Result<(), OperationError> {
        if self.gate.send() {
            return Ok(());
        }
        let name = self.request.operation.name.as_str();
        let why = self.stop.asked().unwrap_or(tools::CANCEL_REQUESTED);
        Err(tools::cancelled(name, why, true))
    }

    /// Who sent the request.
    pub fn caller(&self) -> Caller<'_> {
        self.caller
    }

    /// The project session running the operation; `None` on a control connection, which only
    /// `daemon.*` operations ever see.
    pub fn session(&self) -> Option<&Session> {
        match self.caller {
            Caller::Session(session) => Some(session),
            Caller::Control(_) => None,
        }
    }

    /// The project session running the operation, or `permission_denied` on a control
    /// connection. For operations that act on a project.
    pub fn project_session(&self) -> Result<&Session, OperationError> {
        self.session().ok_or_else(|| {
            permissions::denied(
                "this operation needs a project session, and a control connection has no project",
            )
        })
    }

    /// The session's project; `None` on a control connection.
    pub fn project(&self) -> Option<&Project> {
        self.session().map(|session| session.project().as_ref())
    }

    /// The project's roots; `None` on a control connection.
    pub fn roots(&self) -> Option<&ProjectRoots> {
        self.project().map(Project::roots)
    }

    /// The request being run.
    pub fn request(&self) -> &Request {
        self.request
    }

    /// Plan only: report changes as `planned` and apply none.
    pub fn dry_run(&self) -> bool {
        self.request.dry_run
    }

    /// The daemon's shared state.
    pub fn daemon(&self) -> &DaemonState {
        self.daemon
    }

    /// The registry the request was dispatched from: every operation this daemon offers.
    pub fn registry(&self) -> &Registry {
        self.registry
    }

    /// Checks a path from the operation's input: it must be inside the project
    /// ([`ProjectRoots::resolve`]: `path_outside_project`, or `invalid_request` when malformed)
    /// and inside the request's scope, or the session's when the request gives none
    /// (`permission_denied`). The only way a handler should get a project path.
    /// On a control connection, which has no project, it is `permission_denied`.
    pub fn resolve_path(&self, input: &str) -> Result<ScopedPath, OperationError> {
        let session = self.project_session()?;
        let path = session
            .project()
            .roots()
            .resolve(input)
            .map_err(|err| err.to_operation_error())?;
        let scope = if self.request.scope.is_empty() {
            session.scope()
        } else {
            &self.request.scope
        };
        if permissions::file_scope_covers(session.project(), scope, &path)? {
            Ok(path)
        } else {
            Err(permissions::path_outside_scope(&path, input))
        }
    }
}

/// How long a live edit has to wait before its result says so.
const LONG_WAIT: Duration = Duration::from_secs(1);

/// A Studio's edit turn (decision 0014 rule 4). Hold it for as long as the edit or test run goes.
#[derive(Debug)]
pub struct EditTurn<'a> {
    _turn: Turn<'a, String>,
    waited: Duration,
}

impl EditTurn<'_> {
    /// Says so when the edit waited long for its turn, so its agent knows why it was slow.
    pub fn warning(&self) -> Option<Warning> {
        (self.waited >= LONG_WAIT).then(|| Warning {
            message: format!(
                "This waited {:.1} s for its turn: live edits and test runs in one Studio go one at \
                 a time, and another was running.",
                self.waited.as_secs_f64()
            ),
            resource: None,
        })
    }
}

impl Context<'_> {
    /// `studio_id`'s edit turn, for an operation that runs Luau in that Studio's edit data model
    /// or takes the Studio over (decision 0014 rules 4 and 5). Waits in line behind the edits that
    /// came before, for at most a third of the time the operation has left, so what remains is
    /// enough to run in. If the turn doesn't come, nothing was sent, and the same request may be
    /// sent again: `timeout`, or `not_connected` once the daemon is stopping. For a tool, the wait
    /// also ends when it is cancelled, and both that and a stopping daemon are `cancelled`.
    pub fn edit_turn(&self, studio_id: &str) -> Result<EditTurn<'_>, OperationError> {
        let arrived = Instant::now();
        // Nothing but a tool is ever stopped halfway (decision 0017 rule 4).
        let operation = &self.request.operation;
        let tool = (self.registry.descriptor(operation)).is_some_and(|d| d.tool.is_some());
        let never = Stop::default();
        let turn = self
            .daemon
            .edit_turns()
            .take_unless(
                studio_id.to_string(),
                crate::deadline::turn_ends(),
                if tool { self.stop } else { &never },
            )
            .map_err(|why| match why {
                NoTurn::Cancelled | NoTurn::Closed if tool => {
                    let why = self.stop.asked().unwrap_or(tools::DAEMON_STOPPING);
                    tools::cancelled(operation.name.as_str(), why, true)
                }
                why => no_edit_turn(why, studio_id, arrived.elapsed()),
            })?;
        Ok(EditTurn {
            _turn: turn,
            waited: arrived.elapsed(),
        })
    }
}

fn no_edit_turn(why: NoTurn, studio_id: &str, waited: Duration) -> OperationError {
    let (code, message) = match why {
        NoTurn::TimedOut => (
            ErrorCode::Timeout,
            format!(
                "another live edit or test run in this Studio was still going after {:.1} s, so this \
                 one was never sent: they go one at a time in a Studio, in the order they came. \
                 Send it again; if that keeps happening, studio.probe says whether Studio still \
                 answers",
                waited.as_secs_f64()
            ),
        ),
        NoTurn::Closed => (
            ErrorCode::NotConnected,
            "the daemon is stopping, so this live edit, still waiting for its turn, was never \
             sent; start the daemon again, then send it again"
                .to_string(),
        ),
        NoTurn::Cancelled => (
            ErrorCode::Cancelled,
            "cancelled while it waited for its turn in this Studio, so nothing was sent"
                .to_string(),
        ),
    };
    OperationError {
        code,
        message,
        resource: None,
        details: Some(json!({
            "reason": "edit_turn",
            "studio_id": studio_id,
            "waited_ms": waited.as_millis() as u64,
        })),
        retriable: true,
    }
}

/// A handler's run with its input already parsed.
pub(crate) type Prepared<'r> =
    Box<dyn FnOnce(&Context<'_>) -> Result<Outcome<Value>, OperationError> + 'r>;

/// A [`Handler`] with its types erased, so handlers of different types sit in one map.
pub(crate) trait Registered: Send + Sync {
    fn descriptor(&self) -> &OperationDescriptor;
    /// [`Handler::reports_changes`].
    fn reports_changes(&self) -> bool;
    /// Parses the input into the handler's type, or refuses it.
    fn prepare(&self, input: Value) -> Result<Prepared<'_>, OperationError>;
}

struct Typed<H: Handler> {
    handler: H,
    descriptor: OperationDescriptor,
}

impl<H: Handler> Registered for Typed<H> {
    fn descriptor(&self) -> &OperationDescriptor {
        &self.descriptor
    }

    fn reports_changes(&self) -> bool {
        self.handler.reports_changes()
    }

    fn prepare(&self, input: Value) -> Result<Prepared<'_>, OperationError> {
        let input: H::Input = if self.descriptor.tool.is_some() {
            crate::tools::parse(&self.descriptor.input_schema, input)?
        } else {
            serde_json::from_value(input).map_err(|err| schema_mismatch(&err.to_string()))?
        };
        Ok(Box::new(move |ctx| {
            self.handler.run(ctx, input)?.try_map(|output| {
                serde_json::to_value(output).map_err(|err| OperationError {
                    code: ErrorCode::Internal,
                    message: format!("the operation's output couldn't be written as JSON: {err}"),
                    resource: None,
                    details: None,
                    retriable: false,
                })
            })
        }))
    }
}

/// What looking up an operation found.
pub(crate) enum Lookup<'a> {
    Found(&'a dyn Registered),
    /// The name exists, but at other versions.
    OtherVersions(Vec<OperationVersion>),
    Unknown,
}

/// Every operation the daemon offers, by name and version.
#[derive(Default)]
pub struct Registry {
    operations: BTreeMap<(OperationName, OperationVersion), Box<dyn Registered>>,
    /// The tool runs going on, which every tool shares.
    runs: Runs,
    /// [`Tool::fits_since`] of each tool that says so.
    fits_since: BTreeMap<(OperationName, OperationVersion), OperationVersion>,
}

impl std::fmt::Debug for Registry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.operations.keys()).finish()
    }
}

impl Registry {
    /// A registry with no operations.
    pub fn new() -> Self {
        Self::default()
    }

    /// A registry with the built-in operations: 1.2's `daemon.status`, `project.info` and
    /// `daemon.shutdown` (decision 0006 rule 9), 1.3's `studio.probe`, `studio.read` and
    /// `studio.set_properties` (decision 0007 rule 12), 1.4's `daemon.operations` (decision 0008
    /// rule 11) and `sync.status` (decision 0008 rules 10 and 11), 1.6's and 1.7's other `sync.*`
    /// operations, 1.8's `evidence.list` and `evidence.inspect` (decision 0012 rule 10), 1.9's
    /// `studio.run_tests` (decision 0013 rule 2), and 2E's `asset.import` and `asset.check` (decision
    /// 0018) and `asset.import_by_hand`.
    pub fn builtin() -> Self {
        let mut registry = Self::new();
        crate::ops::register(&mut registry);
        registry
    }

    /// Registers an operation.
    ///
    /// # Panics
    ///
    /// If an operation with the same name and version is already registered, if the name isn't a
    /// valid operation name or the version is 0, or if the input type isn't a JSON object that
    /// refuses unknown fields. These are programming mistakes, caught when the daemon starts.
    pub fn add<H: Handler>(&mut self, handler: H) {
        let info = handler.info();
        let name = OperationName::parse(info.name)
            .unwrap_or_else(|err| panic!("operation {:?}: {err}", info.name));
        let version = OperationVersion::new(info.version)
            .unwrap_or_else(|err| panic!("operation {}: {err}", info.name));
        let input_schema = input_schema::<H::Input>().to_value();
        let refuses_unknown = input_schema.get("type") == Some(&Value::from("object"))
            && input_schema.get("additionalProperties") == Some(&Value::Bool(false));
        assert!(
            refuses_unknown,
            "operation {name}: its input type must be a struct with #[serde(deny_unknown_fields)]"
        );
        assert!(
            info.side_effects == SideEffects::ReadOnly || info.deadline_seconds.is_some(),
            "operation {name}: an operation that changes something needs deadline_seconds \
             (decision 0010 rule 16)"
        );
        assert!(
            info.deadline_seconds != Some(0),
            "operation {name}: deadline_seconds must be at least 1"
        );
        let descriptor = OperationDescriptor {
            name: name.clone(),
            version,
            description: info.description.to_string(),
            side_effects: info.side_effects,
            required_access: info.side_effects.required_access(),
            needs_approval: info.side_effects.needs_approval(),
            duration: info.duration,
            cost: info.cost.to_string(),
            needs_editor: info.needs_editor,
            deadline_seconds: info.deadline_seconds,
            input_schema,
            output_schema: output_schema::<H::Output>().to_value(),
            tool: handler.tool(),
        };
        let key = (name, version);
        assert!(
            !self.operations.contains_key(&key),
            "operation {} version {} is registered twice",
            key.0,
            key.1
        );
        self.operations.insert(
            key,
            Box::new(Typed {
                handler,
                descriptor,
            }),
        );
    }

    /// Registers a tool: an operation with the checks and limits every tool shares
    /// ([`crate::tools`]).
    ///
    /// # Panics
    ///
    /// As [`Registry::add`], and if the tool describes itself wrongly: a time limit that isn't 1 to
    /// [`MOST_SECONDS`](crate::tools::MOST_SECONDS) seconds, a need or change whose name isn't
    /// snake_case or is given twice, an input type that takes unknown fields at any depth, or a
    /// [`Tool::fits_since`] that isn't an earlier version.
    pub fn add_tool<T: Tool>(&mut self, tool: T) {
        let (info, since) = (tool.info(), tool.fits_since());
        let handler = ToolHandler::new(tool, self.runs.clone());
        self.add(handler);
        if let Some(since) = since {
            let since = OperationVersion::new(since).ok();
            let since = since.filter(|since| since.get() < info.version);
            let since = since.unwrap_or_else(|| {
                panic!("tool {}: fits_since must be an earlier version", info.name)
            });
            let name = OperationName::parse(info.name).expect("checked when it was added");
            let version = OperationVersion::new(info.version).expect("checked when it was added");
            self.fits_since.insert((name, version), since);
        }
    }

    /// The tool versions that still fit a skill made for an earlier one, with the earliest such
    /// version (decision 0019 rule 3).
    pub fn fits_since(&self) -> &BTreeMap<(OperationName, OperationVersion), OperationVersion> {
        &self.fits_since
    }

    /// The runs of every tool, for a tool that is a [`Handler`] of its own.
    pub(crate) fn runs(&self) -> Runs {
        self.runs.clone()
    }

    /// Every operation's descriptor, sorted by name, then version.
    pub fn list(&self) -> Vec<OperationDescriptor> {
        self.operations
            .values()
            .map(|operation| operation.descriptor().clone())
            .collect()
    }

    /// The descriptor of one operation, if registered.
    pub fn descriptor(&self, operation: &Operation) -> Option<&OperationDescriptor> {
        match self.lookup(operation) {
            Lookup::Found(found) => Some(found.descriptor()),
            _ => None,
        }
    }

    pub(crate) fn lookup(&self, operation: &Operation) -> Lookup<'_> {
        let key = (operation.name.clone(), operation.version);
        if let Some(found) = self.operations.get(&key) {
            return Lookup::Found(found.as_ref());
        }
        let versions: Vec<OperationVersion> = self
            .operations
            .keys()
            .filter(|(name, _)| name == &operation.name)
            .map(|(_, version)| *version)
            .collect();
        if versions.is_empty() {
            Lookup::Unknown
        } else {
            Lookup::OtherVersions(versions)
        }
    }
}

#[cfg(test)]
mod tests {
    use betterstudio_adapter_studio::import::ImportRequest;

    use super::*;
    use crate::ops::asset::ModelAnswer;
    use crate::ops::by_hand::{ByHandAnswer, ByHandRequest};
    use crate::ops::evidence::{InspectInput, InspectOutput, ListInput, ListOutput};
    use crate::ops::skill_uses::{
        SkillPageOutput, SkillRunOutput, SkillsReadInput, SkillsReportInput, SkillsReportOutput,
        SkillsRunInput,
    };
    use crate::ops::skills::{
        SkillChangeOutput, SkillInput, SkillVersionsOutput, SkillsInspectOutput,
        SkillsInstallInput, SkillsListOutput, SkillsRollbackInput, SkillsUpdateInput,
    };
    use crate::ops::studio::ProbeInput;
    use crate::ops::sync::{
        ReadScriptInput, ReadScriptOutput, SyncCheckInput, SyncCheckOutput, SyncStatusInput,
        SyncStatusOutput, WriteScriptInput, WriteScriptOutput,
    };
    use crate::ops::{
        DaemonShutdown, DaemonStatus, NoInput, ProjectInfo, ProjectInfoOutput, ShutdownOutput,
        StatusOutput,
    };
    use crate::tools::ToolOutput;
    use betterstudio_adapter_studio::{
        ProbeReport, ReadOutput, ReadRequest, RunTestsOutput, RunTestsRequest, SetPropertiesOutput,
        SetPropertiesRequest,
    };
    use betterstudio_protocol::OperationList;
    use serde::Deserialize;

    #[test]
    fn the_builtin_operations_are_listed_with_their_side_effects() {
        let listed: Vec<(String, u32, SideEffects)> = Registry::builtin()
            .list()
            .into_iter()
            .map(|d| (d.name.to_string(), d.version.get(), d.side_effects))
            .collect();
        assert_eq!(
            listed,
            [
                ("asset.check".to_string(), 1, SideEffects::ReadOnly),
                ("asset.import".to_string(), 1, SideEffects::ChangesProject),
                ("asset.import_by_hand".to_string(), 1, SideEffects::ReadOnly),
                ("daemon.operations".to_string(), 1, SideEffects::ReadOnly),
                ("daemon.shutdown".to_string(), 1, SideEffects::ChangesDaemon),
                ("daemon.status".to_string(), 1, SideEffects::ReadOnly),
                ("evidence.inspect".to_string(), 1, SideEffects::ReadOnly),
                ("evidence.list".to_string(), 1, SideEffects::ReadOnly),
                ("knowledge.check".to_string(), 1, SideEffects::ReadOnly),
                ("knowledge.lookup".to_string(), 1, SideEffects::ReadOnly),
                ("knowledge.read".to_string(), 1, SideEffects::ReadOnly),
                ("knowledge.search".to_string(), 1, SideEffects::ReadOnly),
                ("project.info".to_string(), 1, SideEffects::ReadOnly),
                ("skills.inspect".to_string(), 1, SideEffects::ReadOnly),
                ("skills.install".to_string(), 1, SideEffects::ChangesProject),
                ("skills.list".to_string(), 1, SideEffects::ReadOnly),
                ("skills.read".to_string(), 1, SideEffects::ReadOnly),
                ("skills.remove".to_string(), 1, SideEffects::ChangesProject),
                ("skills.report".to_string(), 1, SideEffects::ReadOnly),
                (
                    "skills.rollback".to_string(),
                    1,
                    SideEffects::ChangesProject
                ),
                ("skills.run".to_string(), 1, SideEffects::ReadOnly),
                (
                    "skills.run_change".to_string(),
                    1,
                    SideEffects::ChangesProject
                ),
                ("skills.update".to_string(), 1, SideEffects::ChangesProject),
                ("skills.use".to_string(), 1, SideEffects::ReadOnly),
                ("studio.probe".to_string(), 1, SideEffects::ReadOnly),
                ("studio.read".to_string(), 2, SideEffects::ReadOnly),
                (
                    "studio.run_tests".to_string(),
                    1,
                    SideEffects::ChangesProject
                ),
                (
                    "studio.set_properties".to_string(),
                    2,
                    SideEffects::ChangesProject
                ),
                ("sync.check".to_string(), 1, SideEffects::ReadOnly),
                ("sync.read_script".to_string(), 1, SideEffects::ReadOnly),
                ("sync.status".to_string(), 2, SideEffects::ReadOnly),
                (
                    "sync.write_script".to_string(),
                    2,
                    SideEffects::ChangesProject
                ),
            ]
        );
    }

    #[test]
    fn descriptors_carry_access_approval_duration_cost_and_editor() {
        for descriptor in Registry::builtin().list() {
            let name = descriptor.name.as_str();
            assert_eq!(
                descriptor.required_access,
                descriptor.side_effects.required_access()
            );
            assert!(!descriptor.needs_approval, "{name}");
            assert!(!descriptor.cost.is_empty());
            assert!(!descriptor.description.is_empty());
            // 0007 rule 12: the probe needs no open Studio; reads and writes do.
            let (duration, editor) = match name {
                // An import sends and reads every mesh and picture.
                "asset.import" => (DurationClass::Minutes, true),
                // As long as the longest tool, and Studio only if that needs it.
                "skills.run" => (DurationClass::Minutes, false),
                // What it runs changes the open place.
                "skills.run_change" => (DurationClass::Minutes, true),
                "asset.check" | "asset.import_by_hand" => (DurationClass::Seconds, true),
                "studio.probe" => (DurationClass::Seconds, false),
                "studio.read" | "studio.set_properties" => (DurationClass::Instant, true),
                // Decision 0012 rule 10: inspect reads Studio again, and answers without it.
                "evidence.inspect" => (DurationClass::Seconds, false),
                // 0013 rule 2: a playtest starts, runs and stops.
                "studio.run_tests" => (DurationClass::Seconds, true),
                // 0009 rule 11: one readback per script, and a write waits for Studio.
                "sync.check" | "sync.read_script" | "sync.write_script" => {
                    (DurationClass::Seconds, true)
                }
                // They write and sync files: an install up to 100.
                "skills.install" | "skills.remove" | "skills.rollback" | "skills.update" => {
                    (DurationClass::Seconds, false)
                }
                _ => (DurationClass::Instant, false),
            };
            assert_eq!(descriptor.duration, duration, "{name}");
            assert_eq!(descriptor.needs_editor, editor, "{name}");
        }
        // Each studio.* cost names the undo waypoint where its execute_luau call adds one.
        for name in ["studio.probe", "studio.run_tests", "studio.set_properties"] {
            let descriptor = Registry::builtin()
                .list()
                .into_iter()
                .find(|d| d.name.as_str() == name)
                .unwrap();
            assert!(descriptor.cost.contains("undo waypoint"), "{name}");
        }
    }

    #[test]
    #[should_panic(expected = "registered twice")]
    fn registering_the_same_name_and_version_twice_panics() {
        let mut registry = Registry::builtin();
        registry.add(DaemonStatus);
    }

    /// A changing operation with no deadline.
    struct Unbounded;

    impl Handler for Unbounded {
        type Input = NoInput;
        type Output = ();

        fn info(&self) -> OperationInfo {
            OperationInfo {
                name: "test.unbounded",
                version: 1,
                description: "Changes files with no deadline.",
                side_effects: SideEffects::ChangesProject,
                duration: DurationClass::Instant,
                cost: "none",
                needs_editor: false,
                deadline_seconds: None,
            }
        }

        fn run(&self, _: &Context<'_>, _: NoInput) -> Result<Outcome<()>, OperationError> {
            Ok(Outcome::empty())
        }
    }

    #[test]
    #[should_panic(expected = "needs deadline_seconds")]
    fn a_changing_operation_without_a_deadline_panics_at_registration() {
        // Decision 0010 rule 16.
        Registry::new().add(Unbounded);
    }

    #[derive(Deserialize, JsonSchema)]
    struct Lenient {
        #[allow(dead_code)]
        value: u32,
    }

    struct LenientOp;

    impl Handler for LenientOp {
        type Input = Lenient;
        type Output = ();

        fn info(&self) -> OperationInfo {
            OperationInfo {
                name: "test.lenient",
                version: 1,
                description: "Takes input that doesn't refuse unknown fields.",
                side_effects: SideEffects::ReadOnly,
                duration: DurationClass::Instant,
                cost: "none",
                needs_editor: false,
                deadline_seconds: Some(10),
            }
        }

        fn run(&self, _: &Context<'_>, _: Lenient) -> Result<Outcome<()>, OperationError> {
            Ok(Outcome::empty())
        }
    }

    #[test]
    #[should_panic(expected = "deny_unknown_fields")]
    fn an_input_type_that_accepts_unknown_fields_panics_at_registration() {
        Registry::new().add(LenientOp);
    }

    #[test]
    fn schemas_are_the_ones_the_sdk_registry_would_generate() {
        use betterstudio_sdk::schemas;
        let expected = [
            (
                "asset.check",
                schemas::input_schema::<ImportRequest>(),
                schemas::output_schema::<ToolOutput<ModelAnswer>>(),
            ),
            (
                "asset.import",
                schemas::input_schema::<ImportRequest>(),
                schemas::output_schema::<ModelAnswer>(),
            ),
            (
                "asset.import_by_hand",
                schemas::input_schema::<ByHandRequest>(),
                schemas::output_schema::<ToolOutput<ByHandAnswer>>(),
            ),
            (
                "daemon.operations",
                schemas::input_schema::<NoInput>(),
                schemas::output_schema::<OperationList>(),
            ),
            (
                "daemon.shutdown",
                schemas::input_schema::<NoInput>(),
                schemas::output_schema::<ShutdownOutput>(),
            ),
            (
                "daemon.status",
                schemas::input_schema::<NoInput>(),
                schemas::output_schema::<StatusOutput>(),
            ),
            (
                "evidence.inspect",
                schemas::input_schema::<InspectInput>(),
                schemas::output_schema::<InspectOutput>(),
            ),
            (
                "evidence.list",
                schemas::input_schema::<ListInput>(),
                schemas::output_schema::<ListOutput>(),
            ),
            (
                "knowledge.check",
                schemas::input_schema::<betterstudio_knowledge::check::Input>(),
                schemas::output_schema::<betterstudio_knowledge::check::Checked>(),
            ),
            (
                "knowledge.lookup",
                schemas::input_schema::<betterstudio_knowledge::lookup::Query>(),
                schemas::output_schema::<betterstudio_knowledge::lookup::Lookup>(),
            ),
            (
                "knowledge.read",
                schemas::input_schema::<betterstudio_knowledge::search::PageQuery>(),
                schemas::output_schema::<betterstudio_knowledge::search::PageText>(),
            ),
            (
                "knowledge.search",
                schemas::input_schema::<betterstudio_knowledge::search::Question>(),
                schemas::output_schema::<betterstudio_knowledge::search::SearchAnswer>(),
            ),
            (
                "project.info",
                schemas::input_schema::<NoInput>(),
                schemas::output_schema::<ProjectInfoOutput>(),
            ),
            (
                "skills.inspect",
                schemas::input_schema::<SkillInput>(),
                schemas::output_schema::<SkillsInspectOutput>(),
            ),
            (
                "skills.install",
                schemas::input_schema::<SkillsInstallInput>(),
                schemas::output_schema::<SkillChangeOutput>(),
            ),
            (
                "skills.list",
                schemas::input_schema::<NoInput>(),
                schemas::output_schema::<SkillsListOutput>(),
            ),
            (
                "skills.read",
                schemas::input_schema::<SkillsReadInput>(),
                schemas::output_schema::<SkillPageOutput>(),
            ),
            (
                "skills.remove",
                schemas::input_schema::<SkillInput>(),
                schemas::output_schema::<SkillChangeOutput>(),
            ),
            (
                "skills.report",
                schemas::input_schema::<SkillsReportInput>(),
                schemas::output_schema::<SkillsReportOutput>(),
            ),
            (
                "skills.rollback",
                schemas::input_schema::<SkillsRollbackInput>(),
                schemas::output_schema::<SkillVersionsOutput>(),
            ),
            (
                "skills.run",
                schemas::input_schema::<SkillsRunInput>(),
                schemas::output_schema::<SkillRunOutput>(),
            ),
            (
                "skills.run_change",
                schemas::input_schema::<SkillsRunInput>(),
                schemas::output_schema::<SkillRunOutput>(),
            ),
            (
                "skills.update",
                schemas::input_schema::<SkillsUpdateInput>(),
                schemas::output_schema::<SkillVersionsOutput>(),
            ),
            (
                "skills.use",
                schemas::input_schema::<SkillInput>(),
                schemas::output_schema::<SkillPageOutput>(),
            ),
            (
                "studio.probe",
                schemas::input_schema::<ProbeInput>(),
                schemas::output_schema::<ProbeReport>(),
            ),
            (
                "studio.read",
                schemas::input_schema::<ReadRequest>(),
                schemas::output_schema::<ReadOutput>(),
            ),
            (
                "studio.run_tests",
                schemas::input_schema::<RunTestsRequest>(),
                schemas::output_schema::<RunTestsOutput>(),
            ),
            (
                "studio.set_properties",
                schemas::input_schema::<SetPropertiesRequest>(),
                schemas::output_schema::<SetPropertiesOutput>(),
            ),
            (
                "sync.check",
                schemas::input_schema::<SyncCheckInput>(),
                schemas::output_schema::<SyncCheckOutput>(),
            ),
            (
                "sync.read_script",
                schemas::input_schema::<ReadScriptInput>(),
                schemas::output_schema::<ReadScriptOutput>(),
            ),
            (
                "sync.status",
                schemas::input_schema::<SyncStatusInput>(),
                schemas::output_schema::<SyncStatusOutput>(),
            ),
            (
                "sync.write_script",
                schemas::input_schema::<WriteScriptInput>(),
                schemas::output_schema::<WriteScriptOutput>(),
            ),
        ];
        let listed = Registry::builtin().list();
        assert_eq!(listed.len(), expected.len());
        for (descriptor, (name, input, output)) in listed.iter().zip(expected) {
            assert_eq!(descriptor.name.as_str(), name);
            assert_eq!(descriptor.input_schema, input.to_value(), "{name} input");
            assert_eq!(descriptor.output_schema, output.to_value(), "{name} output");
            assert_eq!(descriptor.input_schema["type"], "object", "{name}");
        }
    }

    #[test]
    fn lookup_tells_an_unknown_name_from_another_version() {
        let registry = Registry::builtin();
        let operation = |name: &str, version: u32| Operation {
            name: OperationName::parse(name).unwrap(),
            version: OperationVersion::new(version).unwrap(),
        };
        assert!(matches!(
            registry.lookup(&operation("project.info", 1)),
            Lookup::Found(_)
        ));
        assert!(matches!(
            registry.lookup(&operation("project.info", 2)),
            Lookup::OtherVersions(versions) if versions == [OperationVersion::new(1).unwrap()]
        ));
        assert!(matches!(
            registry.lookup(&operation("project.nothing", 1)),
            Lookup::Unknown
        ));
        assert!(registry.descriptor(&operation("project.info", 1)).is_some());
        // Keep the unit types used, so the list of handlers stays the one tested above.
        let _ = (DaemonShutdown, ProjectInfo);
    }
}
