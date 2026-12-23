//! The contract check (decision 0001 rule 3, 0007 rule 5).
//!
//! `contract/studio-mcp-tools.json` is a snapshot of the allowlisted tools' names and input
//! schemas as BetterStudio was built against them, without the `description` and `title`
//! keywords (Roblox rewrites that text freely). On every connect, and after
//! `notifications/tools/list_changed`, [`ContractReport::check`] compares the live tool list with
//! it, tool by tool, and says which adapter features that turns off. Nothing is cached by Studio
//! build or server version: the tool list is the only input.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::Serialize;
use serde_json::{Map, Value};

use crate::tools::StudioTool;

/// The checked-in snapshot.
pub const SNAPSHOT: &str = include_str!("../contract/studio-mcp-tools.json");

/// One tool as the server listed it.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolEntry {
    /// The tool's name.
    pub name: String,
    /// Its description: agent-facing text from Roblox, compared only to list changes.
    pub description: Option<String>,
    /// Its input schema.
    pub input_schema: Value,
}

/// How one allowlisted tool compares with the snapshot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ToolStatus {
    /// Listed, with the snapshot's input schema.
    Matches,
    /// Not listed.
    Missing,
    /// Listed, with a different input schema.
    SchemaChanged,
}

/// One allowlisted tool's check.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct ToolCheck {
    /// The tool's name.
    pub tool: String,
    /// How it compares with the snapshot.
    pub status: ToolStatus,
    /// Whether its description differs from the last list this adapter saw. Never turns
    /// anything off.
    pub description_changed: bool,
}

/// What the adapter can do, each part needing its own tools (0007 rule 5's table).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, JsonSchema)]
pub enum Feature {
    /// `studio.probe`'s list of Studio instances.
    #[serde(rename = "studio.probe/instances")]
    ProbeInstances,
    /// `studio.probe`'s build read for a named `studio_id`.
    #[serde(rename = "studio.probe/build")]
    ProbeBuild,
    /// `studio.read`.
    #[serde(rename = "studio.read")]
    Read,
    /// `studio.set_properties`.
    #[serde(rename = "studio.set_properties")]
    SetProperties,
    /// Script readback and the integration check, for `sync.check` and `sync.write_script`
    /// (decision 0009 rule 7's row in 0007 rule 5's table).
    #[serde(rename = "sync/script_readback")]
    ScriptReadback,
    /// `studio.run_tests` (decision 0013 rule 2's row in 0007 rule 5's table).
    #[serde(rename = "studio.run_tests")]
    RunTests,
    /// `asset.import` and `asset.check` (decision 0018).
    #[serde(rename = "asset.import")]
    AssetImport,
    /// `studio.capture` (roadmap 2A).
    #[serde(rename = "studio.capture")]
    Capture,
    /// `rig.inspect` (roadmap 2A).
    #[serde(rename = "rig.inspect")]
    InspectRig,
}

impl Feature {
    /// Every feature.
    pub const ALL: [Feature; 9] = [
        Feature::ProbeInstances,
        Feature::ProbeBuild,
        Feature::Read,
        Feature::SetProperties,
        Feature::ScriptReadback,
        Feature::RunTests,
        Feature::AssetImport,
        Feature::Capture,
        Feature::InspectRig,
    ];

    /// The tools this feature calls.
    pub fn tools(self) -> &'static [StudioTool] {
        match self {
            Feature::ProbeInstances => &[StudioTool::ListRobloxStudios],
            Feature::ProbeBuild => &[StudioTool::ExecuteLuau],
            Feature::Read => &[StudioTool::InspectInstance, StudioTool::SearchGameTree],
            Feature::SetProperties => &[
                StudioTool::ExecuteLuau,
                StudioTool::InspectInstance,
                StudioTool::SearchGameTree,
            ],
            Feature::ScriptReadback => &[
                StudioTool::ScriptRead,
                StudioTool::InspectInstance,
                StudioTool::SearchGameTree,
            ],
            Feature::RunTests => &[
                StudioTool::ListRobloxStudios,
                StudioTool::ExecuteLuau,
                StudioTool::StartStopPlay,
            ],
            Feature::AssetImport => &[StudioTool::ListRobloxStudios, StudioTool::ExecuteLuau],
            Feature::Capture => &[
                StudioTool::ListRobloxStudios,
                StudioTool::GetStudioState,
                StudioTool::ExecuteLuau,
                StudioTool::ScreenCapture,
            ],
            Feature::InspectRig => &[StudioTool::ListRobloxStudios, StudioTool::ExecuteLuau],
        }
    }

    /// The name agents see.
    pub fn name(self) -> &'static str {
        match self {
            Feature::ProbeInstances => "studio.probe/instances",
            Feature::ProbeBuild => "studio.probe/build",
            Feature::Read => "studio.read",
            Feature::SetProperties => "studio.set_properties",
            Feature::ScriptReadback => "sync/script_readback",
            Feature::RunTests => "studio.run_tests",
            Feature::AssetImport => "asset.import",
            Feature::Capture => "studio.capture",
            Feature::InspectRig => "rig.inspect",
        }
    }
}

