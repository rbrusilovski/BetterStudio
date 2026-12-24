//! Every failure the adapter meets becomes exactly one 0005 error, here and nowhere else
//! (decision 0001 rule 6, 0007 rule 7).
//!
//! Studio's reply texts go in `details.studio_text`, never in `message`: they are written for
//! an agent to act on ("Call `list_roblox_studios` …, then continue …"), and BetterStudio passes
//! them on only as data (R27).

use betterstudio_protocol::{
    ConflictReason, ConflictReport, ErrorCode, OperationError, PropertyConflict, ResourceRef,
    Revision,
};
use serde_json::{Value, json};

use crate::capture::MARK_SETTLES;
use crate::connection::{CallError, Stage, ToolReply};
use crate::contract::{ContractReport, Feature};
use crate::diff;
use crate::tools::StudioTool;

fn error(
    code: ErrorCode,
    message: impl Into<String>,
    details: Value,
    retriable: bool,
) -> OperationError {
    OperationError {
        code,
        message: message.into(),
        resource: None,
        details: Some(details),
        retriable,
    }
}

fn stage_name(stage: Stage) -> String {
    stage.to_string()
}

/// The error for a request that got no answer (0007 rule 7's launch, transport and timeout rows).
pub fn from_call_error(e: &CallError) -> OperationError {
    match e {
        CallError::Unsupported => error(
            ErrorCode::CapabilityUnavailable,
            "Roblox Studio doesn't run on this operating system, so BetterStudio can't reach it.",
            json!({ "reason": "os" }),
            false,
        ),
        CallError::Misconfigured(why) => error(
            ErrorCode::NotConnected,
            format!("Can't start Studio's MCP server: {why}."),
            json!({ "reason": "launch_misconfigured" }),
            false,
        ),
        CallError::LaunchFailed { program, detail } => error(
            ErrorCode::NotConnected,
            format!(
                "Can't start Studio's MCP server at {program}: {detail}. Is Roblox Studio installed?"
            ),
            json!({ "reason": "launch_failed", "program": program }),
            false,
        ),
        CallError::Timeout { stage, after } => error(
            ErrorCode::Timeout,
            format!(
                "Studio's MCP server didn't answer {} within {} s; BetterStudio starts a new one for the next request.",
                stage_name(*stage),
                after.as_secs()
            ),
            json!({ "stage": stage_name(*stage), "after_ms": after.as_millis() as u64 }),
            true,
        ),
        CallError::Disconnected { stage, detail } => error(
            ErrorCode::NotConnected,
            format!(
                "Lost the connection to Studio's MCP server during {}; the next request starts it again.",
                stage_name(*stage)
            ),
            json!({ "stage": stage_name(*stage), "transport": detail }),
            true,
        ),
        CallError::NoTimeLeft { stage } => error(
            ErrorCode::Timeout,
            format!(
                "The operation ran out of time before {}, so it wasn't sent.",
                stage_name(*stage)
            ),
            json!({ "stage": stage_name(*stage), "reason": "deadline" }),
            true,
        ),
        CallError::Unreadable { stage, detail } => error(
            ErrorCode::CapabilityUnavailable,
            format!(
                "Studio's MCP server answered {} with something BetterStudio can't read ({detail}).",
                stage_name(*stage)
            ),
            json!({ "stage": stage_name(*stage), "reason": "unreadable_answer" }),
            false,
        ),
        CallError::Rejected { stage, message } => error(
            ErrorCode::CapabilityUnavailable,
            format!("Studio's MCP server refused {}.", stage_name(*stage)),
            json!({ "stage": stage_name(*stage), "studio_text": message }),
            false,
        ),
    }
}

/// Whether `e` says that `tool` was asked of Studio and gave no answer in time. Running out of time
/// before asking, or while starting the server, says nothing about Studio.
pub fn went_unanswered(e: &OperationError, tool: StudioTool) -> bool {
    let detail = |name: &str| e.details.as_ref().and_then(|d| d.get(name));
    e.code == ErrorCode::Timeout
        && detail("after_ms").is_some()
        && detail("stage").and_then(Value::as_str) == Some(&stage_name(Stage::Call(tool)))
}

/// What the adapter knows about the request a reply answers, for the error's details.
#[derive(Debug, Clone, Copy, Default)]
pub struct ReplyContext<'a> {
    /// The `studio_id` the request named, if any.
    pub studio_id: Option<&'a str>,
    /// The instance path the request named, if any.
    pub path: Option<&'a str>,
}

/// The kinds of reply text 0007 rule 7 tells apart. Every pattern here was seen in a recorded
/// reply (`tests/fixtures/replies/`); a test per recorded reply fails by name if Studio changes
/// one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplyKind {
    /// Nothing recognised as an error. For reads, the caller still checks the text parses as
    /// the JSON it expects (`isError` alone isn't trusted).
    Ok,
    /// "The requested `studio_id` is not connected …" (0.2 B follow-up, C).
    StudioIdNotConnected,
    /// "Place is not open" (0.2 B, a Studio still starting).
    PlaceNotOpen,
    /// "No Roblox Studio instances are connected …": the server process answers, but Studio's
    /// MCP server is turned off (1.7 diagnostic, D2; decision 0010 rule 11). Every `studio_id`
    /// is gone until it is turned on again.
    NoStudioConnected,
    /// "Error: Could not find …" from `inspect_instance` or `search_game_tree`, with
    /// `isError: false` (0.2 D).
    InstanceNotFound,
    /// "… is not a valid member of …" from `execute_luau` (0.2 D, E).
    NotAValidMember,
    /// Luau's sandbox refused ("lacking capability …", 0.2's read probe): a limit, not a
    /// person's or Studio's refusal.
    LuauCapability,
    /// "… Script not found at path: …" from `script_read`, with `isError` (1.6 diagnostic D2).
    ScriptNotFound,
    /// "… Object at path is not a script type. Found: …" from `script_read`, with `isError`
    /// (1.6 diagnostic D2). Also what it says for a path naming several instances, one of them
    /// not a script: it picks one without saying so, which is why script readback checks
    /// ambiguity itself (0009 rule 7).
    NotAScript,
    /// "Start play hasn't finished yet" or "Stop play hasn't finished yet" from `start_stop_play`,
    /// with `isError` (1.9's overlap recording): Studio did nothing.
    PlaytestChanging,
    /// Any other reply flagged `isError` (0.2 F's raw text, and anything never seen).
    Unrecognised,
}

impl ReplyKind {
    /// The kind's name, as error details carry it (`details.reply`).
    pub fn name(self) -> &'static str {
        match self {
            ReplyKind::Ok => "ok",
            ReplyKind::StudioIdNotConnected => "studio_id_not_connected",
            ReplyKind::PlaceNotOpen => "place_not_open",
            ReplyKind::NoStudioConnected => "no_studio_connected",
            ReplyKind::InstanceNotFound => "instance_not_found",
            ReplyKind::NotAValidMember => "not_a_valid_member",
            ReplyKind::LuauCapability => "luau_capability",
            ReplyKind::ScriptNotFound => "script_not_found",
            ReplyKind::NotAScript => "not_a_script",
            ReplyKind::PlaytestChanging => "playtest_changing",
            ReplyKind::Unrecognised => "unrecognised",
        }
    }
}

/// Recognises a reply's text, whatever its `isError` says.
pub fn reply_kind(reply: &ToolReply) -> ReplyKind {
    // Patterns anchor at the start of the text, or need isError, so a value inside a good JSON
    // reply (a property or a pcall'd message) can't look like an error.
    let text = reply.text.trim();
    if text.starts_with("The requested `studio_id` is not connected") {
        ReplyKind::StudioIdNotConnected
    } else if text == "Place is not open" {
        ReplyKind::PlaceNotOpen
    } else if text.starts_with("No Roblox Studio instances are connected") {
        ReplyKind::NoStudioConnected
    } else if text.starts_with("Error: Could not find") {
        ReplyKind::InstanceNotFound
    } else if reply.is_error && text.contains(" is not a valid member of ") {
        ReplyKind::NotAValidMember
    } else if reply.is_error && text.contains("lacking capability") {
        ReplyKind::LuauCapability
    } else if reply.is_error && text.contains("Script not found at path: ") {
        ReplyKind::ScriptNotFound
    } else if reply.is_error && text.contains("Object at path is not a script type.") {
        ReplyKind::NotAScript
    } else if reply.is_error
        && (text.starts_with("Start play hasn't finished")
            || text.starts_with("Stop play hasn't finished"))
    {
        ReplyKind::PlaytestChanging
    } else if reply.is_error {
        ReplyKind::Unrecognised
    } else {
        ReplyKind::Ok
    }
}

