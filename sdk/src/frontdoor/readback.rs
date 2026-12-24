//! The read that settles a change (decision 0010 rules 5, 19 and 20): after a changing request
//! whose outcome is unknown, and after a conflict. Built only from the request's own input (or
//! the conflict report's `next`, which the daemon built from it), never from Studio's text.
//!
//! - [`settling_read`]: the read-only request the MCP server runs on a new session after a
//!   change whose daemon restarted, attaching its result as `details.readback`.
//! - [`unknown_outcome_hint`]: the command the CLI's exit 4 names.
//! - [`conflict_hint`]: the command a `stale_revision` result's hint names, from its report's
//!   `next`.

use betterstudio_protocol::{ErrorCode, OperationResult};
use serde_json::{Map, Value, json};

use super::asked_for;

/// Whether `operation` is a test run: the one changing operation that changes nothing in the
/// place, so a lost answer to it leaves another question (decision 0013 rule 5).
pub fn is_test_run(operation: &str) -> bool {
    operation == "studio.run_tests"
}

/// What may be so once `operation` was sent and no answer came: for both front doors' messages.
pub fn what_may_be(operation: &str) -> &'static str {
    if is_test_run(operation) {
        "the playtest may still be running in Studio"
    } else {
        "the change may have applied"
    }
}

/// The read-only operation and input that show what a change to `operation` with `input`
/// left behind (decision 0010 rule 19): `studio.read` of the same `studio_id` and `path`, with
/// the names of the properties written, for `studio.set_properties`; `sync.check` of the file
/// (with the same `studio_id`, if any) for `sync.write_script`. After a cut-off `studio.run_tests`
/// what matters is whether a playtest is still going, so it is `studio.probe` of the same
/// `studio_id`, which lists that Studio's `mode` (decision 0013); named, it waits for Studio to
/// attach to a daemon that has just started. After `asset.import` it is `asset.check` with the same
/// input, which also settles it (decision 0018 rule 4). `skills.list` for a change to the project's
/// skills. After a tool that ran for a skill, what it is after the tool itself. `None` for any other
/// operation, or a write without a `path`.
pub fn settling_read(operation: &str, input: &Value) -> Option<(&'static str, Value)> {
    let (operation, input) = asked_for(operation, input);
    let studio_id = input.get("studio_id").and_then(Value::as_str);
    if is_test_run(operation) {
        let probe = studio_id.map_or_else(|| json!({}), |id| json!({ "studio_id": id }));
        return Some(("studio.probe", probe));
    }
    if operation.starts_with("skills.") {
        return Some(("skills.list", json!({})));
    }
    if operation == "asset.import" {
        return Some(("asset.check", input.clone()));
    }
    let path = input.get("path")?.as_str()?;
    match operation {
        "studio.set_properties" => {
            let mut read = Map::new();
            if let Some(id) = studio_id {
                read.insert("studio_id".into(), json!(id));
            }
            read.insert("path".into(), json!(path));
            if let Some(Value::Object(properties)) = input.get("properties") {
                let names: Vec<&String> = properties.keys().collect();
                read.insert("properties".into(), json!(names));
            }
            Some(("studio.read", Value::Object(read)))
        }
        "sync.write_script" => {
            let mut check = Map::new();
            if let Some(id) = studio_id {
                check.insert("studio_id".into(), json!(id));
            }
            check.insert("paths".into(), json!([path]));
            Some(("sync.check", Value::Object(check)))
        }
        _ => None,
    }
}

/// `betterstudio op run <operation> --input '<input>'`, the input as compact JSON in single
/// quotes (a `'` inside closed, escaped and reopened, as POSIX shells read it).
pub fn op_run_command(operation: &str, input: &Value) -> String {
    let json = input.to_string().replace('\'', r"'\''");
    format!("betterstudio op run {operation} --input '{json}'")
}

/// What the CLI's exit 4 says to run (decision 0010 rule 20): `studio.read` of the instance's
/// `studio_id` and `path` for `studio.set_properties`, `sync.check` of the file (`{"paths":
/// [...]}`; the CLI fills the remembered Studio) for `sync.write_script`, `studio.probe` of the
/// Studio for `studio.run_tests` (decision 0013), `asset.check` with the same input for
/// `asset.import`, and "read the resource back" for any other.
pub fn unknown_outcome_hint(operation: &str, input: &Value) -> String {
    match settling_read(operation, input) {
        Some(("studio.read", mut read)) => {
            if let Value::Object(fields) = &mut read {
                fields.remove("properties");
            }
            format!("run `{}`", op_run_command("studio.read", &read))
        }
        Some(("studio.probe", probe)) => format!(
            "run `{}` and look at that Studio's mode; if it is Play, a person should press Stop \
             in Studio",
            op_run_command("studio.probe", &probe)
        ),
        Some(("asset.check", check)) => format!("run `{}`", op_run_command("asset.check", &check)),
        Some((read, mut check)) => {
            if let Value::Object(fields) = &mut check {
                fields.remove("studio_id");
            }
            format!("run `{}`", op_run_command(read, &check))
        }
        None => "read the resource back".to_string(),
    }
}

