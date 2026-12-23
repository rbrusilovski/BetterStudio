//! The `studio.*` operations (decision 0007 rule 12, decision 0013 rule 2): `studio.probe`,
//! `studio.read`, `studio.set_properties` and `studio.run_tests`, each a thin handler over the
//! daemon's one [`StudioAdapter`].
//!
//! Handlers are sync and run on tokio's blocking pool (the channel's `spawn_blocking`); the
//! adapter is async, so a handler waits on it through the daemon's runtime handle
//! ([`StudioHost::run`]), never by starting a second runtime (roadmap 1.3 plan, Conventions).

use std::future::Future;

use betterstudio_adapter_studio::connection::deadline;
use betterstudio_adapter_studio::errors::tests_not_started;
use betterstudio_adapter_studio::probe::ProbePart;
use betterstudio_adapter_studio::{
    ProbeReport, ReadOutput, ReadRequest, ReadbackCheck, RunTestsOutput, RunTestsRequest,
    SetPropertiesOutput, SetPropertiesRequest, StudioAdapter, WriteOutcome,
};
use betterstudio_protocol::{
    ChangeState, DurationClass, ErrorCode, EvidenceCheck, EvidenceKind, EvidenceResult,
    OperationError, SideEffects, Tested, Warning,
};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;
use tokio::runtime::Handle;

use crate::evidence::EvidenceDraft;
use crate::registry::{Context, Handler, OperationInfo, Outcome, Registry};

/// Adds the `studio.*` operations to `registry`.
pub(crate) fn register(registry: &mut Registry) {
    registry.add(StudioProbe);
    registry.add(StudioRead);
    registry.add(StudioSetProperties);
    registry.add(StudioRunTests);
}

/// The daemon's Studio adapter and the runtime its handlers wait on. Handlers of several agents run
/// side by side; those that edit a Studio take its turn first
/// ([`Context::edit_turn`], decision 0014 rule 4). Created with the daemon;
/// Studio's server starts only when a `studio.*` operation first needs it (0007 rule 1).
pub struct StudioHost {
    adapter: StudioAdapter,
    runtime: Option<Handle>,
}

impl std::fmt::Debug for StudioHost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StudioHost").finish_non_exhaustive()
    }
}

impl StudioHost {
    /// Hosts `adapter`, waiting on the runtime this is called in, if any.
    pub fn new(adapter: StudioAdapter) -> Self {
        Self {
            adapter,
            runtime: Handle::try_current().ok(),
        }
    }

    /// Hosts an adapter that launches Studio's server as 0007 rule 2 says for this machine
    /// (this OS's command, or `BETTERSTUDIO_STUDIO_MCP`). Starts nothing.
    pub fn from_env() -> Self {
        Self::new(StudioAdapter::from_env())
    }

    /// The adapter.
    pub fn adapter(&self) -> &StudioAdapter {
        &self.adapter
    }

    /// Runs `future` to completion on the daemon's runtime, from a handler on the blocking pool,
    /// within the current phase's deadline ([`crate::deadline`]).
    /// `internal` if there is no runtime (a handler called outside the daemon).
    pub fn run<F: Future>(&self, future: F) -> Result<F::Output, OperationError> {
        let handle = match &self.runtime {
            Some(handle) => handle.clone(),
            None => Handle::try_current().map_err(|_| OperationError {
                code: ErrorCode::Internal,
                message: "the Studio adapter needs the daemon's async runtime, and there is none"
                    .into(),
                resource: None,
                details: None,
                retriable: false,
            })?,
        };
        // The operation's deadline, if the dispatcher (or the handler) set one, caps every Studio
        // call inside (decision 0010 rule 16).
        Ok(match crate::deadline::current() {
            Some(end) => handle.block_on(deadline::within(end, future)),
            None => handle.block_on(future),
        })
    }
}

/// What `studio.probe` takes.
#[derive(Debug, Clone, Default, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProbeInput {
    /// A Studio from an earlier probe, to also read its build, place and fixture marker. Costs
    /// one undo waypoint in that Studio.
    #[serde(default)]
    pub studio_id: Option<String>,
}

/// `studio.probe`: what Studio can do right now (§13.2, §23).
#[derive(Debug, Clone, Copy)]
pub struct StudioProbe;

impl Handler for StudioProbe {
    type Input = ProbeInput;
    type Output = ProbeReport;

