//! The capability probe (spec §13.2, §23; decision 0007 rule 12, `studio.probe`).
//!
//! One call says what Studio can do right now: the server, the contract check, the Studio
//! instances, and per operation `ready`, `unavailable` (with the reason) or `needs_approval`.
//! With a `studio_id` it also reads that Studio's build, place name, data model and fixture
//! marker, through one `execute_luau` call: the probe's only cost in Studio (one undo waypoint).
//! Without one, or when that Studio isn't listed or is listed as not answering, it sends no
//! `execute_luau`. Each part carries its own error, so the probe answers
//! even when parts of it fail (§13.6).

use std::time::Instant;

use betterstudio_protocol::OperationError;
use schemars::JsonSchema;
use serde::Serialize;
use serde_json::{Map, Value, json};

use crate::StudioAdapter;
use crate::connection::{CallError, Held, ServerInfo, deadline};
use crate::contract::{ContractReport, Feature};
use crate::errors::{self, ReplyContext};
use crate::playtest::{COPY_PREFIX, is_fixture_copy};
use crate::tools::StudioTool;

/// The probe's Luau, compiled in (0007 rule 10: templates are versioned with the adapter).
pub const PROBE_LUAU: &str = include_str!("../luau/probe.luau");

/// The `studio.*` operations, in the order the probe lists them: 1.3's, then 1.9's
/// `studio.run_tests` (decision 0013).
pub const OPERATIONS: [&str; 4] = [
    "studio.probe",
    "studio.read",
    "studio.set_properties",
    "studio.run_tests",
];

/// One part of the probe: its value, or the error that stopped it.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct ProbePart<T> {
    /// The part's value, when it was found.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<T>,
    /// Why it wasn't, otherwise.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<OperationError>,
}

impl<T> ProbePart<T> {
    fn ok(value: T) -> Self {
        Self {
            value: Some(value),
            error: None,
        }
    }

    /// A part that couldn't be read, and why.
    pub fn err(error: OperationError) -> Self {
        Self {
            value: None,
            error: Some(error),
        }
    }
}

/// Whether a listed Studio can be used yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum InstanceState {
    /// It has a place open.
    Ready,
    /// Listed with no name or mode `Unavailable`: no place is open. It sits on its start page, or is
    /// still loading (0.2 case B).
    Starting,
    /// Listed, but Studio itself doesn't answer: a playtest is just starting there, a place loads,
    /// or it is frozen. What it has open and in which mode isn't known.
    NotAnswering,
}

/// One Studio from `list_roblox_studios`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct StudioInstance {
    /// The id every other operation names.
    pub studio_id: String,
    /// The place's name, if Studio gave one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Studio's mode (`Edit`, `Play`, `Unavailable` …), as Studio gave it for the list.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    /// Ready, without a place open, or not answering.
    pub state: InstanceState,
    /// The open file's name, without its folder, when Studio gives one. Not in the probe's output.
    #[serde(skip)]
    #[schemars(skip)]
    pub file: Option<String>,
    /// Whether the place is stored on Roblox, when Studio says. Not in the probe's output.
    #[serde(skip)]
    #[schemars(skip)]
    pub on_roblox: Option<bool>,
    /// Whether the Studio answered for this list. While a playtest starts it doesn't, for a second
    /// or two, and is listed by its name alone (recorded, `playtest-overlaps-windows.json`). A
    /// frozen one is listed without its mode for as long as that lasts. Not in the probe's output,
    /// where `state` says it.
    #[serde(skip)]
    #[schemars(skip)]
    pub answers: bool,
}

impl StudioInstance {
    /// Whether the open place is a file on this computer named like a fixture copy,
    /// `fixture-run-<x>.rbxl` or `.rbxlx` (decision 0013 rule 3). Fails closed: a place stored on
    /// Roblox isn't one, whatever its name, and neither is one Studio doesn't say that of.
    pub fn has_fixture_copy_open(&self) -> bool {
        self.on_roblox == Some(false) && self.is_named_like_a_copy()
    }