/// The error a reply stands for, or `None` if it isn't one (0007 rule 7's reply rows).
pub fn from_reply(
    tool: StudioTool,
    reply: &ToolReply,
    cx: ReplyContext<'_>,
) -> Option<OperationError> {
    let kind = reply_kind(reply);
    let mut details = json!({
        "tool": tool.name(),
        "reply": kind.name(),
        "studio_text": reply.text,
    });
    if let Some(id) = cx.studio_id {
        details["studio_id"] = json!(id);
    }
    if let Some(path) = cx.path {
        details["path"] = json!(path);
    }
    let at = cx.path.map(|p| format!(" at {p}")).unwrap_or_default();
    let (code, message, retriable) = match kind {
        ReplyKind::Ok => return None,
        ReplyKind::StudioIdNotConnected => (
            ErrorCode::NotConnected,
            "That Studio isn't connected: it was closed, its place was unloaded, or the studio_id is wrong. Run studio.probe for the open Studios.".to_string(),
            true,
        ),
        ReplyKind::PlaceNotOpen => (
            ErrorCode::NotConnected,
            "That Studio has no place open yet; it may still be starting.".to_string(),
            true,
        ),
        ReplyKind::NoStudioConnected => (
            ErrorCode::NotConnected,
            "Studio's MCP server answers, but no Studio is connected to it: Studio was closed, or its MCP server was turned off in Studio's settings. Run studio.probe once it is back.".to_string(),
            true,
        ),
        ReplyKind::InstanceNotFound => (
            ErrorCode::InvalidRequest,
            format!("No instance{at}."),
            false,
        ),
        ReplyKind::NotAValidMember => (
            ErrorCode::InvalidRequest,
            format!("A child or property named in the request doesn't exist{at}."),
            false,
        ),
        ReplyKind::LuauCapability => (
            ErrorCode::CapabilityUnavailable,
            "Studio's Luau sandbox can't do this.".to_string(),
            false,
        ),
        ReplyKind::ScriptNotFound => (
            ErrorCode::InvalidRequest,
            format!("No script{at}."),
            false,
        ),
        ReplyKind::NotAScript => (
            ErrorCode::InvalidRequest,
            format!("The instance{at} isn't a script."),
            false,
        ),
        ReplyKind::PlaytestChanging => (
            ErrorCode::CapabilityUnavailable,
            "Studio is still starting or stopping a playtest, so it did nothing.".to_string(),
            true,
        ),
        ReplyKind::Unrecognised => (
            ErrorCode::CapabilityUnavailable,
            format!("Studio's MCP server answered {} with an error BetterStudio doesn't recognise.", tool.name()),
            false,
        ),
    };
    Some(error(code, message, details, retriable))
}

/// A reply that isn't an error but isn't the JSON or text the adapter expected either: unknown
/// text, so `capability_unavailable`, `details.reason` `unexpected_reply`, with the text
/// attached (0001 rule 6: `isError: false` alone doesn't make a read good; 0009 rule 7: a
/// `script_read` reply whose line numbers aren't exactly as recorded).
pub fn unexpected_reply(tool: StudioTool, reply: &ToolReply, expected: &str) -> OperationError {
    error(
        ErrorCode::CapabilityUnavailable,
        format!(
            "Studio's MCP server answered {} with something other than {expected}.",
            tool.name()
        ),
        json!({
            "reason": "unexpected_reply",
            "tool": tool.name(),
            "reply": "unexpected",
            "studio_text": reply.text,
        }),
        false,
    )
}

/// A property whose value isn't in the form the adapter reads (for example a `RunContext` that
/// isn't `Enum.RunContext.<Name>`, or a script with neither `Enabled` nor `Disabled`): like
/// [`unexpected_reply`], with the value as JSON text in `details.studio_text`.
pub fn unexpected_value(
    tool: StudioTool,
    path: &str,
    property: &str,
    value: Option<&Value>,
) -> OperationError {
    let text = value.map(Value::to_string).unwrap_or_default();
    error(
        ErrorCode::CapabilityUnavailable,
        format!(
            "Studio's MCP server answered {} for {path} with a {property} BetterStudio can't read.",
            tool.name()
        ),
        json!({
            "reason": "unexpected_reply",
            "tool": tool.name(),
            "path": path,
            "property": property,
            "studio_text": text,
        }),
        false,
    )
}

/// A `studio_id` that `list_roblox_studios` doesn't list (0.2 A: server off, no Studio, or
/// Studio restarting all look like this).
pub fn studio_not_listed(studio_id: &str) -> OperationError {
    error(
        ErrorCode::NotConnected,
        "That Studio isn't open, or Studio's MCP server is off. Run studio.probe for the open Studios.",
        json!({ "reason": "studio_not_listed", "studio_id": studio_id }),
        true,
    )
}

/// A listed Studio with no place open yet (0.2 B): its reply's own error, for a caller that saw it
/// in the list instead.
pub fn place_not_open(studio_id: &str) -> OperationError {
    error(
        ErrorCode::NotConnected,
        "That Studio has no place open yet; it may still be starting.",
        json!({ "reason": "place_not_open", "studio_id": studio_id }),
        true,
    )
}

/// `studio.run_tests` found a playtest already running, or this daemon already running tests there
/// (`mode` absent): nothing was started, and that playtest was left alone (decision 0013 rule 4).
pub fn playtest_running(studio_id: &str, mode: Option<&str>) -> OperationError {
    error(
        ErrorCode::CapabilityUnavailable,
        "That Studio is already in a playtest, so its tests can't start, and BetterStudio doesn't stop a playtest it can't tell is its own. Try again once it is back in Edit mode; if nobody is playing, press Stop in Studio.",
        json!({ "reason": "playtest_running", "studio_id": studio_id, "mode": mode }),
        true,
    )
}

/// `studio.run_tests` while this daemon already runs tests in that Studio, for this agent or another.
pub fn tests_running(studio_id: &str) -> OperationError {
    error(
        ErrorCode::CapabilityUnavailable,
        "BetterStudio is already running tests in that Studio. Try again when they are done.",
        json!({ "reason": "playtest_running", "studio_id": studio_id, "playtest": "betterstudio" }),
        true,
    )
}

/// As [`playtest_running`], when the playtest may be one BetterStudio started and couldn't confirm
/// it stopped: it can't tell, so it leaves it, and a person has to end it.
pub fn playtest_still_running(studio_id: &str) -> OperationError {
    error(
        ErrorCode::CapabilityUnavailable,
        format!("That Studio is in a playtest, so its tests can't start. {PLAYTEST_LEFT_RUNNING}"),
        json!({ "reason": "playtest_running", "studio_id": studio_id, "playtest": "left_running" }),
        true,
    )
}

/// Studio lists the window but gets no answer from it, for seconds: nobody can say whether it is in
/// a playtest, or which place it has open, so nothing was started.
pub fn studio_busy(studio_id: &str) -> OperationError {
    error(
        ErrorCode::CapabilityUnavailable,
        "That Studio isn't answering right now: it may be starting a playtest, loading a place or frozen. Nothing was started. Try again in a moment; if it still doesn't answer, look at its window.",
        json!({ "reason": "studio_busy", "studio_id": studio_id }),
        true,
    )
}

/// A model file that Studio can't take as it is. Nothing is shrunk, split or simplified to fit.
pub fn model_wont_fit(why: String) -> OperationError {
    error(
        ErrorCode::InvalidRequest,
        format!("{why} Nothing was changed in Studio."),
        json!({ "reason": "wont_fit" }),
        false,
    )
}

/// Why an import can't go on, before anything changed in the place: what an import template
/// refused, or what the list of open Studios shows. `detail` is Studio's own text.
pub fn import_refused(
    studio_id: &str,
    name: &str,
    reason: &str,
    detail: Option<&str>,
) -> OperationError {
    let shown = format!("{name:?}");
    let (code, message, retriable) = match reason {
        "not_a_fixture" => (
            ErrorCode::PermissionDenied,
            "BetterStudio brings models only into a copy of its fixture place: a file on this computer named fixture-run-*, with the fixture's marker.".to_string(),
            false,
        ),
        "not_edit" => (
            ErrorCode::CapabilityUnavailable,
            "That Studio is in a playtest, or starting or ending one. A model is built and looked for only in Edit mode. Try again once the playtest is over.".into(),
            true,
        ),
        "name_taken" => (
            ErrorCode::InvalidRequest,
            format!("Workspace already has something named {shown}, and asset.import never replaces or changes what is there. asset.check says whether it matches the file. To build a second copy, give it another `name`."),
            false,
        ),
        "run_lost" | "already_added" => (
            ErrorCode::CapabilityUnavailable,
            "What was prepared in Studio's memory is gone: the place was closed or another import cleared it.".into(),
            true,
        ),
        "prepared_changed" => (
            ErrorCode::CapabilityUnavailable,
            "Something changed the model while it was being prepared, so it was not added.".into(),
            true,
        ),
        "too_many_meshes" => (
            ErrorCode::InvalidRequest,
            "This place has too many meshes from Roblox to tell a new one from them. Use a fresh copy of the fixture place.".into(),
            false,
        ),
        "place_closed" => (
            ErrorCode::InvalidRequest,
            "The place was closed since the steps for the import were given, or it is another place, so nobody can tell any more what in it is new. If the model was imported, it is on Roblox all the same. Look there first: another import is another upload, and needs a new yes from the person.".into(),
            false,
        ),
        "recording_unavailable" => (
            ErrorCode::CapabilityUnavailable,
            "Studio wouldn't start an undo recording, so the model was not added.".into(),
            true,
        ),
        _ => (
            ErrorCode::Internal,
            format!("The import template stopped ({reason})."),
            false,
        ),
    };
    let mut details = json!({ "reason": reason, "studio_id": studio_id, "name": name });
    if let Some(detail) = detail {
        details["studio_text"] = json!(detail);
    }
    error(code, message, details, retriable)
}

