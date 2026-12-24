//! The `evidence.*` operations (decision 0012 rules 10 and 11):
//!
//! - `evidence.list` reads only the store, newest first. It says what is known to be stale and
//!   never that anything is `current`. First it turns the running notes another daemon run left
//!   into records of changes whose outcome was never saved (decision 0012 rule 12); if that
//!   fails, it still lists, with a warning.
//! - `evidence.inspect` looks before it answers. A record already marked stale is `stale`, with
//!   its mark, and nothing is read. Otherwise each tested item is looked at now: a file is hashed
//!   (inside the session's scope), an instance at a `studio:<run>:<n>` revision goes through the
//!   Studio adapter's `still_at` (at most one `inspect_instance`), and Studio's copy of a script is
//!   read back, with its integration when that check passed before. Anything changed or gone makes
//!   the record `stale`, and the mark is saved; otherwise anything BetterStudio can't tell makes it
//!   `unconfirmed`, as does having tested nothing. Only a record whose every item was read just now
//!   and is the same is `current`.
//!
//! Both are `read_only`: a stale mark, or the record of a change cut off by a crash, is
//! BetterStudio's own note of what it saw. Neither calls `execute_luau`, changes an adapter
//! baseline or revision, or settles a write in doubt, with one exception: when Studio answers "not
//! connected" while `inspect` reads a script back, that Studio's baselines are dropped, as on every
//! Studio read (0007 rule 6, 0012 rule 10). Neither needs an editor: without Studio, `inspect`
//! answers `unconfirmed`. A store that can't be used is `internal`, `details.reason`
//! `evidence_store`, in the store's own words, which name `.betterstudio/evidence.db` and never an
//! absolute path. One record this version can't read (a later version's, a damaged or a planted
//! one) doesn't make the store unusable: `list` leaves it out and a warning says how many there
//! are, and `inspect` of it fails the same way as above.

use std::time::{Duration, SystemTime};

use betterstudio_adapter_filesystem::revision::STUDIO_TEXT_REVISION_PREFIX;
use betterstudio_adapter_filesystem::{file_revision, studio_text_revision};
use betterstudio_adapter_studio::StillAt;
use betterstudio_adapter_studio::read::is_zero_id;
use betterstudio_adapter_studio::scripts::Integration;
use betterstudio_protocol::time::rfc3339;
use betterstudio_protocol::{
    DurationClass, ErrorCode, EvidenceId, EvidenceRecord, EvidenceResult, OperationError,
    ResourceRef, Revision, SideEffects, StaleMark, StaleReason, Tested, Warning,
};
use betterstudio_verification::{Filter, StoreError, fold_file};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::sync::scripts::{Readback, details_str, read_file};
use crate::permissions::FILE_KIND;
use crate::registry::{Context, Handler, OperationInfo, Outcome, Registry};

/// `evidence.list`'s `limit` when it is left out.
pub const DEFAULT_LIMIT: u32 = 20;
/// The most `limit` may be.
pub const MAX_LIMIT: u32 = 200;

/// The kind of a Studio instance, and so of Studio's copy of a script, in a record's `tested`.
const INSTANCE_KIND: &str = "studio_instance";
/// The check `sync.write_script` records once Studio's text matches (decision 0012 rule 5):
/// whether the script is integrated, with the class and run context expected.
const INTEGRATION_CHECK: &str = "integration";

/// The time `evidence.inspect` keeps back from its deadline for the store, after looking at
/// Studio: saving a mark and reading the record again, each waiting at most 2 s for a lock
/// (decision 0012 rule 8).
const STORE_TIME: Duration = Duration::from_secs(5);

/// Adds the `evidence.*` operations to `registry`.
pub(crate) fn register(registry: &mut Registry) {
    registry.add(EvidenceList);
    registry.add(EvidenceInspect);
}

/// What `evidence.list` takes.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListInput {
    /// Only records that tested this file: a path relative to the project folder, inside the
    /// session's scope.
    #[serde(default)]
    pub file: Option<String>,
    /// Only records with this result.
    #[serde(default)]
    pub result: Option<EvidenceResult>,
    /// At most this many entries, 1 to 200; default 20.
    #[serde(default)]
    #[schemars(range(min = 1, max = 200))]
    pub limit: Option<u32>,
}