    /// Whether the open place's file is named like a fixture copy.
    fn is_named_like_a_copy(&self) -> bool {
        let named = |name: &str| {
            let name = name.to_ascii_lowercase();
            let rest = name.strip_prefix(COPY_PREFIX).unwrap_or("");
            ["", ".rbxl", ".rbxlx"].iter().all(|end| rest != *end)
                && (rest.ends_with(".rbxl") || rest.ends_with(".rbxlx"))
        };
        // Studio names a window opened from a file after it, so the name does if `file` is gone.
        let file = self.file.as_deref().or(self.name.as_deref());
        file.is_some_and(named)
    }
}

/// What the probe read from one Studio.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct StudioDetails {
    /// The Studio asked about.
    pub studio_id: String,
    /// Studio's build, from Luau's `version()`, for example `0.750.0.7502041`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub build: Option<String>,
    /// The open place's name (`game.Name`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub place_name: Option<String>,
    /// Whether the Luau ran in the edit data model.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_edit: Option<bool>,
    /// `Workspace.BetterStudioFixture`'s value when it names a `fixture-place/` version, so
    /// tests and 1.4 can tell a fixture copy (§24).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fixture_version: Option<String>,
}

/// An operation's readiness (§13.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Readiness {
    /// It can run now.
    Ready,
    /// It can't run now; see the reason.
    Unavailable,
    /// It would need a person's separate approval. Nothing in 1.3 does.
    NeedsApproval,
}

/// Why an operation is unavailable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum UnavailableReason {
    /// Studio doesn't run on this OS.
    Os,
    /// A tool it needs is missing or changed (0007 rule 5).
    Contract,
    /// No Studio is open (or the server is off, or Studio is restarting: they look the same).
    NoStudio,
    /// The server couldn't be reached, or the named Studio isn't connected.
    NotConnected,
    /// No fixture copy is open, the only kind of place `studio.run_tests` plays (decision 0013
    /// rule 3): in the named Studio, or in any when none was named. In a real game that is how it
    /// should be, not something to fix.
    NotAFixture,
    /// A playtest is running there, so `studio.run_tests` can't start one (decision 0013 rule 4).
    Playing,
    /// The named Studio, or without a name every one that could do it, isn't answering now, as
    /// while a playtest starts, a place loads or Studio is frozen. For `studio.run_tests` that also
    /// means that nobody can say whether a fixture copy is open.
    Busy,
    /// A place named like a fixture copy is open, and Studio doesn't say whether it is stored on
    /// Roblox. So nobody can say whether it is one, and `studio.run_tests` refuses it.
    NotKnown,
}

/// One operation's line in the probe.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct OperationStatus {
    /// The operation's name.
    pub operation: String,
    /// Whether it can run now.
    pub status: Readiness,
    /// Why not, when it can't.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<UnavailableReason>,
}

/// Everything `studio.probe` reports.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct ProbeReport {
    /// The server's name and version.
    pub server: ProbePart<ServerInfo>,
    /// The contract check against the snapshot.
    pub contract: ProbePart<ContractReport>,
    /// The open Studios.
    pub instances: ProbePart<Vec<StudioInstance>>,
    /// The named Studio's details, only when the probe was given a `studio_id`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub studio: Option<ProbePart<StudioDetails>>,
    /// Each operation's readiness.
    pub operations: Vec<OperationStatus>,
}

fn status(operation: &str, reason: Option<UnavailableReason>) -> OperationStatus {
    OperationStatus {
        operation: operation.to_string(),
        status: if reason.is_some() {
            Readiness::Unavailable
        } else {
            Readiness::Ready
        },
        reason,
    }
}

