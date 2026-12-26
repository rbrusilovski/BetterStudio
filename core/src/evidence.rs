//! The evidence record behind every change (decision 0012 rules 4 to 7, spec §24).
//!
//! A handler never names evidence IDs. For each change it applied or left `unknown` it may hand
//! over an [`EvidenceDraft`]: what it tested and how each check went. The dispatcher calls
//! [`attach`] with the result built from the handler's outcome, before any check, and works in
//! this order:
//!
//! 1. A dry run, a control connection, or a result with no applied or `unknown` change only goes
//!    through [`finalize`]: it leaves no record and never touches the store.
//! 2. Each applied or `unknown` change gets one record, made in memory: from the first unused draft
//!    for its resource, or, with none, from one check named `readback`, `not_run` (`inconclusive`
//!    for an `unknown` change), note `no readback was recorded`. The record's ID goes on the change
//!    and on the result, in change order, so R7 sees the evidence each change really has.
//! 3. A `verified` change whose own draft doesn't have every check `pass` is a handler's bug:
//!    [`VERIFIED_WITHOUT_EVIDENCE`]. This is decided before anything is saved.
//! 4. [`finalize`]. If it left the result as it was, the records are saved, in one transaction
//!    with the stale marks the changes cause (rule 9). If it replaced the result, the drafts are
//!    dropped, so no record vouches for a result BetterStudio refused to send: each change, now
//!    `unknown`, keeps the ID it was given, which names an `inconclusive` record of the second
//!    kind above.
//! 5. If the store can't save them (rule 7), the change still stands: no IDs remain, every
//!    `verified` becomes `synced` in `changes` and where the output repeats it (the draft's
//!    `state_in_output`), a warning says why, and the result goes through [`finalize`] again.
//!
//! The store is used here, outside the handler, so its time isn't part of the operation's
//! deadline; each use waits at most 2 s for a lock (rule 8). A check value whose JSON is longer
//! than 1 KiB is stored as 1.11 stores one, `{"sha256", "bytes"}` (rule 2).
//!
//! **Changes cut off by a crash** (rule 12). Just before a real run of a `changes_project`
//! handler that can report a change (`Handler::reports_changes`) the dispatcher saves a running
//! note ([`begin`]): the operation, the time and, when the input gives them, the `path` and
//! `studio_id`, never content or property values. The note goes in the transaction that saves the
//! change's records, or with [`finish`] once the operation ended without changing anything. If the
//! records can't be saved (rule 7) it stays on purpose.
//! A note another daemon run left is a change whose outcome was never saved: the next change,
//! `evidence.list` or `sync.status` on the project turns it into one record ([`settle_cut_off`]):
//! change state `unknown`, one check `readback`, `inconclusive`, with [`cut_off_note`], naming the
//! file, or the instance as `<studio_id>:path=<path>`, and marking older evidence
//! `may_have_changed`. A handler that panics leaves the same record at once ([`panicked`]).

use std::fmt;
use std::time::{Duration, Instant, SystemTime};

use betterstudio_adapter_studio::diff::digest_long_value;
use betterstudio_protocol::time::{has_rfc3339_shape, rfc3339};
use betterstudio_protocol::{
    Change, ChangeKind, ChangeState, EVIDENCE_FORMAT_VERSION, EvidenceCheck, EvidenceEnvironment,
    EvidenceId, EvidenceKind, EvidenceRecord, EvidenceResult, Operation, OperationResult,
    ResourceId, ResourceKind, ResourceRef, Tested, Warning,
};
use betterstudio_verification::{Batch, RunningNote, StoreError, Touched};
use serde_json::Value;

use crate::dispatch::{finalize, finalize_naming};
use crate::permissions::FILE_KIND;
use crate::project::Project;
use crate::registry::{Caller, Context};
use crate::state::{DAEMON_VERSION, DaemonState};