/// What `evidence.list` returns.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct ListOutput {
    /// The matching records, newest first, at most `limit`.
    pub entries: Vec<ListEntry>,
    /// How many records match, past the limit too. One this version can't read isn't counted: a
    /// warning says how many of those the project has.
    pub total: u64,
}

/// One record in `evidence.list`.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct ListEntry {
    /// The record as it was saved.
    pub record: EvidenceRecord,
    /// The mark that made it stale, when it has one. Without one, nothing is known either way:
    /// `evidence.inspect` looks.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stale: Option<StaleMark>,
}

/// `evidence.list`: the project's evidence records from the store alone.
#[derive(Debug, Clone, Copy)]
pub struct EvidenceList;

impl Handler for EvidenceList {
    type Input = ListInput;
    type Output = ListOutput;

    fn info(&self) -> OperationInfo {
        OperationInfo {
            name: "evidence.list",
            version: 1,
            description: "Lists this project's evidence records, newest first: what each change \
                          BetterStudio made was tested on, at which revision, and how each check \
                          came out (pass, fail, blocked, inconclusive, not_run), with the mark \
                          that made a record stale when it has one. Filters by file \
                          (project-relative path) and result; limit 1 to 200, default 20. A \
                          change an earlier daemon run started and never confirmed (it stopped \
                          first) is listed as an inconclusive record. A record this version can't \
                          read is left out, and a warning says how many there are. Reads only the \
                          store, so it never says a record is current: evidence.inspect looks.",
            side_effects: SideEffects::ReadOnly,
            duration: DurationClass::Instant,
            cost: "Reads .betterstudio/evidence.db, where it may save the records of changes an \
                   earlier daemon run never confirmed; never calls Studio or reads project files.",
            needs_editor: false,
            deadline_seconds: Some(10),
        }
    }

    fn run(
        &self,
        ctx: &Context<'_>,
        input: ListInput,
    ) -> Result<Outcome<ListOutput>, OperationError> {
        let session = ctx.project_session()?;
        let limit = input.limit.unwrap_or(DEFAULT_LIMIT);
        if !(1..=MAX_LIMIT).contains(&limit) {
            return Err(OperationError {
                code: ErrorCode::InvalidRequest,
                message: format!("limit is 1 to {MAX_LIMIT}"),
                resource: None,
                details: Some(json!({ "reason": "limit_out_of_range", "limit": limit })),
                retriable: false,
            });
        }
        // Named as records name files: relative to the project folder, with `/`.
        let file = match &input.file {
            Some(path) => Some(ctx.resolve_path(path)?.relative_string()),
            None => None,
        };
        // Changes another daemon run left without an outcome become records first, so they are
        // listed (decision 0012 rule 12). If some can't, the list still answers, with a warning.
        let unsettled = crate::evidence::settle_cut_off(ctx.daemon(), session.project()).err();
        let page = ctx
            .daemon()
            .evidence(session.project())
            .list(&Filter {
                file,
                result: input.result,
                limit,
            })
            .map_err(store_error)?;
        let mut outcome = Outcome::output(ListOutput {
            entries: page
                .entries
                .into_iter()
                .map(|stored| ListEntry {
                    record: stored.record,
                    stale: stored.stale,
                })
                .collect(),
            total: page.total,
        });
        outcome
            .warnings
            .extend(unsettled.map(|unsettled| unsettled.warning()));
        let unreadable = crate::evidence::unreadable_records(page.unreadable);
        outcome.warnings.extend(unreadable.map(|message| Warning {
            message,
            resource: None,
        }));
        Ok(outcome)
    }
}

/// What `evidence.inspect` takes.
#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct InspectInput {
    /// The record: an ID from a change's `evidence_ids` or from `evidence.list`.
    pub id: EvidenceId,
}

/// What `evidence.inspect` returns.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct InspectOutput {
    /// The record as it was saved.
    pub record: EvidenceRecord,
    /// The mark the store keeps for it, when it has one: the first, which nothing removes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stale: Option<StaleMark>,
    /// Whether it still holds, as found now.
    pub freshness: Freshness,
}

/// Whether a record still holds (decision 0012 rule 11).
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct Freshness {
    /// `current`, `stale` or `unconfirmed`.
    pub state: FreshnessState,
    /// When the look began (RFC 3339, UTC). `current` is true then; a later edit isn't seen
    /// until the next look.
    pub checked_at: String,
    /// Each tested item that isn't the same, with why; for a record marked before, the mark's
    /// reason alone.
    pub reasons: Vec<FreshnessReason>,
}