/// Studio couldn't make `what`, a mesh, a picture or a part, so nothing was added. `text` is Studio's
/// own.
pub fn import_not_prepared(
    studio_id: &str,
    name: &str,
    what: &str,
    text: Option<&str>,
) -> OperationError {
    let details = json!({ "reason": "not_prepared", "studio_id": studio_id, "name": name, "studio_text": text });
    error(
        ErrorCode::CapabilityUnavailable,
        format!("Studio couldn't make {what}."),
        details,
        false,
    )
}

/// The import used up its own time before the model was ready. `last` is what the call it was in
/// then said.
pub fn import_out_of_time(studio_id: &str, last: &OperationError) -> OperationError {
    let stage = last.details.as_ref().map(|d| d["stage"].clone());
    error(
        ErrorCode::Timeout,
        "The import ran out of its own time while the model was still being made in Studio's memory. Try a smaller file, or a simpler `collision`: `box` is the quickest.",
        json!({ "reason": "time_limit", "studio_id": studio_id, "stage": stage }),
        false,
    )
}

/// The daemon is stopping, so an import was ended before its model was added.
pub fn import_cut_short(studio_id: &str) -> OperationError {
    error(
        ErrorCode::Cancelled,
        "The BetterStudio daemon is stopping, so the import was ended.",
        json!({ "reason": "daemon_stopping", "all_gone": true, "studio_id": studio_id }),
        true,
    )
}

/// The model kept changing while it was read, so there is no one state to compare.
pub fn model_keeps_changing(studio_id: &str) -> OperationError {
    error(
        ErrorCode::CapabilityUnavailable,
        "The model kept changing while it was being read, so it couldn't be compared with the file.",
        json!({ "reason": "changed_while_read", "studio_id": studio_id }),
        true,
    )
}

/// The daemon is stopping, so the tests were ended before they finished, or never started
/// (decision 0013 rule 4).
pub fn tests_cut_short(studio_id: &str) -> OperationError {
    error(
        ErrorCode::CapabilityUnavailable,
        "The BetterStudio daemon is stopping, so it ended the tests before they finished; whether they pass isn't known.",
        json!({ "reason": DAEMON_STOPPING, "studio_id": studio_id }),
        false,
    )
}

/// [`tests_cut_short`] for a run that hadn't started a playtest yet: nothing has to be undone.
pub fn tests_not_started(studio_id: &str) -> OperationError {
    OperationError {
        message: "The BetterStudio daemon is stopping, so it didn't start the tests.".into(),
        ..tests_cut_short(studio_id)
    }
}

/// `details.reason` of what a stopping daemon ended.
pub const DAEMON_STOPPING: &str = "daemon_stopping";

/// The daemon is stopping, so a read of Studio that hadn't been answered was ended.
pub fn read_cut_short(studio_id: Option<&str>) -> OperationError {
    error(
        ErrorCode::CapabilityUnavailable,
        "The BetterStudio daemon is stopping, and Studio hadn't answered yet, so it wasn't read.",
        json!({ "reason": DAEMON_STOPPING, "studio_id": studio_id }),
        true,
    )
}

/// [`read_cut_short`] for an edit that hadn't been sent.
pub fn edit_not_sent(studio_id: &str) -> OperationError {
    OperationError {
        message: "The BetterStudio daemon is stopping, and Studio wasn't ready for the edit in time, so the edit wasn't sent.".into(),
        ..read_cut_short(Some(studio_id))
    }
}

/// The daemon is stopping, and Studio hadn't answered an edit that may have reached it. The code is
/// that of any edit Studio didn't answer in time (decision 0010 rule 10).
pub fn edit_cut_short(studio_id: &str) -> OperationError {
    error(
        ErrorCode::Timeout,
        "The BetterStudio daemon is stopping, and Studio hadn't answered the edit, so whether it landed isn't known.",
        json!({ "reason": DAEMON_STOPPING, "studio_id": studio_id }),
        false,
    )
}

/// `studio.run_tests` in a place that isn't a fixture copy: nothing was started (decision 0013
/// rule 3).
pub fn not_a_fixture(studio_id: &str) -> OperationError {
    error(
        ErrorCode::PermissionDenied,
        "BetterStudio runs tests only in a copy of its fixture place: a file on this computer named fixture-run-*, with the fixture's marker. A playtest runs a game's own code, so no other place is ever played, and none stored on Roblox.",
        json!({ "reason": "not_a_fixture", "studio_id": studio_id }),
        false,
    )
}

/// The fixture copy has no `ServerStorage.UnitTest.RunUnitTest` (decision 0013 rule 5).
pub fn no_test_runner(studio_id: &str) -> OperationError {
    error(
        ErrorCode::InvalidRequest,
        "The place has no unit-test runner at ServerStorage.UnitTest.RunUnitTest.",
        json!({ "reason": "no_test_runner", "studio_id": studio_id }),
        false,
    )
}

/// The place's runner raised an error, or answered with counts that don't add up: no outcome can
/// be told, so none is (decision 0013 rule 5). `text` is the place's own.
pub fn test_runner_failed(studio_id: &str, text: &str) -> OperationError {
    error(
        ErrorCode::CapabilityUnavailable,
        "The place's unit-test runner stopped with an error or gave counts that don't add up, so whether the tests pass isn't known.",
        json!({ "reason": "test_runner_failed", "studio_id": studio_id, "studio_text": text }),
        false,
    )
}

/// The playtest ended while the tests ran: a person pressed Stop, or the place closed (decision
/// 0013 rule 5).
pub fn playtest_ended(studio_id: &str, text: &str) -> OperationError {
    error(
        ErrorCode::CapabilityUnavailable,
        "The playtest ended while the tests were running, for example because someone pressed Stop, so whether they pass isn't known.",
        json!({ "reason": "playtest_ended", "studio_id": studio_id, "studio_text": text }),
        false,
    )
}

/// The tests ran past the time they had (decision 0013 rule 5). `text` is Studio's, when it stopped
/// them itself.
pub fn tests_timed_out(studio_id: &str, text: Option<&str>) -> OperationError {
    error(
        ErrorCode::Timeout,
        "The tests didn't finish in time, so whether they pass isn't known.",
        json!({ "reason": "tests_timed_out", "studio_id": studio_id, "studio_text": text }),
        false,
    )
}

/// What a person must do about a playtest BetterStudio started and couldn't confirm it stopped.
pub const PLAYTEST_LEFT_RUNNING: &str =
    "BetterStudio couldn't confirm that the playtest it started has stopped: press Stop in Studio.";

/// `error`, saying as well that the playtest may still be running (decision 0013 rule 4):
/// `details.playtest` `left_running`.
pub fn with_playtest_left_running(mut error: OperationError) -> OperationError {
    error.message = format!("{} {PLAYTEST_LEFT_RUNNING}", error.message);
    let details = error.details.get_or_insert_with(|| json!({}));
    details["playtest"] = json!("left_running");
    error
}

/// The 3D view shows neither the place being edited nor a playtest's player, so where its camera is
/// can't be told (`studio.capture`). `text` is Studio's own.
pub fn other_view(studio_id: &str, text: &str) -> OperationError {
    error(
        ErrorCode::CapabilityUnavailable,
        "Studio's 3D view shows neither the place in Edit mode nor a playtest's player, so no picture was taken. In a playtest, switch the view to the client; otherwise stop the playtest.",
        json!({ "reason": "other_view", "studio_id": studio_id, "studio_text": text }),
        true,
    )
}

