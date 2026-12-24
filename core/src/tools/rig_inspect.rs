//! `rig.inspect`: lists the joints of a rig in the open place and names what is wrong with it. The
//! Studio side is `betterstudio_adapter_studio::rig`, and what makes a fault is in
//! `betterstudio_toolkit::rig`.

use betterstudio_adapter_studio::capture::Place;
use betterstudio_adapter_studio::rig::{RigRead, RigRequest};
use betterstudio_protocol::{DurationClass, OperationError};
use betterstudio_toolkit::rig::Rig;
use schemars::JsonSchema;
use serde::Serialize;

use super::{STUDIO, STUDIO_ID_BYTES, Tool, ToolInfo, ToolRun, check_text};

/// The longest path it takes, in bytes: `studio.read`'s.
const PATH_BYTES: usize = 1024;

/// The tool.
#[derive(Debug, Clone, Copy)]
pub struct RigInspect;

/// What `rig.inspect` returns.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct RigAnswer {
    /// The Studio it was read in.
    pub studio_id: String,
    /// Studio's build.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub studio_build: Option<String>,
    /// The open place.
    pub place: Place,
    /// The inspected instance's full path, as Studio spells it. The place's own words, so data.
    pub path: String,
    /// Its class.
    pub class_name: String,
    /// When it was read, as RFC 3339 in UTC, by this computer's clock.
    pub read_at: String,
    /// What it is made of and what is wrong with it.
    #[serde(flatten)]
    pub rig: Rig,
}

impl Tool for RigInspect {
    type Input = RigRequest;
    type Output = RigAnswer;

    fn info(&self) -> ToolInfo {
        ToolInfo {
            name: "rig.inspect",
            version: 1,
            // MCP's list of tools has the first sentence alone; `describe_operation` has it all.
            description: "Lists the joints of a rig in the open place, as it is edited, with what \
                          each connects and what is wrong with them, or says it isn't a rig. It \
                          reads Motor6D, Bone and AnimationConstraint joints. During a playtest it \
                          still reads the place as it is edited, not the running game. It can't tell \
                          several machines grouped in one model, or fixed to something they share such \
                          as a map, from one rig, and may then call them badly joined or named: \
                          `may_be_several` warns when there is a sign of that, though its absence proves nothing, and each machine's own \
                          model is the one to inspect. It doesn't see a joint kept outside the \
                          inspected model, so what only that joint holds is called `not_connected` or \
                          `missing_joint`. A machine that only stands beside something anchored is called `not_connected` too: don't weld or anchor it on that alone. It doesn't judge where joints sit, how a mesh is skinned, or \
                          animations.",
            duration: DurationClass::Seconds,
            cost: "One execute_luau call, which empties that Studio's Redo. Waits its turn behind the \
                   live edits, test runs and captures there.",
            needs: &[(
                STUDIO,
                "Roblox Studio with the place open and its MCP server on.",
            )],
            changes: &[(
                "undo_waypoints",
                "Whatever the person could still Redo in Studio is lost. The undo history may get an \
                 \"Assistant\" step that changes nothing: on a Mac there was none, or one for \
                 a whole series of calls. On Windows nobody has counted.",
            )],
            time_seconds: 60,
            file_bytes: None,
        }
    }

    fn check(&self, input: &RigRequest) -> Result<(), OperationError> {
        check_text("studio_id", &input.studio_id, STUDIO_ID_BYTES)?;
        check_text("path", &input.path, PATH_BYTES)
    }

    fn run(&self, run: &ToolRun<'_>, input: RigRequest) -> Result<RigAnswer, OperationError> {
        let ended = |error| match run.check_time() {
            Err(end) => end,
            Ok(()) => error,
        };
        let read = read(run, &input).map_err(ended)?;
        run.check_time()?;
        // Studio's turn is over by now. This takes at most a moment (toolkit/src/rig.rs).
        let rig = read.judge(&input).map_err(ended)?;
        run.check_time()?;
        if read.in_playtest {
            run.warn(
                "A playtest is running. This is the rig in the place as it is edited, not in the \
                 running game.",
            );
        }
        Ok(RigAnswer {
            studio_id: input.studio_id,
            studio_build: read.studio_build,
            place: read.place,
            path: read.path,
            class_name: read.class_name,
            read_at: read.read_at,
            rig,
        })
    }
}

/// Reads it in that Studio's edit turn, and gives the turn back.
fn read(run: &ToolRun<'_>, input: &RigRequest) -> Result<RigRead, OperationError> {
    let ctx = run.ctx();
    let turn = ctx.edit_turn(&input.studio_id)?;
    if let Some(waited) = turn.warning() {
        run.warn(&waited.message);
    }
    let host = ctx.daemon().studio();
    let stopped = || run.check_time().is_err();
    host.run(host.adapter().inspect_rig(input, &stopped))?
}