impl ProbeReport {
    /// Adds what the named Studio's own Luau said of it. Only that shows whether the place has the
    /// fixture's marker, so tests may turn out not to run there after all. And if that Studio left
    /// the Luau unanswered, it froze after it was listed: nothing is ready there.
    pub fn add_studio(&mut self, studio_id: &str, studio: ProbePart<StudioDetails>) {
        if (studio.error.as_ref())
            .is_some_and(|e| errors::went_unanswered(e, StudioTool::ExecuteLuau))
        {
            let listed = self.instances.value.iter_mut().flatten();
            for instance in listed.filter(|s| s.studio_id == studio_id) {
                instance.state = InstanceState::NotAnswering;
                instance.answers = false;
            }
            for op in &mut self.operations {
                if op.operation != OPERATIONS[0] && op.reason != Some(UnavailableReason::Contract) {
                    *op = status(&op.operation, Some(UnavailableReason::Busy));
                }
            }
        }
        let mut operations = self.operations.iter_mut();
        if let Some(tests) = operations.find(|op| op.operation == OPERATIONS[3])
            && matches!(
                tests.reason,
                None | Some(UnavailableReason::Playing | UnavailableReason::NotKnown)
            )
            && studio.value.as_ref().is_some_and(|s| !is_fixture_copy(s))
        {
            *tests = status(OPERATIONS[3], Some(UnavailableReason::NotAFixture));
        }
        self.studio = Some(studio);
    }
}

/// `list_roblox_studios`'s text as instances, if it has the recorded shape.
pub fn parse_studios(text: &str) -> Option<Vec<StudioInstance>> {
    let v: Value = serde_json::from_str(text).ok()?;
    let list = v.get("studios")?.as_array()?;
    list.iter()
        .map(|s| {
            let studio_id = s.get("id")?.as_str()?.to_string();
            let name = s.get("name").and_then(Value::as_str).map(str::to_string);
            let mode = s.get("mode").and_then(Value::as_str).map(str::to_string);
            // Every Studio that answers gives its mode, so one without a mode didn't, whether or
            // not the list says so.
            let answers =
                mode.is_some() && s.get("responsive").and_then(Value::as_bool) != Some(false);
            let state = if !answers {
                InstanceState::NotAnswering
            } else if name.is_none() || mode.as_deref() == Some("Unavailable") {
                InstanceState::Starting
            } else {
                InstanceState::Ready
            };
            let file = s.get("file").and_then(Value::as_str);
            let file = file.and_then(|f| f.rsplit(['/', '\\']).next());
            Some(StudioInstance {
                studio_id,
                name,
                mode,
                state,
                file: file.map(str::to_string),
                on_roblox: s.get("persistedToCloud").and_then(Value::as_bool),
                answers,
            })
        })
        .collect()
}

impl StudioAdapter {
    /// Runs the capability probe. Never fails as a whole: each part carries its own error.
    pub async fn probe(&self, studio_id: Option<&str>) -> ProbeReport {
        let mut report = self.probe_without_luau(studio_id).await;
        if let Some(id) = studio_id
            && report.studio.is_none()
        {
            report.add_studio(id, self.studio_details(id).await);
        }
        report
    }