/// Studio has no 3D view that a picture can be taken of now (`studio.capture`), and why. `frames` is
/// how often it was seen drawing.
pub fn no_view(studio_id: &str, reason: &str, frames: Option<f64>) -> OperationError {
    let message = match reason {
        "not_drawing" => {
            "Studio isn't drawing its 3D view, so there is nothing to take a picture of. Bring the 3D view to the front and try again."
        }
        "view_too_small" => {
            "Studio's 3D view is too small to tell whether its picture shows anything. Make it wider or higher than 360 (the size Studio gives as the camera's ViewportSize) and try again."
        }
        "drawing_unknown" => {
            "Studio didn't let BetterStudio see whether it is drawing its 3D view, so a picture could be an old one."
        }
        "camera_in_playtest" => {
            "During a playtest Studio takes the camera back when BetterStudio moves it, so a picture from another camera only works in Edit mode. Nothing was moved. Leave out `camera` to take the picture as the player sees it, or stop the playtest first."
        }
        "camera_not_kept" => {
            "Studio doesn't keep where the camera was between BetterStudio's calls, so it couldn't be put back if something went wrong. The camera wasn't moved. A picture without `camera` is still possible."
        }
        "earlier_camera_not_back" => {
            "An earlier capture moved the camera, and it can't be put back now."
        }
        "view_changed" => {
            "Studio went into or out of a playtest just as the capture began, so no picture was taken. Try again."
        }
        _ => {
            "The open place has no camera now, so there is nothing to take a picture of. Try again in a moment."
        }
    };
    let mut details = json!({ "reason": reason, "studio_id": studio_id });
    if let Some(frames) = frames {
        details["frames"] = json!(frames);
    }
    let again = !matches!(reason, "camera_not_kept" | "camera_in_playtest");
    error(ErrorCode::CapabilityUnavailable, message, details, again)
}

/// `error`, with the 3D view's size as Studio reports it in `details.viewport`.
pub fn with_viewport(mut error: OperationError, width: f64, height: f64) -> OperationError {
    let details = error.details.get_or_insert_with(|| json!({}));
    details["viewport"] = json!({ "width": width, "height": height });
    error
}

/// `error` about a picture of a playtest, with what it was judged by in `details.playtest`: whether
/// Studio's own count showed the mark, and how much the game's interface may cover. If the picture was
/// refused for either, it also says what to do, with what helps most often first. `mark` says why
/// there was no mark to count, if there was none.
pub fn with_playtest(
    mut error: OperationError,
    counted: bool,
    covered: Option<f64>,
    mark: Result<(), &str>,
) -> OperationError {
    let details = error.details.get_or_insert_with(|| json!({}));
    details["playtest"] = json!({ "mark_counted": counted, "interface_covers": covered });
    let menu = details["reason"] == "menu_covers_view";
    let blank = details["reason"] == "blank_picture";
    if menu && covered.is_none() {
        error.message.push_str(" How much the interface covers couldn't be read. A name tag or board in the player's interface, a drawn path or an effect that BetterStudio doesn't know can be why, and then closing a menu may not help.");
    }
    if menu && !MARK_SETTLES {
        error.message.push_str(" On Windows nothing else helps yet, because BetterStudio's mark isn't proven there. Otherwise ask the person to look in Studio instead.");
    } else if let (true, Err(why)) = (menu || blank, mark) {
        error.message.push_str(&format!(" BetterStudio's mark can't settle it: {why}. If nothing of this helps, ask the person to look in Studio instead."));
    } else if (menu || blank) && !counted {
        error.message.push_str(" Nothing shows that Studio drew BetterStudio's mark. Look whether Roblox's own buttons are at the top left of the 3D view. If they are gone, Roblox's interface is switched off: ask the person to click the 3D view and press Cmd+Shift+G (Ctrl+Shift+G on Windows) to bring it back, and try again. If they are there, don't press it, because that would switch it off. The game's own interface may be changing while the picture is taken: then it can help to try again when it stands still. If nothing of this helps, ask the person to look in Studio instead.");
    }
    error
}

/// A capture that gives no picture to rely on, and why. `text` is Studio's own.
pub fn capture_failed(studio_id: &str, reason: &str, text: Option<&str>) -> OperationError {
    let message = match reason {
        "view_hidden" => {
            "The 3D view is hidden, so there is no picture of it: BetterStudio's mark, which Studio leaves out of a picture of a shown view, is in this one. A script or another tab is in front of the 3D view, or Studio is minimised. Click the 3D view's tab, also if it already seems to be in front, and try again."
        }
        "blank_picture" => {
            "Studio's picture may show nothing of the 3D view, so it isn't given: more than half of it is exactly one colour, or nearly all of it is one flat colour, leaving out its top right corner, where Studio may draw its view cube. A hidden 3D view looks like that. If a script or another tab is in front of it, or Studio is minimised, bring the 3D view to the front and try again. But it can also be a true picture, such as of a loading screen, a plain menu, a dark room or an empty sky. Trying again won't help then. Wait until the loading screen is gone, or in Edit mode use a camera that sees more, somewhere with light. Closing a menu or adding light can help too, but in Edit mode that changes the place, so ask the person first. Or ask them to look at it in Studio itself. If the 3D view is small, make it bigger: only a small part of its picture counts then, so a good one can be refused too."
        }
        "menu_covers_view" => {
            "BetterStudio can't tell whether the 3D view was in front or hidden in this playtest, so the picture isn't given: the game's own interface may cover a large part of it, and would look the same over a hidden view. If a menu is open, close it and try again."
        }
        "no_picture" => "Studio answered without a picture.",
        "several_pictures" => {
            "Studio answered with more than one picture, so which one shows the view isn't known."
        }
        "camera_moved" => {
            "The camera moved while the picture was taken, so the picture may not be from the camera asked for. Try again; someone may be moving it in Studio."
        }
        "camera_not_taken" => {
            "The camera couldn't be moved to where it was asked to be, so no picture was taken. Try again; someone may be moving it in Studio."
        }
        "camera_not_back" => "The camera couldn't be put back after the picture.",
        "camera_lost" => {
            "What the camera did after the picture couldn't be read, so where the picture is from isn't known."
        }
        "view_changed" => {
            "Studio went into or out of a playtest, or opened another place, while the picture was taken, so what it shows isn't known. Try again."
        }
        _ => "Studio's picture can't be read.",
    };
    let mut details = json!({ "reason": reason, "studio_id": studio_id });
    if let Some(text) = text {
        details["studio_text"] = json!(text);
    }
    error(ErrorCode::Internal, message, details, true)
}

/// The capture was asked to stop. Its caller knows why, and says that instead.
pub fn capture_stopped(studio_id: &str) -> OperationError {
    error(
        ErrorCode::Cancelled,
        "The capture was stopped before it had a picture.",
        json!({ "reason": "capture_stopped", "studio_id": studio_id }),
        false,
    )
}

/// `error`, met once the camera may have been moved or a picture had been asked for: the capture was
/// under way, so it isn't a refusal (`toolkit/README.md`, "How a run ends").
pub fn capture_unsure(mut error: OperationError) -> OperationError {
    let refusal = matches!(
        error.code,
        ErrorCode::CapabilityUnavailable | ErrorCode::InvalidRequest | ErrorCode::PermissionDenied
    );
    if refusal {
        error.code = ErrorCode::Internal;
        error.retriable = true;
        error.message = format!("The capture was cut short. {}", error.message);
        let details = error.details.get_or_insert_with(|| json!({}));
        if details.get("reason").is_none() {
            details["reason"] = json!("capture_cut_short");
        }
    }
    error
}

/// What an agent and its person should know when the camera may not be where the person left it.
pub const CAMERA_MAYBE_MOVED: &str = "BetterStudio moved the camera in Studio and couldn't confirm that it put it back, so it may be somewhere else than the person left it.";

/// `error`, saying as well that the camera may not be back: `details.camera` `maybe_moved`.
pub fn with_camera_maybe_moved(mut error: OperationError) -> OperationError {
    let ended = error.message.ends_with(['.', '!', '?']);
    let stop = if ended { "" } else { "." };
    error.message = format!("{}{stop} {CAMERA_MAYBE_MOVED}", error.message);
    let details = error.details.get_or_insert_with(|| json!({}));
    details["camera"] = json!("maybe_moved");
    error
}

/// Nothing is at the path a tool was given (`rig.inspect`).
pub fn no_instance(studio_id: &str, path: &str) -> OperationError {
    error(
        ErrorCode::InvalidRequest,
        "`path` names nothing in the open place. A path starts with a service, such as Workspace, and spells every name as Studio shows it.",
        json!({ "field": "path", "reason": "not_found", "studio_id": studio_id, "path": path }),
        false,
    )
}