/// The name the dispatcher gives a `verified` change with no passing record of its own (decision
/// 0012 rule 6), in the `internal` error's `details.violations`.
pub const VERIFIED_WITHOUT_EVIDENCE: &str = "verified_without_evidence";

/// The check a change without a draft gets (decision 0012 rule 4).
const READBACK_CHECK: &str = "readback";
/// That check's note.
const NO_READBACK: &str = "no readback was recorded";

/// The note of the record of a change whose outcome was never saved (decision 0012 rule 12): the
/// daemon stopped before it saved the change's records, or couldn't save them (rule 7). It keeps
/// when the change started, which the record holds nowhere else and whose running note is deleted;
/// a `started_at` that isn't written as a time, which only something else could have saved, is
/// left out.
fn cut_off_note(started_at: &str) -> String {
    let started = if has_rfc3339_shape(started_at) {
        format!(", started {started_at}")
    } else {
        String::new()
    };
    format!(
        "no outcome was saved for this change{started}: the daemon stopped, or couldn't save it"
    )
}

/// A `studio_property`'s kind: its instance is the part of its ID before the last `#`.
const PROPERTY_KIND: &str = "studio_property";
const INSTANCE_KIND: &str = "studio_instance";
/// What the record of a change whose outcome was never saved names when its running note names
/// neither a file nor an instance: the project, by its ID.
const PROJECT_KIND: &str = "project";
/// The operations whose input `path` is a Studio dot path in its `studio_id`, not a project file.
const STUDIO_FAMILY: &str = "studio.";

/// What a handler checked for one change it applied or left `unknown` (decision 0012 rule 5).
/// The dispatcher turns it into an evidence record; a handler never makes one itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EvidenceDraft {
    /// The change's resource: the draft is about the change with this resource.
    pub change: ResourceRef,
    /// How the evidence was gathered.
    pub kind: EvidenceKind,
    /// What was tested, each with the revision it was tested at. Every item is touched by the
    /// change too (decision 0012 rule 9).
    pub tested: Vec<Tested>,
    /// Each check. The record's result is the worst of them.
    pub checks: Vec<EvidenceCheck>,
    /// JSON pointer to where the operation's own output repeats this change's state, such as
    /// "/properties/0/state", so a `verified` there becomes `synced` too when the record can't
    /// be saved.
    pub state_in_output: Option<String>,
}

/// One change that gets a record: where it is in the result, its record's ID, and its draft.
struct Made {
    index: usize,
    id: EvidenceId,
    draft: Option<EvidenceDraft>,
}