/// The result of comparing a live tool list with the snapshot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct ContractReport {
    /// One entry per allowlisted tool, in allowlist order.
    pub tools: Vec<ToolCheck>,
    /// The features turned off because a tool they need is missing or changed.
    pub disabled: Vec<Feature>,
}

impl ContractReport {
    /// Compares `live` with the checked-in snapshot. `previous` holds the descriptions seen at
    /// the last check (empty at the first); a tool's description counts as changed only if it
    /// was seen before with other text.
    pub fn check(live: &[ToolEntry], previous: &BTreeMap<String, String>) -> Self {
        Self::check_against(&snapshot_schemas(), live, previous)
    }

    /// [`Self::check`] against another snapshot (tests).
    pub fn check_against(
        snapshot: &BTreeMap<String, Value>,
        live: &[ToolEntry],
        previous: &BTreeMap<String, String>,
    ) -> Self {
        let tools: Vec<ToolCheck> = StudioTool::ALL
            .iter()
            .map(|tool| {
                let found = live.iter().find(|t| t.name == tool.name());
                let status = match (found, snapshot.get(tool.name())) {
                    (None, _) => ToolStatus::Missing,
                    (Some(t), Some(expected)) if normalize(&t.input_schema) == *expected => {
                        ToolStatus::Matches
                    }
                    (Some(_), _) => ToolStatus::SchemaChanged,
                };
                let description_changed = match (found, previous.get(tool.name())) {
                    (Some(t), Some(before)) => t.description.as_deref().unwrap_or("") != before,
                    _ => false,
                };
                ToolCheck {
                    tool: tool.name().to_string(),
                    status,
                    description_changed,
                }
            })
            .collect();
        let broken = |tool: &StudioTool| {
            tools
                .iter()
                .any(|c| c.tool == tool.name() && c.status != ToolStatus::Matches)
        };
        let disabled = Feature::ALL
            .into_iter()
            .filter(|f| f.tools().iter().any(broken))
            .collect();
        Self { tools, disabled }
    }

    /// Whether `feature` is usable with this tool list.
    pub fn allows(&self, feature: Feature) -> bool {
        !self.disabled.contains(&feature)
    }

    /// The tools that make `feature` unusable, with their status.
    pub fn blockers(&self, feature: Feature) -> Vec<&ToolCheck> {
        self.tools
            .iter()
            .filter(|c| {
                c.status != ToolStatus::Matches
                    && feature.tools().iter().any(|t| t.name() == c.tool)
            })
            .collect()
    }
}

/// Each allowlisted tool's description, for the next check's `previous`.
pub fn descriptions(live: &[ToolEntry]) -> BTreeMap<String, String> {
    live.iter()
        .filter(|t| StudioTool::from_name(&t.name).is_some())
        .map(|t| (t.name.clone(), t.description.clone().unwrap_or_default()))
        .collect()
}

/// The snapshot's tools and their normalised input schemas.
pub fn snapshot_schemas() -> BTreeMap<String, Value> {
    let snapshot: Value = serde_json::from_str(SNAPSHOT).expect("the contract snapshot parses");
    snapshot["tools"]
        .as_object()
        .expect("the snapshot has a tools object")
        .iter()
        .map(|(name, entry)| (name.clone(), normalize(&entry["inputSchema"])))
        .collect()
}