/// `rig.inspect` of something that holds more than it reads.
pub fn rig_too_large(studio_id: &str, path: &str, instances: usize, most: usize) -> OperationError {
    error(
        ErrorCode::InvalidRequest,
        format!(
            "`path` names something that holds {instances} instances, and rig.inspect reads at most {most}. Name the rig itself."
        ),
        json!({
            "field": "path",
            "reason": "too_large",
            "studio_id": studio_id,
            "path": path,
            "instances": instances,
            "limit_instances": most,
        }),
        false,
    )
}

/// `rig.inspect` of something whose list or answer would take too much.
pub fn rig_too_long(studio_id: &str, path: &str) -> OperationError {
    error(
        ErrorCode::InvalidRequest,
        "The answer would be too long: what `path` names is nested very deep, has very long names, or has thousands of welds that work against its joints. Name a smaller part of it.",
        json!({ "field": "path", "reason": "too_long", "studio_id": studio_id, "path": path }),
        false,
    )
}

/// The inspection was asked to stop. Its caller knows why, and says that instead.
pub fn inspect_stopped(studio_id: &str) -> OperationError {
    error(
        ErrorCode::Cancelled,
        "The inspection was stopped before it had an answer.",
        json!({ "reason": "inspect_stopped", "studio_id": studio_id }),
        false,
    )
}

/// A feature the contract check turned off (0007 rule 5).
pub fn feature_off(feature: Feature, report: &ContractReport) -> OperationError {
    let tools: Vec<Value> = report
        .blockers(feature)
        .iter()
        .map(|c| json!({ "tool": c.tool, "status": c.status }))
        .collect();
    error(
        ErrorCode::CapabilityUnavailable,
        format!(
            "{} is off: Studio's MCP server doesn't offer a tool it needs in the form BetterStudio was built against. Update Studio and restart it once; if it is up to date, update BetterStudio.",
            feature.name()
        ),
        json!({ "reason": "contract", "feature": feature.name(), "tools": tools }),
        false,
    )
}

/// Agent input the adapter refuses before sending anything.
pub fn invalid_input(message: impl Into<String>) -> OperationError {
    error(
        ErrorCode::InvalidRequest,
        message,
        json!({ "reason": "invalid_input" }),
        false,
    )
}

/// A requested property the instance doesn't have (`inspect_instance` leaves it out, 0.2 E).
pub fn missing_property(path: &str, property: &str) -> OperationError {
    error(
        ErrorCode::InvalidRequest,
        format!("The instance at {path} has no property {property}."),
        json!({ "reason": "property_not_found", "path": path, "property": property }),
        false,
    )
}

/// A path that names more than one instance (0007 rule 8). `matches` lists each one: path and
/// class, and its `uniqueId` when the caller has it (`inspect_instance` returns every match with
/// its `uniqueId`; the tree search gives none). `known_unique_ids` holds the `uniqueId`s known.
pub fn ambiguous_path(
    studio_id: &str,
    path: &str,
    matches: Vec<Value>,
    known_unique_ids: Vec<String>,
) -> OperationError {
    error(
        ErrorCode::InvalidRequest,
        format!(
            "{path} names {} instances, so BetterStudio can't tell which one is meant. Rename one, or address it another way.",
            matches.len()
        ),
        json!({
            "reason": "ambiguous_path",
            "studio_id": studio_id,
            "path": path,
            "matches": matches,
            "unique_ids": known_unique_ids,
        }),
        false,
    )
}

/// A path the tree search couldn't find under its parent, so it can't be confirmed to name
/// exactly one instance (for example a name with a dot in it).
pub fn unconfirmed_path(studio_id: &str, path: &str) -> OperationError {
    error(
        ErrorCode::InvalidRequest,
        format!("Can't confirm that {path} names exactly one instance."),
        json!({ "reason": "path_not_confirmed", "studio_id": studio_id, "path": path }),
        false,
    )
}

/// The instance a Studio conflict is about, and the revisions the write expected and found:
/// what every conflict report of `studio.set_properties` names (decision 0010 rules 2 and 4).
#[derive(Debug, Clone)]
pub struct Conflicted {
    /// The Studio written in.
    pub studio_id: String,
    /// The dot path the write named.
    pub path: String,
    /// The instance as a resource: `studio_instance`.
    pub resource: ResourceRef,
    /// The revision the write was based on: the request's `expected_revision`, or what stands in
    /// for it (decision 0014 rule 7), if any.
    pub expected: Option<Revision>,
    /// The instance's current revision, when this run tracks it.
    pub current: Option<Revision>,
}

impl Conflicted {
    fn report(&self, reason: ConflictReason) -> ConflictReport {
        ConflictReport::studio(reason, self.resource.clone(), &self.studio_id, &self.path)
            .with_expected(self.expected.clone())
            .with_current(self.current.clone())
    }
}

/// Whether `expected` is a revision this adapter's format names (`studio:<run>:<n>`, 0007 rule
/// 9) with a `<run>` other than `run`: it comes from another daemon run (decision 0010 rules 3,
/// 4 (b) and 17). A Studio text revision (`studio:sha256:<hex>`) or anything else is not.
pub fn from_other_run(expected: &Revision, run: &str) -> bool {
    let Some(rest) = expected.as_str().strip_prefix("studio:") else {
        return false;
    };
    let Some((other, n)) = rest.split_once(':') else {
        return false;
    };
    let is_run = other.len() == 32
        && other
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    let is_number = !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit());
    is_run && is_number && other != run
}

/// A write whose `expected_revision` comes from another daemon run (decision 0010 rule 4 (b)):
/// nothing from then is known, so nothing was sent.
pub fn daemon_restarted(subject: &Conflicted) -> OperationError {
    subject.report(ConflictReason::DaemonRestarted).into_error(format!(
        "The expected revision for {} comes from an earlier run of the BetterStudio daemon, and nothing from before it restarted is known, so nothing was written. Read it again with studio.read.",
        subject.path
    ))
}

/// A write to an instance this run has no baseline for (0007 rule 9): nothing was sent. The message
/// covers every way to get here: not read in this daemon run when the write came (decision 0014
/// rule 7), not read since the agent's session was replaced (rule 11), or read and its baseline
/// dropped since (a conflict, a lost Studio; Rik's macOS live run, step 1 note).
pub fn no_baseline(subject: &Conflicted) -> OperationError {
    subject.report(ConflictReason::NoBaseline).into_error(format!(
        "BetterStudio has no read of {} in this Studio to compare with: it hasn't read it in this daemon run, or hadn't when this write came; your connection was replaced since you read it; or it dropped that read after a conflict or after losing the Studio. So it can't tell whether a write would overwrite someone else's change, and nothing was written. Read it again with studio.read, then write with the revision that read gives.",
        subject.path
    ))
}

/// `other_changed` as a report holds it (decision 0011 rule 10): at most [`diff::MAX_NAMES`]
/// names, sorted, and the sentence the message adds for the rest, if any.
fn other_changed(names: &[&str]) -> (Vec<String>, String) {
    let mut sorted: Vec<&str> = names.to_vec();
    sorted.sort_unstable();
    sorted.dedup();
    let kept: Vec<String> = sorted
        .iter()
        .take(diff::MAX_NAMES)
        .map(|n| n.to_string())
        .collect();
    let more = sorted.len() - kept.len();
    let sentence = if more > 0 {
        format!(
            " Other properties changed too: other_changed lists {}, and {more} more changed.",
            kept.len()
        )
    } else {
        String::new()
    };
    (kept, sentence)
}

/// A write under `conflict_scope` `instance` that found the instance changed (decision 0011
/// rule 9): its `expected_revision` isn't the current revision, or, with no `expected_revision`,
/// the check before sending found unrelated live changes. Nothing was sent. `others` names the
/// properties that changed but aren't written, when both maps are known (decision 0011 rule 10).
pub fn revision_mismatch(subject: &Conflicted, others: &[&str]) -> OperationError {
    let (names, more) = other_changed(others);
    let what = if subject.expected.is_some() {
        "is at another revision than this write was based on"
    } else {
        "changed since BetterStudio last read it"
    };
    subject
        .report(ConflictReason::RevisionMoved)
        .with_cause("revision_mismatch")
        .with_other_changed(names)
        .into_error(format!(
            "{} {what}, so nothing was written. Read it again with studio.read.{more}",
            subject.path
        ))
}

/// A write whose `expected_revision` is no longer in the instance's revision history (decision
/// 0011 rule 6): evicted, issued before a dropped baseline, or another instance's, so what changed
/// since can't be told. Nothing was sent.
pub fn history_gone(subject: &Conflicted) -> OperationError {
    subject
        .report(ConflictReason::RevisionMoved)
        .with_cause("history_gone")
        .into_error(format!(
            "{} is at another revision than this write was based on, and BetterStudio no longer keeps that revision's values, so it can't tell which properties changed since. Nothing was written. Read it again with studio.read.",
            subject.path
        ))
}

