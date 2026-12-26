//! The dispatcher: the one entry point that turns request bytes from a session into a result
//! envelope (spec §13.3, decision 0005 rule 11, decision 0006 rules 4, 8, 9 and 10).
//!
//! [`Dispatcher::handle`] runs, in order: parse with `Request::from_json`; look up the operation;
//! the permission checks; parse the operation's input; the idempotency check; the handler (which
//! only plans in a dry run, and for a real run of a changing operation comes after a running note
//! is saved, decision 0012 rule 12); build the result; give each applied or `unknown` change its
//! evidence record and `validate()` the result, then save the records ([`crate::evidence`],
//! decision 0012 rules 4 to 7). Every result leaves through [`finalize`], which replaces one that
//! fails `validate()` with an `internal` failure, so no invalid result is ever returned.

use std::collections::{HashMap, VecDeque};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use betterstudio_protocol::{
    Acknowledgement, ChangeState, ConflictReport, ENVELOPE_VERSION, EnvelopeError, ErrorCode,
    IdempotencyKey, Operation, OperationError, OperationName, OperationResult, OperationVersion,
    ProjectId, Request, RuleViolation, SideEffects, Status, Warning,
};
use betterstudio_toolkit::process::Stop;
use serde_json::{Value, json};

use crate::early::EarlyAnswer;
use crate::permissions;
use crate::registry::{Caller, Context, Lookup, Outcome, Registry};
use crate::session::{ControlConnection, Session, SessionTable};
use crate::state::DaemonState;
use crate::tools::{self, ChangeGate};

/// How many idempotency keys are kept per project before the oldest is dropped (decision 0006
/// rule 10).
pub const DEFAULT_IDEMPOTENCY_CAP: usize = 1000;

/// The operation a result names when the request's own `operation` can't be read (decision 0006
/// rule 4). Defined in `betterstudio_protocol::channel`, so clients can recognise it.
pub const UNREADABLE_OPERATION: &str = betterstudio_protocol::channel::UNREADABLE_OPERATION;

/// Runs requests for sessions against a registry.
#[derive(Debug)]
pub struct Dispatcher {
    registry: Registry,
    state: DaemonState,
    idempotency: IdempotencyStore,
    /// Deadlines that replace descriptors' `deadline_seconds`, by operation name: set only by
    /// tests (`Dispatcher::with_deadline`, built only for them), so they run fast. Empty in the
    /// daemon.
    deadlines: HashMap<String, Duration>,
}

/// The deadline of an operation with no `deadline_seconds` (a read-only one may leave it out,
/// decision 0010 rule 16): the front doors' usual 30 s wait for such an operation
/// (`client::DEFAULT_TIMEOUT`) less the 10 s margin they keep past a declared deadline
/// (`frontdoor::DEADLINE_MARGIN`, rule 18), so the daemon's answer still comes before the front
/// door gives up.
const NO_DEADLINE_GIVEN: Duration = Duration::from_secs(20);

/// How far past its deadline a handler may answer before the overrun is logged: the time to
/// build its answer once its last call ended.
const OVERRUN_SLACK: Duration = Duration::from_millis(500);

/// Test-only: the operation whose handler ran last on this thread, when the handler started and how
/// long it took, which is what its deadline is about (decision 0010 rule 16). The whole answer also
/// takes the dispatcher's own time in the evidence store, which isn't part of it (decision 0012
/// rule 8).
#[cfg(feature = "test-support")]
pub fn last_handler() -> Option<(String, Instant, Duration)> {
    LAST_HANDLER.with_borrow(Clone::clone)
}

#[cfg(feature = "test-support")]
thread_local! {
    static LAST_HANDLER: std::cell::RefCell<Option<(String, Instant, Duration)>> =
        const { std::cell::RefCell::new(None) };
}

impl Dispatcher {
    /// A dispatcher over `registry`, for the sessions in `sessions`, keeping at most
    /// `idempotency_cap` idempotency keys per project ([`DEFAULT_IDEMPOTENCY_CAP`] in the daemon).
    pub fn new(registry: Registry, sessions: Arc<SessionTable>, idempotency_cap: usize) -> Self {
        Self::with_state(registry, DaemonState::new(sessions), idempotency_cap)
    }

    /// As [`Dispatcher::new`], with this daemon state (for example one with a given Studio
    /// adapter, [`DaemonState::with_studio`]).
    pub fn with_state(registry: Registry, state: DaemonState, idempotency_cap: usize) -> Self {
        Self {
            registry,
            state,
            idempotency: IdempotencyStore::new(idempotency_cap),
            deadlines: HashMap::new(),
        }
    }

    /// This dispatcher, running `operation` under `deadline` instead of its descriptor's
    /// `deadline_seconds`. For tests, which shorten deadlines so a hung Studio doesn't make them
    /// wait a minute; the daemon never calls it, and it is built only for tests (this crate's
    /// own, or with the `test-support` feature).
    #[cfg(any(test, feature = "test-support"))]
    pub fn with_deadline(mut self, operation: &str, deadline: Duration) -> Self {
        self.deadlines.insert(operation.to_string(), deadline);
        self
    }

    /// How long `descriptor`'s operation may run (decision 0010 rule 16).
    fn deadline_of(&self, descriptor: &betterstudio_protocol::OperationDescriptor) -> Duration {
        match self.deadlines.get(descriptor.name.as_str()) {
            Some(deadline) => *deadline,
            None => descriptor
                .deadline_seconds
                .map_or(NO_DEADLINE_GIVEN, |s| Duration::from_secs(u64::from(s))),
        }
    }

    /// The operations it runs.
    pub fn registry(&self) -> &Registry {
        &self.registry
    }

    /// The daemon-wide state, including the sessions and the shutdown flag.
    pub fn state(&self) -> &DaemonState {
        &self.state
    }

    /// Runs one request frame from `session` and returns its result, which always passes
    /// `OperationResult::validate()`. Never panics because a handler did.
    pub fn handle(&self, session: &Session, bytes: &[u8]) -> OperationResult {
        self.handle_until(session, bytes, &Stop::default())
    }

    /// As [`Dispatcher::handle`], for a request that `stop` can end early if it runs a tool
    /// (decision 0017). Any other request runs to its end.
    pub fn handle_until(&self, session: &Session, bytes: &[u8], stop: &Stop) -> OperationResult {
        let (gate, early) = (ChangeGate::default(), EarlyAnswer::default());
        self.handle_tool(session, bytes, stop, &gate, &early)
    }

    /// As [`Dispatcher::handle_until`], for the channel, which may give the run up at `gate`, and
    /// may give what `early` offers in place of the result ([`Dispatcher::given_early`]).
    pub(crate) fn handle_tool(
        &self,
        session: &Session,
        bytes: &[u8],
        stop: &Stop,
        gate: &ChangeGate,
        early: &EarlyAnswer,
    ) -> OperationResult {
        let result = self.answer(Caller::Session(session), bytes, stop, gate, early);
        self.fitted(result, gate)
    }

    /// The answer to a request whose own a stopping daemon can't wait for any longer.
    pub(crate) fn given_early(
        &self,
        result: OperationResult,
        gate: &ChangeGate,
    ) -> OperationResult {
        eprintln!(
            "betterstudio-daemon: {} was answered while it still waited for the disk: the time was up",
            result.operation.name
        );
        self.fitted(self.with_slow_servers(result), gate)
    }

    fn fitted(&self, mut result: OperationResult, gate: &ChangeGate) -> OperationResult {
        gate.label_errors(&mut result);
        match self.registry.descriptor(&result.operation) {
            Some(descriptor) if descriptor.tool.is_some() => tools::fit(result),
            _ => result,
        }
    }

    /// What the channel has to know of a request that runs a tool; `None` for any other request.
    pub(crate) fn tool_run(&self, bytes: &[u8]) -> Option<ToolCall> {
        let request = Request::from_json(std::str::from_utf8(bytes).ok()?).ok()?;
        let descriptor = self.registry.descriptor(&request.operation)?;
        let tool = descriptor.tool.as_ref()?;
        Some(ToolCall {
            deadline: self.deadline_of(descriptor),
            limit_seconds: tool.limits.time_seconds,
            changes: descriptor.side_effects != SideEffects::ReadOnly,
            gate: ChangeGate::default(),
            operation: request.operation,
            dry_run: request.dry_run,
        })
    }

    /// Runs one request frame from a control connection, which may run only `daemon.*`
    /// operations ([`permissions::check_control`]) and, having no project, sends no idempotency
    /// key. Otherwise as [`Dispatcher::handle`].
    pub fn handle_control(&self, control: &ControlConnection, bytes: &[u8]) -> OperationResult {
        let (stop, gate) = (Stop::default(), ChangeGate::default());
        let early = EarlyAnswer::default();
        self.answer(Caller::Control(control), bytes, &stop, &gate, &early)
    }

    /// The final answer to one request. An operation doesn't wait past its deadline for a Studio
    /// server that is to go, so every answer until that server has gone says that it may still be
    /// running. That is about now, not about what the operation did, so it isn't kept with the
    /// result for its idempotency key: a repeated request says what is true then.
    fn answer(
        &self,
        caller: Caller<'_>,
        bytes: &[u8],
        stop: &Stop,
        gate: &ChangeGate,
        early: &EarlyAnswer,
    ) -> OperationResult {
        self.with_slow_servers(self.run(caller, bytes, stop, gate, early))
    }

    /// The answer to a tool's run once nobody waits for its own any longer.
    pub(crate) fn given_up(&self, call: ToolCall, stop: &Stop) -> OperationResult {
        self.with_slow_servers(call.given_up(stop))
    }

    fn with_slow_servers(&self, mut result: OperationResult) -> OperationResult {
        let slow = self.state.studio().adapter().servers_slow_to_exit();
        result
            .warnings
            .extend(slow.into_iter().map(server_still_running));
        finalize(result)
    }

    fn run(
        &self,
        caller: Caller<'_>,
        bytes: &[u8],
        stop: &Stop,
        gate: &ChangeGate,
        early: &EarlyAnswer,
    ) -> OperationResult {
        let Ok(text) = std::str::from_utf8(bytes) else {
            return failure(
                unreadable_operation(),
                false,
                error(ErrorCode::InvalidRequest, "the request isn't UTF-8"),
            );
        };
        let request = match Request::from_json(text) {
            Ok(request) => request,
            Err(err) => return envelope_failure(text, err),
        };
        let fail = |err: OperationError| failure(request.operation.clone(), request.dry_run, err);

        let operation = match self.registry.lookup(&request.operation) {
            Lookup::Found(operation) => operation,
            Lookup::OtherVersions(versions) => {
                let versions: Vec<u32> = versions.iter().map(|v| v.get()).collect();
                return fail(OperationError {
                    details: Some(json!({ "supported_versions": versions })),
                    ..error(
                        ErrorCode::UnsupportedVersion,
                        &format!(
                            "operation {} has no version {}",
                            request.operation.name, request.operation.version
                        ),
                    )
                });
            }
            Lookup::Unknown => {
                return fail(error(
                    ErrorCode::UnknownOperation,
                    &format!("no operation is named {}", request.operation.name),
                ));
            }
        };
        let checked = match caller {
            Caller::Session(session) => {
                permissions::check(session, &request, operation.descriptor())
            }
            Caller::Control(control) => {
                permissions::check_control(control, &request, operation.descriptor())
            }
        };
        if let Err(err) = checked {
            return fail(err);
        }
        let prepared = match operation.prepare(request.input.clone()) {
            Ok(prepared) => prepared,
            Err(err) => return fail(err),
        };

        // Dry runs change nothing, so they neither check nor record keys (0006 rule 10).
        let key = request.idempotency_key.clone().filter(|_| !request.dry_run);
        // Keys are kept per project, and a control connection has none.
        let session = match caller {
            Caller::Session(session) => Some(session),
            Caller::Control(_) if key.is_some() => {
                return fail(error(
                    ErrorCode::InvalidRequest,
                    "idempotency keys are kept per project, and a control connection has none; \
                     send the request without one",
                ));
            }
            Caller::Control(_) => None,
        };
        let fingerprint = key
            .as_ref()
            .zip(session)
            .map(|(_, session)| fingerprint(session, &request));
        if let (Some(key), Some(fingerprint), Some(session)) = (&key, &fingerprint, session) {
            match self
                .idempotency
                .begin(session.project_id(), key, fingerprint)
            {
                Begin::Run => {}
                Begin::Replay(result) => return *result,
                Begin::Mismatch => {
                    return fail(error(
                        ErrorCode::InvalidRequest,
                        "this idempotency key was already used for a different request, or by a \
                         session with different access or scope",
                    ));
                }
                Begin::Running => {
                    return fail(OperationError {
                        retriable: true,
                        details: Some(json!({
                            "reason": betterstudio_protocol::channel::KEY_STILL_RUNNING
                        })),
                        ..error(
                            ErrorCode::InvalidRequest,
                            "a request with this idempotency key is still running",
                        )
                    });
                }
            }
        }

        let ctx = Context {
            caller,
            request: &request,
            daemon: &self.state,
            registry: &self.registry,
            stop,
            gate,
            early,
        };
        // A real run of a changing operation that can report a change leaves a running note first,
        // so a change cut off by a crash still leaves a record (decision 0012 rule 12); if it can't
        // be saved, the change goes ahead. Before that, the notes other daemon runs left become
        // records: none of them is listed on this change's result, and what can't be done now waits
        // for `sync.status` or `evidence.list`, which say so. Both happen before the handler
        // starts, so their time isn't part of the deadline. A panic in either (a bug) is caught,
        // each on its own: the key is still finished below, and this change keeps its note's ID.
        // Until the handler starts, a stopping daemon can still refuse the request (0006 rule 5).
        let noted = operation.descriptor().side_effects == SideEffects::ChangesProject
            && operation.reports_changes()
            && !request.dry_run;
        let begun = if noted {
            early.offer(fail(never_started(&request.operation)));
            if let Some(project) = ctx.project() {
                let _ = catch_unwind(AssertUnwindSafe(|| {
                    crate::evidence::settle_cut_off(ctx.daemon(), project)
                }));
            }
            catch_unwind(AssertUnwindSafe(|| crate::evidence::begin(&ctx)))
                .ok()
                .flatten()
        } else {
            None
        };
        // The operation's deadline runs from here, when its handler starts (decision 0010 rule
        // 16): every Studio call inside is capped by the time left. A handler is never cut off
        // (that would leave a write's outcome unknown with nobody to settle it); one that
        // overruns anyway is logged, as a bug.
        let started = Instant::now();
        let allowed = self.deadline_of(operation.descriptor());
        let ran = catch_unwind(AssertUnwindSafe(|| {
            if !early.start() {
                return Err(never_started(&request.operation));
            }
            crate::deadline::within(started + allowed, || prepared(&ctx))
        }));
        let took = started.elapsed();
        #[cfg(feature = "test-support")]
        LAST_HANDLER.set(Some((request.operation.name.to_string(), started, took)));
        if took > allowed + OVERRUN_SLACK {
            eprintln!(
                "betterstudio-daemon: {} overran its {} ms deadline: it took {} ms (a bug)",
                request.operation.name,
                allowed.as_millis(),
                took.as_millis()
            );
        }
        // The records are made and saved here, outside the handler, so the store's time isn't
        // part of the operation's deadline (decision 0012 rule 8). A panic there is caught like a
        // handler's, so the key is still finished below.
        let attached = ran.map(|ran| {
            ran.map(|mut outcome| {
                let drafts = std::mem::take(&mut outcome.evidence);
                let built = build(&request, outcome);
                catch_unwind(AssertUnwindSafe(|| {
                    crate::evidence::attach(&ctx, built, drafts, begun.as_ref())
                }))
            })
        });
        let result = match attached {
            Ok(Ok(Ok(result))) => result,
            Ok(Err(err)) => {
                // A handler's error is a result with no change (0005): its note goes.
                let failed = fail(err);
                if noted {
                    early.offer(failed.clone());
                }
                crate::evidence::finish(&ctx, begun.as_ref());
                failed
            }
            // The key is kept (its error isn't retriable): the handler may have changed something
            // before it, or recording its evidence, stopped, so a retry with the key gets this
            // answer, not a second run. Its running note becomes an `inconclusive` record at once
            // (decision 0012 rule 12), listed here, even if the note couldn't be saved before.
            Err(_) | Ok(Ok(Err(_))) => {
                let mut failed = fail(error(
                    ErrorCode::Internal,
                    "the operation stopped unexpectedly (a bug in BetterStudio); it may have \
                     made changes before it stopped, so read back before retrying",
                ));
                if noted {
                    early.offer(failed.clone());
                }
                failed.evidence_ids = begun
                    .as_ref()
                    .and_then(|begun| {
                        catch_unwind(AssertUnwindSafe(|| crate::evidence::panicked(&ctx, begun)))
                            .ok()
                            .flatten()
                    })
                    .into_iter()
                    .collect();
                failed
            }
        };
        if let (Some(key), Some(fingerprint), Some(session)) = (key, fingerprint, session) {
            self.idempotency
                .finish(session.project_id(), key, fingerprint, &result);
        }
        result
    }
}