/// For each `stale_revision` error of `result` whose `details` is a conflict report, a line
/// naming its reason and the read that settles it (the report's `next`, decision 0010 rules 5
/// and 20), then one line per property the report lists, with its `baseline`, `live` and `sent`
/// values (Studio's data, never script text: a conflict report carries none). A `revision_moved`
/// report that names properties (decision 0011 rule 10) first gets a line naming them, and one
/// naming its `other_changed`.
pub fn conflict_hints(result: &OperationResult) -> Vec<String> {
    let mut lines = Vec::new();
    for error in result
        .errors
        .iter()
        .filter(|e| e.code == ErrorCode::StaleRevision)
    {
        let Some(details) = error.details.as_ref() else {
            continue;
        };
        let Some(reason) = details.get("reason").and_then(Value::as_str) else {
            continue;
        };
        let next = details
            .get("next")
            .and_then(|next| Some((next.get("operation")?.as_str()?, next.get("input")?)));
        lines.push(match next {
            Some((operation, input)) => format!(
                "conflict ({reason}): to see what is there now, run `{}`",
                op_run_command(operation, input)
            ),
            None => format!("conflict ({reason})"),
        });
        let properties = details.get("properties").and_then(Value::as_array);
        // A property-level conflict (decision 0011 rule 10): name the properties this write
        // sets that someone changed since its revision, and the others that changed too.
        if reason == "revision_moved" {
            let names: Vec<&str> = properties
                .into_iter()
                .flatten()
                .filter_map(|p| p.get("property").and_then(Value::as_str))
                .collect();
            if !names.is_empty() {
                lines.push(format!(
                    "  changed meanwhile, and set by this write: {}",
                    names.join(", ")
                ));
            }
        }
        let others: Vec<&str> = details
            .get("other_changed")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        if !others.is_empty() {
            lines.push(format!(
                "  also changed meanwhile, not set by this write: {}",
                others.join(", ")
            ));
        }
        for property in properties.into_iter().flatten() {
            let Some(name) = property.get("property").and_then(Value::as_str) else {
                continue;
            };
            let values: Vec<String> = ["baseline", "live", "sent"]
                .iter()
                .filter_map(|key| Some(format!("{key} {}", short(property.get(*key)?))))
                .collect();
            lines.push(format!("  {name}: {}", values.join(", ")));
        }
    }
    lines
}