    /// [`Self::probe`] but for the one call that runs Luau, which reads the named Studio's build,
    /// place and marker, and which the daemon makes in that Studio's turn (decision 0014 rule 4).
    /// `studio` is left out when that call is still to be made ([`Self::studio_details`], then
    /// [`ProbeReport::add_studio`]); when there is no use in making it, it says why.
    pub async fn probe_without_luau(&self, studio_id: Option<&str>) -> ProbeReport {
        let connection = self.connection();
        let reached = async {
            Ok(match connection.server_info().await {
                Ok(server) => connection.contract().await.map(|c| (server, c)),
                Err(e) => Err(e),
            })
        };
        let not_connected = UnavailableReason::NotConnected;
        let reached = self.read_before_the_daemon_stops(studio_id, reached);
        let (server, contract) = match reached.await {
            Ok(Ok(reached)) => reached,
            Ok(Err(e)) => {
                let os = matches!(e, CallError::Unsupported);
                let reason = if os {
                    UnavailableReason::Os
                } else {
                    not_connected
                };
                return Self::probe_unreachable(&errors::from_call_error(&e), reason, studio_id);
            }
            Err(e) => return Self::probe_unreachable(&e, not_connected, studio_id),
        };

        let instances = if contract.allows(Feature::ProbeInstances) {
            let list = async { Ok(self.list_instances(studio_id).await) };
            let list = self.read_before_the_daemon_stops(studio_id, list);
            list.await.unwrap_or_else(ProbePart::err)
        } else {
            ProbePart::err(errors::feature_off(Feature::ProbeInstances, &contract))
        };
        // The named Studio's state, once there is a list: `None` in it is one that isn't listed.
        let state_of = |id: &str| {
            let list = instances.value.as_ref()?;
            let named = list.iter().find(|s| s.studio_id == id);
            Some(named.map(|s| s.state))
        };

        let studio = match studio_id {
            Some(id) if state_of(id) == Some(None) => {
                Some(ProbePart::err(errors::studio_not_listed(id)))
            }
            // Its Luau would only wait there until the time is up.
            Some(id) if state_of(id) == Some(Some(InstanceState::NotAnswering)) => {
                Some(ProbePart::err(errors::studio_busy(id)))
            }
            Some(_) if !contract.allows(Feature::ProbeBuild) => Some(ProbePart::err(
                errors::feature_off(Feature::ProbeBuild, &contract),
            )),
            // Nothing was asked about one Studio, or its details are still to be read.
            _ => None,
        };

        let probe_reason =
            (!contract.allows(Feature::ProbeInstances)).then_some(UnavailableReason::Contract);
        let studio_reason = |feature: Feature| {
            if !contract.allows(feature) {
                Some(UnavailableReason::Contract)
            } else if let Some(id) = studio_id {
                match state_of(id) {
                    Some(None) => Some(UnavailableReason::NotConnected),
                    Some(Some(InstanceState::Starting | InstanceState::NotAnswering)) => {
                        Some(UnavailableReason::Busy)
                    }
                    Some(Some(InstanceState::Ready)) | None => None,
                }
            } else {
                let any = |list: &[StudioInstance], state| list.iter().any(|s| s.state == state);
                match &instances.value {
                    Some(list) if any(list, InstanceState::Ready) => None,
                    Some(list) if any(list, InstanceState::NotAnswering) => {
                        Some(UnavailableReason::Busy)
                    }
                    Some(_) => Some(UnavailableReason::NoStudio),
                    None => Some(UnavailableReason::NotConnected),
                }
            }
        };
        let tests_reason = studio_reason(Feature::RunTests).or_else(|| {
            // The Studios a test run could be asked for: the named one, or every one listed.
            let listed = instances.value.as_deref().unwrap_or_default();
            let asked = |s: &&StudioInstance| studio_id.is_none_or(|id| s.studio_id == id);
            let in_state = |state| {
                listed
                    .iter()
                    .filter(asked)
                    .filter(move |s| s.state == state)
            };
            let mut copies = in_state(InstanceState::Ready)
                .filter(|s| s.has_fixture_copy_open())
                .peekable();
            if instances.value.is_none() {
                Some(UnavailableReason::NotConnected)
            } else if copies.peek().is_some() {
                let in_edit = copies.any(|s| s.mode.as_deref() == Some("Edit"));
                (!in_edit).then_some(UnavailableReason::Playing)
            } else if in_state(InstanceState::Ready)
                .any(|s| s.on_roblox.is_none() && s.is_named_like_a_copy())
            {
                Some(UnavailableReason::NotKnown)
            } else if in_state(InstanceState::NotAnswering).next().is_some() {
                // What it has open isn't known, so it may be a copy. One that is still starting has
                // no place open yet.
                Some(UnavailableReason::Busy)
            } else {
                Some(UnavailableReason::NotAFixture)
            }
        });
        let operations = vec![
            status(OPERATIONS[0], probe_reason),
            status(OPERATIONS[1], studio_reason(Feature::Read)),
            status(OPERATIONS[2], studio_reason(Feature::SetProperties)),
            status(OPERATIONS[3], tests_reason),
        ];

        ProbeReport {
            server: ProbePart::ok(server),
            contract: ProbePart::ok(contract),
            instances,
            studio,
            operations,
        }
    }