/// Gives each applied or `unknown` change in `result` its evidence record, checks that each
/// `verified` change has a passing one, runs [`finalize`] and saves the records (module docs),
/// with the deletion of the change's running note, `begun`, in the same transaction. With nothing
/// to record, it deletes the note ([`finish`]). Before it uses the store it offers the result as it
/// is without its evidence ([`crate::early`]). The returned result always passes `validate()`.
pub(crate) fn attach(
    ctx: &Context<'_>,
    mut result: OperationResult,
    drafts: Vec<EvidenceDraft>,
    begun: Option<&Begun>,
) -> OperationResult {
    let project = match ctx.caller() {
        Caller::Session(session) if !result.dry_run => session.project(),
        _ => {
            debug_assert!(
                drafts.is_empty(),
                "drafts with nothing to record: {drafts:?}"
            );
            finish(ctx, begun);
            return finalize(result);
        }
    };
    if !result
        .changes
        .iter()
        .any(|change| leaves_record(change.state))
    {
        debug_assert!(
            drafts.is_empty(),
            "drafts with nothing to record: {drafts:?}"
        );
        let result = finalize(result);
        if begun.is_some() {
            ctx.early.offer(result.clone());
        }
        finish(ctx, begun);
        return result;
    }

    let mut drafts: Vec<Option<EvidenceDraft>> = drafts.into_iter().map(Some).collect();
    let mut made = Vec::new();
    for (index, change) in result.changes.iter_mut().enumerate() {
        if !leaves_record(change.state) {
            continue;
        }
        let draft = drafts
            .iter_mut()
            .find(|draft| {
                draft
                    .as_ref()
                    .is_some_and(|draft| draft.change == change.resource)
            })
            .and_then(Option::take);
        let id = new_id();
        change.evidence_ids = vec![id.clone()];
        result.evidence_ids.push(id.clone());
        made.push(Made { index, id, draft });
    }
    // A handler's bugs, caught in debug builds and tests: a draft no change took, and a
    // `verified` change whose output repeats its state without the draft saying where, which
    // an unsaved record (rule 7) would leave saying `verified`.
    debug_assert!(
        drafts.iter().all(Option::is_none),
        "drafts no applied or unknown change took: {drafts:?}"
    );
    debug_assert!(
        made.iter().all(|m| {
            let verified = result.changes[m.index].state == ChangeState::Verified;
            let pointed = |output: &Value| {
                m.draft
                    .as_ref()
                    .and_then(|draft| draft.state_in_output.as_deref())
                    .and_then(|pointer| output.pointer(pointer))
                    == Some(&Value::from("verified"))
            };
            !verified || m.draft.is_none() || result.output.as_ref().is_none_or(pointed)
        }),
        "a verified change's draft has no state_in_output pointing at its state"
    );

    let unbacked = made.iter().any(|m| {
        result.changes[m.index].state == ChangeState::Verified
            && !m.draft.as_ref().is_some_and(passes)
    });
    let also: &[&'static str] = if unbacked {
        &[VERIFIED_WITHOUT_EVIDENCE]
    } else {
        &[]
    };
    let (checked, replaced) = finalize_naming(result, also);
    let store = ctx.daemon().evidence(project);
    let mut batch = batch(ctx, &checked, &made, !replaced);
    // The note goes with the records. With no record to save (a replaced result that kept no
    // change, which today's rules never make) it stays: the change's outcome was never saved.
    batch.finished = begun
        .and_then(|begun| begun.id)
        .filter(|_| !batch.records.is_empty());
    ctx.early
        .offer(unsaved(checked.clone(), &made, &NOT_SAVED_YET));
    #[cfg(feature = "test-support")]
    test_slow_disk::wait(ctx.daemon().shutdown());
    match store.record(&batch) {
        Ok(()) => checked,
        Err(err) => unsaved(checked, &made, &err),
    }
}

/// Test-only (the `test-support` feature; never in a shipped daemon): a disk that is too slow for a
/// stopping daemon. With `BETTERSTUDIO_TEST_SAVES_AFTER_STOP_MS` set, a change's evidence is only
/// saved that long after the daemon was asked to stop.
#[cfg(feature = "test-support")]
mod test_slow_disk {
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    use crate::state::ShutdownFlag;

    pub(super) fn wait(shutdown: &ShutdownFlag) {
        let set = std::env::var("BETTERSTUDIO_TEST_SAVES_AFTER_STOP_MS").ok();
        let Some(after) = set.and_then(|ms| ms.parse().ok()) else {
            return;
        };
        let (asked, stop) = mpsc::channel();
        shutdown.on_request(move || {
            let _ = asked.send(Instant::now());
        });
        if let Ok(asked) = stop.recv() {
            let until = asked + Duration::from_millis(after);
            std::thread::sleep(until.saturating_duration_since(Instant::now()));
            eprintln!("betterstudio-daemon: test slow disk: saves now");
        }
    }
}

/// Whether a change in this state leaves a record: applied, or `unknown` (decision 0012 rule 4).
fn leaves_record(state: ChangeState) -> bool {
    state.is_applied() || state == ChangeState::Unknown
}

/// Whether a draft can back a `verified` change: every check `pass`, and at least one check.
fn passes(draft: &EvidenceDraft) -> bool {
    EvidenceResult::worst(draft.checks.iter().map(|check| check.result)) == EvidenceResult::Pass
}