/// A value as compact JSON, cut at 200 characters.
pub fn short(value: &Value) -> String {
    let text = value.to_string();
    if text.chars().count() <= 200 {
        return text;
    }
    let cut: String = text.chars().take(200).collect();
    format!("{cut}…")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_conflict_hint_lists_each_property_with_its_values() {
        let result = OperationResult::from_json(
            &json!({
                "envelope_version": 1,
                "operation": { "name": "studio.set_properties", "version": 2 },
                "status": "failed",
                "acknowledgement": "none",
                "errors": [{
                    "code": "stale_revision",
                    "message": "someone else changed it",
                    "details": {
                        "reason": "values_changed",
                        "next": { "operation": "studio.read", "input": { "path": "Workspace.P" } },
                        "properties": [
                            { "property": "Transparency", "baseline": 0, "live": 0.75, "sent": 0.3 },
                            { "property": "Anchored", "baseline": true }
                        ]
                    }
                }]
            })
            .to_string(),
        )
        .unwrap();
        let lines = conflict_hints(&result);
        assert_eq!(lines.len(), 3, "{lines:?}");
        assert!(lines[0].starts_with("conflict (values_changed): to see what is there now, run `betterstudio op run studio.read"));
        assert_eq!(lines[1], "  Transparency: baseline 0, live 0.75, sent 0.3");
        assert_eq!(lines[2], "  Anchored: baseline true");
    }

    #[test]
    fn a_broken_import_is_settled_by_a_check_of_the_same_input() {
        let input = json!({ "studio_id": "s", "file": "props/crate.glb", "name": "Crate" });
        let read = settling_read("asset.import", &input);
        assert_eq!(read, Some(("asset.check", input.clone())));
        assert_eq!(
            unknown_outcome_hint("asset.import", &input),
            format!("run `betterstudio op run asset.check --input '{input}'`")
        );
        // The same when it ran for a skill.
        let for_a_skill = json!({ "use": "u", "tool": "asset.import", "input": input });
        assert_eq!(settling_read("skills.run_change", &for_a_skill), read);
    }

    #[test]
    fn a_property_level_conflict_hint_names_the_overlapping_properties() {
        let result = OperationResult::from_json(
            &json!({
                "envelope_version": 1,
                "operation": { "name": "studio.set_properties", "version": 2 },
                "status": "failed",
                "acknowledgement": "none",
                "errors": [{
                    "code": "stale_revision",
                    "message": "Size changed since your revision",
                    "details": {
                        "reason": "revision_moved",
                        "cause": "properties_changed",
                        "next": { "operation": "studio.read", "input": { "path": "Workspace.P" } },
                        "properties": [
                            { "property": "Size", "baseline": "4, 1, 2", "live": "8, 1, 2" }
                        ],
                        "other_changed": ["Color"]
                    }
                }]
            })
            .to_string(),
        )
        .unwrap();
        assert_eq!(
            crate::frontdoor::exit::exit_code(&result),
            6,
            "still exit 6"
        );
        let lines = conflict_hints(&result);
        assert_eq!(lines.len(), 4, "{lines:?}");
        assert!(lines[0].starts_with("conflict (revision_moved): to see what is there now"));
        assert_eq!(lines[1], "  changed meanwhile, and set by this write: Size");
        assert_eq!(
            lines[2],
            "  also changed meanwhile, not set by this write: Color"
        );
        assert_eq!(lines[3], r#"  Size: baseline "4, 1, 2", live "8, 1, 2""#);
    }

    #[test]
    fn the_settling_read_comes_from_the_request_alone() {
        let write = json!({
            "studio_id": "s1",
            "path": "Workspace.Part",
            "properties": { "Transparency": 0.5, "Anchored": true }
        });
        let (operation, input) = settling_read("studio.set_properties", &write).unwrap();
        assert_eq!(operation, "studio.read");
        assert_eq!(input["studio_id"], "s1");
        assert_eq!(input["path"], "Workspace.Part");
        let mut names: Vec<&str> = input["properties"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap())
            .collect();
        names.sort_unstable();
        assert_eq!(names, ["Anchored", "Transparency"]);

        let script = json!({ "path": "src/a.luau", "content": "-- secret text" });
        let (operation, input) = settling_read("sync.write_script", &script).unwrap();
        assert_eq!(operation, "sync.check");
        assert_eq!(input, json!({ "paths": ["src/a.luau"] }));
        assert!(
            !input.to_string().contains("secret"),
            "never the script's text"
        );
        let tests = json!({ "studio_id": "s1" });
        assert_eq!(
            settling_read("studio.run_tests", &tests),
            Some(("studio.probe", json!({ "studio_id": "s1" })))
        );
        assert_eq!(
            settling_read("studio.run_tests", &json!({})),
            Some(("studio.probe", json!({})))
        );
        assert_eq!(settling_read("sync.delete_script", &script), None);
        assert_eq!(settling_read("studio.set_properties", &json!({})), None);
    }

    #[test]
    fn the_exit_4_hint_names_studio_read_or_sync_check() {
        let write = json!({ "studio_id": "s1", "path": "W.P", "properties": { "X": 1 } });
        // Key order follows serde_json's map (sorted, or as inserted with `preserve_order`).
        let read = json!({ "studio_id": "s1", "path": "W.P" });
        assert_eq!(
            unknown_outcome_hint("studio.set_properties", &write),
            format!("run `betterstudio op run studio.read --input '{read}'`")
        );
        let script = json!({ "studio_id": "s1", "path": "src/it's.luau", "content": "x" });
        assert_eq!(
            unknown_outcome_hint("sync.write_script", &script),
            r#"run `betterstudio op run sync.check --input '{"paths":["src/it'\''s.luau"]}'`"#
        );
        assert_eq!(
            unknown_outcome_hint("studio.run_tests", &json!({ "studio_id": "s1" })),
            "run `betterstudio op run studio.probe --input '{\"studio_id\":\"s1\"}'` and look at \
             that Studio's mode; if it is Play, a person should press Stop in Studio"
        );
        assert_eq!(
            unknown_outcome_hint("other.change", &script),
            "read the resource back"
        );
    }
}