/// A snapshot document for `live`'s allowlisted tools, naming `sources`. This is how
/// `contract/studio-mcp-tools.json` was made (from the recorded 0.6 list); after a live run
/// shows a change, a person regenerates it with this and commits it on its own.
pub fn snapshot_document(live: &[ToolEntry], sources: &[&str]) -> Value {
    let mut tools = Map::new();
    for tool in StudioTool::ALL {
        if let Some(t) = live.iter().find(|t| t.name == tool.name()) {
            let mut entry = Map::new();
            entry.insert("inputSchema".into(), normalize(&t.input_schema));
            tools.insert(tool.name().into(), Value::Object(entry));
        }
    }
    serde_json::json!({
        "about": "The allowlisted tools of Roblox Studio's MCP server that BetterStudio was built against: names and input schemas only, without description or title keywords (decision 0007 rule 5). Change it only after a live run shows a change, in its own commit.",
        "sources": sources,
        "tools": Value::Object(tools),
    })
}

/// A schema without the keywords that only carry text for people (`description`, `title`), and
/// with `required` sorted. Property names inside `properties` are kept, whatever they are.
pub fn normalize(schema: &Value) -> Value {
    normalize_schema(schema)
}

fn normalize_schema(v: &Value) -> Value {
    match v {
        Value::Object(map) => {
            let mut out = Map::new();
            for (k, val) in map {
                match k.as_str() {
                    "description" | "title" => {}
                    // A map from property names to schemas: keep every key.
                    "properties" | "patternProperties" | "$defs" | "definitions" => {
                        let inner = match val {
                            Value::Object(props) => Value::Object(
                                props
                                    .iter()
                                    .map(|(name, s)| (name.clone(), normalize_schema(s)))
                                    .collect(),
                            ),
                            other => other.clone(),
                        };
                        out.insert(k.clone(), inner);
                    }
                    "required" => {
                        let mut r = val.as_array().cloned().unwrap_or_default();
                        r.sort_by_key(|v| v.to_string());
                        out.insert(k.clone(), Value::Array(r));
                    }
                    _ => {
                        out.insert(k.clone(), normalize_schema(val));
                    }
                }
            }
            Value::Object(out)
        }
        Value::Array(items) => Value::Array(items.iter().map(normalize_schema).collect()),
        other => other.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// The snapshot's `sources`, newest first.
    const SNAPSHOT_SOURCES: &[&str] = &[
        "adapters/studio/tests/fixtures/tools/0.751.0.7511598-macos.json (0.751.0.7511598, macOS, 2026-12-21)",
        "adapters/studio/tests/fixtures/tools/0.751-macos.json (0.751, macOS, 2026-12-16)",
        "spikes/studio-bridge/evidence/fixture-0.6-windows/preflight.json at f0281a1 (0.6, Windows)",
        "spikes/studio-bridge/evidence/failures/AB-recovery-preflight.json at bbb6a23 (0.2, macOS, after restart)",
        "spikes/studio-bridge/evidence/preflight.json at bbb6a23 (0.2, macOS, first launch)",
    ];

    /// The list the snapshot is made from.
    const LATEST: &str = "0.751.0.7511598-macos.json";

    fn recorded(file: &str) -> Vec<ToolEntry> {
        let path = format!("{}/tests/fixtures/tools/{file}", env!("CARGO_MANIFEST_DIR"));
        let v: Value = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        v["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| ToolEntry {
                name: t["name"].as_str().unwrap().into(),
                description: t["description_sha256"].as_str().map(str::to_string),
                input_schema: t["inputSchema"].clone(),
            })
            .collect()
    }

    #[test]
    fn snapshot_is_the_newest_0_751_list() {
        let doc = snapshot_document(&recorded(LATEST), SNAPSHOT_SOURCES);
        let checked_in: Value = serde_json::from_str(SNAPSHOT).unwrap();
        assert_eq!(doc, checked_in, "regenerate contract/studio-mcp-tools.json");
    }

    #[test]
    fn snapshot_holds_only_allowlisted_tools() {
        let names: Vec<String> = snapshot_schemas().into_keys().collect();
        assert_eq!(names.len(), StudioTool::ALL.len());
        for name in &names {
            assert!(StudioTool::from_name(name).is_some(), "{name}");
            assert!(!crate::tools::is_excluded(name), "{name}");
        }
        assert!(!SNAPSHOT.contains("\"description\""));
    }

    #[test]
    fn the_latest_list_matches_the_snapshot() {
        let report = ContractReport::check(&recorded(LATEST), &BTreeMap::new());
        assert!(
            report.tools.iter().all(|c| c.status == ToolStatus::Matches),
            "{report:?}"
        );
        assert!(report.disabled.is_empty());
    }

    /// Studio 0.751 added `execute_luau`'s optional `timeout` and `screen_capture`'s required
    /// `datamodel_type`, and 0.751.0.7511598 made `datamodel_type` required in `inspect_instance`
    /// and `script_read` too. The older lists differ from the snapshot in those tools only.
    #[test]
    fn older_recorded_lists_differ_only_where_studio_changed() {
        let since_0_750 = [
            "inspect_instance",
            "execute_luau",
            "script_read",
            "screen_capture",
        ];
        for (file, expected) in [
            ("0.2-macos-first-launch.json", &since_0_750[..]),
            ("0.2-macos-after-restart.json", &since_0_750[..]),
            ("0.6-windows.json", &since_0_750[..]),
            ("0.751-macos.json", &["inspect_instance", "script_read"][..]),
        ] {
            let report = ContractReport::check(&recorded(file), &BTreeMap::new());
            let changed: Vec<&str> = report
                .tools
                .iter()
                .filter(|c| c.status != ToolStatus::Matches)
                .map(|c| c.tool.as_str())
                .collect();
            assert_eq!(changed, expected, "{file}");
        }
    }

    #[test]
    fn a_missing_tool_turns_off_only_its_features() {
        let live: Vec<ToolEntry> = recorded(LATEST)
            .into_iter()
            .filter(|t| t.name != "execute_luau")
            .collect();
        let report = ContractReport::check(&live, &BTreeMap::new());
        assert_eq!(
            report.disabled,
            [
                Feature::ProbeBuild,
                Feature::SetProperties,
                Feature::RunTests,
                Feature::AssetImport,
                Feature::Capture,
                Feature::InspectRig
            ]
        );
        assert!(report.allows(Feature::Read));
        assert!(report.allows(Feature::ProbeInstances));
        assert_eq!(
            report.blockers(Feature::SetProperties)[0].tool,
            "execute_luau"
        );
    }

    #[test]
    fn a_missing_script_read_turns_off_only_script_readback() {
        let live: Vec<ToolEntry> = recorded(LATEST)
            .into_iter()
            .filter(|t| t.name != "script_read")
            .collect();
        let report = ContractReport::check(&live, &BTreeMap::new());
        assert_eq!(report.disabled, [Feature::ScriptReadback]);
        assert!(report.allows(Feature::Read));
        assert!(report.allows(Feature::SetProperties));
        assert_eq!(
            report.blockers(Feature::ScriptReadback)[0].tool,
            "script_read"
        );
    }

    #[test]
    fn a_changed_script_read_turns_off_only_script_readback() {
        let mut live = recorded(LATEST);
        let t = live.iter_mut().find(|t| t.name == "script_read").unwrap();
        t.input_schema["required"] = json!(["studio_id", "target_file", "should_read_entire_file"]);
        let report = ContractReport::check(&live, &BTreeMap::new());
        assert_eq!(report.disabled, [Feature::ScriptReadback]);
        assert_eq!(
            report.blockers(Feature::ScriptReadback)[0].status,
            ToolStatus::SchemaChanged
        );
    }

    #[test]
    fn descriptions_and_titles_inside_schemas_are_ignored() {
        let mut live = recorded(LATEST);
        let t = live
            .iter_mut()
            .find(|t| t.name == "inspect_instance")
            .unwrap();
        t.input_schema["properties"]["path"]["description"] = json!("Rewritten by Roblox");
        t.input_schema["title"] = json!("A title");
        t.input_schema["required"] = json!(["studio_id", "path", "datamodel_type"]);
        let report = ContractReport::check(&live, &BTreeMap::new());
        assert!(report.disabled.is_empty(), "{report:?}");
    }

    #[test]
    fn a_property_named_description_is_still_compared() {
        let schema = json!({"type": "object", "properties": {"description": {"type": "string", "description": "x"}}});
        assert_eq!(
            normalize(&schema),
            json!({"type": "object", "properties": {"description": {"type": "string"}}})
        );
    }

    #[test]
    fn description_changes_are_listed_but_turn_nothing_off() {
        let live = recorded(LATEST);
        let mut before = descriptions(&live);
        before.insert("execute_luau".into(), "an older text".into());
        let report = ContractReport::check(&live, &before);
        let luau = report
            .tools
            .iter()
            .find(|c| c.tool == "execute_luau")
            .unwrap();
        assert!(luau.description_changed);
        assert_eq!(luau.status, ToolStatus::Matches);
        assert!(report.disabled.is_empty());
    }
}