/// A new evidence ID: `ev-` plus a v4 UUID as 32 lowercase hex digits (decision 0012 rule 2).
fn new_id() -> EvidenceId {
    EvidenceId::parse(format!("ev-{}", uuid::Uuid::new_v4().simple()))
        .expect("ev- and 32 hex digits is a valid evidence ID")
}

/// The records of `result`'s changes that carry an ID from `made`, and what those changes touch.
/// With `use_drafts`, a change's record comes from its draft; otherwise (the result was replaced)
/// every record is the `readback` check with no readback recorded. Either way the drafts' tested
/// items are touched: the change may have happened.
fn batch(ctx: &Context<'_>, result: &OperationResult, made: &[Made], use_drafts: bool) -> Batch {
    let at = rfc3339(SystemTime::now());
    let environment = environment(ctx.daemon());
    let mut touched: Vec<Touched> = Vec::new();
    let mut records = Vec::new();
    for m in made {
        // A replaced result keeps its changes in order, each with the ID it was given; the
        // bare failure it falls back to has none, and then nothing is recorded.
        let Some(change) = result.changes.get(m.index) else {
            continue;
        };
        if change.evidence_ids != std::slice::from_ref(&m.id) {
            continue;
        }
        let own = bare(&change.resource);
        let (kind, mut tested, checks) = match (&m.draft, use_drafts) {
            (Some(draft), true) => (
                draft.kind,
                draft.tested.clone(),
                draft.checks.iter().map(capped).collect(),
            ),
            _ => (
                EvidenceKind::Readback,
                Vec::new(),
                vec![EvidenceCheck {
                    name: READBACK_CHECK.to_string(),
                    result: if change.state == ChangeState::Unknown {
                        EvidenceResult::Inconclusive
                    } else {
                        EvidenceResult::NotRun
                    },
                    expected: None,
                    measured: None,
                    note: Some(NO_READBACK.to_string()),
                }],
            ),
        };
        if tested.is_empty() {
            tested.push(own.clone());
        }

        let certain = change.state.is_applied();
        // One entry per item; if any change that touches it certainly landed, it is certain.
        let mut touch = |item: &Tested| match touched.iter_mut().find(|t| t.tested == *item) {
            Some(seen) => seen.certain |= certain,
            None => touched.push(Touched {
                tested: item.clone(),
                certain,
            }),
        };
        touch(&own);
        if let Some(instance) = instance_of(&change.resource) {
            touch(&instance);
        }
        for item in &tested {
            touch(item);
        }
        if let Some(draft) = &m.draft {
            for item in &draft.tested {
                touch(item);
            }
        }

        let record = EvidenceRecord {
            format_version: EVIDENCE_FORMAT_VERSION,
            id: m.id.clone(),
            recorded_at: at.clone(),
            kind,
            result: EvidenceResult::worst(checks.iter().map(|check: &EvidenceCheck| check.result)),
            operation: result.operation.clone(),
            change: Some(change.clone()),
            tested,
            checks,
            environment: environment.clone(),
        };
        debug_assert_eq!(record.validate(), Ok(()), "{record:?}");
        records.push(record);
    }
    // The store keeps a record's first mark: items a change certainly reached go first, so a
    // record another item also matches says `changed_by_operation`, not `may_have_changed`.
    touched.sort_by_key(|t| !t.certain);
    Batch {
        operation: result.operation.clone(),
        at,
        touched,
        records,
        // [`attach`] sets the change's running note (decision 0012 rule 12).
        finished: None,
    }
}

/// Where a record is made: this daemon run, its version and the OS (decision 0012 rule 2).
fn environment(daemon: &DaemonState) -> EvidenceEnvironment {
    EvidenceEnvironment {
        daemon_run: daemon.daemon_run().to_string(),
        betterstudio_version: DAEMON_VERSION.to_string(),
        os: std::env::consts::OS.to_string(),
    }
}