    /// The probe when the server can't be reached at all: every part carries the same error.
    fn probe_unreachable(
        error: &OperationError,
        reason: UnavailableReason,
        studio_id: Option<&str>,
    ) -> ProbeReport {
        ProbeReport {
            server: ProbePart::err(error.clone()),
            contract: ProbePart::err(error.clone()),
            instances: ProbePart::err(error.clone()),
            studio: studio_id.map(|_| ProbePart::err(error.clone())),
            operations: OPERATIONS
                .iter()
                .map(|op| status(op, Some(reason)))
                .collect(),
        }
    }

    /// The open Studios, from `list_roblox_studios`. Asked about one Studio (`wanted`), it waits
    /// for a server process that has just started to see it (decision 0010 rule 11): until then,
    /// the list is empty or leaves it out. It waits as long again for a Studio that is listed but
    /// doesn't answer, as while a playtest starts: until it does, its mode isn't known.
    pub(crate) async fn list_instances(
        &self,
        wanted: Option<&str>,
    ) -> ProbePart<Vec<StudioInstance>> {
        let Some(studio_id) = wanted else {
            return self.list_once().await;
        };
        if let Err(e) = self.connection().attach(studio_id).await {
            return ProbePart::err(errors::from_call_error(&e));
        }
        let config = self.connection().config();
        let until = Instant::now() + config.attach_wait;
        loop {
            let listed = self.list_once().await;
            let silent = listed
                .value
                .iter()
                .flatten()
                .any(|s| s.studio_id == studio_id && !s.answers);
            let needed = config.attach_poll + config.min_call_time;
            let time_left = deadline::time_left().is_none_or(|left| left >= needed);
            if !silent || !time_left || Instant::now() + config.attach_poll >= until {
                return listed;
            }
            tokio::time::sleep(config.attach_poll).await;
        }
    }

    /// One `list_roblox_studios`. The baselines of every Studio that isn't in it are dropped (0007
    /// rule 6), unless the list may only have missed it: a list can be older than another agent's
    /// read (decision 0014 rule 3), or older than Studio's attaching to a new server (decision 0010
    /// rule 11).
    async fn list_once(&self) -> ProbePart<Vec<StudioInstance>> {
        let tool = StudioTool::ListRobloxStudios;
        let answer = match self.connection().call(tool, Map::new()).await {
            Ok(answer) => answer,
            Err(e) => return ProbePart::err(errors::from_call_error(&e)),
        };
        let reply = &answer.reply;
        if let Some(e) = errors::from_reply(tool, reply, ReplyContext::default()) {
            return ProbePart::err(e);
        }
        let Some(list) = parse_studios(&reply.text) else {
            return ProbePart::err(errors::unexpected_reply(tool, reply, "a list of Studios"));
        };
        self.revisions().retain_studios(|sid| {
            list.iter().any(|s| s.studio_id == sid) || answer.may_have_missed(sid)
        });
        for studio in list.iter().filter(|s| s.mode.as_deref() == Some("Edit")) {
            self.forget_left_running(&studio.studio_id, answer.asked);
        }
        ProbePart::ok(list)
    }