    fn info(&self) -> OperationInfo {
        OperationInfo {
            name: "studio.probe",
            version: 1,
            description: "Reports Studio's MCP server, whether its tools still match what \
                          BetterStudio was built against, the open Studios, and which studio.* \
                          operations are ready; with a studio_id, also that Studio's build, place \
                          and whether it is a fixture copy.",
            side_effects: SideEffects::ReadOnly,
            duration: DurationClass::Seconds,
            cost: "Starts Studio's MCP server if it isn't running. With a studio_id, one \
                   execute_luau call, which adds one undo waypoint in that Studio and waits its \
                   turn behind any live edit there, at most 10 s; without, none.",
            needs_editor: false,
            deadline_seconds: Some(30),
        }
    }

    fn run(
        &self,
        ctx: &Context<'_>,
        input: ProbeInput,
    ) -> Result<Outcome<ProbeReport>, OperationError> {
        let host = ctx.daemon().studio();
        let adapter = host.adapter();
        let named = input.studio_id.as_deref();
        let probe = async { Ok(adapter.probe_without_luau(named).await) };
        let mut report = host.run(adapter.read_before_the_daemon_stops(named, probe))??;
        let mut warnings = Vec::new();
        if let Some(studio_id) = named
            && report.studio.is_none()
        {
            // Reading a Studio's build runs Luau in it, so that call takes the Studio's turn (0014
            // rule 4). The rest of the probe doesn't.
            report.add_studio(match ctx.edit_turn(studio_id) {
                Ok(turn) => {
                    warnings.extend(turn.warning());
                    let details = async { Ok(adapter.studio_details(studio_id).await) };
                    let details = adapter.read_before_the_daemon_stops(named, details);
                    host.run(details)?.unwrap_or_else(ProbePart::err)
                }
                Err(why) => ProbePart::err(why),
            });
        }
        Ok(Outcome {
            warnings,
            ..Outcome::output(report)
        })
    }
}

/// `studio.read` v2: one instance's properties, with a revision (0007 rules 8 and 9), and which
/// properties changed since the last read or a named revision (decision 0011 rule 11). v1 is
/// removed.
#[derive(Debug, Clone, Copy)]
pub struct StudioRead;

impl Handler for StudioRead {
    type Input = ReadRequest;
    type Output = ReadOutput;

    fn info(&self) -> OperationInfo {
        OperationInfo {
            name: "studio.read",
            version: 2,
            description: "Reads one instance's properties by dot path in a named Studio, records \
                          them as the baseline later writes are checked against, and returns its \
                          revision. When anything changed since you last read or edited it in \
                          this session, lists each changed property with its value before and \
                          after (changed_properties), whoever changed it; with since_revision, \
                          lists what changed since that revision instead. When BetterStudio no \
                          longer knows what it was then, it says since_revision_unknown. Each \
                          CLI command is a session of its own: pass since_revision there. A path \
                          that names more than one instance is refused. On an instance whose last \
                          write was cut off, also says per property whether that write landed \
                          (settled).",
            side_effects: SideEffects::ReadOnly,
            duration: DurationClass::Instant,
            cost: "Two calls to Studio's MCP server (inspect_instance, search_game_tree), up to \
                   six when other agents' reads and edits overtake them; no undo waypoint.",
            needs_editor: true,
            deadline_seconds: Some(30),
        }
    }

    fn run(
        &self,
        ctx: &Context<'_>,
        input: ReadRequest,
    ) -> Result<Outcome<ReadOutput>, OperationError> {
        let host = ctx.daemon().studio();
        let agent = ctx.project_session()?.revisions();
        let adapter = host.adapter();
        let read = adapter.read_for(&input, agent);
        let (output, warnings) =
            host.run(adapter.read_before_the_daemon_stops(Some(&input.studio_id), read))??;
        Ok(Outcome {
            warnings,
            ..Outcome::output(output)
        })
    }
}

/// `studio.set_properties` v2: writes properties of one instance (0007 rules 9–11), checking an
/// older `expected_revision` per property (decision 0011 rules 5–10). v1 is removed.
#[derive(Debug, Clone, Copy)]
pub struct StudioSetProperties;

impl Handler for StudioSetProperties {
    type Input = SetPropertiesRequest;
    type Output = SetPropertiesOutput;