/// A request that runs a tool, as the channel sees it. A tool's programs are killed at its time
/// limit or when it is cancelled, but its own work in this process can't be, so the channel answers
/// without it when that goes on for too long (`toolkit/README.md`).
#[derive(Debug)]
pub(crate) struct ToolCall {
    /// How long to wait for its result.
    pub(crate) deadline: Duration,
    limit_seconds: u32,
    /// Whether it changes something.
    changes: bool,
    /// Passed once only its own answer will do, such as when its change is on its way. It also says
    /// which tool the run started for a skill.
    pub(crate) gate: ChangeGate,
    operation: Operation,
    dry_run: bool,
}

impl ToolCall {
    /// The result to give once nobody waits for the tool's own any longer.
    fn given_up(self, stop: &Stop) -> OperationResult {
        // Who waits for a skill's tool hears of the tool, not of the operation that ran it.
        let (name, limit_seconds, output) = match self.gate.started() {
            Some(tool) => (&tool.name, tool.limit_seconds, Some(tool.output.clone())),
            None => (&self.operation.name, self.limit_seconds, None),
        };
        let mut late = tools::given_up(name, limit_seconds, stop.asked());
        if self.changes {
            late.message += "; it had changed nothing yet, and won't";
        }
        let mut result = OperationResult {
            output,
            ..failure(self.operation, self.dry_run, late)
        };
        self.gate.label_errors(&mut result);
        result
    }
}

/// The refusal of a change that hadn't started when a stopping daemon had no time left: what an edit
/// that wasn't sent in time says too (decision 0006 rule 5).
fn never_started(operation: &Operation) -> OperationError {
    OperationError {
        details: Some(json!({ "reason": tools::DAEMON_STOPPING })),
        retriable: true,
        ..error(
            ErrorCode::CapabilityUnavailable,
            &format!(
                "The BetterStudio daemon is stopping, and {} hadn't started yet, so it changed \
                 nothing and won't; start the daemon again, then send it again.",
                operation.name
            ),
        )
    }
}

fn server_still_running(pid: u32) -> Warning {
    Warning {
        message: format!(
            "BetterStudio no longer uses one of the Studio MCP servers it started (process {pid}), \
             but that server hasn't exited yet, so it may still be running. A change that was cut \
             off while using it may still reach Studio."
        ),
        resource: None,
    }
}

/// Builds a result from a handler's outcome; the status follows from its errors and changes.
fn build(request: &Request, outcome: Outcome<Value>) -> OperationResult {
    let applied = outcome.changes.iter().any(|c| c.state.is_applied());
    let status = match (outcome.errors.is_empty(), applied) {
        (true, _) => Status::Succeeded,
        (false, true) => Status::PartiallyApplied,
        (false, false) => Status::Failed,
    };
    OperationResult {
        envelope_version: ENVELOPE_VERSION,
        operation: request.operation.clone(),
        status,
        dry_run: request.dry_run,
        revision_before: outcome.revision_before,
        revision_after: outcome.revision_after,
        acknowledgement: outcome.acknowledgement,
        changes: outcome.changes,
        output: outcome.output,
        warnings: outcome.warnings,
        // The dispatcher fills these from the handler's drafts ([`crate::evidence::attach`]).
        evidence_ids: Vec::new(),
        errors: outcome.errors,
    }
}

/// Returns `result` if it passes `validate()` (0005 rule 11). Otherwise replaces it with a
/// `failed` result whose `internal` error names the broken rules: changes it reported as applied
/// become `unknown` (in a dry run its changes are dropped), and its output, new revision and
/// acknowledgement are dropped.
///
/// In debug builds and tests it also checks that every `stale_revision` error carries a conflict
/// report as its `details` (decision 0010 rule 1), naming `conflict_report_missing` when one
/// doesn't, so a new conflict path can't forget its report.
pub fn finalize(result: OperationResult) -> OperationResult {
    finalize_naming(result, &[]).0
}