/// A write on an older `expected_revision` that a property it writes changed since (decision
/// 0011 rules 6 and 10): nothing was sent. `properties` lists each such property with its value
/// at `expected_revision` (`baseline`) and at the current revision (`live`), both through the
/// 1 KiB rule; `others` names the properties that changed too but aren't written.
pub fn properties_changed(
    subject: &Conflicted,
    properties: Vec<PropertyConflict>,
    others: &[&str],
) -> OperationError {
    let names: Vec<&str> = properties.iter().map(|p| p.property.as_str()).collect();
    let (others, more) = other_changed(others);
    let message = format!(
        "{} changed on {} since the revision this write was based on, so nothing was written. Read it again with studio.read.{more}",
        names.join(", "),
        subject.path
    );
    subject
        .report(ConflictReason::RevisionMoved)
        .with_cause("properties_changed")
        .with_properties(properties)
        .with_other_changed(others)
        .into_error(message)
}

/// Properties whose live values differ from the baseline: someone else changed them since the
/// read, so nothing was applied (0007 rule 10 step 2). `properties` lists each with its baseline
/// and live value, which are Studio's data. `found_by` says which check saw it: `inspect` (the
/// read before sending) or `template` (inside the write's own chunk).
pub fn conflict(
    subject: &Conflicted,
    properties: Vec<PropertyConflict>,
    found_by: &str,
) -> OperationError {
    let names: Vec<&str> = properties.iter().map(|p| p.property.as_str()).collect();
    let message = format!(
        "Someone else changed {} on {} since BetterStudio read it, so nothing was written. Read it again with studio.read.",
        names.join(", "),
        subject.path
    );
    subject
        .report(ConflictReason::ValuesChanged)
        .with_cause(found_by)
        .with_properties(properties)
        .into_error(message)
}

/// The instance at the path isn't the one that was read (another `uniqueId` or class, none at
/// all, or several): nothing was applied. `cause` names what changed: `instance_gone`,
/// `class_changed`, `unique_id_changed`, or the template's `not_found`, `class_mismatch` or
/// `ambiguous`.
pub fn instance_changed(subject: &Conflicted, cause: &str) -> OperationError {
    subject
        .report(ConflictReason::InstanceReplaced)
        .with_cause(cause)
        .into_error(format!(
            "The instance at {} isn't the one BetterStudio read, so nothing was written. Read it again with studio.read.",
            subject.path
        ))
}

/// Whether `e` is a failure of the connection to Studio's MCP server itself (a call or its
/// server's start timed out, or the connection broke), not a Studio reply, a launch failure or
/// an operation out of time: the next call starts a new server (0007 rule 1), so a wait may go
/// on (decision 0010 rule 15).
pub fn connection_broke(e: &OperationError) -> bool {
    matches!(e.code, ErrorCode::Timeout | ErrorCode::NotConnected)
        && e.details.as_ref().is_some_and(|d| {
            d.get("stage").is_some() && d.get("reply").is_none() && d["reason"] != "deadline"
        })
}

/// Whether an operation ran out of time before it could ask Studio: its line to Studio was taken,
/// by another operation or by its own earlier calls. Studio wasn't found to be out of reach.
pub fn never_asked(e: &OperationError) -> bool {
    e.code == ErrorCode::Timeout
        && e.details
            .as_ref()
            .is_some_and(|d| d["reason"] == "deadline")
}

/// A script write whose look at Studio never got a turn ([`never_asked`]). Writing anyway could
/// replace an edit a person made there, so it isn't treated as a Studio that can't be reached.
pub fn no_turn_to_check() -> OperationError {
    error(
        ErrorCode::CapabilityUnavailable,
        "BetterStudio was busy with Studio all the time this write had to look at the script there, for example with a test run. Nothing was written, because someone may have edited it in Studio. Try again in a moment.",
        json!({ "reason": "studio_busy" }),
        true,
    )
}

/// Whether a reply says the Studio it named is gone, so its baselines are dropped and its
/// in-doubt records move to the lost list (0007 rule 6, decision 0010 rule 11): its `studio_id`
/// isn't connected, its place isn't open, or no Studio is connected at all.
pub fn studio_gone(kind: ReplyKind) -> bool {
    matches!(
        kind,
        ReplyKind::StudioIdNotConnected | ReplyKind::PlaceNotOpen | ReplyKind::NoStudioConnected
    )
}

/// A write to an instance in doubt (decision 0010 rules 4 (a) and 9): an earlier write's outcome
/// is unknown and no read has settled it, so nothing was sent. `properties` lists each property
/// that write sent with its `baseline` and `sent` value; `current_revision` is the kept one.
pub fn in_doubt(subject: &Conflicted, properties: Vec<PropertyConflict>) -> OperationError {
    subject
        .report(ConflictReason::InDoubt)
        .with_properties(properties)
        .into_error(format!(
            "An earlier write to {} was cut off and its outcome is unknown, so nothing was written. Read it with studio.read: that read says whether the earlier write landed, and gives the revision to write against.",
            subject.path
        ))
}

/// Another write to the instance is still running, so its outcome isn't known yet (decision
/// 0010 rule 9): refused before anything is sent, as a write to an instance in doubt is, with
/// reason `in_doubt` and cause `write_in_flight`. `properties` lists what that write is sending,
/// each with its `baseline` and `sent` value.
pub fn write_in_flight(subject: &Conflicted, properties: Vec<PropertyConflict>) -> OperationError {
    subject
        .report(ConflictReason::InDoubt)
        .with_cause("write_in_flight")
        .with_properties(properties)
        .into_error(format!(
            "Another write to {} is still running and its outcome isn't known yet, so nothing was written. Once it has answered, read the instance with studio.read: that read gives the revision to write against.",
            subject.path
        ))
}

/// The recovery readback after a cut-off write found values that are neither the baseline nor
/// what was sent (decision 0010 rule 13): someone else changed them. `properties` lists each
/// with its `baseline`, `sent` and `live` value.
pub fn changed_during_recovery(
    subject: &Conflicted,
    properties: Vec<PropertyConflict>,
) -> OperationError {
    let names: Vec<&str> = properties.iter().map(|p| p.property.as_str()).collect();
    let message = format!(
        "After the write to {} was cut off, BetterStudio read it back and found {} at values that are neither what it had nor what it sent: someone else changed them. Read it again with studio.read.",
        subject.path,
        names.join(", ")
    );
    subject
        .report(ConflictReason::ValuesChanged)
        .with_cause("recovery")
        .with_properties(properties)
        .into_error(message)
}

/// An instance read without a `uniqueId`: readable, never written (0007 rule 8).
pub fn not_writable(studio_id: &str, path: &str) -> OperationError {
    error(
        ErrorCode::InvalidRequest,
        format!(
            "Studio gave no uniqueId for {path}, so BetterStudio can read it but not write it."
        ),
        json!({ "reason": "no_unique_id", "studio_id": studio_id, "path": path }),
        false,
    )
}

/// The details `reason` of [`script_source_refused`].
pub const SCRIPT_SOURCE_REASON: &str = "script_source_until_1_6";

/// A write naming a script's `Source` or `LinkedSource`: refused for good, before anything is
/// sent to Studio (0007 rules 7, 12 and 13, as decision 0009 rule 15 amends them). A script's
/// source changes through its file, with `sync.write_script` and the project's sync tool. The
/// `details.reason` keeps its old name, so clients that match on it don't break.
pub fn script_source_refused(studio_id: &str, path: &str, property: &str) -> OperationError {
    error(
        ErrorCode::PermissionDenied,
        format!(
            "studio.set_properties doesn't write {property} on {path}: a script's source changes through its file, with sync.write_script and the project's sync tool, so nothing was written."
        ),
        json!({
            "reason": SCRIPT_SOURCE_REASON,
            "studio_id": studio_id,
            "path": path,
            "property": property,
        }),
        false,
    )
}

/// A write step that raised a Luau error inside the template (0007 rule 7): a property the
/// instance doesn't have is `invalid_request`; Luau's sandbox and any other text are
/// `capability_unavailable`, with the text attached.
pub fn step_failed(path: &str, property: &str, text: &str) -> OperationError {
    let reply = ToolReply {
        is_error: true,
        text: text.to_string(),
    };
    let kind = reply_kind(&reply);
    let (code, message) = match kind {
        ReplyKind::NotAValidMember => (
            ErrorCode::InvalidRequest,
            format!("The instance at {path} has no property {property}, or it can't be set."),
        ),
        _ => (
            ErrorCode::CapabilityUnavailable,
            format!("Studio refused to set {property} on {path}."),
        ),
    };
    error(
        code,
        message,
        json!({
            "reason": "step_failed",
            "path": path,
            "property": property,
            "reply": kind.name(),
            "studio_text": text,
        }),
        false,
    )
}