/// A record's freshness.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FreshnessState {
    /// Every tested item was read just now and is the same.
    Current,
    /// Something it tested changed or is gone, so it proves nothing about the present. For good.
    Stale,
    /// BetterStudio can't tell (`reasons` says why); never `current`.
    Unconfirmed,
}

/// Why a tested item isn't confirmed the same.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct FreshnessReason {
    /// The tested item. Absent for a mark saved before, which names no item (see `stale`), and
    /// for `nothing_tested`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resource: Option<ResourceRef>,
    /// Why.
    pub reason: Reason,
}

/// Why a record is `stale` or `unconfirmed`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    /// Stale: a BetterStudio operation changed what it tested (a mark saved before).
    ChangedByOperation,
    /// Stale: an operation with an unknown outcome touched what it tested (a mark saved before).
    MayHaveChanged,
    /// Stale: it is different now.
    ChangedOutside,
    /// Stale: it is missing now.
    Gone,
    /// Unconfirmed: the file is outside this session's scope or the project, so it wasn't read.
    OutOfScope,
    /// Unconfirmed: the file couldn't be read.
    FileUnreadable,
    /// Unconfirmed: the instance's revision comes from before the daemon restarted.
    DaemonRestarted,
    /// Unconfirmed: the daemon no longer holds the instance at that revision (not read in this
    /// run, or dropped since).
    NotTracked,
    /// Unconfirmed: a write to the instance has an unknown outcome that no read has settled, or
    /// is still running.
    InDoubt,
    /// Unconfirmed: Studio couldn't be read.
    StudioUnavailable,
    /// Unconfirmed: the script's Studio path names several instances, so which one the record
    /// tested can't be told.
    StudioAmbiguous,
    /// Unconfirmed: it was saved without a revision, or without what it takes to look again.
    NoRevision,
    /// Unconfirmed: the record names nothing it tested, so there is nothing to look at. No record
    /// BetterStudio saves is like that, and the store reads none that is: a second check.
    NothingTested,
}

impl From<StaleReason> for Reason {
    fn from(reason: StaleReason) -> Self {
        match reason {
            StaleReason::ChangedByOperation => Reason::ChangedByOperation,
            StaleReason::MayHaveChanged => Reason::MayHaveChanged,
            StaleReason::ChangedOutside => Reason::ChangedOutside,
            StaleReason::Gone => Reason::Gone,
        }
    }
}

/// What looking at one tested item found.
enum Look {
    /// Read just now, and the same.
    Same,
    /// Changed or gone (`changed_outside` or `gone`).
    Stale(StaleReason),
    /// Can't tell.
    Unconfirmed(Reason),
}

/// `evidence.inspect`: one record, and whether it still holds.
#[derive(Debug, Clone, Copy)]
pub struct EvidenceInspect;

impl Handler for EvidenceInspect {
    type Input = InspectInput;
    type Output = InspectOutput;

    fn info(&self) -> OperationInfo {
        OperationInfo {
            name: "evidence.inspect",
            version: 1,
            description: "Shows one evidence record by ID and whether it still holds, looking \
                          again first: current (every file and Studio instance it tested was \
                          read just now and is the same), stale (something it tested changed or \
                          is gone; the mark is saved and stays, even if the old content comes \
                          back) or unconfirmed (BetterStudio can't tell: Studio unreachable, the \
                          daemon restarted since, a write in doubt, or nothing to look at \
                          again), with a reason for each tested item that isn't the same. \
                          Changes nothing in the project or Studio and never settles a write in \
                          doubt.",
            side_effects: SideEffects::ReadOnly,
            duration: DurationClass::Seconds,
            cost: "Reads .betterstudio/evidence.db, where it may save a stale mark. For a record \
                   not yet stale, reads each file it tested, and calls Studio's MCP server once \
                   (inspect_instance) per tested instance and three times (inspect_instance, \
                   search_game_tree, script_read) per tested script; no execute_luau, so no undo \
                   waypoint. Starts Studio's MCP server if it isn't running and an instance or a \
                   script must be read.",
            needs_editor: false,
            deadline_seconds: Some(30),
        }
    }

