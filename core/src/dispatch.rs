//! The dispatcher: the one entry point that turns request bytes from a session into a result
//! envelope (spec §13.3, decision 0005 rule 11, decision 0006 rules 4, 8, 9 and 10).
//!
//! [`Dispatcher::handle`] runs, in order: parse with `Request::from_json`; look up the operation;
//! the permission checks; parse the operation's input; the idempotency check; the handler (which
//! only plans in a dry run); build the result; `validate()` it. Every result leaves through
//! [`finalize`], which replaces one that fails `validate()` with an `internal` failure, so no
//! invalid result is ever returned.

use std::collections::{HashMap, VecDeque};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use betterstudio_protocol::{
    Acknowledgement, ChangeState, ConflictReport, ENVELOPE_VERSION, EnvelopeError, ErrorCode,
    IdempotencyKey, Operation, OperationError, OperationName, OperationResult, OperationVersion,
    ProjectId, Request, RuleViolation, Status,
};
use serde_json::{Value, json};

use crate::permissions;
use crate::registry::{Caller, Context, Lookup, Outcome, Registry};
use crate::session::{ControlConnection, Session, SessionTable};
use crate::state::DaemonState;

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
        finalize(self.run(Caller::Session(session), bytes))
    }

    /// Runs one request frame from a control connection, which may run only `daemon.*`
    /// operations ([`permissions::check_control`]) and, having no project, sends no idempotency
    /// key. Otherwise as [`Dispatcher::handle`].
    pub fn handle_control(&self, control: &ControlConnection, bytes: &[u8]) -> OperationResult {
        finalize(self.run(Caller::Control(control), bytes))
    }

    fn run(&self, caller: Caller<'_>, bytes: &[u8]) -> OperationResult {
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
            Err(err) => {
                let reason = err.to_string();
                return fail(OperationError {
                    details: Some(json!({ "reason": reason })),
                    ..error(ErrorCode::InvalidRequest, &schema_mismatch_message(&reason))
                });
            }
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
        };
        // The operation's deadline runs from here, when its handler starts (decision 0010 rule
        // 16): every Studio call inside is capped by the time left. A handler is never cut off
        // (that would leave a write's outcome unknown with nobody to settle it); one that
        // overruns anyway is logged, as a bug.
        let started = Instant::now();
        let allowed = self.deadline_of(operation.descriptor());
        let ran = catch_unwind(AssertUnwindSafe(|| {
            crate::deadline::within(started + allowed, || prepared(&ctx))
        }));
        let took = started.elapsed();
        if took > allowed + OVERRUN_SLACK {
            eprintln!(
                "betterstudio-daemon: {} overran its {} ms deadline: it took {} ms (a bug)",
                request.operation.name,
                allowed.as_millis(),
                took.as_millis()
            );
        }
        let result = match ran {
            Ok(Ok(outcome)) => finalize(build(&request, outcome)),
            Ok(Err(err)) => fail(err),
            // The key is kept (its error isn't retriable): the handler may have changed something
            // before it stopped, so a retry with the key gets this answer, not a second run.
            Err(_) => fail(error(
                ErrorCode::Internal,
                "the operation stopped unexpectedly (a bug in BetterStudio); it may have \
                 made changes before it stopped, so read back before retrying",
            )),
        };
        if let (Some(key), Some(fingerprint), Some(session)) = (key, fingerprint, session) {
            self.idempotency
                .finish(session.project_id(), key, fingerprint, &result);
        }
        result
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
        evidence_ids: outcome.evidence_ids,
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
    let mut names: Vec<&str> = match result.validate() {
        Ok(()) => Vec::new(),
        Err(violations) => violations.iter().map(RuleViolation::name).collect(),
    };
    if cfg!(debug_assertions) && result.errors.iter().any(missing_report) {
        names.push(CONFLICT_REPORT_MISSING);
    }
    if names.is_empty() {
        return result;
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
        replaced
    } else {
        // Can't happen with today's rules; the bare failure always passes.
        failure(result.operation, result.dry_run, internal)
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
    use crate::registry::{Handler, OperationInfo};
    use crate::session::tests::{client, file, project};
    use betterstudio_protocol::{
        AccessLevel, Change, ChangeKind, DurationClass, ResourceId, ResourceKind, ResourceRef,
        SideEffects,
    };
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

    /// `test.panic`: counts its calls, then panics.
    struct Panics(Arc<AtomicUsize>);

    impl Handler for Panics {
        type Input = Empty;
        type Output = ();

        fn info(&self) -> OperationInfo {
            info("test.panic", SideEffects::ChangesProject)
        }

        fn run(&self, _: &Context<'_>, _: Empty) -> Result<Outcome<()>, OperationError> {
            self.0.fetch_add(1, Ordering::SeqCst);
            panic!("test.panic was asked to panic");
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
    }

    fn harness_with(access: AccessLevel, cap: usize) -> Harness {
        let (dir, project) = project(AccessLevel::ReadWrite);
        let writes = Arc::new(AtomicUsize::new(0));
        let uploads = Arc::new(AtomicUsize::new(0));
        let panics = Arc::new(AtomicUsize::new(0));
        let flaky = Arc::new(AtomicUsize::new(0));
        let gate = Arc::new(Gate::default());
        let mut registry = Registry::builtin();
        registry.add(Write(Arc::clone(&writes)));
        registry.add(Inconsistent);
        registry.add(Panics(Arc::clone(&panics)));
        registry.add(Upload(Arc::clone(&uploads)));
        registry.add(Flaky(Arc::clone(&flaky)));
        registry.add(Block(Arc::clone(&gate)));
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
    }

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
}