/// How long one use of the store keeps turning other runs' notes into records before it leaves
/// the rest for the next use. A change does it before its handler starts, so with the 2 s each
/// use may wait for a lock (one more conversion, then the change's note, then its records) its
/// answer still fits in the 10 s the front doors add to its deadline (decision 0010 rule 18).
const SETTLE_TIME: Duration = Duration::from_secs(2);

/// A change's running note (decision 0012 rule 12), made just before its handler ran.
#[derive(Debug)]
pub(crate) struct Begun {
    /// Its ID in the store, or `None` when it couldn't be saved.
    id: Option<i64>,
    /// What it says.
    note: RunningNote,
}

/// Saves the running note of a real run of a `changes_project` operation that can report a change
/// in its project's store, just before the handler starts (decision 0012 rule 12). If it can't be
/// saved the change goes ahead all the same, and the note is kept here, so a panic can still leave
/// a record ([`panicked`]). `None` on a control connection or in a dry run.
pub(crate) fn begin(ctx: &Context<'_>) -> Option<Begun> {
    let Caller::Session(session) = ctx.caller() else {
        return None;
    };
    if ctx.dry_run() {
        return None;
    }
    let note = running_note(ctx);
    let store = ctx.daemon().evidence(session.project());
    let id = store.begin(ctx.daemon().daemon_run(), &note).ok();
    Some(Begun { id, note })
}

/// Deletes `begun`'s note: its change ended without changing anything. If that fails the note
/// stays, and after a restart it becomes the record of a change whose outcome was never saved,
/// which errs on the safe side.
pub(crate) fn finish(ctx: &Context<'_>, begun: Option<&Begun>) {
    if let (Some(id), Some(project)) = (begun.and_then(|begun| begun.id), ctx.project()) {
        let _ = ctx.daemon().evidence(project).finish(id);
    }
}

/// `begun`'s note as a record at once, for a change whose handler, or the recording of its
/// evidence, panicked (decision 0012 rule 12), also when the note itself couldn't be saved: the
/// store may be free again by now. [`attach`] never panics once it has saved a change's records,
/// so this makes no second one. Its ID; `None` when it couldn't be saved (a saved note then stays,
/// for a later run).
pub(crate) fn panicked(ctx: &Context<'_>, begun: &Begun) -> Option<EvidenceId> {
    let project = ctx.project()?;
    let (id, batch) = cut_off_batch(ctx.daemon(), project, begun.id, &begun.note);
    let store = ctx.daemon().evidence(project);
    let saved = match begun.id {
        Some(_) => store.record_cut_off(&batch),
        None => store.record(&batch).map(|()| true),
    };
    matches!(saved, Ok(true)).then_some(id)
}

/// Why some changes an earlier daemon run never confirmed aren't records yet, so what the store
/// says about unknown outcomes is incomplete. Its text names `.betterstudio/evidence.db`, never an
/// absolute path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Unsettled {
    /// The store couldn't be used, and why. The next use tries again.
    Store(StoreError),
    /// [`SETTLE_TIME`] ran out. The next use goes on with the rest.
    OutOfTime,
    /// All but this many notes became records; these can't be read, now or later.
    Unreadable(u64),
}

impl fmt::Display for Unsettled {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Unsettled::Store(err) => write!(
                f,
                "Changes an earlier daemon run never confirmed may be missing from the evidence \
                 ({err})."
            ),
            Unsettled::OutOfTime => write!(
                f,
                "Not every change an earlier daemon run never confirmed is in \
                 .betterstudio/evidence.db as evidence yet; the next change, evidence.list or \
                 sync.status goes on with the rest."
            ),
            Unsettled::Unreadable(notes) => write!(
                f,
                "{notes} saved note(s) of unfinished changes in .betterstudio/evidence.db \
                 couldn't be read, so what those changes did, and to what, isn't known."
            ),
        }
    }
}

impl Unsettled {
    /// The warning `evidence.list` adds, which still answers (decision 0012 rule 10).
    pub(crate) fn warning(&self) -> Warning {
        Warning {
            message: self.to_string(),
            resource: None,
        }
    }
}