    /// One Studio's build, place and fixture marker, through one `execute_luau` call in Edit.
    pub async fn studio_details(&self, studio_id: &str) -> ProbePart<StudioDetails> {
        let details = async { Ok(self.details_as(None, studio_id).await) };
        let details = self.read_before_the_daemon_stops(Some(studio_id), details);
        details.await.unwrap_or_else(ProbePart::err)
    }

    /// [`Self::studio_details`], for whoever `held` that Studio, or else beside everyone's calls.
    pub(crate) async fn details_as(
        &self,
        held: Option<&Held<'_>>,
        studio_id: &str,
    ) -> ProbePart<StudioDetails> {
        let tool = StudioTool::ExecuteLuau;
        let args = Map::from_iter([
            ("studio_id".to_string(), json!(studio_id)),
            ("datamodel_type".to_string(), json!("Edit")),
            ("code".to_string(), json!(PROBE_LUAU)),
        ]);
        let answer = match self.connection().call_as(held, tool, args).await {
            Ok(answer) => answer,
            Err(e) => return ProbePart::err(errors::from_call_error(&e)),
        };
        let reply = &answer.reply;
        let cx = ReplyContext {
            studio_id: Some(studio_id),
            path: None,
        };
        if let Some(e) = errors::from_reply(tool, reply, cx) {
            self.drop_if_gone(&answer, studio_id);
            return ProbePart::err(e);
        }
        let parsed: Option<Map<String, Value>> = serde_json::from_str(&reply.text).ok();
        let Some(v) = parsed.filter(|v| v.get("template") == Some(&json!("probe/1"))) else {
            return ProbePart::err(errors::unexpected_reply(
                tool,
                reply,
                "the probe template's answer",
            ));
        };
        let text = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
        ProbePart::ok(StudioDetails {
            studio_id: studio_id.to_string(),
            build: text("build"),
            place_name: text("place_name"),
            is_edit: v.get("is_edit").and_then(Value::as_bool),
            fixture_version: text("fixture_marker").filter(|m| m.starts_with("fixture-place/")),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Decision 0013 rule 3: which place's code may be played. When in doubt, it isn't.
    #[test]
    fn only_a_local_file_named_like_a_copy_is_a_fixture_copy() {
        let open = |file: Option<&str>, name: Option<&str>, on_roblox: Option<bool>| {
            let studio = StudioInstance {
                studio_id: "s".into(),
                name: name.map(str::to_string),
                mode: Some("Edit".into()),
                state: InstanceState::Ready,
                file: file.map(str::to_string),
                on_roblox,
                answers: true,
            };
            studio.has_fixture_copy_open()
        };
        let local = Some(false);
        assert!(open(Some("fixture-run-a.rbxlx"), None, local));
        assert!(open(Some("Fixture-Run-a.RBXL"), None, local));
        assert!(open(None, Some("fixture-run-a.rbxlx"), local));
        // Stored on Roblox, or Studio doesn't say.
        assert!(!open(Some("fixture-run-a.rbxlx"), None, Some(true)));
        assert!(!open(Some("fixture-run-a.rbxlx"), None, None));
        // The original, a game, a name that isn't a file's, and a name with nothing in it.
        for name in [
            "fixture-place.rbxlx",
            "MyGame.rbxl",
            "fixture-run-a",
            "fixture-run-.rbxlx",
            "my-fixture-run-a.rbxlx",
        ] {
            assert!(
                !open(Some(name), Some("fixture-run-a.rbxlx"), local),
                "{name}"
            );
        }
        assert!(!open(None, None, local));
    }

    #[test]
    fn recorded_lists_parse() {
        let one = r#"{"studios":[{"id":"<studio-id-1>","mode":"Edit","name":"Place1","persistedToCloud":false,"state":"- Current Studio Mode: Edit"}]}"#;
        let list = parse_studios(one).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].state, InstanceState::Ready);
        // 0.2 case B: a restarting Studio has no name and mode Unavailable.
        let starting = r#"{"studios":[{"id":"<studio-id-2>","name":null,"mode":"Unavailable"}]}"#;
        assert_eq!(
            parse_studios(starting).unwrap()[0].state,
            InstanceState::Starting
        );
        // One on its start page (a real Mac, 2026-12-24).
        let start_page = r#"{"studios":[{"id":"<studio-id-1>","mode":"Unavailable","name":null,"state":"Place is not open"}]}"#;
        assert_eq!(
            parse_studios(start_page).unwrap()[0].state,
            InstanceState::Starting
        );
        assert_eq!(parse_studios(r#"{"studios":[]}"#).unwrap(), []);
        // A window opened from a file says so (recorded on both systems).
        let file = r#"{"studios":[{"file":"C:\\x\\fixture-run-19.rbxlx","id":"<studio-id-1>","mode":"Edit","name":"fixture-run-19.rbxlx","persistedToCloud":false}]}"#;
        let copy = &parse_studios(file).unwrap()[0];
        assert_eq!(copy.file.as_deref(), Some("fixture-run-19.rbxlx"));
        assert_eq!(copy.on_roblox, Some(false));
        assert!(copy.answers);
        let shown = serde_json::to_value(copy).unwrap();
        for internal in ["file", "on_roblox", "answers"] {
            assert!(shown.get(internal).is_none(), "{shown}");
        }
        // The same window while a playtest starts: it may well be a copy, and nothing says so.
        let silent = r#"{"studios":[{"id":"<studio-id-1>","name":"fixture-run-19.rbxlx","responsive":false}]}"#;
        let silent = &parse_studios(silent).unwrap()[0];
        assert!(!silent.answers);
        assert!(!silent.has_fixture_copy_open());
        assert_eq!(silent.state, InstanceState::NotAnswering);
        assert_eq!(
            serde_json::to_value(silent).unwrap()["state"],
            "not_answering"
        );
        // A frozen one has no mode; whether the list says anything more of it isn't recorded.
        for frozen in [
            r#"{"studios":[{"id":"<studio-id-1>","name":"fixture-run-19.rbxlx"}]}"#,
            r#"{"studios":[{"id":"<studio-id-1>","name":null}]}"#,
            r#"{"studios":[{"id":"<studio-id-1>","name":"x.rbxl","mode":null,"persistedToCloud":false}]}"#,
            r#"{"studios":[{"id":"<studio-id-1>","name":"x.rbxl","mode":"Edit","responsive":false}]}"#,
        ] {
            let frozen = &parse_studios(frozen).unwrap()[0];
            assert!(!frozen.answers, "{frozen:?}");
            assert_eq!(frozen.state, InstanceState::NotAnswering, "{frozen:?}");
        }
        assert_eq!(parse_studios("not json"), None);
        assert_eq!(parse_studios(r#"{"studios":[{"name":"x"}]}"#), None);
    }

    #[test]
    fn the_probe_template_only_reads() {
        assert!(PROBE_LUAU.starts_with("-- betterstudio:probe v1"));
        let code: String = PROBE_LUAU
            .lines()
            .filter(|l| !l.trim_start().starts_with("--"))
            .collect::<Vec<_>>()
            .join("\n");
        // No recording, no deletes, no reparenting, no attributes.
        for banned in [
            "ChangeHistoryService",
            "Destroy",
            ".Parent",
            "SetAttribute",
            "workspace.",
        ] {
            assert!(!code.contains(banned), "{banned}");
        }
        // And nothing that may yield, compared without regard to case like the write
        // template's check: `wait` (so `WaitForChild` too), `spawn`, `delay`, `defer`,
        // `coroutine`, `task.`, `yield`, and any `…Async` method.
        let lower = code.to_lowercase();
        for banned in [
            "wait",
            "spawn",
            "delay",
            "defer",
            "coroutine",
            "task.",
            "yield",
            "async",
        ] {
            assert!(!lower.contains(banned), "{banned}");
        }
    }
}