    fn run(
        &self,
        ctx: &Context<'_>,
        input: InspectInput,
    ) -> Result<Outcome<InspectOutput>, OperationError> {
        let session = ctx.project_session()?;
        let store = ctx.daemon().evidence(session.project());
        let Some(stored) = store.get(&input.id).map_err(store_error)? else {
            return Err(unknown_evidence(&input.id));
        };
        let checked_at = rfc3339(SystemTime::now());
        // Marked before: stale for good, and nothing is read.
        if let Some(mark) = stored.stale {
            return Ok(Outcome::output(InspectOutput {
                record: stored.record,
                freshness: Freshness {
                    state: FreshnessState::Stale,
                    checked_at,
                    reasons: vec![FreshnessReason {
                        resource: None,
                        reason: mark.reason.into(),
                    }],
                },
                stale: Some(mark),
            }));
        }

        // Look at each tested item, keeping time for the store afterwards.
        let looks = match crate::deadline::current() {
            Some(end) => {
                crate::deadline::within(end.checked_sub(STORE_TIME).unwrap_or(end), || {
                    look_at_all(ctx, &stored.record)
                })
            }
            None => look_at_all(ctx, &stored.record),
        };
        let (mut state, mut reasons, changed) = judge(looks);

        let mut warnings = Vec::new();
        if let Some(reason) = changed {
            // The first stale item's reason; the store keeps the first mark it gets.
            let mark = StaleMark {
                reason,
                at: checked_at.clone(),
                operation: None,
            };
            if let Err(err) = store.mark_stale(&input.id, &mark) {
                warnings.push(Warning {
                    message: format!(
                        "The stale mark for {} couldn't be saved ({err}). The record is stale \
                         all the same, but evidence.list won't show it as stale until a later \
                         evidence.inspect saves the mark.",
                        input.id
                    ),
                    resource: None,
                });
            }
        }
        // The mark the store keeps now: this one, or one a change saved meanwhile.
        let stale = match store.get(&input.id) {
            Ok(now) => now.and_then(|now| now.stale),
            Err(err) => {
                warnings.push(Warning {
                    message: format!(
                        "The evidence store couldn't be read again after the look ({err}), so a \
                         stale mark saved meanwhile may not show here."
                    ),
                    resource: None,
                });
                None
            }
        };
        if let Some(mark) = &stale
            && state != FreshnessState::Stale
        {
            state = FreshnessState::Stale;
            reasons.push(FreshnessReason {
                resource: None,
                reason: mark.reason.into(),
            });
        }
        let mut outcome = Outcome::output(InspectOutput {
            record: stored.record,
            stale,
            freshness: Freshness {
                state,
                checked_at,
                reasons,
            },
        });
        outcome.warnings = warnings;
        Ok(outcome)
    }
}

/// What the looks at a record's tested items make it (decision 0012 rule 11): `stale` when any
/// changed or is gone, otherwise `unconfirmed` when any can't be told or there are none, `current`
/// only when all of them are the same. With why for each that isn't the same, and the first stale
/// one's reason.
fn judge(
    looks: Vec<(ResourceRef, Look)>,
) -> (FreshnessState, Vec<FreshnessReason>, Option<StaleReason>) {
    let mut reasons = Vec::new();
    let mut changed = None;
    let mut unconfirmed = looks.is_empty();
    if unconfirmed {
        reasons.push(FreshnessReason {
            resource: None,
            reason: Reason::NothingTested,
        });
    }
    for (resource, look) in looks {
        let reason = match look {
            Look::Same => continue,
            Look::Stale(why) => {
                changed.get_or_insert(why);
                why.into()
            }
            Look::Unconfirmed(why) => {
                unconfirmed = true;
                why
            }
        };
        reasons.push(FreshnessReason {
            resource: Some(resource),
            reason,
        });
    }
    let state = match (changed, unconfirmed) {
        (Some(_), _) => FreshnessState::Stale,
        (None, true) => FreshnessState::Unconfirmed,
        (None, false) => FreshnessState::Current,
    };
    (state, reasons, changed)
}

/// Each tested item of `record`, with what looking at it now found.
fn look_at_all(ctx: &Context<'_>, record: &EvidenceRecord) -> Vec<(ResourceRef, Look)> {
    record
        .tested
        .iter()
        .map(|item| (item.resource.clone(), look_at(ctx, record, item)))
        .collect()
}