#[cfg(test)]
thread_local! {
    /// Set by a test to make this thread's next conversion panic, as a bug in it would.
    pub(crate) static PANIC_WHILE_SETTLING: std::cell::Cell<bool> =
        const { std::cell::Cell::new(false) };
}

/// Turns each running note another daemon run left in `project`'s store into the record of a
/// change whose outcome was never saved (decision 0012 rule 12), oldest first, each in its own
/// transaction with the marks it causes, for at most about [`SETTLE_TIME`]. A note another use
/// turned into a record meanwhile is skipped, so each note becomes one record. `Err` when some
/// aren't records yet; the ones that could be are.
pub(crate) fn settle_cut_off(daemon: &DaemonState, project: &Project) -> Result<(), Unsettled> {
    settle_within(daemon, project, SETTLE_TIME)
}

/// [`settle_cut_off`], stopping once `time` has passed. It always tries one note, so every use
/// gets further. The store gives the notes a page at a time; only the time stops it, not how many
/// there are.
pub(crate) fn settle_within(
    daemon: &DaemonState,
    project: &Project,
    time: Duration,
) -> Result<(), Unsettled> {
    #[cfg(test)]
    assert!(
        !PANIC_WHILE_SETTLING.take(),
        "asked to panic while converting"
    );
    let started = Instant::now();
    let store = daemon.evidence(project);
    // Looked at before each conversion but the first, and before each page but the first: either
    // may wait 2 s for a lock, so a use waits for one of them past `time` at most.
    let time_is_up = || started.elapsed() >= time;
    let mut tried = false;
    loop {
        let left = store
            .cut_off(daemon.daemon_run())
            .map_err(Unsettled::Store)?;
        for (note_id, note) in left.notes {
            if tried && time_is_up() {
                return Err(Unsettled::OutOfTime);
            }
            let (_, batch) = cut_off_batch(daemon, project, Some(note_id), &note);
            store.record_cut_off(&batch).map_err(Unsettled::Store)?;
            tried = true;
        }
        // This page's notes are records now, so the next page starts after them.
        if !left.more {
            return match left.unreadable {
                0 => Ok(()),
                notes => Err(Unsettled::Unreadable(notes)),
            };
        }
        if time_is_up() {
            return Err(Unsettled::OutOfTime);
        }
    }
}

/// What `evidence.list` and `sync.status` say about records this version can't read (decision
/// 0012 rules 8, 10 and 12), or `None` when there are none.
pub(crate) fn unreadable_records(records: u64) -> Option<String> {
    (records > 0).then(|| {
        format!(
            "{records} evidence record(s) in .betterstudio/evidence.db can't be read by this \
             version of BetterStudio, so they aren't listed or counted: a newer version saved \
             them, or something else changed or added them."
        )
    })
}

/// The running note of the request `ctx` runs: its operation, the time and, when its input gives
/// them, the `studio_id` and the `path`. For a `studio.*` operation the path is the Studio dot
/// path as given, kept when it names a resource with the `studio_id`; for any other, the project
/// file, named relative to the project folder as records name files (never as given, which may
/// be absolute), kept when it is in the project folder and the session's scope. Never content or
/// property values.
fn running_note(ctx: &Context<'_>) -> RunningNote {
    let request = ctx.request();
    let operation = request.operation.clone();
    let field = |name: &str| request.input.get(name).and_then(Value::as_str);
    let studio_id = field("studio_id").map(str::to_string);
    let path = field("path").and_then(|path| {
        if names_instance(&operation) {
            let studio_id = studio_id.as_deref()?;
            instance_id(studio_id, path).map(|_| path.to_string())
        } else {
            let scoped = ctx.resolve_path(path).ok()?;
            (scoped.root_index() == 0).then(|| scoped.relative_string())
        }
    });
    RunningNote {
        operation,
        started_at: rfc3339(SystemTime::now()),
        path,
        studio_id,
    }
}