/// No per-call recording was open and Studio wouldn't start one for the template
/// (`TryBeginRecording` returned nil), so it applied nothing (0007 rule 10, step 3).
pub fn recording_unavailable(path: &str) -> OperationError {
    error(
        ErrorCode::CapabilityUnavailable,
        format!("Studio wouldn't start an undo recording for {path}, so nothing was written."),
        json!({ "reason": "recording_unavailable", "path": path }),
        false,
    )
}

/// An answer from the write template that isn't the shape it writes: `internal`, with the text
/// attached. The write treats it like a lost connection: every sent change is `unknown`.
pub fn template_reply_unreadable(why: &str, text: &str) -> OperationError {
    error(
        ErrorCode::Internal,
        format!("The write template's answer couldn't be read: {why}."),
        json!({ "reason": "template_reply", "studio_text": text }),
        false,
    )
}

/// The template didn't accept its own parameters: a bug in BetterStudio.
pub fn template_refused(reason: &str, detail: Option<&str>) -> OperationError {
    error(
        ErrorCode::Internal,
        "The write template refused its parameters (a bug in BetterStudio); nothing was written.",
        json!({ "reason": reason, "studio_text": detail }),
        false,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn subject() -> Conflicted {
        Conflicted {
            studio_id: "<studio-id-1>".into(),
            path: "Workspace.Part".into(),
            resource: betterstudio_protocol::ResourceRef {
                kind: betterstudio_protocol::ResourceKind::parse("studio_instance").unwrap(),
                id: betterstudio_protocol::ResourceId::parse("<studio-id-1>:RBX1").unwrap(),
            },
            expected: Some(Revision::parse("studio:0123:1").unwrap()),
            current: Some(Revision::parse("studio:0123:5").unwrap()),
        }
    }

    /// A server that is slow to start, a list that is late, and time that ran out before the question
    /// say nothing about the Studio.
    #[test]
    fn only_silence_to_the_tool_asked_counts_as_unanswered() {
        let luau = StudioTool::ExecuteLuau;
        let after = Duration::from_secs(20);
        let counts = |e: CallError| went_unanswered(&from_call_error(&e), luau);
        assert!(counts(CallError::Timeout {
            stage: Stage::Call(luau),
            after
        }));
        for stage in [
            Stage::Launch,
            Stage::Initialize,
            Stage::ListTools,
            Stage::Call(StudioTool::ListRobloxStudios),
        ] {
            assert!(!counts(CallError::Timeout { stage, after }), "{stage}");
        }
        let stage = Stage::Call(luau);
        assert!(!counts(CallError::NoTimeLeft { stage }));
        let detail = String::new();
        assert!(!counts(CallError::Disconnected { stage, detail }));
        assert!(!went_unanswered(&studio_busy("s"), luau));
    }

    #[test]
    fn revision_moved_other_changed_names_at_most_twenty_and_the_message_counts_the_rest() {
        let names: Vec<String> = (0..25).rev().map(|i| format!("P{i:02}")).collect();
        let refs: Vec<&str> = names.iter().map(String::as_str).collect();
        for e in [
            revision_mismatch(&subject(), &refs),
            properties_changed(&subject(), vec![], &refs),
        ] {
            let report = betterstudio_protocol::ConflictReport::of_error(&e).unwrap();
            assert_eq!(report.other_changed.len(), diff::MAX_NAMES);
            assert_eq!(report.other_changed[0], "P00", "sorted");
            assert_eq!(report.other_changed[19], "P19");
            assert!(e.message.contains("and 5 more changed"), "{}", e.message);
        }
        let few = revision_mismatch(&subject(), &["Color"]);
        let report = betterstudio_protocol::ConflictReport::of_error(&few).unwrap();
        assert_eq!(report.other_changed, ["Color"]);
        assert!(!few.message.contains("more changed"), "{}", few.message);
        let gone = history_gone(&subject());
        let report = betterstudio_protocol::ConflictReport::of_error(&gone).unwrap();
        assert_eq!(report.cause.as_deref(), Some("history_gone"));
        assert!(report.other_changed.is_empty() && report.properties.is_empty());
    }

    #[test]
    fn revision_mismatch_without_an_expected_revision_says_changed_since_last_read() {
        let with = revision_mismatch(&subject(), &["Color"]);
        assert!(
            with.message
                .starts_with("Workspace.Part is at another revision than this write was based on"),
            "{}",
            with.message
        );
        let without = revision_mismatch(
            &Conflicted {
                expected: None,
                ..subject()
            },
            &["Color"],
        );
        assert!(
            without
                .message
                .starts_with("Workspace.Part changed since BetterStudio last read it"),
            "{}",
            without.message
        );
        assert!(
            !without.message.contains("this write was based on"),
            "{}",
            without.message
        );
        let report = betterstudio_protocol::ConflictReport::of_error(&without).unwrap();
        assert_eq!(report.cause.as_deref(), Some("revision_mismatch"));
        assert_eq!(report.other_changed, ["Color"]);
    }

    #[test]
    fn conflict_report_only_another_runs_instance_revision_is_from_another_run() {
        let run = "0123456789abcdef0123456789abcdef";
        let other = "fedcba9876543210fedcba9876543210";
        let r = |s: &str| Revision::parse(s).unwrap();
        assert!(from_other_run(&r(&format!("studio:{other}:7")), run));
        for same_or_not_ours in [
            format!("studio:{run}:7"),
            format!("studio:sha256:{}", "a".repeat(64)),
            "file:sha256:00".to_string(),
            format!("studio:{other}:"),
            format!("studio:{other}:x"),
            format!("studio:{}:1", other.to_uppercase()),
            "r1".to_string(),
        ] {
            assert!(
                !from_other_run(&r(&same_or_not_ours), run),
                "{same_or_not_ours}"
            );
        }
    }

    /// The replies recorded in `tests/fixtures/replies/<file>`.
    fn recorded(file: &str) -> Vec<(StudioTool, ToolReply)> {
        let path = format!(
            "{}/tests/fixtures/replies/{file}",
            env!("CARGO_MANIFEST_DIR")
        );
        let v: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        v["replies"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| {
                (
                    StudioTool::from_name(r["tool"].as_str().unwrap()).unwrap(),
                    ToolReply {
                        is_error: r["is_error"].as_bool().unwrap(),
                        text: r["text"].as_str().unwrap().to_string(),
                    },
                )
            })
            .collect()
    }

    const CX: ReplyContext<'static> = ReplyContext {
        studio_id: Some("<studio-id-1>"),
        path: Some("Workspace.DoesNotExist_0_2_Spike"),
    };

    /// Every recorded reply in `file` maps to `code`, keeps its text out of `message` and in
    /// `details.studio_text`.
    fn all_map_to(file: &str, code: ErrorCode, retriable: bool) {
        let replies = recorded(file);
        assert!(!replies.is_empty(), "{file}");
        for (tool, reply) in replies {
            let e =
                from_reply(tool, &reply, CX).unwrap_or_else(|| panic!("{file} {tool}: no error"));
            assert_eq!(e.code, code, "{file} {tool}");
            assert_eq!(e.retriable, retriable, "{file} {tool}");
            assert!(
                !e.message.contains(reply.text.trim()),
                "{file} {tool}: text in message"
            );
            assert_eq!(
                e.details.unwrap()["studio_text"],
                reply.text,
                "{file} {tool}"
            );
        }
    }

    #[test]
    fn fixture_reply_a_no_studios() {
        // An empty list isn't an error; a studio_id the list doesn't hold is not_connected.
        let [(tool, reply)] = recorded("A-no-studios.json").try_into().unwrap();
        assert_eq!(from_reply(tool, &reply, ReplyContext::default()), None);
        let v: Value = serde_json::from_str(&reply.text).unwrap();
        assert_eq!(v["studios"], json!([]));
        let e = studio_not_listed("<studio-id-1>");
        assert_eq!(e.code, ErrorCode::NotConnected);
        assert!(e.retriable);
    }

    #[test]
    fn fixture_reply_no_studio_connected() {
        // Decision 0010 rule 11 (D2): a recognised reply, not_connected and retriable.
        let [(tool, reply)] = recorded("no-studio-connected-macos.json")
            .try_into()
            .unwrap();
        assert_eq!(reply_kind(&reply), ReplyKind::NoStudioConnected);
        assert!(studio_gone(ReplyKind::NoStudioConnected));
        all_map_to(
            "no-studio-connected-macos.json",
            ErrorCode::NotConnected,
            true,
        );
        let e = from_reply(tool, &reply, CX).unwrap();
        assert_eq!(e.details.unwrap()["reply"], "no_studio_connected");
    }

    #[test]
    fn fixture_reply_b_studio_restart() {
        let replies = recorded("B-studio-restart.json");
        assert_eq!(
            from_reply(replies[0].0, &replies[0].1, CX),
            None,
            "the list itself"
        );
        let e = from_reply(replies[1].0, &replies[1].1, CX).unwrap();
        assert_eq!(reply_kind(&replies[1].1), ReplyKind::PlaceNotOpen);
        assert_eq!(e.code, ErrorCode::NotConnected);
        assert!(e.retriable);
    }

    #[test]
    fn fixture_reply_b_followup_stale_studio_id() {
        all_map_to(
            "B-followup-stale-studio-id.json",
            ErrorCode::NotConnected,
            true,
        );
    }

    #[test]
    fn fixture_reply_c_unknown_studio_id() {
        all_map_to("C-unknown-studio-id.json", ErrorCode::NotConnected, true);
    }

    #[test]
    fn fixture_reply_c_windows_unknown_studio_id() {
        all_map_to(
            "windows-C-unknown-studio-id.json",
            ErrorCode::NotConnected,
            true,
        );
    }

    #[test]
    fn fixture_reply_d_missing_instance_path() {
        // inspect_instance and search_game_tree say isError: false; the text still decides.
        let replies = recorded("D-missing-instance-path.json");
        assert!(!replies[0].1.is_error && !replies[1].1.is_error);
        all_map_to(
            "D-missing-instance-path.json",
            ErrorCode::InvalidRequest,
            false,
        );
    }

    #[test]
    fn fixture_reply_d_windows_missing_instance_path() {
        all_map_to(
            "windows-D-missing-instance-path.json",
            ErrorCode::InvalidRequest,
            false,
        );
    }

    #[test]
    fn fixture_reply_e_missing_property() {
        all_map_to("E-missing-property.json", ErrorCode::InvalidRequest, false);
        // inspect_instance just leaves the property out; the read reports it.
        let [(_, read)] = recorded("read-baseplate-macos.json").try_into().unwrap();
        let v: Value = serde_json::from_str(&read.text).unwrap();
        assert!(v["properties"].get("NotARealProperty").is_none());
        assert_eq!(
            missing_property("Workspace.Baseplate", "NotARealProperty").code,
            ErrorCode::InvalidRequest
        );
    }

    #[test]
    fn fixture_reply_e_windows_missing_property() {
        all_map_to(
            "windows-E-missing-property.json",
            ErrorCode::InvalidRequest,
            false,
        );
    }

    #[test]
    fn fixture_reply_inspect_twins_is_ambiguous() {
        // Studio answers a path that names two instances with every match and its uniqueId
        // (macOS run 1): the ambiguous-path invalid_request, naming each match.
        let [(tool, reply)] = recorded("inspect-twins-macos.json").try_into().unwrap();
        assert_eq!(tool, StudioTool::InspectInstance);
        assert_eq!(from_reply(tool, &reply, CX), None, "not an error text");
        let path = "Workspace.FixtureLab.Twins.Twin";
        let e = match crate::read::parse_inspect(&reply.text, "<studio-id-1>", path) {
            Err(e) => e,
            Ok(_) => panic!("an ambiguous path was read as one instance"),
        };
        assert_eq!(e.code, ErrorCode::InvalidRequest);
        assert!(!e.retriable);
        let d = e.details.unwrap();
        assert_eq!(d["reason"], "ambiguous_path");
        assert_eq!(d["path"], path);
        assert_eq!(
            d["matches"],
            json!([
                { "path": path, "class_name": "Part", "unique_id": "<unique-id-1>" },
                { "path": path, "class_name": "Part", "unique_id": "<unique-id-2>" },
            ])
        );
        assert_eq!(d["unique_ids"], json!(["<unique-id-1>", "<unique-id-2>"]));
    }

    #[test]
    fn fixture_reply_f_partial_failure() {
        // The raw text alone says nothing about which step landed: capability_unavailable with
        // the text attached. Inside the write template, its per-step result decides (stage 4).
        all_map_to(
            "F-partial-failure.json",
            ErrorCode::CapabilityUnavailable,
            false,
        );
    }

    #[test]
    fn fixture_reply_f_windows_partial_failure() {
        all_map_to(
            "windows-F-partial-failure.json",
            ErrorCode::CapabilityUnavailable,
            false,
        );
    }

    #[test]
    fn fixture_reply_g_server_binary_missing() {
        let e = from_call_error(&CallError::LaunchFailed {
            program: "/nonexistent/StudioMCP".into(),
            detail: "No such file or directory (os error 2)".into(),
        });
        assert_eq!(e.code, ErrorCode::NotConnected);
        assert!(e.message.contains("/nonexistent/StudioMCP"));
        assert!(!e.retriable);
    }

    #[test]
    fn fixture_reply_reads_are_not_errors() {
        for file in [
            "read-baseplate-macos.json",
            "read-baseplate-windows.json",
            "list-studios-macos.json",
            "probe-luau-windows.json",
            "search-workspace-windows.json",
        ] {
            for (tool, reply) in recorded(file) {
                assert_eq!(from_reply(tool, &reply, CX), None, "{file}");
            }
        }
    }

    #[test]
    fn unseen_text_is_capability_unavailable_with_the_text() {
        let reply = ToolReply {
            is_error: true,
            text: "Something Studio never said before".into(),
        };
        let e = from_reply(StudioTool::ExecuteLuau, &reply, CX).unwrap();
        assert_eq!(e.code, ErrorCode::CapabilityUnavailable);
        assert!(!e.retriable);
        assert_eq!(e.details.unwrap()["studio_text"], reply.text);
        // Not an error by its flag, but not the JSON a read expects either.
        let odd = ToolReply {
            is_error: false,
            text: "Error: something new".into(),
        };
        assert_eq!(from_reply(StudioTool::InspectInstance, &odd, CX), None);
        let e = unexpected_reply(StudioTool::InspectInstance, &odd, "an instance");
        assert_eq!(e.code, ErrorCode::CapabilityUnavailable);
        assert_eq!(e.details.unwrap()["studio_text"], odd.text);
    }

    #[test]
    fn timeouts_and_lost_connections() {
        let t = from_call_error(&CallError::Timeout {
            stage: Stage::Call(StudioTool::InspectInstance),
            after: Duration::from_secs(30),
        });
        assert_eq!(t.code, ErrorCode::Timeout);
        assert!(t.retriable);
        let d = from_call_error(&CallError::Disconnected {
            stage: Stage::Initialize,
            detail: "Transport closed".into(),
        });
        assert_eq!(d.code, ErrorCode::NotConnected);
        assert!(d.retriable);
        let r = from_call_error(&CallError::Rejected {
            stage: Stage::Call(StudioTool::ExecuteLuau),
            message: "Invalid params".into(),
        });
        assert_eq!(r.code, ErrorCode::CapabilityUnavailable);
        assert_eq!(r.details.unwrap()["studio_text"], "Invalid params");
    }

    #[test]
    fn a_luau_sandbox_limit_is_not_permission_denied() {
        // The text the 0.2 read probe caught with pcall, as an uncaught error would carry it.
        let reply = ToolReply {
            is_error: true,
            text: "The current thread cannot read 'UniqueId' (lacking capability RobloxScript)"
                .into(),
        };
        let e = from_reply(StudioTool::ExecuteLuau, &reply, CX).unwrap();
        assert_eq!(e.code, ErrorCode::CapabilityUnavailable);
    }

    #[test]
    fn script_source_is_permission_denied_until_1_6() {
        let e = script_source_refused("<studio-id-1>", "Workspace.Door.Script", "Source");
        assert_eq!(e.code, ErrorCode::PermissionDenied);
        assert!(!e.retriable);
        assert!(e.message.contains("sync.write_script"), "{}", e.message);
        let d = e.details.unwrap();
        assert_eq!(d["reason"], "script_source_until_1_6");
        assert_eq!(d["property"], "Source");
        assert_eq!(d["path"], "Workspace.Door.Script");
    }

    #[test]
    fn linked_source_is_permission_denied_until_1_6() {
        let e = script_source_refused("<studio-id-1>", "Workspace.Door.Script", "LinkedSource");
        assert_eq!(e.code, ErrorCode::PermissionDenied);
        assert!(!e.retriable);
        assert!(e.message.contains("LinkedSource"), "{}", e.message);
        let d = e.details.unwrap();
        assert_eq!(d["reason"], "script_source_until_1_6");
        assert_eq!(d["property"], "LinkedSource");
    }
}
