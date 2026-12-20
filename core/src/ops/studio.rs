//! The `studio.*` operations (decision 0007 rule 12): `studio.probe`, `studio.read` and
//! `studio.set_properties`, each a thin handler over the daemon's one [`StudioAdapter`].
//!
//! Handlers are sync and run on tokio's blocking pool (the channel's `spawn_blocking`); the
//! adapter is async, so a handler waits on it through the daemon's runtime handle
//! ([`StudioHost::run`]), never by starting a second runtime (roadmap 1.3 plan, Conventions).

use std::future::Future;

use betterstudio_adapter_studio::connection::deadline;
use betterstudio_adapter_studio::{
    ProbeReport, ReadOutput, ReadRequest, ReadbackCheck, SetPropertiesOutput, SetPropertiesRequest,
    StudioAdapter, WriteOutcome,
};
use betterstudio_protocol::{
    ChangeState, DurationClass, ErrorCode, EvidenceCheck, EvidenceKind, EvidenceResult,
    OperationError, SideEffects, Tested,
};
use schemars::JsonSchema;
use serde::Deserialize;
use tokio::runtime::Handle;

use crate::evidence::EvidenceDraft;
use crate::registry::{Context, Handler, OperationInfo, Outcome, Registry};

/// Adds the `studio.*` operations to `registry`.
pub(crate) fn register(registry: &mut Registry) {
    registry.add(StudioProbe);
    registry.add(StudioRead);
    registry.add(StudioSetProperties);
}

/// The daemon's Studio adapter and the runtime its handlers wait on. Created with the daemon;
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
                   execute_luau call, which adds one undo waypoint in that Studio; without, none.",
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
        let report = host.run(host.adapter().probe(input.studio_id.as_deref()))?;
        Ok(Outcome::output(report))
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
                          revision. When anything changed since the last read, lists each changed \
                          property with its value before and after (changed_properties); with \
                          since_revision, lists what changed since that revision instead, or says \
                          since_revision_unknown when this daemon run no longer holds it. A path \
                          that names more than one instance is refused. On an instance whose last \
                          write was cut off, also says per property whether that write landed \
                          (settled).",
            side_effects: SideEffects::ReadOnly,
            duration: DurationClass::Instant,
            cost: "Two calls to Studio's MCP server (inspect_instance, search_game_tree); no undo \
                   waypoint.",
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
        let (output, warnings) = host.run(host.adapter().read_reporting(&input))??;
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
                          checking conflicts per property: stops with stale_revision if anyone \
                          changed a property it sets since expected_revision, and otherwise \
                          writes on the current revision and names it in rebased_from \
                          (conflict_scope \"instance\" stops on any change to the instance); \
                          reports per property whether it was applied and confirmed by an \
                          independent read. \
                          Refuses a script's Source or LinkedSource with permission_denied: \
                          a script's source is changed by writing its file with \
                          sync.write_script, which the project's sync tool carries into Studio. \
                          Changes the open place; never saves it.",
            side_effects: SideEffects::ChangesProject,
            duration: DurationClass::Instant,
            cost: "One execute_luau call, which adds one undo waypoint in that Studio, plus two \
                   inspect_instance calls (before, and the readback after). A dry run, or a \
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
        let expected = ctx.request().expected_revision.as_ref();
        let written = host.run(
            host.adapter()
                .set_properties(&input, expected, ctx.dry_run()),
        )?;
        let evidence = property_drafts(&input, &written);
        Ok(Outcome {
            output: Some(written.output),
            changes: written.changes,
            warnings: written.warnings,
            errors: written.errors,
            revision_before: written.revision_before,
            revision_after: written.revision_after,
            acknowledgement: written.acknowledgement,
            evidence,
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