/// Whether `operation`'s input `path` is a Studio dot path in its `studio_id`.
fn names_instance(operation: &Operation) -> bool {
    operation.name.as_str().starts_with(STUDIO_FAMILY)
}

/// The instance at `path` in Studio window `studio_id`, as BetterStudio names one read without
/// its `uniqueId` (0007 rule 8): `<studio_id>:path=<path>`.
fn instance_id(studio_id: &str, path: &str) -> Option<ResourceId> {
    ResourceId::parse(format!("{studio_id}:path={path}")).ok()
}

/// What `note` names, as a tested item with no revision: for a `studio.*` operation, the instance
/// at its path in its Studio; for any other, the project file at its path; with neither known, the
/// project itself.
fn noted(project: &Project, note: &RunningNote) -> Tested {
    let kind = |kind: &str| ResourceKind::parse(kind).expect("a valid kind");
    match (&note.path, &note.studio_id) {
        (Some(path), Some(studio_id)) if names_instance(&note.operation) => {
            if let Some(id) = instance_id(studio_id, path) {
                return Tested {
                    resource: ResourceRef {
                        kind: kind(INSTANCE_KIND),
                        id,
                    },
                    revision: None,
                    studio_id: Some(studio_id.clone()),
                    path: Some(path.clone()),
                };
            }
        }
        (Some(path), _) if !names_instance(&note.operation) => {
            if let Ok(id) = ResourceId::parse(path.as_str()) {
                return bare(&ResourceRef {
                    kind: kind(FILE_KIND),
                    id,
                });
            }
        }
        _ => {}
    }
    bare(&ResourceRef {
        kind: kind(PROJECT_KIND),
        id: ResourceId::parse(project.id().as_str()).expect("a project ID is a valid resource ID"),
    })
}

/// The record of a change whose outcome was never saved, in place of its running note `note_id`
/// if that was saved (decision 0012 rule 12), and the batch that saves it: change state `unknown`
/// (kind `modified`: whether it would have created the file isn't known), one check `readback`,
/// `inconclusive`, with [`cut_off_note`], naming what [`noted`] says. Touching that marks older
/// evidence of it `may_have_changed`, evidence saved after the change too, which errs on the safe
/// side (rule 16).
fn cut_off_batch(
    daemon: &DaemonState,
    project: &Project,
    note_id: Option<i64>,
    note: &RunningNote,
) -> (EvidenceId, Batch) {
    let at = rfc3339(SystemTime::now());
    let id = new_id();
    let tested = noted(project, note);
    let record = EvidenceRecord {
        format_version: EVIDENCE_FORMAT_VERSION,
        id: id.clone(),
        recorded_at: at.clone(),
        kind: EvidenceKind::Readback,
        result: EvidenceResult::Inconclusive,
        operation: note.operation.clone(),
        change: Some(Change {
            resource: tested.resource.clone(),
            kind: ChangeKind::Modified,
            state: ChangeState::Unknown,
            evidence_ids: vec![id.clone()],
        }),
        tested: vec![tested.clone()],
        checks: vec![EvidenceCheck {
            name: READBACK_CHECK.to_string(),
            result: EvidenceResult::Inconclusive,
            expected: None,
            measured: None,
            note: Some(cut_off_note(&note.started_at)),
        }],
        environment: environment(daemon),
    };
    debug_assert_eq!(record.validate(), Ok(()), "{record:?}");
    let batch = Batch {
        operation: note.operation.clone(),
        at,
        touched: vec![Touched {
            tested,
            certain: false,
        }],
        records: vec![record],
        finished: note_id,
    };
    (id, batch)
}

/// `resource` as a tested item with nothing else known: a file also names its path.
fn bare(resource: &ResourceRef) -> Tested {
    Tested {
        resource: resource.clone(),
        revision: None,
        studio_id: None,
        path: (resource.kind.as_str() == FILE_KIND).then(|| resource.id.as_str().to_string()),
    }
}