    fn info(&self) -> OperationInfo {
        OperationInfo {
            name: "studio.set_properties",
            version: 2,
            description: "Sets properties of one instance read with studio.read in this run, \
                          checking conflicts per property: stops with stale_revision if anyone, \
                          another agent included, changed a property it sets since \
                          expected_revision (left out: since you last read or edited the \
                          instance in this session), and otherwise writes on the current \
                          revision, with a warning naming what else changed, and in rebased_from \
                          the revision you gave (conflict_scope \"instance\" stops on any change \
                          to the instance); reports per property whether it was applied and \
                          confirmed by an independent read. \
                          Refuses a script's Source or LinkedSource with permission_denied: \
                          a script's source is changed by writing its file with \
                          sync.write_script, which the project's sync tool carries into Studio. \
                          Live edits in one Studio go one at a time, in the order they came: \
                          this waits its turn, at most 20 s, then fails with timeout and nothing \
                          sent. Changes the open place; never saves it.",
            side_effects: SideEffects::ChangesProject,
            duration: DurationClass::Instant,
            cost: "One execute_luau call, which adds one undo waypoint in that Studio, plus two \
                   inspect_instance calls (before, and the readback after), up to six when \
                   other agents' reads overtake them. A dry run, or a \
                   write naming Source or LinkedSource, calls nothing.",
            needs_editor: true,
            deadline_seconds: Some(60),
        }
    }

    fn run(
        &self,
        ctx: &Context<'_>,
        input: SetPropertiesRequest,
    ) -> Result<Outcome<SetPropertiesOutput>, OperationError> {
        let host = ctx.daemon().studio();
        let adapter = host.adapter();
        if let Some(refused) = adapter.refused_unseen(&input) {
            return Ok(edited(refused, Vec::new(), None));
        }
        let agent = ctx.project_session()?.revisions();
        // What the edit is based on is settled when it arrives, before it waits for its turn: what
        // lands meanwhile counts as a change (decision 0014 rules 4 and 7).
        let arrival = adapter.arrive(&input.studio_id, &input.path, agent);
        let turn = ctx.edit_turn(&input.studio_id)?;
        let expected = ctx.request().expected_revision.as_ref();
        let written =
            host.run(adapter.set_properties_for(&input, expected, &arrival, ctx.dry_run()))?;
        let evidence = property_drafts(&input, &written);
        Ok(edited(written, evidence, turn.warning()))
    }
}

/// An edit's outcome in the adapter, as the operation's, with its `evidence` and a `warning` about
/// its wait, if any.
fn edited(
    written: WriteOutcome,
    evidence: Vec<EvidenceDraft>,
    warning: Option<Warning>,
) -> Outcome<SetPropertiesOutput> {
    let mut warnings = written.warnings;
    warnings.extend(warning);
    Outcome {
        output: Some(written.output),
        changes: written.changes,
        warnings,
        errors: written.errors,
        revision_before: written.revision_before,
        revision_after: written.revision_after,
        acknowledgement: written.acknowledgement,
        evidence,
    }
}

/// `studio.run_tests` v1: a fixture copy's own unit tests, in a playtest BetterStudio starts and
/// stops (decision 0013 rules 2 to 5). It needs `read_write` because it takes over the person's
/// Studio for a few seconds and runs the place's code; it changes nothing in the place, so it
/// reports no change, and nothing as verified.
#[derive(Debug, Clone, Copy)]
pub struct StudioRunTests;

impl Handler for StudioRunTests {
    type Input = RunTestsRequest;
    type Output = RunTestsOutput;

    /// It only tests, so it leaves no record (decision 0012 rule 5).
    fn reports_changes(&self) -> bool {
        false
    }

    fn info(&self) -> OperationInfo {
        OperationInfo {
            name: "studio.run_tests",
            version: 1,
            description: "Runs the open fixture place's own unit tests in a playtest it starts and \
                          stops, and reports pass, fail or not_run with each test's name and \
                          failure message. Runs only in a local copy of BetterStudio's fixture \
                          place (permission_denied anywhere else), and is refused while someone \
                          is playing. Says so if the playtest may still be running afterwards. \
                          Changes nothing in the place.",
            side_effects: SideEffects::ChangesProject,
            duration: DurationClass::Seconds,
            cost: "Takes over that Studio for a few seconds: one playtest started and stopped, and \
                   two execute_luau calls, the first of which adds one undo waypoint. Waits its \
                   turn behind the live edits and test runs there, at most 17 s; other operations \
                   in that Studio wait for it meanwhile. A dry run calls nothing.",
            needs_editor: true,
            deadline_seconds: Some(50),
        }
    }