/// Looks at one tested item now (decision 0012 rule 11's table).
fn look_at(ctx: &Context<'_>, record: &EvidenceRecord, item: &Tested) -> Look {
    let Some(revision) = &item.revision else {
        return Look::Unconfirmed(Reason::NoRevision);
    };
    match item.resource.kind.as_str() {
        FILE_KIND => file(ctx, item.resource.id.as_str(), revision),
        INSTANCE_KIND if revision.as_str().starts_with(STUDIO_TEXT_REVISION_PREFIX) => {
            script_copy(ctx, record, item, revision)
        }
        INSTANCE_KIND => instance(ctx, item, revision),
        // Nothing BetterStudio records today; nothing it knows how to look at again.
        _ => Look::Unconfirmed(Reason::NoRevision),
    }
}

/// A file at `revision`: hashed now, through the session's scope.
///
/// Records name files relative to the project folder (only its files map to scripts, and
/// `sync.write_script` asserts so). A path that resolves into another root, such as an extra root
/// nested in the project folder, can't be told from a file named the same relative to that root,
/// so it is never read: `out_of_scope`.
fn file(ctx: &Context<'_>, path: &str, revision: &Revision) -> Look {
    let Ok(scoped) = ctx.resolve_path(path) else {
        return Look::Unconfirmed(Reason::OutOfScope);
    };
    // The file the record names: in the project folder, the same path as this OS compares paths.
    if scoped.root_index() != 0 || fold_file(&scoped.relative_string()) != fold_file(path) {
        return Look::Unconfirmed(Reason::OutOfScope);
    }
    match read_file(scoped.path()) {
        Ok(None) => Look::Stale(StaleReason::Gone),
        Ok(Some(bytes)) if file_revision(&bytes) == *revision => Look::Same,
        Ok(Some(_)) => Look::Stale(StaleReason::ChangedOutside),
        Err(_) => Look::Unconfirmed(Reason::FileUnreadable),
    }
}

/// An instance at a `studio:<run>:<n>` revision, through the adapter's `still_at`.
fn instance(ctx: &Context<'_>, item: &Tested, revision: &Revision) -> Look {
    let (Some(studio_id), Some(path)) = (&item.studio_id, &item.path) else {
        return Look::Unconfirmed(Reason::NoRevision);
    };
    // Its resource is `<studio_id>:<uniqueId>` (0007 rule 8); one read without a `uniqueId`
    // (`<studio_id>:path=…`) is never written, so it has no evidence at a revision to check.
    let Some(unique_id) = item
        .resource
        .id
        .as_str()
        .strip_prefix(studio_id.as_str())
        .and_then(|rest| rest.strip_prefix(':'))
        .filter(|uid| !uid.is_empty() && !uid.starts_with("path="))
    else {
        return Look::Unconfirmed(Reason::NotTracked);
    };
    let host = ctx.daemon().studio();
    let adapter = host.adapter();
    let look = async { Ok(adapter.still_at(studio_id, path, unique_id, revision).await) };
    let look = adapter.read_before_the_daemon_stops(Some(studio_id), look);
    match host.run(look).and_then(|look| look) {
        Ok(StillAt::Same) => Look::Same,
        Ok(StillAt::Moved) => Look::Stale(StaleReason::ChangedOutside),
        Ok(StillAt::Gone) => Look::Stale(StaleReason::Gone),
        Ok(StillAt::DaemonRestarted) => Look::Unconfirmed(Reason::DaemonRestarted),
        Ok(StillAt::NotTracked) => Look::Unconfirmed(Reason::NotTracked),
        Ok(StillAt::InDoubt) => Look::Unconfirmed(Reason::InDoubt),
        Ok(StillAt::Unreadable(_)) | Err(_) => Look::Unconfirmed(Reason::StudioUnavailable),
    }
}

