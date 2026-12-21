//! The capability probe (spec §13.2, §23; decision 0007 rule 12, `studio.probe`).
//!
//! One call says what Studio can do right now: the server, the contract check, the Studio
//! instances, and per operation `ready`, `unavailable` (with the reason) or `needs_approval`.
//! With a `studio_id` it also reads that Studio's build, place name, data model and fixture
//! marker, through one `execute_luau` call: the probe's only cost in Studio (one undo waypoint).
//! Without one it sends no `execute_luau`. Each part carries its own error, so the probe answers
//! even when parts of it fail (§13.6).

use std::collections::BTreeSet;

use betterstudio_protocol::OperationError;
use schemars::JsonSchema;
use serde::Serialize;
use serde_json::{Map, Value, json};

use crate::StudioAdapter;
use crate::connection::{CallError, ServerInfo};
use crate::contract::{ContractReport, Feature};
use crate::errors::{self, ReplyContext};
use crate::tools::StudioTool;

/// The probe's Luau, compiled in (0007 rule 10: templates are versioned with the adapter).
pub const PROBE_LUAU: &str = include_str!("../luau/probe.luau");

/// The operations 1.3 offers, in the order the probe lists them.
pub const OPERATIONS: [&str; 3] = ["studio.probe", "studio.read", "studio.set_properties"];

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
    /// Listed with no name or mode `Unavailable`: still starting (0.2 case B).
    Starting,
}

/// One Studio from `list_roblox_studios`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct StudioInstance {
    /// The id every other operation names.
    pub studio_id: String,
    /// The place's name, if Studio gave one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Studio's mode (`Edit`, `Play`, `Unavailable` …), as Studio gave it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    /// Ready, or still starting.
    pub state: InstanceState,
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

/// `list_roblox_studios`'s text as instances, if it has the recorded shape.
pub fn parse_studios(text: &str) -> Option<Vec<StudioInstance>> {
    let v: Value = serde_json::from_str(text).ok()?;
    let list = v.get("studios")?.as_array()?;
    list.iter()
        .map(|s| {
            let studio_id = s.get("id")?.as_str()?.to_string();
            let name = s.get("name").and_then(Value::as_str).map(str::to_string);
            let mode = s.get("mode").and_then(Value::as_str).map(str::to_string);
            let starting = name.is_none() || mode.as_deref() == Some("Unavailable");
            Some(StudioInstance {
                studio_id,
                name,
                mode,
                state: if starting {
                    InstanceState::Starting
                } else {
                    InstanceState::Ready
                },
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
            report.studio = Some(self.studio_details(id).await);
        }
        report
    }

    /// [`Self::probe`] but for the one call that runs Luau, which reads the named Studio's build,
    /// place and marker, and which the daemon makes in that Studio's turn (decision 0014 rule 4).
    /// `studio` is left out when that call is still to be made ([`Self::studio_details`]); when
    /// there is no use in making it, it says why.
    pub async fn probe_without_luau(&self, studio_id: Option<&str>) -> ProbeReport {
        let connection = self.connection();
        if let Some(id) = studio_id
            && let Err(e) = connection.attach(id).await
        {
            return Self::probe_unreachable(&e, studio_id);
        }
        let server = match connection.server_info().await {
            Ok(info) => info,
            Err(e) => return Self::probe_unreachable(&e, studio_id),
        };
        let contract = match connection.contract().await {
            Ok(c) => c,
            Err(e) => return Self::probe_unreachable(&e, studio_id),
        };

        let instances = if contract.allows(Feature::ProbeInstances) {
            self.list_instances().await
        } else {
            ProbePart::err(errors::feature_off(Feature::ProbeInstances, &contract))
        };
        let listed: Option<BTreeSet<String>> = instances
            .value
            .as_ref()
            .map(|list| list.iter().map(|s| s.studio_id.clone()).collect());

        let studio = match studio_id {
            Some(id) if listed.as_ref().is_some_and(|l| !l.contains(id)) => {
                Some(ProbePart::err(errors::studio_not_listed(id)))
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
                match &listed {
                    Some(l) if !l.contains(id) => Some(UnavailableReason::NotConnected),
                    _ => None,
                }
            } else {
                match &instances.value {
                    Some(list) if list.iter().any(|s| s.state == InstanceState::Ready) => None,
                    Some(_) => Some(UnavailableReason::NoStudio),
                    None => Some(UnavailableReason::NotConnected),
                }
            }
        };
        let operations = vec![
            status(OPERATIONS[0], probe_reason),
            status(OPERATIONS[1], studio_reason(Feature::Read)),
            status(OPERATIONS[2], studio_reason(Feature::SetProperties)),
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
    fn probe_unreachable(e: &CallError, studio_id: Option<&str>) -> ProbeReport {
        let error = errors::from_call_error(e);
        let reason = if matches!(e, CallError::Unsupported) {
            UnavailableReason::Os
        } else {
            UnavailableReason::NotConnected
        };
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

    /// The open Studios. The baselines of every other one are dropped (0007 rule 6), unless the
    /// list may only have missed it: a list can be older than another agent's read (decision 0014
    /// rule 3), or older than Studio's attaching to a new server (decision 0010 rule 11).
    async fn list_instances(&self) -> ProbePart<Vec<StudioInstance>> {
        let tool = StudioTool::ListRobloxStudios;
        let answer = match self.connection().ask(tool, Map::new()).await {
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
        let window = self.connection().config().attach_wait;
        self.revisions().retain_studios(|sid| {
            list.iter().any(|s| s.studio_id == sid) || answer.may_have_missed(sid, window)
        });
        ProbePart::ok(list)
    }

    /// A Studio's build, place and fixture marker, read with Luau.
    pub async fn studio_details(&self, studio_id: &str) -> ProbePart<StudioDetails> {
        let tool = StudioTool::ExecuteLuau;
        let args = Map::from_iter([
            ("studio_id".to_string(), json!(studio_id)),
            ("datamodel_type".to_string(), json!("Edit")),
            ("code".to_string(), json!(PROBE_LUAU)),
        ]);
        let reply = match self.connection().call(tool, args).await {
            Ok(r) => r,
            Err(e) => return ProbePart::err(errors::from_call_error(&e)),
        };
        let cx = ReplyContext {
            studio_id: Some(studio_id),
            path: None,
        };
        if let Some(e) = errors::from_reply(tool, &reply, cx) {
            if errors::studio_gone(errors::reply_kind(&reply)) {
                self.revisions().drop_studio(studio_id);
            }
            return ProbePart::err(e);
        }
        let parsed: Option<Map<String, Value>> = serde_json::from_str(&reply.text).ok();
        let Some(v) = parsed.filter(|v| v.get("template") == Some(&json!("probe/1"))) else {
            return ProbePart::err(errors::unexpected_reply(
                tool,
                &reply,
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
        assert_eq!(parse_studios(r#"{"studios":[]}"#).unwrap(), []);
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