    fn run(
        &self,
        ctx: &Context<'_>,
        input: RunTestsRequest,
    ) -> Result<Outcome<RunTestsOutput>, OperationError> {
        // It has no revision to compare, and ignoring one would break 0005 rule 2's promise.
        if ctx.request().expected_revision.is_some() {
            return Err(OperationError {
                code: ErrorCode::InvalidRequest,
                message: "studio.run_tests takes no expected_revision: it tests what Studio holds \
                          now. Look at a script's state with sync.check first."
                    .into(),
                resource: None,
                details: Some(json!({ "reason": "no_revision" })),
                retriable: false,
            });
        }
        let host = ctx.daemon().studio();
        let adapter = host.adapter();
        let mut turn = None;
        // A playtest takes the whole Studio over, so it takes its turn like an edit (decision 0014
        // rule 4), unless waiting can't help it. A dry run calls nothing, so it waits for nobody.
        if !ctx.dry_run() {
            host.run(adapter.refuse_tests_early(&input))??;
            turn = match ctx.edit_turn(&input.studio_id) {
                Err(_) if ctx.daemon().shutdown().is_requested() => {
                    return Err(tests_not_started(&input.studio_id));
                }
                turn => Some(turn?),
            };
        }
        let done = host.run(adapter.run_tests(&input, ctx.dry_run()))??;
        let mut warnings = done.warnings;
        warnings.extend(turn.and_then(|turn| turn.warning()));
        Ok(Outcome {
            warnings,
            ..Outcome::output(done.output)
        })
    }
}

/// One draft per property the write applied or left `unknown` (decision 0012 rule 5): it tested
/// the instance (`studio_id`, `path`) at `revision_after`, with no revision when another change in
/// the write is `unknown` (0005 R12), and has one check, named after the property, with the value
/// sent and the value read back. The verdict is the adapter's own readback comparison, taken as
/// it is: the same is `pass`, different is `fail`; not read back, or an `unknown` outcome, is
/// `inconclusive`.
fn property_drafts(request: &SetPropertiesRequest, written: &WriteOutcome) -> Vec<EvidenceDraft> {
    let Some(instance) = &written.output.resource else {
        return Vec::new();
    };
    let unknown = |state: ChangeState| state == ChangeState::Unknown;
    let any_unknown = written.changes.iter().any(|change| unknown(change.state));
    let tested = Tested {
        resource: instance.clone(),
        revision: written.revision_after.clone().filter(|_| !any_unknown),
        studio_id: Some(written.output.studio_id.clone()),
        path: Some(written.output.path.clone()),
    };
    written
        .changes
        .iter()
        .enumerate()
        .filter(|(_, change)| change.state.is_applied() || unknown(change.state))
        .filter_map(|(i, change)| {
            let property = &written.output.properties.get(i)?.property;
            let found = written.checks.get(i).cloned().flatten();
            let (result, measured, note) = match found {
                Some(ReadbackCheck::Matches(value)) => (EvidenceResult::Pass, Some(value), None),
                Some(ReadbackCheck::Differs(value)) => (EvidenceResult::Fail, Some(value), None),
                Some(ReadbackCheck::Unreadable(why)) => {
                    (EvidenceResult::Inconclusive, None, Some(why))
                }
                None => (
                    EvidenceResult::Inconclusive,
                    None,
                    Some("no readback was recorded".to_string()),
                ),
            };
            let (result, note) = if unknown(change.state) {
                let why = match note {
                    Some(why) => format!("the write's outcome is unknown; {why}"),
                    None => "the write's outcome is unknown".to_string(),
                };
                (EvidenceResult::Inconclusive, Some(why))
            } else {
                (result, note)
            };
            Some(EvidenceDraft {
                change: change.resource.clone(),
                kind: EvidenceKind::Readback,
                tested: vec![tested.clone()],
                checks: vec![EvidenceCheck {
                    name: property.clone(),
                    result,
                    expected: request
                        .properties
                        .get(property)
                        .map(|value| value.to_json()),
                    measured,
                    note,
                }],
                state_in_output: Some(format!("/properties/{i}/state")),
            })
        })
        .collect()
}
