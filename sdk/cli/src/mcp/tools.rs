//! The MCP tools (decision 0008 rule 13): one tool per family and side-effect class, plus
//! `describe_operation`, built from the daemon's `daemon.operations` list. Every fact a
//! description gives about an operation comes from its descriptor; the only hand-written text is
//! each family's opening line. Nothing here comes from Studio's own tool descriptions (0007 rule
//! 7, R27).

use std::collections::BTreeMap;
use std::sync::Arc;

use betterstudio_protocol::{OperationDescriptor, SideEffects};
use betterstudio_sdk::frontdoor::mcp_family;
use rmcp::model::{JsonObject, Tool, ToolAnnotations};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::op::effects_name;

/// The family tools, in the order the tool list gives them, with each one's opening line.
pub const FAMILIES: [(&str, &str); 3] = [
    (
        "project",
        "What BetterStudio knows about this project, its daemon and its sync. Changes nothing.",
    ),
    (
        "scene_read",
        "Probes and reads the open Roblox Studio place. Changes nothing in the place.",
    ),
    (
        "scene_change",
        "Changes the open Roblox Studio place. Studio can undo a change; BetterStudio can't. \
         Read the instance with scene_read's studio.read first and pass the revision it returned \
         as expected_revision, so a change made by anyone else since stops the write \
         (stale_revision). dry_run reports what would change and applies nothing.",
    ),
];

/// The tool that describes one operation.
pub const DESCRIBE: &str = "describe_operation";

/// Every tool name, families first.
pub const TOOL_NAMES: [&str; 4] = ["project", "scene_read", "scene_change", DESCRIBE];

/// The `snake_case` name a value serializes as.
fn name_of<T: serde::Serialize>(value: &T) -> String {
    serde_json::to_value(value)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_default()
}

/// The operations the MCP server exposes in `family` (all families when `None`), newest version
/// of each name, sorted by name.
pub fn exposed<'a>(
    list: &'a [OperationDescriptor],
    family: Option<&str>,
) -> Vec<&'a OperationDescriptor> {
    let mut newest: BTreeMap<&str, &OperationDescriptor> = BTreeMap::new();
    for d in list {
        let Some(f) = mcp_family(d) else { continue };
        if family.is_some_and(|family| family != f) {
            continue;
        }
        let slot = newest.entry(d.name.as_str()).or_insert(d);
        if d.version.get() > slot.version.get() {
            *slot = d;
        }
    }
    newest.into_values().collect()
}

/// One operation's entry in a tool description: its one-line description, side effects,
/// duration class, the access it needs, whether an editor is needed and its cost note, all from
/// its descriptor.
pub fn operation_entry(d: &OperationDescriptor) -> String {
    format!(
        "- {} (version {}): {}\n  side effects: {}; duration: {}; access needed: {}; \
         needs Roblox Studio open: {}\n  cost: {}\n",
        d.name.as_str(),
        d.version.get(),
        d.description,
        effects_name(d.side_effects),
        name_of(&d.duration),
        name_of(&d.required_access),
        if d.needs_editor { "yes" } else { "no" },
        d.cost,
    )
}

/// A family tool's description: its opening line, how to call it, then one entry per operation.
fn family_description(intro: &str, ops: &[&OperationDescriptor]) -> String {
    let mut text = format!(
        "{intro}\n\nName the operation in `operation` and give its input in `input` (a JSON \
         object, checked by BetterStudio against the operation's input schema; \
         describe_operation gives the exact schema). A studio_id an operation requires, and \
         sync.check's and sync.write_script's, may be left out when the project has a chosen \
         Studio (`betterstudio connect`). The result is \
         BetterStudio's result envelope.\n\nOperations:\n"
    );
    for d in ops {
        text.push_str(&operation_entry(d));
    }
    text
}

/// The hints a tool carries (decision 0008 rule 13): read-only when every operation in it only
/// reads; otherwise not read-only, destructive and not idempotent. Never open-world: everything
/// stays in this project and its Studio.
pub fn annotations(title: &str, ops: &[&OperationDescriptor]) -> ToolAnnotations {
    let read_only = ops.iter().all(|d| d.side_effects == SideEffects::ReadOnly);
    let annotations = ToolAnnotations::with_title(title)
        .read_only(read_only)
        .open_world(false);
    if read_only {
        annotations
    } else {
        annotations.destructive(true).idempotent(false)
    }
}

fn schema(value: Value) -> Arc<JsonObject> {
    match value {
        Value::Object(map) => Arc::new(map),
        _ => unreachable!("a tool's input schema is a JSON object"),
    }
}

/// A family tool's input schema: `{operation, input, expected_revision?, dry_run?,
/// idempotency_key?}`, with `operation` an enum of the family's operations.
fn family_schema(ops: &[&OperationDescriptor]) -> Arc<JsonObject> {
    let names: Vec<&str> = ops.iter().map(|d| d.name.as_str()).collect();
    schema(json!({
        "type": "object",
        "properties": {
            "operation": {
                "type": "string",
                "enum": names,
                "description": "The operation to run."
            },
            "input": {
                "type": "object",
                "description": "The operation's input. describe_operation gives its schema.",
                "default": {}
            },
            "expected_revision": {
                "type": "string",
                "description": "Stop with stale_revision if the current revision isn't this one."
            },
            "dry_run": {
                "type": "boolean",
                "description": "Report what the operation would change and apply nothing.",
                "default": false
            },
            "idempotency_key": {
                "type": "string",
                "description": "Apply at most once per project; a repeat gets the first result."
            }
        },
        "required": ["operation"],
        "additionalProperties": false
    }))
}