/// Studio's copy of a script at a text revision: read back now, and, when the record's
/// `integration` check passed, whether it is still integrated as that check expected. Something
/// that isn't a script at its path is `gone`; several instances there are `studio_ambiguous`.
fn script_copy(
    ctx: &Context<'_>,
    record: &EvidenceRecord,
    item: &Tested,
    revision: &Revision,
) -> Look {
    let (Some(studio_id), Some(path)) = (&item.studio_id, &item.path) else {
        return Look::Unconfirmed(Reason::NoRevision);
    };
    let source = match Readback::read(ctx.daemon().studio(), studio_id, path) {
        Readback::Script(source) => source,
        Readback::Missing => return Look::Stale(StaleReason::Gone),
        Readback::Failed(err) => {
            return match details_str(&err, "reply").or(details_str(&err, "reason")) {
                Some("not_a_script") => Look::Stale(StaleReason::Gone),
                Some("ambiguous_path") => Look::Unconfirmed(Reason::StudioAmbiguous),
                _ => Look::Unconfirmed(Reason::StudioUnavailable),
            };
        }
    };
    // Before anything is compared: the running game's copy says nothing about the place's.
    if source.unique_id.as_deref().is_some_and(is_zero_id) {
        return Look::Unconfirmed(Reason::StudioUnavailable);
    }
    if studio_text_revision(&source.source) != *revision {
        return Look::Stale(StaleReason::ChangedOutside);
    }
    let Some(integration) = record
        .checks
        .iter()
        .find(|check| check.name == INTEGRATION_CHECK && check.result == EvidenceResult::Pass)
    else {
        return Look::Same;
    };
    let expected = integration.expected.as_ref();
    let Some(class) = expected
        .and_then(|e| e.get("class"))
        .and_then(Value::as_str)
    else {
        return Look::Unconfirmed(Reason::NoRevision);
    };
    let run_context = expected
        .and_then(|e| e.get("run_context"))
        .and_then(Value::as_str);
    match source.integration(class, run_context) {
        Ok(Integration::Integrated) => Look::Same,
        Ok(Integration::NotIntegrated { .. }) => Look::Stale(StaleReason::ChangedOutside),
        Err(_) => Look::Unconfirmed(Reason::StudioUnavailable),
    }
}

/// An unusable store, or a record this version can't read (decision 0012 rule 8): `internal`, in
/// the store's own words.
fn store_error(err: StoreError) -> OperationError {
    OperationError {
        code: ErrorCode::Internal,
        message: match &err {
            StoreError::Unreadable(_) => format!("This record can't be shown: {err}."),
            _ => format!("The evidence store can't be used: {err}."),
        },
        resource: None,
        details: Some(json!({ "reason": "evidence_store" })),
        retriable: err == StoreError::Busy,
    }
}

/// An ID the store doesn't hold (decision 0012 rule 11).
fn unknown_evidence(id: &EvidenceId) -> OperationError {
    OperationError {
        code: ErrorCode::InvalidRequest,
        message: format!(
            "This project's evidence store has no record {id}; evidence.list shows the records it \
             holds."
        ),
        resource: None,
        details: Some(json!({ "reason": "unknown_evidence", "id": id })),
        retriable: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: &str) -> ResourceRef {
        serde_json::from_value(json!({ "kind": "file", "id": id })).unwrap()
    }

    #[test]
    fn a_record_is_current_only_when_every_item_was_looked_at_and_is_the_same() {
        let judged = |looks: Vec<Look>| {
            let (state, reasons, changed) = judge(
                looks
                    .into_iter()
                    .enumerate()
                    .map(|(i, look)| (item(&format!("src/{i}.luau")), look))
                    .collect(),
            );
            let reasons: Vec<(Option<String>, Reason)> = reasons
                .into_iter()
                .map(|r| (r.resource.map(|r| r.id.as_str().to_string()), r.reason))
                .collect();
            (state, reasons, changed)
        };
        assert_eq!(
            judged(vec![Look::Same, Look::Same]),
            (FreshnessState::Current, vec![], None)
        );
        assert_eq!(
            judged(vec![
                Look::Unconfirmed(Reason::OutOfScope),
                Look::Stale(StaleReason::Gone)
            ]),
            (
                FreshnessState::Stale,
                vec![
                    (Some("src/0.luau".to_string()), Reason::OutOfScope),
                    (Some("src/1.luau".to_string()), Reason::Gone)
                ],
                Some(StaleReason::Gone)
            )
        );
        // Nothing to look at is never current.
        assert_eq!(
            judged(vec![]),
            (
                FreshnessState::Unconfirmed,
                vec![(None, Reason::NothingTested)],
                None
            )
        );
    }
}