/// [`finalize`], also replacing `result` when `also` names a rule the daemon itself found broken
/// (such as [`crate::evidence::VERIFIED_WITHOUT_EVIDENCE`]), which the replacement's
/// `details.violations` then lists after `validate()`'s. Says whether it replaced the result.
pub(crate) fn finalize_naming(
    mut result: OperationResult,
    also: &[&'static str],
) -> (OperationResult, bool) {
    // A result says the lowest version that has all it holds (decision 0017 rule 3).
    result.envelope_version = result.envelope_version.max(result.version_needed());
    let mut names: Vec<&str> = match result.validate() {
        Ok(()) => Vec::new(),
        Err(violations) => violations.iter().map(RuleViolation::name).collect(),
    };
    if cfg!(debug_assertions) && result.errors.iter().any(missing_report) {
        names.push(CONFLICT_REPORT_MISSING);
    }
    names.extend_from_slice(also);
    if names.is_empty() {
        return (result, false);
    }
    let internal = OperationError {
        details: Some(json!({ "violations": names })),
        ..error(
            ErrorCode::Internal,
            "the operation returned an inconsistent result (a bug in BetterStudio); changes it \
             reported as applied are now unknown, so read back before retrying",
        )
    };
    let changes = if result.dry_run {
        Vec::new()
    } else {
        result
            .changes
            .into_iter()
            .map(|mut change| {
                if change.state != ChangeState::Planned {
                    change.state = ChangeState::Unknown;
                }
                change
            })
            .collect()
    };
    let mut evidence_ids = result.evidence_ids;
    let mut seen = std::collections::HashSet::new();
    evidence_ids.retain(|id| seen.insert(id.clone()));
    let mut errors = result.errors;
    errors.push(internal.clone());
    let replaced = OperationResult {
        envelope_version: ENVELOPE_VERSION,
        operation: result.operation.clone(),
        status: Status::Failed,
        dry_run: result.dry_run,
        revision_before: result.revision_before,
        revision_after: None,
        acknowledgement: Acknowledgement::None,
        changes,
        output: None,
        warnings: result.warnings,
        evidence_ids,
        errors,
    };
    if replaced.validate().is_ok() {
        (replaced, true)
    } else {
        // Can't happen with today's rules; the bare failure always passes.
        (failure(result.operation, result.dry_run, internal), true)
    }
}

/// The name [`finalize`] gives a `stale_revision` error without a conflict report (debug builds).
pub const CONFLICT_REPORT_MISSING: &str = "conflict_report_missing";

/// Whether `error` is a `stale_revision` whose `details` isn't a conflict report.
fn missing_report(error: &OperationError) -> bool {
    error.code == ErrorCode::StaleRevision && ConflictReport::of_error(error).is_none()
}

/// A `failed` result naming the placeholder operation `daemon.unreadable_request` (decision 0006
/// rule 4), for a frame the channel couldn't hand to [`Dispatcher::handle`] at all, such as one
/// longer than the frame cap, or a dispatch that panicked outside the handler.
pub fn unreadable_request(code: ErrorCode, message: &str) -> OperationResult {
    finalize(failure(unreadable_operation(), false, error(code, message)))
}

/// A `failed` result with one error and nothing else.
fn failure(operation: Operation, dry_run: bool, err: OperationError) -> OperationResult {
    OperationResult {
        envelope_version: ENVELOPE_VERSION,
        operation,
        status: Status::Failed,
        dry_run,
        revision_before: None,
        revision_after: None,
        acknowledgement: Acknowledgement::None,
        changes: Vec::new(),
        output: None,
        warnings: Vec::new(),
        evidence_ids: Vec::new(),
        errors: vec![err],
    }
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

fn unreadable_operation() -> Operation {
    Operation {
        name: OperationName::parse(UNREADABLE_OPERATION).expect("a valid operation name"),
        version: OperationVersion::new(1).expect("1 is a valid version"),
    }
}

/// The result for a request that `Request::from_json` refused: `unsupported_version` if its
/// envelope version is the problem, `invalid_request` otherwise. Names the request's operation
/// when that part can be read.
fn envelope_failure(text: &str, err: EnvelopeError) -> OperationResult {
    let raw: Option<Value> = serde_json::from_str(text).ok();
    let operation = raw
        .as_ref()
        .and_then(|raw| raw.get("operation"))
        .and_then(|op| serde_json::from_value::<Operation>(op.clone()).ok())
        .unwrap_or_else(unreadable_operation);
    let dry_run = raw
        .as_ref()
        .and_then(|raw| raw.get("dry_run"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let err = match err {
        EnvelopeError::Json(err) => OperationError {
            details: Some(json!({ "reason": err.to_string() })),
            ..error(
                ErrorCode::InvalidRequest,
                "the request envelope is malformed",
            )
        },
        EnvelopeError::Rules(violations) => {
            let unsupported = violations
                .iter()
                .any(|v| matches!(v, RuleViolation::UnsupportedEnvelopeVersion { .. }));
            let names: Vec<&str> = violations.iter().map(RuleViolation::name).collect();
            let (code, message) = if unsupported {
                (
                    ErrorCode::UnsupportedVersion,
                    format!("this daemon reads envelope version {ENVELOPE_VERSION} only"),
                )
            } else {
                (
                    ErrorCode::InvalidRequest,
                    "the request envelope breaks a rule".to_string(),
                )
            };
            OperationError {
                details: Some(json!({ "violations": names })),
                ..error(code, &message)
            }
        }
    };
    failure(operation, dry_run, err)
}

/// What makes two requests "the same" for an idempotency key: the request without its `session`,
/// since a retry after a dropped connection comes from a new session, plus that session's granted
/// access and scope, so a session can't replay a result computed under wider rights than its own
/// (decision 0006 rule 10).
fn fingerprint(session: &Session, request: &Request) -> Value {
    let mut value = serde_json::to_value(request).expect("a request always serializes");
    if let Value::Object(fields) = &mut value {
        fields.remove("session");
    }
    json!({
        "request": value,
        "session_access": session.access(),
        "session_scope": session.scope(),
    })
}

/// Whether a result lets its idempotency key be used again: it `failed`, no change in it is
/// applied or `unknown`, and every error is retriable. Anything else may have changed something,
/// so the key keeps its result and a retry gets that result instead of a second run (decision
/// 0005 rule 2, decision 0006 rule 10).
fn frees_key(result: &OperationResult) -> bool {
    result.status == Status::Failed
        && result
            .changes
            .iter()
            .all(|change| !change.state.is_applied() && change.state != ChangeState::Unknown)
        && !result.errors.is_empty()
        && result.errors.iter().all(|err| err.retriable)
}

/// Idempotency keys, per project, in memory, at most `cap` per project, oldest dropped first
/// (decision 0006 rule 10).
#[derive(Debug)]
struct IdempotencyStore {
    cap: usize,
    projects: Mutex<HashMap<ProjectId, Keys>>,
}

#[derive(Debug, Default)]
struct Keys {
    entries: HashMap<IdempotencyKey, Entry>,
    /// Oldest first.
    order: VecDeque<IdempotencyKey>,
}

#[derive(Debug)]
enum Entry {
    Running(Value),
    Done(Value, Box<OperationResult>),
}

impl Keys {
    /// Drops the oldest finished keys until at most `cap` are kept. A key whose request is still
    /// running is never dropped, or a duplicate sent meanwhile would run a second time; while
    /// more than `cap` requests with keys run at once, the store holds more than `cap`.
    fn evict(&mut self, cap: usize) {
        while self.order.len() > cap {
            let Some(index) = self
                .order
                .iter()
                .position(|key| matches!(self.entries.get(key), Some(Entry::Done(..))))
            else {
                break;
            };
            if let Some(oldest) = self.order.remove(index) {
                self.entries.remove(&oldest);
            }
        }
    }
}

enum Begin {
    /// New key: run the operation, then call `finish` or `forget`.
    Run,
    /// The same request ran before: here is its result.
    Replay(Box<OperationResult>),
    /// The key was used for a different request.
    Mismatch,
    /// The same request is running now.
    Running,
}

impl IdempotencyStore {
    fn new(cap: usize) -> Self {
        Self {
            cap: cap.max(1),
            projects: Mutex::new(HashMap::new()),
        }
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<ProjectId, Keys>> {
        self.projects
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn begin(&self, project: &ProjectId, key: &IdempotencyKey, fingerprint: &Value) -> Begin {
        let mut projects = self.lock();
        let keys = projects.entry(project.clone()).or_default();
        match keys.entries.get(key) {
            Some(Entry::Done(seen, result)) if seen == fingerprint => Begin::Replay(result.clone()),
            Some(Entry::Running(seen)) if seen == fingerprint => Begin::Running,
            Some(_) => Begin::Mismatch,
            None => {
                keys.entries
                    .insert(key.clone(), Entry::Running(fingerprint.clone()));
                keys.order.push_back(key.clone());
                keys.evict(self.cap);
                Begin::Run
            }
        }
    }

    /// Records the result of a run, unless [`frees_key`] says a retry may run it again.
    fn finish(
        &self,
        project: &ProjectId,
        key: IdempotencyKey,
        fingerprint: Value,
        result: &OperationResult,
    ) {
        if frees_key(result) {
            self.forget(project, &key);
            return;
        }
        let mut projects = self.lock();
        let keys = projects.entry(project.clone()).or_default();
        if !keys.order.contains(&key) {
            // Running keys are never evicted, so this can't happen; keep the order whole anyway.
            keys.order.push_back(key.clone());
        }
        keys.entries
            .insert(key, Entry::Done(fingerprint, Box::new(result.clone())));
        keys.evict(self.cap);
    }

    fn forget(&self, project: &ProjectId, key: &IdempotencyKey) {
        let mut projects = self.lock();
        if let Some(keys) = projects.get_mut(project) {
            keys.entries.remove(key);
            keys.order.retain(|k| k != key);
        }
    }
}

/// The refusal of an input that doesn't fit its operation's type, for serde's `reason`. A tool's
/// input is refused by `tools::parse` instead.
pub(crate) fn schema_mismatch(reason: &str) -> OperationError {
    OperationError {
        details: Some(json!({ "reason": reason })),
        ..error(ErrorCode::InvalidRequest, &schema_mismatch_message(reason))
    }
}

/// The message for an input `serde` refused: names the field when the refusal is about a
/// field (`unknown field `text`, expected one of …`, `missing field …`, `duplicate field …`),
/// which holds only field names. Other refusals (a wrong type or value) can quote the value the
/// caller sent, which may be script text, so the message only points at `details.reason`.
fn schema_mismatch_message(reason: &str) -> String {
    const BASE: &str = "the input doesn't match the operation's schema";
    let about_a_field = ["unknown field `", "missing field `", "duplicate field `"]
        .iter()
        .any(|start| reason.starts_with(start));
    if about_a_field {
        // serde_json may add a position (" at line 1 column 9"); it means nothing here.
        let reason = reason.split(" at line ").next().unwrap_or(reason);
        format!("{BASE}: {reason}")
    } else {
        format!("{BASE} (a value has the wrong type or form; see details.reason)")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::evidence::{EvidenceDraft, VERIFIED_WITHOUT_EVIDENCE};
    use crate::registry::{Handler, OperationInfo};
    use crate::session::tests::{client, file, project};
    use betterstudio_protocol::time::has_rfc3339_shape;
    use betterstudio_protocol::{
        AccessLevel, Change, ChangeKind, DurationClass, EvidenceCheck, EvidenceId, EvidenceKind,
        EvidenceRecord, EvidenceResult, ResourceId, ResourceKind, ResourceRef, Revision,
        SideEffects, StaleReason, Tested,
    };
    use betterstudio_verification::{CUT_OFF_PAGE, EvidenceStore, Filter, RunningNote, Stored};
    use schemars::JsonSchema;
    use serde::{Deserialize, Serialize};
    use std::sync::Condvar;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tempfile::TempDir;

    // Test-only operations, registered only here.

    #[derive(Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    struct PathInput {
        path: String,
    }

    #[derive(Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    struct Empty {}

    #[derive(Serialize, JsonSchema)]
    struct Written {
        path: String,
    }

    fn info(name: &'static str, side_effects: SideEffects) -> OperationInfo {
        OperationInfo {
            name,
            version: 1,
            description: "A test operation.",
            side_effects,
            duration: DurationClass::Instant,
            cost: "none",
            needs_editor: false,
            deadline_seconds: Some(10),
        }
    }

    /// `test.write`: changes a project file (only counts the call), planned in a dry run.
    struct Write(Arc<AtomicUsize>);

    impl Handler for Write {
        type Input = PathInput;
        type Output = Written;

        fn info(&self) -> OperationInfo {
            info("test.write", SideEffects::ChangesProject)
        }

        fn run(
            &self,
            ctx: &Context<'_>,
            input: PathInput,
        ) -> Result<Outcome<Written>, OperationError> {
            let path = ctx.resolve_path(&input.path)?;
            let state = if ctx.dry_run() {
                ChangeState::Planned
            } else {
                self.0.fetch_add(1, Ordering::SeqCst);
                ChangeState::Written
            };
            Ok(Outcome {
                changes: vec![Change {
                    resource: ResourceRef {
                        kind: ResourceKind::parse("file").unwrap(),
                        id: ResourceId::parse(path.relative_string()).unwrap(),
                    },
                    kind: ChangeKind::Modified,
                    state,
                    evidence_ids: Vec::new(),
                }],
                ..Outcome::output(Written {
                    path: path.relative_string(),
                })
            })
        }
    }

    /// `test.inconsistent`: a real run that "succeeds" with a change left `planned` (breaks R5)
    /// and another `written`.
    struct Inconsistent;

    impl Handler for Inconsistent {
        type Input = Empty;
        type Output = ();

        fn info(&self) -> OperationInfo {
            info("test.inconsistent", SideEffects::ChangesProject)
        }

        fn run(&self, _: &Context<'_>, _: Empty) -> Result<Outcome<()>, OperationError> {
            let change = |id: &str, state| Change {
                resource: ResourceRef {
                    kind: ResourceKind::parse("file").unwrap(),
                    id: ResourceId::parse(id).unwrap(),
                },
                kind: ChangeKind::Modified,
                state,
                evidence_ids: Vec::new(),
            };
            Ok(Outcome {
                changes: vec![
                    change("a.luau", ChangeState::Planned),
                    change("b.luau", ChangeState::Written),
                ],
                ..Outcome::empty()
            })
        }
    }

    #[derive(Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    struct MaybePath {
        /// A project file the handler names, if any.
        #[serde(default)]
        #[allow(dead_code)]
        path: Option<String>,
    }

    /// `test.panic`: counts its calls, then panics, perhaps after changing `path`.
    struct Panics(Arc<AtomicUsize>);

    impl Handler for Panics {
        type Input = MaybePath;
        type Output = ();

        fn info(&self) -> OperationInfo {
            info("test.panic", SideEffects::ChangesProject)
        }

        fn run(&self, _: &Context<'_>, _: MaybePath) -> Result<Outcome<()>, OperationError> {
            self.0.fetch_add(1, Ordering::SeqCst);
            panic!("test.panic was asked to panic");
        }
    }

    /// `test.panic_unchanged`: panics too, but never reports a change, as `studio.run_tests`.
    struct PanicsUnchanged;

    impl Handler for PanicsUnchanged {
        type Input = MaybePath;
        type Output = ();

        fn info(&self) -> OperationInfo {
            info("test.panic_unchanged", SideEffects::ChangesProject)
        }

        fn reports_changes(&self) -> bool {
            false
        }

        fn run(&self, _: &Context<'_>, _: MaybePath) -> Result<Outcome<()>, OperationError> {
            panic!("test.panic_unchanged was asked to panic");
        }
    }

    #[derive(Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    struct FlakyInput {
        mode: FlakyMode,
    }

    /// What `test.flaky` leaves behind before its retriable error.
    #[derive(Clone, Copy, Deserialize, JsonSchema)]
    #[serde(rename_all = "snake_case")]
    enum FlakyMode {
        /// No change: the handler returns only the error.
        Clean,
        /// One change `written`, so the result is `partially_applied`.
        Partial,
        /// One change whose state is `unknown`, so the result is `failed`.
        Unknown,
    }

    /// `test.flaky`: counts its calls and fails with a retriable `timeout`, after leaving one
    /// change as its `mode` says.
    struct Flaky(Arc<AtomicUsize>);

    impl Handler for Flaky {
        type Input = FlakyInput;
        type Output = ();

        fn info(&self) -> OperationInfo {
            info("test.flaky", SideEffects::ChangesProject)
        }

        fn run(&self, _: &Context<'_>, input: FlakyInput) -> Result<Outcome<()>, OperationError> {
            self.0.fetch_add(1, Ordering::SeqCst);
            let timeout = OperationError {
                retriable: true,
                ..error(ErrorCode::Timeout, "the destination didn't answer in time")
            };
            let state = match input.mode {
                FlakyMode::Clean => return Err(timeout),
                FlakyMode::Partial => ChangeState::Written,
                FlakyMode::Unknown => ChangeState::Unknown,
            };
            Ok(Outcome {
                changes: vec![Change {
                    resource: ResourceRef {
                        kind: ResourceKind::parse("file").unwrap(),
                        id: ResourceId::parse("src/main.luau").unwrap(),
                    },
                    kind: ChangeKind::Modified,
                    state,
                    evidence_ids: Vec::new(),
                }],
                errors: vec![timeout],
                ..Outcome::empty()
            })
        }
    }

    /// Lets a test hold `test.block` inside its handler until it says go.
    #[derive(Default)]
    struct Gate {
        /// (calls that entered, released)
        state: Mutex<(usize, bool)>,
        changed: Condvar,
    }

    impl Gate {
        fn lock(&self) -> MutexGuard<'_, (usize, bool)> {
            self.state.lock().unwrap()
        }

        /// Called by the handler: counts the call, then waits for `release`.
        fn enter(&self) {
            let mut state = self.lock();
            state.0 += 1;
            self.changed.notify_all();
            while !state.1 {
                state = self.changed.wait(state).unwrap();
            }
        }

        /// Waits until `calls` handlers have entered.
        fn wait_entered(&self, calls: usize) {
            let mut state = self.lock();
            while state.0 < calls {
                state = self.changed.wait(state).unwrap();
            }
        }

        fn entered(&self) -> usize {
            self.lock().0
        }

        fn release(&self) {
            self.lock().1 = true;
            self.changed.notify_all();
        }
    }

    /// `test.block`: waits at its gate, then succeeds.
    struct Block(Arc<Gate>);

    impl Handler for Block {
        type Input = Empty;
        type Output = ();

        fn info(&self) -> OperationInfo {
            info("test.block", SideEffects::ChangesProject)
        }

        fn run(&self, _: &Context<'_>, _: Empty) -> Result<Outcome<()>, OperationError> {
            self.0.enter();
            Ok(Outcome::empty())
        }
    }

    #[derive(Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    struct ScriptedInput {
        /// Each change the handler reports, in order.
        changes: Vec<ScriptedChange>,
        /// What the handler says it checked.
        #[serde(default)]
        drafts: Vec<ScriptedDraft>,
        /// Acknowledgement `readback`; otherwise `destination` when something is applied.
        #[serde(default)]
        readback: bool,
        /// Adds a `stale_revision` conflict, as a refused write reports one.
        #[serde(default)]
        conflict: bool,
    }

    #[derive(Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    struct ScriptedChange {
        /// A project file, the change's resource.
        path: String,
        state: ChangeState,
    }

    #[derive(Deserialize, JsonSchema)]
    #[serde(deny_unknown_fields)]
    struct ScriptedDraft {
        /// The path of the change it is about.
        change: String,
        kind: EvidenceKind,
        /// The result of its one check.
        result: EvidenceResult,
        /// The tested file's revision.
        #[serde(default)]
        revision: Option<String>,
        /// What the check measured.
        #[serde(default)]
        measured: Option<Value>,
    }

    #[derive(Serialize, JsonSchema)]
    struct ScriptedOutput {
        /// Each change's state, as an operation's output repeats it.
        states: Vec<ChangeState>,
    }

    fn file_ref(path: &str) -> ResourceRef {
        ResourceRef {
            kind: ResourceKind::parse("file").unwrap(),
            id: ResourceId::parse(path).unwrap(),
        }
    }

    /// `test.scripted`: reports the changes, drafts and acknowledgement its input names, and
    /// changes nothing. An `unknown` change comes with the `timeout` that caused it.
    struct Scripted;

    impl Handler for Scripted {
        type Input = ScriptedInput;
        type Output = ScriptedOutput;

        fn info(&self) -> OperationInfo {
            info("test.scripted", SideEffects::ChangesProject)
        }

        fn run(
            &self,
            _: &Context<'_>,
            input: ScriptedInput,
        ) -> Result<Outcome<ScriptedOutput>, OperationError> {
            let changes: Vec<Change> = input
                .changes
                .iter()
                .map(|c| Change {
                    resource: file_ref(&c.path),
                    kind: ChangeKind::Modified,
                    state: c.state,
                    evidence_ids: Vec::new(),
                })
                .collect();
            let applied = changes.iter().any(|c| c.state.is_applied());
            let evidence = input
                .drafts
                .iter()
                .map(|d| {
                    let at = input.changes.iter().position(|c| c.path == d.change);
                    EvidenceDraft {
                        change: file_ref(&d.change),
                        kind: d.kind,
                        tested: vec![Tested {
                            resource: file_ref(&d.change),
                            revision: d.revision.as_ref().map(|r| Revision::parse(r).unwrap()),
                            studio_id: None,
                            path: Some(d.change.clone()),
                        }],
                        checks: vec![EvidenceCheck {
                            name: "content".to_string(),
                            result: d.result,
                            expected: Some(json!("what was sent")),
                            measured: d.measured.clone(),
                            note: None,
                        }],
                        state_in_output: at.map(|i| format!("/states/{i}")),
                    }
                })
                .collect();
            let mut errors = Vec::new();
            if changes.iter().any(|c| c.state == ChangeState::Unknown) {
                errors.push(error(ErrorCode::Timeout, "the destination didn't answer"));
            }
            if input.conflict {
                errors.push(
                    ConflictReport::script(
                        betterstudio_protocol::ConflictReason::FileChanged,
                        file_ref("src/main.luau"),
                        "src/main.luau",
                        None,
                        None,
                    )
                    .into_error("the file changed"),
                );
            }
            Ok(Outcome {
                changes,
                errors,
                acknowledgement: match (input.readback, applied) {
                    (true, _) => Acknowledgement::Readback,
                    (false, true) => Acknowledgement::Destination,
                    (false, false) => Acknowledgement::None,
                },
                evidence,
                ..Outcome::output(ScriptedOutput {
                    states: input.changes.iter().map(|c| c.state).collect(),
                })
            })
        }
    }

    /// `test.hold`: changes `path`, and leaves the project's evidence store locked by another
    /// connection, as a backup or antivirus might, until the test drops that connection.
    struct Hold(Arc<Mutex<Option<rusqlite::Connection>>>);

    impl Handler for Hold {
        type Input = PathInput;
        type Output = ();

        fn info(&self) -> OperationInfo {
            info("test.hold", SideEffects::ChangesProject)
        }

        fn run(&self, ctx: &Context<'_>, input: PathInput) -> Result<Outcome<()>, OperationError> {
            let path = ctx.resolve_path(&input.path)?;
            let store = ctx
                .project()
                .unwrap()
                .folder()
                .join(crate::project::CONFIG_DIR)
                .join(betterstudio_verification::EVIDENCE_FILE);
            let holder = rusqlite::Connection::open(store).unwrap();
            holder.execute_batch("BEGIN EXCLUSIVE").unwrap();
            *self.0.lock().unwrap() = Some(holder);
            Ok(Outcome {
                changes: vec![Change {
                    resource: file_ref(&path.relative_string()),
                    kind: ChangeKind::Modified,
                    state: ChangeState::Written,
                    evidence_ids: Vec::new(),
                }],
                ..Outcome::empty()
            })
        }
    }

    /// `test.free_and_panic`: lets go of the connection a test locked the evidence store with,
    /// then panics, as if it had changed `path` first.
    struct FreeAndPanic(Arc<Mutex<Option<rusqlite::Connection>>>);

    impl Handler for FreeAndPanic {
        type Input = PathInput;
        type Output = ();

        fn info(&self) -> OperationInfo {
            info("test.free_and_panic", SideEffects::ChangesProject)
        }

        fn run(&self, _: &Context<'_>, _: PathInput) -> Result<Outcome<()>, OperationError> {
            drop(self.0.lock().unwrap().take());
            panic!("test.free_and_panic was asked to panic");
        }
    }

    /// `test.upload`: needs a person's approval; counts calls, which must stay 0.
    struct Upload(Arc<AtomicUsize>);

    impl Handler for Upload {
        type Input = Empty;
        type Output = ();

        fn info(&self) -> OperationInfo {
            info("test.upload", SideEffects::External)
        }

        fn run(&self, _: &Context<'_>, _: Empty) -> Result<Outcome<()>, OperationError> {
            self.0.fetch_add(1, Ordering::SeqCst);
            Ok(Outcome::empty())
        }
    }

    struct Harness {
        _dir: TempDir,
        dispatcher: Dispatcher,
        session: Arc<Session>,
        writes: Arc<AtomicUsize>,
        uploads: Arc<AtomicUsize>,
        panics: Arc<AtomicUsize>,
        flaky: Arc<AtomicUsize>,
        gate: Arc<Gate>,
        /// The connection the store is locked by: `test.hold` leaves one here, and
        /// `test.free_and_panic` drops the one a test put here.
        hold: Arc<Mutex<Option<rusqlite::Connection>>>,
    }

    fn harness_with(access: AccessLevel, cap: usize) -> Harness {
        let (dir, project) = project(AccessLevel::ReadWrite);
        let writes = Arc::new(AtomicUsize::new(0));
        let uploads = Arc::new(AtomicUsize::new(0));
        let panics = Arc::new(AtomicUsize::new(0));
        let flaky = Arc::new(AtomicUsize::new(0));
        let gate = Arc::new(Gate::default());
        let hold = Arc::new(Mutex::new(None));
        let mut registry = Registry::builtin();
        registry.add(Write(Arc::clone(&writes)));
        registry.add(Inconsistent);
        registry.add(Panics(Arc::clone(&panics)));
        registry.add(PanicsUnchanged);
        registry.add(Upload(Arc::clone(&uploads)));
        registry.add(Flaky(Arc::clone(&flaky)));
        registry.add(Block(Arc::clone(&gate)));
        registry.add(Scripted);
        registry.add(Hold(Arc::clone(&hold)));
        registry.add(FreeAndPanic(Arc::clone(&hold)));
        let sessions = Arc::new(SessionTable::new());
        let session = sessions.open(project, access, vec![], client()).unwrap();
        Harness {
            _dir: dir,
            dispatcher: Dispatcher::new(registry, sessions, cap),
            session,
            writes,
            uploads,
            panics,
            flaky,
            gate,
            hold,
        }
    }

    fn harness() -> Harness {
        harness_with(AccessLevel::ReadWrite, DEFAULT_IDEMPOTENCY_CAP)
    }

    impl Harness {
        /// A request from this session, with `extra` fields merged in.
        fn request(&self, name: &str, extra: Value) -> Value {
            let mut request = json!({
                "envelope_version": 1,
                "project": self.session.project_id(),
                "session": self.session.id(),
                "operation": { "name": name, "version": 1 },
            });
            if let (Value::Object(fields), Value::Object(extra)) = (&mut request, extra) {
                fields.extend(extra);
            }
            request
        }

        /// Sends raw bytes; asserts the result is valid (0005 rule 11) before returning it.
        fn send_bytes(&self, bytes: &[u8]) -> OperationResult {
            let result = self.dispatcher.handle(&self.session, bytes);
            if let Err(violations) = result.validate() {
                panic!("the dispatcher returned an invalid result: {violations:?}\n{result:#?}");
            }
            // It also survives the trip through JSON, as a client would read it.
            let json = serde_json::to_string(&result).unwrap();
            OperationResult::from_json(&json).expect("a client can read the result");
            result
        }

        fn send(&self, request: Value) -> OperationResult {
            self.send_bytes(request.to_string().as_bytes())
        }

        fn writes(&self) -> usize {
            self.writes.load(Ordering::SeqCst)
        }

        /// The project's evidence store.
        fn store(&self) -> EvidenceStore {
            self.dispatcher
                .state()
                .evidence(self.session.project().as_ref())
        }

        /// `.betterstudio/evidence.db` in the project folder.
        fn evidence_file(&self) -> std::path::PathBuf {
            self.session
                .project()
                .folder()
                .join(crate::project::CONFIG_DIR)
                .join(betterstudio_verification::EVIDENCE_FILE)
        }

        /// Every saved record, oldest first.
        fn records(&self) -> Vec<Stored> {
            let mut page = self
                .store()
                .list(&Filter {
                    file: None,
                    result: None,
                    limit: 200,
                })
                .unwrap();
            page.entries.reverse();
            page.entries
        }

        /// The saved record with `id`.
        fn record(&self, id: &EvidenceId) -> Stored {
            self.store()
                .get(id)
                .unwrap()
                .unwrap_or_else(|| panic!("no record {id}"))
        }

        /// Runs `test.scripted` with `input`.
        fn scripted(&self, input: Value) -> OperationResult {
            self.send(self.request("test.scripted", json!({ "input": input })))
        }
    }

    /// Each change's own evidence IDs.
    fn ids_of(result: &OperationResult) -> Vec<Vec<EvidenceId>> {
        result
            .changes
            .iter()
            .map(|c| c.evidence_ids.clone())
            .collect()
    }

    const NO_READBACK: &str = "no readback was recorded";

    fn only_error(result: &OperationResult) -> &OperationError {
        assert_eq!(result.status, Status::Failed, "{result:#?}");
        assert_eq!(result.errors.len(), 1, "{result:#?}");
        &result.errors[0]
    }

    #[test]
    fn malformed_json_is_invalid_request() {
        let h = harness();
        let result = h.send_bytes(b"{ not json");
        assert_eq!(only_error(&result).code, ErrorCode::InvalidRequest);
        assert_eq!(result.operation.name.as_str(), UNREADABLE_OPERATION);
        let result = h.send_bytes(&[0xff, 0xfe]);
        assert_eq!(only_error(&result).code, ErrorCode::InvalidRequest);
    }

    #[test]
    fn an_unknown_request_field_is_invalid_request() {
        let h = harness();
        let result = h.send(h.request("project.info", json!({ "dryrun": true })));
        assert_eq!(only_error(&result).code, ErrorCode::InvalidRequest);
        assert_eq!(result.operation.name.as_str(), "project.info");
    }

    #[test]
    fn envelope_version_2_is_unsupported_version() {
        let h = harness();
        let result = h.send(h.request("project.info", json!({ "envelope_version": 2 })));
        assert_eq!(only_error(&result).code, ErrorCode::UnsupportedVersion);
    }

    #[test]
    fn an_unknown_operation_is_unknown_operation() {
        let h = harness();
        let result = h.send(h.request("project.nothing", json!({})));
        assert_eq!(only_error(&result).code, ErrorCode::UnknownOperation);
    }

    #[test]
    fn a_known_name_at_another_version_is_unsupported_version() {
        let h = harness();
        let mut request = h.request("project.info", json!({}));
        request["operation"]["version"] = json!(7);
        let result = h.send(request);
        let err = only_error(&result);
        assert_eq!(err.code, ErrorCode::UnsupportedVersion);
        assert_eq!(err.details, Some(json!({ "supported_versions": [1] })));
    }

    #[test]
    fn a_schema_mismatch_names_the_field_but_never_a_value() {
        let h = harness();
        let unknown = h.send(h.request(
            "test.write",
            json!({ "input": { "text": "-- a secret line" } }),
        ));
        let err = only_error(&unknown);
        assert!(
            err.message.contains("unknown field `text`"),
            "{}",
            err.message
        );
        assert!(err.message.contains("`path`"), "{}", err.message);
        let missing = h.send(h.request("test.write", json!({ "input": {} })));
        let err = only_error(&missing);
        assert!(
            err.message.contains("missing field `path`"),
            "{}",
            err.message
        );
        let wrong_type = h.send(h.request(
            "test.write",
            json!({ "input": { "path": ["-- a secret line"] } }),
        ));
        let err = only_error(&wrong_type);
        assert!(!err.message.contains("secret"), "{}", err.message);
        assert!(err.message.contains("details.reason"), "{}", err.message);
        assert_eq!(h.writes(), 0);
    }

    #[test]
    fn input_with_an_unknown_field_or_a_wrong_type_is_invalid_request() {
        let h = harness();
        let unknown = h.send(h.request(
            "test.write",
            json!({ "input": { "path": "src/main.luau", "force": true } }),
        ));
        assert_eq!(only_error(&unknown).code, ErrorCode::InvalidRequest);
        let wrong_type = h.send(h.request("test.write", json!({ "input": { "path": 3 } })));
        let err = only_error(&wrong_type);
        assert_eq!(err.code, ErrorCode::InvalidRequest);
        assert!(err.details.as_ref().unwrap()["reason"].is_string());
        assert_eq!(h.writes(), 0);
    }

    #[test]
    fn a_read_only_session_writing_studio_properties_is_permission_denied() {
        // 0006 rule 8, before the handler runs: the Studio adapter starts nothing.
        let h = harness_with(AccessLevel::ReadOnly, DEFAULT_IDEMPOTENCY_CAP);
        let result = h.send(h.request(
            "studio.set_properties",
            json!({
                "operation": { "name": "studio.set_properties", "version": 2 },
                "input": {
                    "studio_id": "<studio-id-1>",
                    "path": "Workspace.FixtureLab.RoundTrip",
                    "properties": { "Transparency": 0.5 }
                }
            }),
        ));
        assert_eq!(only_error(&result).code, ErrorCode::PermissionDenied);
        let adapter = h.dispatcher.state().studio().adapter();
        assert_eq!(adapter.server_starts(), 0);
    }

    #[test]
    fn a_read_only_session_running_a_changing_operation_is_permission_denied() {
        let h = harness_with(AccessLevel::ReadOnly, DEFAULT_IDEMPOTENCY_CAP);
        let result = h.send(h.request(
            "test.write",
            json!({ "input": { "path": "src/main.luau" } }),
        ));
        assert_eq!(only_error(&result).code, ErrorCode::PermissionDenied);
        assert_eq!(h.writes(), 0, "the handler ran");
        let shutdown = h.send(h.request("daemon.shutdown", json!({})));
        assert_eq!(only_error(&shutdown).code, ErrorCode::PermissionDenied);
        assert!(!h.dispatcher.state().shutdown().is_requested());
    }

    #[test]
    fn an_approval_needing_operation_is_approval_required() {
        let h = harness();
        let result = h.send(h.request("test.upload", json!({})));
        assert_eq!(only_error(&result).code, ErrorCode::ApprovalRequired);
        assert_eq!(h.uploads.load(Ordering::SeqCst), 0, "the handler ran");
    }

    #[test]
    fn a_path_outside_the_project_is_path_outside_project() {
        let h = harness();
        for path in ["../elsewhere.luau", "src/../../x"] {
            let result = h.send(h.request("test.write", json!({ "input": { "path": path } })));
            let err = only_error(&result);
            assert_eq!(err.code, ErrorCode::PathOutsideProject, "{path}");
            assert_eq!(err.details.as_ref().unwrap()["input"], path);
        }
        assert_eq!(h.writes(), 0);
    }

    #[test]
    fn a_path_outside_the_request_scope_is_permission_denied() {
        let h = harness();
        let scope = json!([{ "kind": "file", "id": "src" }]);
        let inside = h.send(h.request(
            "test.write",
            json!({ "input": { "path": "src/main.luau" }, "scope": scope }),
        ));
        assert_eq!(inside.status, Status::Succeeded);
        let outside = h.send(h.request(
            "test.write",
            json!({ "input": { "path": "other.luau" }, "scope": scope }),
        ));
        assert_eq!(only_error(&outside).code, ErrorCode::PermissionDenied);
        assert_eq!(h.writes(), 1);
    }

    #[test]
    fn a_dry_run_plans_every_change_and_changes_nothing() {
        let h = harness();
        let result = h.send(h.request(
            "test.write",
            json!({ "input": { "path": "src/main.luau" }, "dry_run": true }),
        ));
        assert_eq!(result.status, Status::Succeeded);
        assert!(result.dry_run);
        assert!(!result.changes.is_empty());
        assert!(
            result
                .changes
                .iter()
                .all(|c| c.state == ChangeState::Planned)
        );
        assert_eq!(h.writes(), 0);

        let shutdown = h.send(h.request("daemon.shutdown", json!({ "dry_run": true })));
        assert_eq!(shutdown.output, Some(json!({ "stopping": false })));
        assert!(!h.dispatcher.state().shutdown().is_requested());
    }

    #[test]
    fn the_same_key_and_request_twice_returns_the_first_result() {
        let h = harness();
        let request = h.request(
            "test.write",
            json!({ "input": { "path": "src/main.luau" }, "idempotency_key": "k1" }),
        );
        let first = h.send(request.clone());
        let second = h.send(request);
        assert_eq!(first.status, Status::Succeeded);
        assert_eq!(second, first);
        assert_eq!(h.writes(), 1);
    }

    #[test]
    fn the_same_key_from_a_new_session_still_returns_the_first_result() {
        let h = harness();
        let request = h.request(
            "test.write",
            json!({ "input": { "path": "src/main.luau" }, "idempotency_key": "k1" }),
        );
        let first = h.send(request.clone());
        // A retry after reconnecting: same project, new session.
        let retry_session = h
            .dispatcher
            .state()
            .sessions()
            .open(
                Arc::clone(h.session.project()),
                AccessLevel::ReadWrite,
                vec![],
                client(),
            )
            .unwrap();
        let mut retry = request;
        retry["session"] = json!(retry_session.id());
        let second = h
            .dispatcher
            .handle(&retry_session, retry.to_string().as_bytes());
        assert_eq!(second, first);
        assert_eq!(h.writes(), 1);
    }

    /// Opens another session on the harness's project, as a client that reconnected would.
    fn reconnect(h: &Harness, access: AccessLevel, scope: Vec<ResourceRef>) -> Arc<Session> {
        h.dispatcher
            .state()
            .sessions()
            .open(Arc::clone(h.session.project()), access, scope, client())
            .unwrap()
    }

    /// Sends `request` from `session`, with the request's `session` set to it.
    fn send_as(h: &Harness, session: &Session, mut request: Value) -> OperationResult {
        request["session"] = json!(session.id());
        let result = h.dispatcher.handle(session, request.to_string().as_bytes());
        result.validate().expect("a valid result");
        result
    }

    #[test]
    fn the_same_key_from_a_session_with_a_narrower_scope_is_invalid_request() {
        let h = harness();
        let request = h.request(
            "test.write",
            json!({ "input": { "path": "src/main.luau" }, "idempotency_key": "k1" }),
        );
        assert_eq!(h.send(request.clone()).status, Status::Succeeded);
        let narrow = reconnect(&h, AccessLevel::ReadWrite, vec![file("a")]);
        let replay = send_as(&h, &narrow, request);
        assert_eq!(only_error(&replay).code, ErrorCode::InvalidRequest);
        assert_eq!(h.writes(), 1);
    }

    #[test]
    fn the_same_key_from_a_session_with_less_access_is_invalid_request() {
        let h = harness();
        let request = h.request("project.info", json!({ "idempotency_key": "k1" }));
        let first = h.send(request.clone());
        assert_eq!(first.output.as_ref().unwrap()["access"], "read_write");
        let reader = reconnect(&h, AccessLevel::ReadOnly, vec![]);
        let replay = send_as(&h, &reader, request);
        assert_eq!(only_error(&replay).code, ErrorCode::InvalidRequest);
    }

    #[test]
    fn the_same_key_with_a_different_request_is_invalid_request() {
        let h = harness();
        let first = h.send(h.request(
            "test.write",
            json!({ "input": { "path": "src/a.luau" }, "idempotency_key": "k1" }),
        ));
        assert_eq!(first.status, Status::Succeeded);
        let other = h.send(h.request(
            "test.write",
            json!({ "input": { "path": "src/b.luau" }, "idempotency_key": "k1" }),
        ));
        assert_eq!(only_error(&other).code, ErrorCode::InvalidRequest);
        assert_eq!(h.writes(), 1);
    }

    #[test]
    fn over_its_cap_the_store_forgets_the_oldest_key() {
        let h = harness_with(AccessLevel::ReadWrite, 2);
        let keyed = |key: &str| {
            h.request(
                "test.write",
                json!({ "input": { "path": "src/main.luau" }, "idempotency_key": key }),
            )
        };
        for key in ["k1", "k2", "k3"] {
            h.send(keyed(key));
        }
        assert_eq!(h.writes(), 3);
        h.send(keyed("k3"));
        assert_eq!(h.writes(), 3, "k3 is still kept");
        h.send(keyed("k1"));
        assert_eq!(h.writes(), 4, "k1 was dropped, so it ran again");
    }

    #[test]
    fn a_retriable_failure_frees_its_key() {
        let h = harness();
        let request = h.request(
            "test.flaky",
            json!({ "input": { "mode": "clean" }, "idempotency_key": "k1" }),
        );
        let first = h.send(request.clone());
        let err = only_error(&first);
        assert_eq!((err.code, err.retriable), (ErrorCode::Timeout, true));
        h.send(request);
        assert_eq!(h.flaky.load(Ordering::SeqCst), 2, "the retry ran again");
    }

    #[test]
    fn a_retriable_partial_result_keeps_its_key() {
        let h = harness();
        let request = h.request(
            "test.flaky",
            json!({ "input": { "mode": "partial" }, "idempotency_key": "k1" }),
        );
        let first = h.send(request.clone());
        assert_eq!(first.status, Status::PartiallyApplied);
        assert!(first.errors.iter().all(|err| err.retriable));
        let second = h.send(request);
        assert_eq!(second, first, "the retry got the first result");
        assert_eq!(h.flaky.load(Ordering::SeqCst), 1, "the retry didn't run");
    }

    #[test]
    fn a_retriable_failure_with_an_unknown_change_keeps_its_key() {
        let h = harness();
        let request = h.request(
            "test.flaky",
            json!({ "input": { "mode": "unknown" }, "idempotency_key": "k1" }),
        );
        let first = h.send(request.clone());
        assert_eq!(first.status, Status::Failed);
        let err = only_error(&first);
        assert_eq!((err.code, err.retriable), (ErrorCode::Timeout, true));
        let states: Vec<_> = first.changes.iter().map(|c| c.state).collect();
        assert_eq!(states, [ChangeState::Unknown]);
        let second = h.send(request);
        assert_eq!(second, first, "the retry got the first result");
        assert_eq!(h.flaky.load(Ordering::SeqCst), 1, "the retry didn't run");
    }

    #[test]
    fn a_panic_keeps_its_key() {
        let h = harness();
        let request = h.request("test.panic", json!({ "idempotency_key": "k1" }));
        let first = h.send(request.clone());
        assert_eq!(only_error(&first).code, ErrorCode::Internal);
        let second = h.send(request);
        assert_eq!(second, first, "the retry got the first result");
        assert_eq!(h.panics.load(Ordering::SeqCst), 1, "the retry didn't run");
    }

    #[test]
    fn the_same_key_while_its_request_runs_is_a_retriable_invalid_request() {
        let h = harness();
        let request = h.request("test.block", json!({ "idempotency_key": "k1" }));
        std::thread::scope(|scope| {
            let running = scope.spawn(|| h.send(request.clone()));
            h.gate.wait_entered(1);
            let second = h.send(request.clone());
            let err = only_error(&second);
            assert_eq!((err.code, err.retriable), (ErrorCode::InvalidRequest, true));
            assert_eq!(
                err.details,
                Some(json!({ "reason": betterstudio_protocol::channel::KEY_STILL_RUNNING })),
                "a client recognises it by its reason"
            );
            h.gate.release();
            let first = running.join().unwrap();
            assert_eq!(first.status, Status::Succeeded);
            assert_eq!(
                h.send(request.clone()),
                first,
                "after it ran, a retry replays it"
            );
        });
        assert_eq!(h.gate.entered(), 1, "the handler ran once");
    }

    #[test]
    fn a_running_key_is_never_evicted_at_the_cap() {
        let h = harness_with(AccessLevel::ReadWrite, 1);
        let blocked = h.request("test.block", json!({ "idempotency_key": "k1" }));
        std::thread::scope(|scope| {
            let running = scope.spawn(|| h.send(blocked.clone()));
            h.gate.wait_entered(1);
            // k2 runs and finishes while k1 still runs: the store is over its cap of 1, and the
            // finished key goes, not the running one.
            let write = h.request(
                "test.write",
                json!({ "input": { "path": "src/main.luau" }, "idempotency_key": "k2" }),
            );
            assert_eq!(h.send(write).status, Status::Succeeded);
            let duplicate = h.send(blocked.clone());
            let err = only_error(&duplicate);
            assert_eq!((err.code, err.retriable), (ErrorCode::InvalidRequest, true));
            h.gate.release();
            let first = running.join().unwrap();
            assert_eq!(
                h.send(blocked.clone()),
                first,
                "k1 is kept once it finishes"
            );
        });
        assert_eq!(h.gate.entered(), 1, "k1 ran once");
    }

    #[test]
    fn a_dry_run_with_a_key_doesnt_use_up_the_key() {
        let h = harness();
        let mut request = h.request(
            "test.write",
            json!({ "input": { "path": "src/main.luau" }, "idempotency_key": "k1" }),
        );
        request["dry_run"] = json!(true);
        h.send(request.clone());
        request["dry_run"] = json!(false);
        let real = h.send(request);
        assert_eq!(real.status, Status::Succeeded);
        assert_eq!(h.writes(), 1);
    }

    #[test]
    fn an_inconsistent_result_becomes_an_internal_failure() {
        let h = harness();
        let result = h.send(h.request("test.inconsistent", json!({})));
        let err = only_error(&result);
        assert_eq!(err.code, ErrorCode::Internal);
        assert_eq!(
            err.details,
            Some(json!({ "violations": ["succeeded_with_planned_changes"] }))
        );
        // The change it said was written may or may not have happened.
        let states: Vec<ChangeState> = result.changes.iter().map(|c| c.state).collect();
        assert_eq!(states, [ChangeState::Planned, ChangeState::Unknown]);
    }

    #[test]
    fn a_handler_panic_becomes_internal_and_the_next_request_still_works() {
        let h = harness();
        let result = h.send(h.request("test.panic", json!({})));
        assert_eq!(only_error(&result).code, ErrorCode::Internal);
        let next = h.send(h.request("project.info", json!({})));
        assert_eq!(next.status, Status::Succeeded);
    }

    #[test]
    fn project_info_on_a_good_session_returns_the_project_id_and_roots() {
        let h = harness();
        let result = h.send(h.request("project.info", json!({})));
        assert_eq!(result.status, Status::Succeeded);
        let output = result.output.unwrap();
        assert_eq!(output["project"], json!(h.session.project_id()));
        assert_eq!(output["session"], json!(h.session.id()));
        assert_eq!(output["access"], "read_write");
        let roots = output["roots"].as_array().unwrap();
        assert_eq!(roots.len(), 1);
        assert_eq!(
            roots[0],
            json!(crate::paths::display_path(h.session.project().folder()))
        );
    }

    #[test]
    fn daemon_status_and_shutdown() {
        let h = harness();
        let status = h.send(h.request("daemon.status", json!({})));
        assert_eq!(status.status, Status::Succeeded);
        let output = status.output.unwrap();
        assert_eq!(output["sessions"], 1);
        assert_eq!(output["envelope_version"], 1);

        let shutdown = h.send(h.request("daemon.shutdown", json!({})));
        assert_eq!(shutdown.status, Status::Succeeded);
        assert_eq!(shutdown.output, Some(json!({ "stopping": true })));
        assert!(h.dispatcher.state().shutdown().is_requested());
    }

    #[test]
    fn a_read_write_session_with_another_session_open_may_not_shut_down() {
        let h = harness();
        let sessions = h.dispatcher.state().sessions();
        let other = sessions
            .open(
                Arc::clone(h.session.project()),
                AccessLevel::ReadOnly,
                vec![],
                client(),
            )
            .unwrap();
        for dry_run in [true, false] {
            let result = h.send(h.request("daemon.shutdown", json!({ "dry_run": dry_run })));
            let err = only_error(&result);
            assert_eq!(err.code, ErrorCode::PermissionDenied, "dry_run {dry_run}");
            assert!(
                err.message.contains("other session"),
                "names the other sessions: {err:?}"
            );
            assert!(!h.dispatcher.state().shutdown().is_requested());
            assert!(!sessions.is_stopping());
        }
        // The other session still works, and once it closes this one may stop the daemon.
        let status = h.dispatcher.handle(
            &other,
            json!({
                "envelope_version": 1,
                "project": other.project_id(),
                "session": other.id(),
                "operation": { "name": "daemon.status", "version": 1 },
            })
            .to_string()
            .as_bytes(),
        );
        assert_eq!(status.status, Status::Succeeded);
        sessions.close(other.id());
        let result = h.send(h.request("daemon.shutdown", json!({})));
        assert_eq!(result.status, Status::Succeeded, "{result:#?}");
        assert!(h.dispatcher.state().shutdown().is_requested());
        assert!(sessions.is_stopping());
    }

    #[test]
    fn a_refused_shutdown_with_a_key_can_be_retried_once_alone() {
        let h = harness();
        let sessions = h.dispatcher.state().sessions();
        let other = sessions
            .open(
                Arc::clone(h.session.project()),
                AccessLevel::ReadOnly,
                vec![],
                client(),
            )
            .unwrap();
        let request = h.request("daemon.shutdown", json!({ "idempotency_key": "stop-1" }));
        let refused = h.send(request.clone());
        assert_eq!(only_error(&refused).code, ErrorCode::PermissionDenied);
        sessions.close(other.id());
        let retried = h.send(request);
        assert_eq!(retried.status, Status::Succeeded, "{retried:#?}");
    }

    /// A control connection on the harness's dispatcher, and requests from it.
    fn control_request(control: &ControlConnection, name: &str, extra: Value) -> Value {
        let mut request = json!({
            "envelope_version": 1,
            "project": "daemon",
            "session": control.id(),
            "operation": { "name": name, "version": 1 },
        });
        if let (Value::Object(fields), Value::Object(extra)) = (&mut request, extra) {
            fields.extend(extra);
        }
        request
    }

    fn send_control(h: &Harness, control: &ControlConnection, request: Value) -> OperationResult {
        let result = h
            .dispatcher
            .handle_control(control, request.to_string().as_bytes());
        result.validate().expect("a valid result");
        result
    }

    #[test]
    fn a_control_connection_runs_daemon_operations_and_stops_with_sessions_open() {
        let h = harness();
        let control = ControlConnection::new(client());
        let status = send_control(
            &h,
            &control,
            control_request(&control, "daemon.status", json!({})),
        );
        assert_eq!(status.status, Status::Succeeded, "{status:#?}");
        assert_eq!(
            status.output.unwrap()["sessions"],
            1,
            "a control connection isn't counted"
        );

        let dry = send_control(
            &h,
            &control,
            control_request(&control, "daemon.shutdown", json!({ "dry_run": true })),
        );
        assert_eq!(dry.output, Some(json!({ "stopping": false })));
        assert!(!h.dispatcher.state().shutdown().is_requested());

        // The harness's session is open; a control connection may stop the daemon anyway.
        let stop = send_control(
            &h,
            &control,
            control_request(&control, "daemon.shutdown", json!({})),
        );
        assert_eq!(stop.status, Status::Succeeded, "{stop:#?}");
        assert_eq!(stop.output, Some(json!({ "stopping": true })));
        assert!(h.dispatcher.state().shutdown().is_requested());
        assert!(h.dispatcher.state().sessions().is_stopping());
    }

    #[test]
    fn a_control_connection_is_denied_everything_but_daemon_operations() {
        let h = harness();
        let control = ControlConnection::new(client());
        for name in ["project.info", "test.write"] {
            let result = send_control(
                &h,
                &control,
                control_request(
                    &control,
                    name,
                    json!({ "input": { "path": "src/main.luau" } }),
                ),
            );
            let err = only_error(&result);
            assert_eq!(err.code, ErrorCode::PermissionDenied, "{name}");
            assert!(err.message.contains("daemon.*"), "{err:?}");
        }
        assert_eq!(h.writes(), 0);

        // The request must name project `daemon` and this connection.
        let wrong_project = send_control(
            &h,
            &control,
            control_request(
                &control,
                "daemon.status",
                json!({ "project": h.session.project_id() }),
            ),
        );
        assert_eq!(only_error(&wrong_project).code, ErrorCode::PermissionDenied);
        let wrong_session = send_control(
            &h,
            &control,
            control_request(
                &control,
                "daemon.status",
                json!({ "session": h.session.id() }),
            ),
        );
        assert_eq!(only_error(&wrong_session).code, ErrorCode::PermissionDenied);
        // A session's request can't pose as the control connection either.
        let posing = h.send(control_request(&control, "daemon.shutdown", json!({})));
        assert_eq!(only_error(&posing).code, ErrorCode::PermissionDenied);

        // No scope and no idempotency key: a control connection has no project.
        let scoped = send_control(
            &h,
            &control,
            control_request(
                &control,
                "daemon.status",
                json!({ "scope": [{ "kind": "file", "id": "src" }] }),
            ),
        );
        assert_eq!(only_error(&scoped).code, ErrorCode::PermissionDenied);
        let keyed = send_control(
            &h,
            &control,
            control_request(
                &control,
                "daemon.shutdown",
                json!({ "idempotency_key": "k" }),
            ),
        );
        assert_eq!(only_error(&keyed).code, ErrorCode::InvalidRequest);
        assert!(!h.dispatcher.state().shutdown().is_requested());
    }

    #[test]
    fn a_request_for_another_session_is_permission_denied() {
        let h = harness();
        let result = h.send(h.request("project.info", json!({ "session": "someone-else" })));
        assert_eq!(only_error(&result).code, ErrorCode::PermissionDenied);
    }

    #[test]
    fn finalize_keeps_a_valid_result_unchanged() {
        let result = failure(
            unreadable_operation(),
            false,
            error(ErrorCode::InvalidRequest, "x"),
        );
        assert_eq!(finalize(result.clone()), result);
    }

    // Decision 0010 rule 1: a stale_revision error without a conflict report can't leave the
    // daemon unnoticed in a debug build or a test.
    #[test]
    fn conflict_report_a_stale_revision_without_one_is_caught_by_finalize() {
        let bare = failure(
            unreadable_operation(),
            false,
            error(ErrorCode::StaleRevision, "x"),
        );
        let caught = finalize(bare);
        assert_eq!(caught.status, Status::Failed);
        let internal = caught.errors.last().unwrap();
        assert_eq!(internal.code, ErrorCode::Internal);
        assert_eq!(
            internal.details.as_ref().unwrap()["violations"],
            json!([CONFLICT_REPORT_MISSING])
        );

        let resource = ResourceRef {
            kind: ResourceKind::parse("file").unwrap(),
            id: ResourceId::parse("a.luau").unwrap(),
        };
        let reported = failure(
            unreadable_operation(),
            false,
            betterstudio_protocol::ConflictReport::script(
                betterstudio_protocol::ConflictReason::FileChanged,
                resource,
                "a.luau",
                None,
                None,
            )
            .into_error("x"),
        );
        assert_eq!(finalize(reported.clone()), reported);
    }

    // Decision 0012 rules 4 to 7: the record behind every change.

    #[test]
    fn every_applied_or_unknown_change_leaves_one_record() {
        let h = harness();
        let result = h.scripted(json!({
            "changes": [
                { "path": "src/a.luau", "state": "written" },
                { "path": "src/b.luau", "state": "synced" },
                { "path": "src/c.luau", "state": "unknown" },
                { "path": "src/d.luau", "state": "planned" }
            ],
            "drafts": [{ "change": "src/b.luau", "kind": "readback", "result": "pass" }]
        }));
        assert_eq!(result.status, Status::PartiallyApplied, "{result:#?}");
        let ids = ids_of(&result);
        assert_eq!(ids.iter().map(Vec::len).collect::<Vec<_>>(), [1, 1, 1, 0]);
        let listed: Vec<EvidenceId> = ids.iter().flatten().cloned().collect();
        assert_eq!(result.evidence_ids, listed, "in change order");

        let records = h.records();
        assert_eq!(records.len(), 3);
        for (stored, change) in records.iter().zip(&result.changes) {
            let record = &stored.record;
            assert_eq!(record.validate(), Ok(()));
            assert_eq!(
                record.change.as_ref(),
                Some(change),
                "the change as reported"
            );
            assert_eq!(change.evidence_ids, std::slice::from_ref(&record.id));
            assert!(record.id.as_str().starts_with("ev-"), "{}", record.id);
            assert_eq!(record.id.as_str().len(), 35, "ev- and 32 hex digits");
            assert_eq!(record.operation, result.operation);
            assert_eq!(
                record.environment.daemon_run,
                h.dispatcher.state().daemon_run()
            );
            assert!(stored.stale.is_none());
        }
        // No draft: one `readback` check, `not_run`, or `inconclusive` for an unknown change.
        let a = &records[0].record;
        assert_eq!(a.kind, EvidenceKind::Readback);
        assert_eq!(a.result, EvidenceResult::NotRun);
        assert_eq!(a.checks.len(), 1);
        assert_eq!(a.checks[0].name, "readback");
        assert_eq!(a.checks[0].note.as_deref(), Some(NO_READBACK));
        assert_eq!(a.tested[0].resource, file_ref("src/a.luau"));
        assert_eq!(records[1].record.result, EvidenceResult::Pass, "its draft");
        let c = &records[2].record;
        assert_eq!(c.result, EvidenceResult::Inconclusive);
        assert_eq!(c.checks[0].note.as_deref(), Some(NO_READBACK));

        // A real operation without drafts, too.
        let written = h.send(h.request(
            "test.write",
            json!({ "input": { "path": "src/main.luau" } }),
        ));
        assert_eq!(written.evidence_ids.len(), 1);
        assert_eq!(h.records().len(), 4);
    }

    #[test]
    fn a_dry_run_a_refusal_and_a_conflict_leave_none() {
        let h = harness();
        let dry = h.send(h.request(
            "test.write",
            json!({ "input": { "path": "src/main.luau" }, "dry_run": true }),
        ));
        assert_eq!(dry.status, Status::Succeeded);
        assert!(dry.evidence_ids.is_empty());
        // Refused before the handler runs.
        let unapproved = h.send(h.request("test.upload", json!({})));
        assert_eq!(only_error(&unapproved).code, ErrorCode::ApprovalRequired);
        assert!(
            fs_absent(&h.evidence_file()),
            "a dry run and a refusal before the handler don't create evidence.db"
        );
        // Refused by the handler, which runs after its running note is saved (decision 0012 rule
        // 12): the note goes, and nothing is recorded.
        let refused = h.send(h.request(
            "test.write",
            json!({
                "input": { "path": "other.luau" },
                "scope": [{ "kind": "file", "id": "src" }]
            }),
        ));
        assert_eq!(only_error(&refused).code, ErrorCode::PermissionDenied);
        assert!(refused.evidence_ids.is_empty());
        assert!(notes(&h).is_empty());
        let conflict = h.scripted(json!({
            "changes": [{ "path": "src/main.luau", "state": "planned" }],
            "conflict": true
        }));
        assert_eq!(only_error(&conflict).code, ErrorCode::StaleRevision);
        assert!(conflict.evidence_ids.is_empty());
        assert!(h.records().is_empty(), "evidence.list is empty");
        assert_eq!(h.writes(), 0);
    }

    fn fs_absent(path: &std::path::Path) -> bool {
        std::fs::symlink_metadata(path).is_err()
    }

    /// The refusal of a `verified` change without its own passing record: `internal`, naming
    /// only `verified_without_evidence`; the change is now `unknown` and keeps its ID, which
    /// names an `inconclusive` record.
    fn assert_verified_refused(h: &Harness, result: &OperationResult) {
        let err = only_error(result);
        assert_eq!(err.code, ErrorCode::Internal);
        assert_eq!(
            err.details,
            Some(json!({ "violations": [VERIFIED_WITHOUT_EVIDENCE] }))
        );
        assert_eq!(VERIFIED_WITHOUT_EVIDENCE, "verified_without_evidence");
        assert!(
            result
                .changes
                .iter()
                .all(|c| c.state == ChangeState::Unknown)
        );
        for change in &result.changes {
            assert_eq!(change.evidence_ids.len(), 1, "{change:?}");
            let record = h.record(&change.evidence_ids[0]).record;
            assert_eq!(record.result, EvidenceResult::Inconclusive);
            assert_eq!(record.checks.len(), 1, "the drafts are dropped");
            assert_eq!(record.checks[0].note.as_deref(), Some(NO_READBACK));
            assert_eq!(record.change.as_ref(), Some(change));
        }
        assert_eq!(h.records().len(), result.changes.len());
    }

    #[test]
    fn verified_without_a_passing_record_is_refused() {
        let h = harness();
        let none = h.scripted(json!({
            "changes": [{ "path": "src/a.luau", "state": "verified" }],
            "readback": true
        }));
        assert_verified_refused(&h, &none);

        let h = harness();
        let failing = h.scripted(json!({
            "changes": [{ "path": "src/a.luau", "state": "verified" }],
            "drafts": [{ "change": "src/a.luau", "kind": "readback", "result": "fail" }],
            "readback": true
        }));
        assert_verified_refused(&h, &failing);
    }

    #[test]
    fn verified_backed_by_another_changes_record_is_refused() {
        let h = harness();
        let result = h.scripted(json!({
            "changes": [
                { "path": "src/a.luau", "state": "verified" },
                { "path": "src/b.luau", "state": "synced" }
            ],
            "drafts": [{ "change": "src/b.luau", "kind": "readback", "result": "pass" }],
            "readback": true
        }));
        assert_verified_refused(&h, &result);
    }

    #[test]
    fn a_passing_test_record_backs_verified() {
        let h = harness();
        let result = h.scripted(json!({
            "changes": [{ "path": "src/a.luau", "state": "verified" }],
            "drafts": [{ "change": "src/a.luau", "kind": "test", "result": "pass" }]
        }));
        assert_eq!(result.status, Status::Succeeded, "{result:#?}");
        assert_eq!(result.acknowledgement, Acknowledgement::Destination);
        assert_eq!(result.changes[0].state, ChangeState::Verified);
        assert_eq!(result.evidence_ids.len(), 1);
        assert_eq!(result.changes[0].evidence_ids, result.evidence_ids);
        let record = h.record(&result.evidence_ids[0]).record;
        assert_eq!(record.kind, EvidenceKind::Test);
        assert_eq!(record.result, EvidenceResult::Pass);
        assert_eq!(
            record.change.as_ref().map(|c| c.state),
            Some(ChangeState::Verified)
        );
    }

    #[test]
    fn an_unsaved_record_means_synced_and_a_warning() {
        let h = harness();
        std::fs::create_dir(h.evidence_file()).unwrap();
        let result = h.scripted(json!({
            "changes": [{ "path": "src/a.luau", "state": "verified" }],
            "drafts": [{ "change": "src/a.luau", "kind": "readback", "result": "pass" }],
            "readback": true
        }));
        assert_eq!(result.status, Status::Succeeded, "{result:#?}");
        assert_eq!(result.changes[0].state, ChangeState::Synced);
        assert_eq!(
            result.output.as_ref().unwrap()["states"],
            json!(["synced"]),
            "the output says the same"
        );
        assert_eq!(result.acknowledgement, Acknowledgement::Readback, "kept");
        assert!(result.evidence_ids.is_empty());
        assert!(result.changes[0].evidence_ids.is_empty());
        assert_eq!(result.warnings.len(), 1, "{:?}", result.warnings);
        let message = &result.warnings[0].message;
        assert!(
            message.starts_with("The evidence for this change couldn't be saved (")
                && message.ends_with(
                    "), so nothing here is reported as verified. The change itself was made."
                ),
            "{message}"
        );
        assert!(message.contains(".betterstudio/evidence.db"), "{message}");
        let folder = h.session.project().folder().to_string_lossy().into_owned();
        assert!(!message.contains(&folder), "{message}");
        // The folder was left alone.
        assert!(
            std::fs::read_dir(h.evidence_file())
                .unwrap()
                .next()
                .is_none()
        );
    }

    #[test]
    fn a_replayed_key_returns_the_same_evidence() {
        let h = harness();
        let request = h.request(
            "test.write",
            json!({ "input": { "path": "src/main.luau" }, "idempotency_key": "k1" }),
        );
        let first = h.send(request.clone());
        assert_eq!(first.evidence_ids.len(), 1);
        assert_eq!(h.records().len(), 1);
        let second = h.send(request);
        assert_eq!(second.evidence_ids, first.evidence_ids);
        assert_eq!(second, first);
        assert_eq!(h.records().len(), 1, "nothing more saved");
    }

    #[test]
    fn a_then_b_then_a_leaves_the_first_a_stale() {
        let h = harness();
        let put = |revision: &str| {
            let result = h.scripted(json!({
                "changes": [{ "path": "src/main.luau", "state": "synced" }],
                "drafts": [{
                    "change": "src/main.luau", "kind": "readback", "result": "pass",
                    "revision": revision
                }]
            }));
            assert_eq!(result.status, Status::Succeeded, "{result:#?}");
            result.evidence_ids[0].clone()
        };
        let first_a = put("file:sha256:aaaa");
        let b = put("file:sha256:bbbb");
        let second_a = put("file:sha256:aaaa");
        let stale = |id: &EvidenceId| h.record(id).stale.map(|mark| mark.reason);
        assert_eq!(stale(&first_a), Some(StaleReason::ChangedByOperation));
        assert_eq!(stale(&b), Some(StaleReason::ChangedByOperation));
        assert_eq!(stale(&second_a), None, "only the newest is unmarked");
        let mark = h.record(&first_a).stale.unwrap();
        assert_eq!(mark.operation.unwrap().name.as_str(), "test.scripted");
    }

    #[cfg(any(windows, target_os = "macos"))]
    #[test]
    fn the_same_file_in_other_case_is_the_same_file() {
        let h = harness();
        let first = h.send(h.request("test.write", json!({ "input": { "path": "src/A.luau" } })));
        let second = h.send(h.request("test.write", json!({ "input": { "path": "src/a.luau" } })));
        assert_eq!(first.status, Status::Succeeded, "{first:#?}");
        assert_eq!(second.status, Status::Succeeded, "{second:#?}");
        let mark = h.record(&first.evidence_ids[0]).stale;
        assert_eq!(
            mark.map(|m| m.reason),
            Some(StaleReason::ChangedByOperation),
            "src/A.luau written again as src/a.luau"
        );
        assert!(h.record(&second.evidence_ids[0]).stale.is_none());
    }

    #[test]
    fn a_long_check_value_is_stored_as_its_digest() {
        // Decision 0012 rule 2: over 1 KiB of JSON, 1.11's {sha256, bytes}; at most, as it is.
        let h = harness();
        let long = "x".repeat(2000);
        let short = "y".repeat(100);
        let result = h.scripted(json!({
            "changes": [
                { "path": "src/a.luau", "state": "synced" },
                { "path": "src/b.luau", "state": "synced" }
            ],
            "drafts": [
                { "change": "src/a.luau", "kind": "readback", "result": "pass", "measured": long },
                { "change": "src/b.luau", "kind": "readback", "result": "pass", "measured": short }
            ]
        }));
        let measured = |i: usize| {
            let record: EvidenceRecord = h.record(&result.evidence_ids[i]).record;
            record.checks[0].measured.clone().unwrap()
        };
        let digest = measured(0);
        assert_eq!(digest["bytes"], json!(2002), "{digest}");
        assert_eq!(digest["sha256"].as_str().unwrap().len(), 64, "{digest}");
        assert!(!digest.to_string().contains("xxxx"));
        assert_eq!(measured(1), json!(short));
    }

    // Review fixes for Tasks 4 and 5.

    #[test]
    fn a_certain_change_marks_before_an_unknown_one() {
        // The store keeps a record's first mark, so a change that certainly landed must mark
        // `changed_by_operation` even when an `unknown` change on the same thing comes first.
        let h = harness();
        let older = h.scripted(json!({
            "changes": [{ "path": "src/main.luau", "state": "synced" }],
            "drafts": [{ "change": "src/main.luau", "kind": "readback", "result": "pass" }]
        }));
        let result = h.scripted(json!({
            "changes": [
                { "path": "src/main.luau", "state": "unknown" },
                { "path": "src/main.luau", "state": "synced" }
            ]
        }));
        assert_eq!(result.status, Status::PartiallyApplied, "{result:#?}");
        let mark = h.record(&older.evidence_ids[0]).stale.unwrap();
        assert_eq!(mark.reason, StaleReason::ChangedByOperation);
    }

    #[test]
    fn a_replaced_result_that_cant_be_saved_leaves_no_ids() {
        let h = harness();
        std::fs::create_dir(h.evidence_file()).unwrap();
        let result = h.scripted(json!({
            "changes": [{ "path": "src/a.luau", "state": "verified" }],
            "readback": true
        }));
        let internal = result
            .errors
            .iter()
            .find(|e| e.code == ErrorCode::Internal)
            .expect("the internal error");
        assert_eq!(
            internal.details,
            Some(json!({ "violations": [VERIFIED_WITHOUT_EVIDENCE] }))
        );
        assert_eq!(result.changes[0].state, ChangeState::Unknown);
        assert!(result.evidence_ids.is_empty(), "{result:#?}");
        assert!(result.changes[0].evidence_ids.is_empty(), "{result:#?}");
        assert_eq!(result.warnings.len(), 1, "{:?}", result.warnings);
        let message = &result.warnings[0].message;
        assert!(
            message.starts_with("The evidence for this change couldn't be saved (")
                && message.ends_with("), so nothing here is reported as verified."),
            "nothing was applied, so it doesn't say the change was made: {message}"
        );
    }

    /// What a stopping daemon says of `request` if the disk is too slow for its own answer: the
    /// last thing on offer. With its own answer.
    fn with_early(h: &Harness, request: Value) -> (OperationResult, OperationResult) {
        let early = EarlyAnswer::default();
        let bytes = request.to_string();
        let (stop, gate) = (Stop::default(), ChangeGate::default());
        let own = (h.dispatcher).handle_tool(&h.session, bytes.as_bytes(), &stop, &gate, &early);
        (taken(&early), own)
    }

    /// What is on offer, waiting for it if nothing is yet.
    fn taken(early: &EarlyAnswer) -> OperationResult {
        let started = Instant::now();
        loop {
            if let Some(result) = early.take() {
                assert_eq!(result.validate(), Ok(()), "{result:#?}");
                return result;
            }
            assert!(started.elapsed() < Duration::from_secs(20), "no offer came");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// Decision 0006 rule 5: a stopping daemon tells what a change did even if its evidence can't
    /// be saved in time, as decision 0012 rule 7 has it: nothing is `verified` without a record.
    #[test]
    fn an_early_answer_says_what_was_done_without_its_evidence() {
        let h = harness();
        let input = json!({
            "changes": [{ "path": "src/a.luau", "state": "verified" }],
            "drafts": [{ "change": "src/a.luau", "kind": "readback", "result": "pass" }],
            "readback": true
        });
        let (early, own) = with_early(&h, h.request("test.scripted", json!({ "input": input })));
        assert_eq!(own.evidence_ids.len(), 1, "{own:#?}");
        assert_eq!(early.status, Status::Succeeded, "{early:#?}");
        assert_eq!(early.changes[0].state, ChangeState::Synced);
        assert!(early.changes[0].evidence_ids.is_empty(), "{early:#?}");
        assert!(early.evidence_ids.is_empty(), "{early:#?}");
        let states = |result: &OperationResult| result.output.clone().unwrap()["states"].clone();
        assert_eq!(states(&early), json!(["synced"]));
        assert_eq!(states(&own), json!(["verified"]));
        assert_eq!(early.warnings.len(), 1, "{early:#?}");
        let message = &early.warnings[0].message;
        assert!(
            message.starts_with("The evidence for this change couldn't be saved (not in the time")
                && message.ends_with("The change itself was made."),
            "{message}"
        );

        // A handler that failed changed nothing, and that is all there is to say.
        let refused = json!({ "input": { "path": "../outside.luau" } });
        let (early, own) = with_early(&h, h.request("test.hold", refused));
        assert_eq!(own.status, Status::Failed, "{own:#?}");
        assert_eq!(early, own);
    }

    /// Once the client was told that nothing was changed, nothing is.
    #[test]
    fn a_change_refused_before_it_started_never_starts() {
        let h = harness();
        h.scripted(json!({ "changes": [{ "path": "src/b.luau", "state": "synced" }] }));
        let holder = lock_store(&h);
        let early = EarlyAnswer::default();
        let request = h.request("test.write", json!({ "input": { "path": "src/a.luau" } }));
        let (stop, gate) = (Stop::default(), ChangeGate::default());
        let (told, own) = std::thread::scope(|scope| {
            let told = scope.spawn(|| {
                let told = taken(&early);
                // Until now the running note waited for the store.
                drop(holder);
                told
            });
            let bytes = request.to_string();
            let own =
                (h.dispatcher).handle_tool(&h.session, bytes.as_bytes(), &stop, &gate, &early);
            (told.join().unwrap(), own)
        });
        assert_eq!(h.writes(), 0, "it never started");
        assert_eq!(told, own);
        assert_eq!(told.status, Status::Failed);
        assert!(told.changes.is_empty(), "{told:#?}");
        let error = &told.errors[0];
        assert_eq!(error.code, ErrorCode::CapabilityUnavailable);
        assert!(error.retriable);
        assert_eq!(error.details, Some(json!({ "reason": "daemon_stopping" })));
        assert!(error.message.contains("changed nothing"), "{error:?}");
        assert!(notes(&h).is_empty(), "its running note went");
    }

    #[test]
    fn a_busy_store_means_synced_and_a_warning_within_its_wait() {
        let h = harness();
        // The file exists; another connection then holds its write lock.
        h.scripted(json!({ "changes": [{ "path": "src/b.luau", "state": "synced" }] }));
        let holder = rusqlite::Connection::open(h.evidence_file()).unwrap();
        holder.execute_batch("BEGIN EXCLUSIVE").unwrap();
        let started = Instant::now();
        let result = h.scripted(json!({
            "changes": [{ "path": "src/a.luau", "state": "verified" }],
            "drafts": [{ "change": "src/a.luau", "kind": "readback", "result": "pass" }],
            "readback": true
        }));
        let took = started.elapsed();
        holder.execute_batch("ROLLBACK").unwrap();
        drop(holder);
        assert_eq!(result.status, Status::Succeeded, "{result:#?}");
        assert_eq!(result.changes[0].state, ChangeState::Synced);
        assert_eq!(result.output.as_ref().unwrap()["states"], json!(["synced"]));
        assert!(result.evidence_ids.is_empty());
        assert_eq!(result.warnings.len(), 1, "{:?}", result.warnings);
        let message = &result.warnings[0].message;
        assert!(message.contains("busy"), "{message}");
        assert!(
            message.ends_with("The change itself was made."),
            "{message}"
        );
        // Three uses of the store, each waiting 2 s for its lock: other runs' notes and the
        // change's own running note before the handler (decision 0012 rule 12), neither of which
        // stops the change, and the records after it. The front doors add 10 s.
        assert!(
            took < Duration::from_secs(7),
            "the store waits 2 s for its lock, three times; the answer took {took:?}"
        );
        assert_eq!(h.records().len(), 1, "only the first change's record");
    }

    #[cfg(debug_assertions)]
    #[test]
    fn a_panic_while_attaching_evidence_is_internal_and_keeps_its_key() {
        // A draft no change uses is a handler's bug, caught by a debug assertion in `attach`.
        let h = harness();
        let request = h.request(
            "test.scripted",
            json!({
                "input": {
                    "changes": [{ "path": "src/a.luau", "state": "synced" }],
                    "drafts": [{ "change": "src/other.luau", "kind": "readback", "result": "pass" }]
                },
                "idempotency_key": "k1"
            }),
        );
        let first = h.send(request.clone());
        let err = only_error(&first);
        assert_eq!(err.code, ErrorCode::Internal);
        assert!(!err.retriable);
        let second = h.send(request);
        assert_eq!(second, first, "the key was finished, not left running");
        // Its running note became one record at once, of a change of the project: the input
        // names no path.
        assert_eq!(first.evidence_ids.len(), 1, "{first:#?}");
        let records = h.records();
        assert_eq!(records.len(), 1);
        let project = ResourceRef {
            kind: ResourceKind::parse("project").unwrap(),
            id: ResourceId::parse(h.session.project_id().as_str()).unwrap(),
        };
        assert_cut_off(&records[0].record, "test.scripted", &bare_tested(project));
        assert_eq!(records[0].record.id, first.evidence_ids[0]);
        assert!(notes(&h).is_empty());
    }

    // Decision 0012 rule 12: changes cut off by a crash.

    /// When [`leave_note`]'s change started.
    const STARTED: &str = "2026-12-20T09:00:00.000Z";

    /// Checks a cut-off record's note, and returns the time the change started that it names, if
    /// it names one: the running note is deleted, so nothing else keeps it.
    fn started_in(record: &EvidenceRecord) -> Option<String> {
        let note = record.checks[0].note.clone().expect("a note");
        let rest = note
            .strip_prefix("no outcome was saved for this change")
            .and_then(|rest| rest.strip_suffix(": the daemon stopped, or couldn't save it"))
            .unwrap_or_else(|| panic!("{note}"));
        (!rest.is_empty()).then(|| {
            rest.strip_prefix(", started ")
                .unwrap_or_else(|| panic!("{note}"))
                .to_string()
        })
    }

    /// Every running note in the project's store, whichever run saved it.
    fn notes(h: &Harness) -> Vec<(i64, RunningNote)> {
        h.store().cut_off("no-run-is-named-this").unwrap().notes
    }

    /// A note an earlier daemon run left for a `test.write` of `path` it never finished.
    fn leave_note(h: &Harness, path: &str) -> i64 {
        let note = RunningNote {
            operation: Operation {
                name: OperationName::parse("test.write").unwrap(),
                version: OperationVersion::new(1).unwrap(),
            },
            started_at: STARTED.to_string(),
            path: Some(path.to_string()),
            studio_id: None,
        };
        h.store().begin("an-earlier-run", &note).unwrap()
    }

    /// `resource` as a tested item with nothing else known: a file also names its path.
    fn bare_tested(resource: ResourceRef) -> Tested {
        let path = (resource.kind.as_str() == "file").then(|| resource.id.as_str().to_string());
        Tested {
            resource,
            revision: None,
            studio_id: None,
            path,
        }
    }

    /// Checks `record` is a change of `operation` whose outcome was never saved, naming `tested`.
    fn assert_cut_off(record: &EvidenceRecord, operation: &str, tested: &Tested) {
        assert_eq!(record.validate(), Ok(()));
        assert_eq!(record.kind, EvidenceKind::Readback);
        assert_eq!(record.result, EvidenceResult::Inconclusive);
        assert_eq!(record.operation.name.as_str(), operation);
        let change = record.change.as_ref().expect("the change");
        assert_eq!(change.state, ChangeState::Unknown);
        assert_eq!(change.resource, tested.resource);
        assert_eq!(change.evidence_ids, std::slice::from_ref(&record.id));
        assert_eq!(record.tested, std::slice::from_ref(tested));
        assert_eq!(
            record.checks,
            [EvidenceCheck {
                name: "readback".to_string(),
                result: EvidenceResult::Inconclusive,
                expected: None,
                measured: None,
                note: record.checks[0].note.clone(),
            }]
        );
        let started = started_in(record).expect("when it started");
        assert!(has_rfc3339_shape(&started), "{started}");
        assert!(started <= record.recorded_at, "{started}");
    }

    #[test]
    fn a_cut_off_record_says_when_the_change_started() {
        let h = harness();
        leave_note(&h, "src/a.luau");
        // A note whose time isn't one, as only something else writes: its text is left out.
        plant_note(
            &h,
            &json!({
                "operation": { "name": "test.write", "version": 1 },
                "started_at": "at noon\u{1b}[2K",
                "path": "src/b.luau"
            })
            .to_string(),
        );
        // An operation stops converting after 2 s, which a slow machine can need for one note.
        let (state, project) = (h.dispatcher.state(), h.session.project());
        let settled = crate::evidence::settle_within(state, project, Duration::MAX);
        assert_eq!(settled, Ok(()));
        let records = h.records();
        assert_eq!(records.len(), 2);
        assert_eq!(started_in(&records[0].record).as_deref(), Some(STARTED));
        assert_eq!(started_in(&records[1].record), None);
    }

    #[test]
    fn a_running_change_has_a_note_until_it_ends() {
        let h = harness();
        // Everything is looked at while the handler waits, and checked once it is released, so a
        // failed check can't leave it waiting.
        let (during, listed, still, finished) = std::thread::scope(|scope| {
            let running = scope.spawn(|| h.send(h.request("test.block", json!({}))));
            h.gate.wait_entered(1);
            let during = h.store().cut_off("no-run-is-named-this");
            // This run's own note is never taken for a change cut off by a crash.
            let listed = h.send(h.request("evidence.list", json!({})));
            let still = h.store().cut_off("no-run-is-named-this");
            h.gate.release();
            (during, listed, still, running.join().unwrap())
        });
        let during = during.unwrap().notes;
        assert_eq!(during.len(), 1, "{during:?}");
        let note = &during[0].1;
        assert_eq!(note.operation.name.as_str(), "test.block");
        assert_eq!(
            (note.path.as_deref(), note.studio_id.as_deref()),
            (None, None)
        );
        assert_eq!(listed.output.unwrap()["total"], 0, "no record made of it");
        assert_eq!(still.unwrap().notes.len(), 1);
        assert_eq!(finished.status, Status::Succeeded);
        assert!(notes(&h).is_empty(), "nothing changed, so it was deleted");
    }

    #[test]
    fn a_finished_change_leaves_no_note() {
        let h = harness();
        // Applied: the note is deleted with its record.
        let written = h.send(h.request(
            "test.write",
            json!({ "input": { "path": "src/main.luau" } }),
        ));
        assert_eq!(written.status, Status::Succeeded, "{written:#?}");
        assert!(notes(&h).is_empty());
        // Nothing applied: a conflict, and a handler's error.
        let conflict = h.scripted(json!({
            "changes": [{ "path": "src/main.luau", "state": "planned" }],
            "conflict": true
        }));
        assert_eq!(only_error(&conflict).code, ErrorCode::StaleRevision);
        let failed = h.send(h.request("test.flaky", json!({ "input": { "mode": "clean" } })));
        assert_eq!(only_error(&failed).code, ErrorCode::Timeout);
        assert!(notes(&h).is_empty());
        assert_eq!(h.records().len(), 1, "only the write's record");
    }

    #[test]
    fn a_dry_run_saves_no_note_and_no_file() {
        let h = harness();
        let dry = h.send(h.request(
            "test.write",
            json!({ "input": { "path": "src/main.luau" }, "dry_run": true }),
        ));
        assert_eq!(dry.status, Status::Succeeded);
        assert!(fs_absent(&h.evidence_file()));
    }

    #[test]
    fn a_panic_leaves_one_inconclusive_record_at_once() {
        let h = harness();
        // Spelled another way: the record names it as records name files, relative to the
        // project folder.
        let result = h.send(h.request(
            "test.panic",
            json!({ "input": { "path": "./src/sub/../a.luau" } }),
        ));
        assert_eq!(only_error(&result).code, ErrorCode::Internal);
        assert_eq!(result.evidence_ids.len(), 1, "{result:#?}");
        let records = h.records();
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].record.id, result.evidence_ids[0]);
        assert_cut_off(
            &records[0].record,
            "test.panic",
            &bare_tested(file_ref("src/a.luau")),
        );
        assert!(notes(&h).is_empty());
        // A later use has no note left to turn into another record.
        h.send(h.request("evidence.list", json!({})));
        assert_eq!(h.records().len(), 1);
    }

    #[test]
    fn an_operation_that_never_reports_a_change_leaves_no_note_and_no_record() {
        let h = harness();
        leave_note(&h, "src/a.luau");
        let result = h.send(h.request("test.panic_unchanged", json!({})));
        assert_eq!(only_error(&result).code, ErrorCode::Internal);
        assert!(result.evidence_ids.is_empty(), "{result:#?}");
        assert!(h.records().is_empty());
        assert_eq!(notes(&h).len(), 1, "only the other run's, left as it was");
    }

    #[test]
    fn a_note_left_by_another_run_becomes_exactly_one_record() {
        let h = harness();
        // Evidence from before: this run's record of src/a.luau.
        let older = h.send(h.request("test.write", json!({ "input": { "path": "src/a.luau" } })));
        assert_eq!(older.evidence_ids.len(), 1);
        leave_note(&h, "src/a.luau");

        // evidence.list turns it into a record before it lists, and a second list makes no other.
        for _ in 0..2 {
            let listed = h.send(h.request("evidence.list", json!({})));
            assert_eq!(listed.status, Status::Succeeded, "{listed:#?}");
            assert!(listed.warnings.is_empty(), "{listed:#?}");
            assert_eq!(listed.output.unwrap()["total"], 2);
        }
        let records = h.records();
        assert_eq!(records.len(), 2);
        let made = &records[1].record;
        assert_cut_off(made, "test.write", &bare_tested(file_ref("src/a.luau")));
        assert_eq!(
            made.environment.daemon_run,
            h.dispatcher.state().daemon_run(),
            "made by this run"
        );
        assert!(records[1].stale.is_none());
        // It marks the older evidence of what it names.
        let mark = h.record(&older.evidence_ids[0]).stale.unwrap();
        assert_eq!(mark.reason, StaleReason::MayHaveChanged);
        assert_eq!(mark.operation.unwrap().name.as_str(), "test.write");
        assert!(notes(&h).is_empty());
    }

    #[test]
    fn a_cut_off_record_made_during_a_change_isnt_listed_on_its_result() {
        let h = harness();
        leave_note(&h, "src/a.luau");
        let written = h.send(h.request("test.write", json!({ "input": { "path": "src/b.luau" } })));
        assert_eq!(written.status, Status::Succeeded, "{written:#?}");
        assert_eq!(written.evidence_ids.len(), 1, "its own record only");
        let records = h.records();
        assert_eq!(records.len(), 2, "the change's, and the cut-off one");
        let cut_off = records
            .iter()
            .find(|stored| stored.record.id != written.evidence_ids[0])
            .unwrap();
        assert_cut_off(
            &cut_off.record,
            "test.write",
            &bare_tested(file_ref("src/a.luau")),
        );
        assert!(notes(&h).is_empty());
    }

    #[test]
    fn uses_at_the_same_time_make_one_record_of_a_note() {
        let h = harness();
        for path in ["src/a.luau", "src/b.luau", "src/c.luau"] {
            leave_note(&h, path);
        }
        std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| list_all(&h));
            }
        });
        let made: Vec<String> = h
            .records()
            .iter()
            .map(|stored| stored.record.tested[0].resource.id.as_str().to_string())
            .collect();
        assert_eq!(made, ["src/a.luau", "src/b.luau", "src/c.luau"]);
    }

    #[test]
    fn a_note_whose_records_cant_be_saved_stays_for_the_next_run() {
        let h = harness();
        let result = h.send(h.request("test.hold", json!({ "input": { "path": "src/a.luau" } })));
        let holder = h.hold.lock().unwrap().take().expect("the store's lock");
        holder.execute_batch("ROLLBACK").unwrap();
        drop(holder);
        // Decision 0012 rule 7: the change stands, without evidence.
        assert_eq!(result.status, Status::Succeeded, "{result:#?}");
        assert!(result.evidence_ids.is_empty(), "{result:#?}");
        assert_eq!(result.warnings.len(), 1, "{:?}", result.warnings);
        let left = notes(&h);
        assert_eq!(left.len(), 1, "its note stays: {left:?}");
        assert_eq!(left[0].1.path.as_deref(), Some("src/a.luau"));
        // In this run it isn't taken for a change cut off by a crash.
        let listed = h.send(h.request("evidence.list", json!({})));
        assert_eq!(listed.output.unwrap()["total"], 0);

        // After a restart, it is.
        let sessions = Arc::new(SessionTable::new());
        let session = sessions
            .open(
                Arc::clone(h.session.project()),
                AccessLevel::ReadWrite,
                vec![],
                client(),
            )
            .unwrap();
        let next = Dispatcher::new(Registry::builtin(), sessions, DEFAULT_IDEMPOTENCY_CAP);
        assert_ne!(next.state().daemon_run(), h.dispatcher.state().daemon_run());
        let request = json!({
            "envelope_version": 1,
            "project": session.project_id(),
            "session": session.id(),
            "operation": { "name": "evidence.list", "version": 1 },
        });
        let listed = next.handle(&session, request.to_string().as_bytes());
        assert_eq!(listed.status, Status::Succeeded, "{listed:#?}");
        let records = h.records();
        assert_eq!(records.len(), 1);
        assert_cut_off(
            &records[0].record,
            "test.hold",
            &bare_tested(file_ref("src/a.luau")),
        );
        assert!(notes(&h).is_empty());
    }

    /// Adds a row to `running` by hand, as the note an earlier daemon run left.
    fn plant_note(h: &Harness, note: &str) {
        let raw = rusqlite::Connection::open(h.evidence_file()).unwrap();
        raw.execute(
            "INSERT INTO running (daemon_run, note) VALUES ('an-earlier-run', ?1)",
            [note],
        )
        .unwrap();
    }

    /// Takes the evidence store's write lock on another connection: reading still works, saving
    /// gives up after its 2 s wait.
    fn lock_store(h: &Harness) -> rusqlite::Connection {
        let holder = rusqlite::Connection::open(h.evidence_file()).unwrap();
        holder.execute_batch("BEGIN IMMEDIATE").unwrap();
        holder
    }

    /// Sends `evidence.list` until every note it can convert is a record. One use may leave some for
    /// the next, but only once its 2 s are over, as on a slow machine, and it converts at least one.
    fn list_all(h: &Harness) -> OperationResult {
        let out_of_time = crate::evidence::Unsettled::OutOfTime.to_string();
        for _ in 0..10 {
            let started = Instant::now();
            let listed = h.send(h.request("evidence.list", json!({})));
            assert_eq!(listed.status, Status::Succeeded, "{listed:#?}");
            if !listed.warnings.iter().any(|w| w.message == out_of_time) {
                return listed;
            }
            let took = started.elapsed();
            assert!(took >= Duration::from_secs(2), "it had time left: {took:?}");
        }
        panic!("it never converts them all");
    }

    /// The file each saved record names, oldest first.
    fn files_recorded(h: &Harness) -> Vec<String> {
        h.records()
            .iter()
            .map(|stored| stored.record.tested[0].resource.id.as_str().to_string())
            .collect()
    }

    /// The one warning in `result`, which must name the store's file and never the folder.
    fn store_warning(h: &Harness, result: &OperationResult) -> String {
        assert_eq!(result.warnings.len(), 1, "{:?}", result.warnings);
        let message = result.warnings[0].message.clone();
        assert!(message.contains(".betterstudio/evidence.db"), "{message}");
        let folder = h.session.project().folder().to_string_lossy().into_owned();
        assert!(!message.contains(&folder), "{message}");
        message
    }

    #[test]
    fn one_unreadable_note_doesnt_stop_the_others_becoming_records() {
        use crate::evidence::{Unsettled, settle_within};
        let h = harness();
        let older = h.send(h.request("test.write", json!({ "input": { "path": "src/b.luau" } })));
        leave_note(&h, "src/a.luau");
        plant_note(&h, "not json");
        leave_note(&h, "src/b.luau");
        // A later build's note, with a field this one doesn't know, still names its change.
        plant_note(
            &h,
            &json!({
                "operation": { "name": "test.write", "version": 1 },
                "started_at": "2026-12-20T09:00:00.000Z",
                "path": "src/c.luau",
                "from_a_later_build": true
            })
            .to_string(),
        );
        // One use converts all three that can be read. It gets a long time here, because a slow
        // disk may need more than the 2 s that `evidence.list` allows.
        assert_eq!(
            settle_within(
                h.dispatcher.state(),
                h.session.project(),
                Duration::from_secs(60)
            ),
            Err(Unsettled::Unreadable(1))
        );
        for _ in 0..2 {
            let listed = list_all(&h);
            assert_eq!(listed.output.as_ref().unwrap()["total"], 4, "{listed:#?}");
            // It says what is wrong each time, and doesn't suggest that trying again helps.
            let message = store_warning(&h, &listed);
            assert!(message.contains("couldn't be read"), "{message}");
            assert!(!message.contains("again"), "{message}");
        }
        assert_eq!(
            files_recorded(&h),
            ["src/b.luau", "src/a.luau", "src/b.luau", "src/c.luau"]
        );
        let mark = h.record(&older.evidence_ids[0]).stale.unwrap();
        assert_eq!(mark.reason, StaleReason::MayHaveChanged);
        // A change isn't stopped by the bad note either, and converts what it can.
        leave_note(&h, "src/d.luau");
        let written = h.send(h.request("test.write", json!({ "input": { "path": "src/e.luau" } })));
        assert_eq!(written.status, Status::Succeeded, "{written:#?}");
        assert_eq!(files_recorded(&h)[4..], ["src/d.luau", "src/e.luau"]);
    }

    #[test]
    fn converting_notes_stops_when_its_time_is_up_and_goes_on_next_time() {
        use crate::evidence::{Unsettled, settle_within};
        let h = harness();
        for path in ["src/a.luau", "src/b.luau", "src/c.luau"] {
            leave_note(&h, path);
        }
        plant_note(&h, "not json");
        // With no time at all, each use still converts one.
        let settle = || settle_within(h.dispatcher.state(), h.session.project(), Duration::ZERO);
        assert_eq!(settle(), Err(Unsettled::OutOfTime));
        assert_eq!(files_recorded(&h), ["src/a.luau"]);
        assert_eq!(settle(), Err(Unsettled::OutOfTime));
        assert_eq!(files_recorded(&h), ["src/a.luau", "src/b.luau"]);
        // The last one, and then only the note nobody can read is left.
        assert_eq!(settle(), Err(Unsettled::Unreadable(1)));
        assert_eq!(
            files_recorded(&h),
            ["src/a.luau", "src/b.luau", "src/c.luau"]
        );
        assert_eq!(settle(), Err(Unsettled::Unreadable(1)));
        assert_eq!(h.records().len(), 3);
        let message = Unsettled::OutOfTime.to_string();
        assert!(message.contains(".betterstudio/evidence.db"), "{message}");
    }

    #[test]
    fn only_the_time_stops_converting_notes_not_how_many_there_are() {
        use crate::evidence::{Unsettled, settle_within};
        let h = harness();
        leave_note(&h, "src/first.luau");
        // More than the store reads at once, saved in one transaction to keep the test quick.
        let mut raw = rusqlite::Connection::open(h.evidence_file()).unwrap();
        let tx = raw.transaction().unwrap();
        for _ in 0..CUT_OFF_PAGE + 1 {
            tx.execute(
                "INSERT INTO running (daemon_run, note) SELECT daemon_run, note FROM running \
                 WHERE id = 1",
                [],
            )
            .unwrap();
        }
        tx.commit().unwrap();
        drop(raw);
        let settle = |time| settle_within(h.dispatcher.state(), h.session.project(), time);
        assert_eq!(settle(Duration::ZERO), Err(Unsettled::OutOfTime));
        assert_eq!(h.records().len(), 1);
        assert_eq!(settle(Duration::from_secs(600)), Ok(()));
        assert_eq!(h.records().len(), CUT_OFF_PAGE + 2, "every one, in one use");
        assert!(notes(&h).is_empty());
    }

    #[test]
    fn evidence_list_still_answers_when_a_record_cant_be_saved() {
        let h = harness();
        leave_note(&h, "src/a.luau");
        let holder = lock_store(&h);
        let listed = h.send(h.request("evidence.list", json!({})));
        drop(holder);
        assert_eq!(listed.status, Status::Succeeded, "{listed:#?}");
        assert_eq!(listed.output.as_ref().unwrap()["total"], 0);
        let message = store_warning(&h, &listed);
        assert!(message.contains("busy"), "{message}");
        assert_eq!(notes(&h).len(), 1, "it waits for the next use");
        let listed = h.send(h.request("evidence.list", json!({})));
        assert!(listed.warnings.is_empty(), "{:?}", listed.warnings);
        assert_eq!(files_recorded(&h), ["src/a.luau"]);
    }

    #[test]
    fn a_panic_while_converting_notes_doesnt_lose_the_changes_own_note() {
        let h = harness();
        leave_note(&h, "src/a.luau");
        crate::evidence::PANIC_WHILE_SETTLING.set(true);
        let written = h.send(h.request("test.write", json!({ "input": { "path": "src/b.luau" } })));
        assert!(
            !crate::evidence::PANIC_WHILE_SETTLING.get(),
            "the conversion was tried"
        );
        assert_eq!(written.status, Status::Succeeded, "{written:#?}");
        assert_eq!(written.evidence_ids.len(), 1, "{written:#?}");
        let left = notes(&h);
        assert_eq!(left.len(), 1, "its own note went with its record: {left:?}");
        assert_eq!(left[0].1.path.as_deref(), Some("src/a.luau"));
    }

    #[test]
    fn a_panic_whose_note_couldnt_be_saved_still_leaves_a_record() {
        let h = harness();
        // Make the file, then lock it: saving the running note gives up, and the handler lets go
        // of the lock before it panics.
        h.scripted(json!({ "changes": [{ "path": "src/b.luau", "state": "synced" }] }));
        *h.hold.lock().unwrap() = Some(lock_store(&h));
        let result = h.send(h.request(
            "test.free_and_panic",
            json!({ "input": { "path": "src/a.luau" } }),
        ));
        assert_eq!(only_error(&result).code, ErrorCode::Internal);
        assert_eq!(result.evidence_ids.len(), 1, "{result:#?}");
        assert_eq!(h.records().len(), 2);
        assert_cut_off(
            &h.record(&result.evidence_ids[0]).record,
            "test.free_and_panic",
            &bare_tested(file_ref("src/a.luau")),
        );
        assert!(notes(&h).is_empty());
    }
}