/// The instance a `studio_property` belongs to: its ID up to the last `#` (decision 0012 rule 9).
fn instance_of(resource: &ResourceRef) -> Option<Tested> {
    if resource.kind.as_str() != PROPERTY_KIND {
        return None;
    }
    let (instance, _) = resource.id.as_str().rsplit_once('#')?;
    Some(bare(&ResourceRef {
        kind: ResourceKind::parse(INSTANCE_KIND).expect("a valid kind"),
        id: ResourceId::parse(instance).ok()?,
    }))
}

/// `check` with `expected` and `measured` over 1 KiB of JSON stored as their digest (decision
/// 0012 rule 2, the rule 1.11 uses).
fn capped(check: &EvidenceCheck) -> EvidenceCheck {
    let digest = |value: &Option<Value>| value.as_ref().map(digest_long_value);
    EvidenceCheck {
        expected: digest(&check.expected),
        measured: digest(&check.measured),
        ..check.clone()
    }
}

/// Why a result has no evidence when a stopping daemon had to answer while it was being saved. The
/// daemon goes on with that until it exits, so whether it is saved in the end isn't known here.
const NOT_SAVED_YET: &str = "not in the time a stopping daemon has; if it still was saved after \
                             this answer, evidence.list shows it";

/// `result` when its records couldn't be saved (decision 0012 rule 7), because of `why`: no evidence IDs, every
/// `verified` is `synced` in `changes` and where the output repeats it, and a warning says why,
/// adding that the change was made only when something was applied. The status, revisions and
/// acknowledgement stay; no change is refused for this.
fn unsaved(mut result: OperationResult, made: &[Made], why: &dyn fmt::Display) -> OperationResult {
    result.evidence_ids.clear();
    for change in &mut result.changes {
        change.evidence_ids.clear();
        if change.state == ChangeState::Verified {
            change.state = ChangeState::Synced;
        }
    }
    if let Some(output) = result.output.as_mut() {
        let verified = Value::from("verified");
        for pointer in made
            .iter()
            .filter_map(|m| m.draft.as_ref()?.state_in_output.as_deref())
        {
            if let Some(state) = output.pointer_mut(pointer)
                && *state == verified
            {
                *state = Value::from("synced");
            }
        }
    }
    // The store's own text names `.betterstudio/evidence.db`, never an absolute path. A result
    // replaced as inconsistent has nothing applied: its changes are `unknown`.
    let made_it = if result.changes.iter().any(|c| c.state.is_applied()) {
        " The change itself was made."
    } else {
        ""
    };
    result.warnings.push(Warning {
        message: format!(
            "The evidence for this change couldn't be saved ({why}), so nothing here is reported \
             as verified.{made_it}"
        ),
        resource: None,
    });
    finalize(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resource(kind: &str, id: &str) -> ResourceRef {
        ResourceRef {
            kind: ResourceKind::parse(kind).unwrap(),
            id: ResourceId::parse(id).unwrap(),
        }
    }

    #[test]
    fn a_property_touches_its_instance() {
        let property = resource("studio_property", "<studio-id-1>:54312ab6#Transparency");
        let instance = instance_of(&property).unwrap();
        assert_eq!(
            instance.resource,
            resource("studio_instance", "<studio-id-1>:54312ab6")
        );
        assert_eq!(instance_of(&resource("file", "src/a#b.luau")), None);
        assert_eq!(
            bare(&resource("file", "src/a.luau")).path.as_deref(),
            Some("src/a.luau")
        );
        assert_eq!(bare(&property).path, None);
    }

    #[test]
    fn new_ids_are_ev_and_32_hex_digits() {
        let id = new_id();
        let hex = id.as_str().strip_prefix("ev-").unwrap();
        assert_eq!(hex.len(), 32);
        assert!(
            hex.chars()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
        );
        assert_ne!(new_id(), id);
    }
}
