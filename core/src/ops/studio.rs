//! The `studio.*` operations (decision 0007 rule 12, decision 0013 rule 2): `studio.probe`,
//! `studio.read`, `studio.set_properties` and `studio.run_tests`, each a thin handler over the
//! daemon's one [`StudioAdapter`].
//!
//! Handlers are sync and run on tokio's blocking pool (the channel's `spawn_blocking`); the
//! adapter is async, so a handler waits on it through the daemon's runtime handle
//! ([`StudioHost::run`]), never by starting a second runtime (roadmap 1.3 plan, Conventions).

use std::future::Future;

use betterstudio_adapter_studio::connection::deadline;
use betterstudio_adapter_studio::{
    ProbeReport, ReadOutput, ReadRequest, RunTestsOutput, RunTestsRequest, SetPropertiesOutput,
    SetPropertiesRequest, StudioAdapter,
};
use betterstudio_protocol::{DurationClass, ErrorCode, OperationError, SideEffects};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::json;
use tokio::runtime::Handle;

use crate::registry::{Context, Handler, OperationInfo, Outcome, Registry};

/// Adds the `studio.*` operations to `registry`.
pub(crate) fn register(registry: &mut Registry) {
    registry.add(StudioProbe);
    registry.add(StudioRead);
    registry.add(StudioSetProperties);
    registry.add(StudioRunTests);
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
        Ok(Outcome {
            output: Some(written.output),
            changes: written.changes,
            warnings: written.warnings,
            errors: written.errors,
            revision_before: written.revision_before,
            revision_after: written.revision_after,
            acknowledgement: written.acknowledgement,
            evidence_ids: Vec::new(),
        })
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
                   two execute_luau calls, the first of which adds one undo waypoint. Other \
                   operations wait for it meanwhile. A dry run calls nothing.",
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
        let done = host.run(host.adapter().run_tests(&input, ctx.dry_run()))??;
        Ok(Outcome {
            warnings: done.warnings,
            ..Outcome::output(done.output)
        })
    }
}