/// The tool list for `list` (the daemon's `daemon.operations`): each family tool that has an
/// operation, then `describe_operation`.
pub fn tools(list: &[OperationDescriptor]) -> Vec<Tool> {
    let mut tools = Vec::new();
    for (name, intro) in FAMILIES {
        let ops = exposed(list, Some(name));
        if ops.is_empty() {
            continue;
        }
        let tool = Tool::new(name, family_description(intro, &ops), family_schema(&ops))
            .with_title(title(name))
            .annotate(annotations(title(name), &ops));
        tools.push(tool);
    }
    let all = exposed(list, None);
    let names: Vec<&str> = all.iter().map(|d| d.name.as_str()).collect();
    let describe_ops = exposed(list, Some(DESCRIBE));
    let mut description = String::from(
        "Gives one operation's full descriptor: its description, side effects, access needed, \
         duration, cost, whether Roblox Studio must be open, and its exact input and output \
         schemas. Changes nothing.\n\nIt runs:\n",
    );
    for d in &describe_ops {
        description.push_str(&operation_entry(d));
    }
    let input = schema(json!({
        "type": "object",
        "properties": {
            "operation": {
                "type": "string",
                "enum": names,
                "description": "The operation to describe."
            },
            "version": {
                "type": "integer",
                "minimum": 1,
                "description": "Which version (default: the newest)."
            }
        },
        "required": ["operation"],
        "additionalProperties": false
    }));
    if !describe_ops.is_empty() {
        tools.push(
            Tool::new(DESCRIBE, description, input)
                .with_title(title(DESCRIBE))
                .annotate(annotations(title(DESCRIBE), &describe_ops)),
        );
    }
    tools
}

/// A tool's title, for people.
fn title(name: &str) -> &'static str {
    match name {
        "project" => "BetterStudio project",
        "scene_read" => "Read Roblox Studio",
        "scene_change" => "Change Roblox Studio",
        _ => "Describe a BetterStudio operation",
    }
}

/// A family tool's arguments.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FamilyCall {
    pub operation: String,
    #[serde(default = "empty_object")]
    pub input: Value,
    #[serde(default)]
    pub expected_revision: Option<String>,
    #[serde(default)]
    pub dry_run: bool,
    #[serde(default)]
    pub idempotency_key: Option<String>,
}

/// `describe_operation`'s arguments.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DescribeCall {
    pub operation: String,
    #[serde(default)]
    pub version: Option<u32>,
}

fn empty_object() -> Value {
    json!({})
}

/// Reads a tool's arguments as `T`, or says what is wrong with them.
pub fn arguments<T: serde::de::DeserializeOwned>(
    arguments: Option<JsonObject>,
) -> Result<T, String> {
    serde_json::from_value(Value::Object(arguments.unwrap_or_default()))
        .map_err(|err| format!("the tool's arguments: {err}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use betterstudio_protocol::{DurationClass, OperationName, OperationVersion};

    fn descriptor(name: &str, version: u32, side_effects: SideEffects) -> OperationDescriptor {
        OperationDescriptor {
            name: OperationName::parse(name).unwrap(),
            version: OperationVersion::new(version).unwrap(),
            description: format!("{name} does things."),
            side_effects,
            required_access: side_effects.required_access(),
            needs_approval: side_effects.needs_approval(),
            duration: DurationClass::Seconds,
            cost: format!("{name} costs little."),
            needs_editor: true,
            input_schema: json!({}),
            output_schema: json!({}),
        }
    }

    #[test]
    fn mcp_tools_families_take_the_newest_version_and_leave_out_unexposed_operations() {
        use SideEffects::*;
        let list = vec![
            descriptor("studio.read", 1, ReadOnly),
            descriptor("studio.read", 2, ReadOnly),
            descriptor("studio.set_properties", 1, ChangesProject),
            descriptor("daemon.shutdown", 1, ChangesDaemon),
            descriptor("daemon.operations", 1, ReadOnly),
            descriptor("skills.list", 1, ReadOnly),
        ];
        let read = exposed(&list, Some("scene_read"));
        assert_eq!(read.len(), 1);
        assert_eq!(read[0].version.get(), 2);
        let all: Vec<&str> = exposed(&list, None)
            .iter()
            .map(|d| d.name.as_str())
            .collect();
        assert_eq!(
            all,
            ["daemon.operations", "studio.read", "studio.set_properties"]
        );
        let names: Vec<String> = tools(&list).iter().map(|t| t.name.to_string()).collect();
        assert_eq!(names, ["scene_read", "scene_change", "describe_operation"]);
    }

    #[test]
    fn mcp_tools_arguments_refuse_unknown_fields() {
        let args = json!({ "operation": "studio.read", "inputs": {} });
        let Value::Object(map) = args else { panic!() };
        assert!(arguments::<FamilyCall>(Some(map)).is_err());
        let call: FamilyCall = arguments(Some(JsonObject::from_iter([(
            "operation".to_string(),
            json!("project.info"),
        )])))
        .unwrap();
        assert_eq!(call.input, json!({}));
        assert!(!call.dry_run);
    }
}
