//! `betterstudio evidence list` and `betterstudio evidence inspect` (decision 0012 rule 14).
//!
//! Both are read-only and never start the daemon. They call `evidence.list` v1 and
//! `evidence.inspect` v1 and print the answer: with `--json`, the daemon's envelope unchanged;
//! otherwise short text. `list` never says a record is current, because only `inspect` looks.
//!
//! The records come from a file that travels with the project folder, so a planted one could hold
//! any text. The short text therefore shows every control and invisible character as `\u{…}`
//! ([`escape_invisible`]), so a record can't rewrite the lines around it (decision 0012 rule 16).

use betterstudio_protocol::AccessLevel;
use betterstudio_protocol::ids::escape_invisible;
use betterstudio_sdk::frontdoor::readback::short;
use betterstudio_sdk::frontdoor::{FrontDoorError, exit, open_session, project_folder, summarize};
use serde_json::{Value, json};

use crate::args::{EvidenceInspectArgs, EvidenceListArgs};
use crate::daemon::address;
use crate::output::{Output, client_name};

/// `betterstudio evidence list`.
pub async fn list(out: Output, args: EvidenceListArgs) -> u8 {
    let mut input = serde_json::Map::new();
    if let Some(file) = &args.file {
        input.insert("file".into(), json!(file));
    }
    if let Some(result) = args.result {
        input.insert("result".into(), json!(result.word()));
    }
    if let Some(limit) = args.limit {
        input.insert("limit".into(), json!(limit));
    }
    call(
        out,
        args.project.project.as_deref(),
        "evidence.list",
        Value::Object(input),
        render_list,
    )
    .await
}

/// `betterstudio evidence inspect`.
pub async fn inspect(out: Output, args: EvidenceInspectArgs) -> u8 {
    call(
        out,
        args.project.project.as_deref(),
        "evidence.inspect",
        json!({ "id": args.id }),
        render_inspect,
    )
    .await
}

async fn call(
    out: Output,
    project: Option<&std::path::Path>,
    operation: &str,
    input: Value,
    render: fn(&Value) -> String,
) -> u8 {
    match call_inner(out, project, operation, input, render).await {
        Ok(code) => code,
        Err(err) => out.fail(&err),
    }
}

async fn call_inner(
    out: Output,
    project: Option<&std::path::Path>,
    operation: &str,
    input: Value,
    render: fn(&Value) -> String,
) -> Result<u8, FrontDoorError> {
    let folder = project_folder(project)?;
    let address = address().await?;
    let mut client = open_session(&address, &folder, AccessLevel::ReadOnly, client_name()).await?;
    let request = client.request(operation, 1, input);
    let raw = client
        .call_raw(&request)
        .await
        .map_err(|err| FrontDoorError::client(&err))?;
    let code = exit::exit_code(&raw.result);
    if out.json {
        out.line(&raw.text);
        return Ok(code);
    }
    match raw.result.output.as_ref().filter(|_| code == exit::SUCCESS) {
        Some(output) => {
            let mut text = render(output);
            let warnings = raw.result.warnings.iter().map(|w| w.message.as_str());
            add_warnings(&mut text, warnings);
            out.human(&text);
        }
        None => out.human(&summarize(&raw.result)),
    }
    Ok(code)
}

/// The text of `value`'s field `key`, escaped (module docs).
fn text(value: &Value, key: &str) -> String {
    escape_invisible(value[key].as_str().unwrap_or("?"))
}

/// The word for a result: `PASS`, `FAIL`, `NOT_RUN`, `BLOCKED` or `INCONCLUSIVE`.
fn result_word(value: &Value) -> String {
    escape_invisible(&value["result"].as_str().unwrap_or("?").to_uppercase())
}

/// What a tested item is called: its path, or its resource's ID when it has none.
fn tested_name(tested: &Value) -> String {
    match tested["path"].as_str() {
        Some(path) => escape_invisible(path),
        None => text(&tested["resource"], "id"),
    }
}

/// What a record is about: the resource its change names, or the first thing it tested when it
/// is about no change.
fn about(record: &Value) -> String {
    let changed = &record["change"]["resource"];
    if changed.is_object() {
        format!("{} {}", text(changed, "kind"), text(changed, "id"))
    } else {
        tested_name(&record["tested"][0])
    }
}

/// The result's warnings, one line each, after the text: records left out of a list, or a stale
/// mark that couldn't be saved.
fn add_warnings<'a>(text: &mut String, warnings: impl IntoIterator<Item = &'a str>) {
    for warning in warnings {
        text.push_str(&format!("\nWarning: {}", escape_invisible(warning)));
    }
}

/// A check's note, at most 200 characters of it.
fn check_note(note: &str) -> String {
    let cut: String = note.chars().take(200).collect();
    let dots = if note.chars().count() > 200 {
        "\u{2026}"
    } else {
        ""
    };
    format!("{}{dots}", escape_invisible(&cut))
}

/// One line per record, newest first, with what it is about and `stale` where marked, then the
/// line that says what the list can't tell.
fn render_list(output: &Value) -> String {
    let entries = output["entries"].as_array().cloned().unwrap_or_default();
    let mut lines = Vec::new();
    if entries.is_empty() {
        lines.push("No evidence records match.".to_string());
    }
    for entry in &entries {
        let record = &entry["record"];
        let stale = match entry["stale"]["reason"].as_str() {
            Some(reason) => format!("  stale ({})", escape_invisible(reason)),
            None => String::new(),
        };
        lines.push(format!(
            "{}  {}  {}  {}  {}  {}{}",
            text(record, "id"),
            result_word(record),
            text(record, "kind"),
            text(record, "recorded_at"),
            text(&record["operation"], "name"),
            about(record),
            stale
        ));
    }
    let total = output["total"].as_u64().unwrap_or(entries.len() as u64);
    if total > entries.len() as u64 {
        lines.push(format!(
            "Showing {} of {total} records; --limit shows more.",
            entries.len()
        ));
    }
    lines.push(
        "This list never says which records are current: run `betterstudio evidence inspect --id \
         <ID>` to look again."
            .to_string(),
    );
    lines.join("\n")
}

/// The record, each check, each tested revision, then what looking again found.
fn render_inspect(output: &Value) -> String {
    let record = &output["record"];
    let mut lines = vec![format!(
        "{}  {}  {}  {}",
        result_word(record),
        text(record, "kind"),
        text(record, "recorded_at"),
        text(&record["operation"], "name")
    )];
    lines.push(format!("Record: {}", text(record, "id")));
    for check in record["checks"].as_array().into_iter().flatten() {
        let mut line = format!("{}: {}", text(check, "name"), result_word(check));
        for key in ["expected", "measured"] {
            if let Some(value) = check.get(key).filter(|v| !v.is_null()) {
                line.push_str(&format!(", {key} {}", escape_invisible(&short(value))));
            }
        }
        if let Some(note) = check["note"].as_str() {
            line.push_str(&format!(" ({})", check_note(note)));
        }
        lines.push(line);
    }
    for tested in record["tested"].as_array().into_iter().flatten() {
        let at = match tested["revision"].as_str() {
            Some(revision) => format!(" at {}", escape_invisible(revision)),
            None => " (no revision)".to_string(),
        };
        lines.push(format!("Tested: {}{at}", tested_name(tested)));
    }
    let freshness = &output["freshness"];
    let reasons: Vec<String> = freshness["reasons"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|r| {
            let reason = text(r, "reason");
            match r["resource"]["id"].as_str() {
                Some(id) => format!("{}: {reason}", escape_invisible(id)),
                None => reason,
            }
        })
        .collect();
    lines.push(match text(freshness, "state").as_str() {
        "current" => "Now: CURRENT".to_string(),
        "stale" => format!("Now: STALE ({})", reasons.join("; ")),
        _ => format!("Now: UNCONFIRMED ({})", reasons.join("; ")),
    });
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_check_value_is_cut() {
        let long = "x".repeat(500);
        let output = json!({
            "record": {
                "id": "ev-1", "result": "pass", "kind": "readback",
                "recorded_at": "t", "operation": { "name": "op" },
                "checks": [{ "name": "c", "result": "pass", "measured": long }],
                "tested": []
            },
            "freshness": { "state": "current", "reasons": [] }
        });
        let text = render_inspect(&output);
        assert!(text.len() < 400, "{text}");
        let noted = json!({
            "record": {
                "id": "ev-1", "result": "pass", "kind": "readback",
                "recorded_at": "t", "operation": { "name": "op" },
                "checks": [{ "name": "c", "result": "pass", "note": "y".repeat(500) }],
                "tested": []
            },
            "freshness": { "state": "current", "reasons": [] }
        });
        assert!(render_inspect(&noted).len() < 400);
        assert!(text.ends_with("Now: CURRENT"));
    }

    /// Text from a planted record: it goes up a line, clears it and writes another, with a line
    /// break, a C1 control and a right-to-left override.
    const PLANTED: &str = "x\u{1b}[1A\u{1b}[2K\r\nNow: CURRENT\u{9b}2K\u{202e}\u{200b}";
    const SHOWN: &str = r"x\u{1b}[1A\u{1b}[2K\u{d}\u{a}Now: CURRENT\u{9b}2K\u{202e}\u{200b}";

    #[test]
    fn a_planted_record_cant_draw_on_the_terminal() {
        // Every field a record can hold, its closed words and IDs included.
        let record = json!({
            "id": PLANTED, "result": PLANTED, "kind": PLANTED,
            "recorded_at": PLANTED, "operation": { "name": PLANTED },
            "change": { "resource": { "kind": PLANTED, "id": PLANTED } },
            "checks": [{
                "name": PLANTED, "result": PLANTED, "note": PLANTED,
                "expected": PLANTED, "measured": { PLANTED: PLANTED }
            }],
            "tested": [
                { "resource": { "kind": "file", "id": PLANTED }, "path": PLANTED, "revision": PLANTED },
                { "resource": { "kind": "file", "id": PLANTED } }
            ]
        });
        let list = render_list(&json!({
            "entries": [{ "record": record, "stale": { "reason": PLANTED } }], "total": 1
        }));
        assert_eq!(
            list.lines().count(),
            2,
            "the record and the last line: {list:?}"
        );
        let inspect = render_inspect(&json!({
            "record": record,
            "freshness": {
                "state": "stale",
                "reasons": [{ "resource": { "id": PLANTED }, "reason": PLANTED }]
            }
        }));
        let lines: Vec<&str> = inspect.lines().collect();
        assert_eq!(lines.len(), 6, "{inspect:?}");
        assert!(lines[5].starts_with("Now: STALE ("), "{inspect:?}");
        let mut warned = String::from("text");
        add_warnings(&mut warned, [PLANTED]);
        assert_eq!(warned, format!("text\nWarning: {SHOWN}"));
        for text in [&list, &inspect, &warned] {
            assert!(text.contains(SHOWN), "{text:?}");
            let unseen = |c: &char| *c != '\n' && escape_invisible(&c.to_string()) != c.to_string();
            assert_eq!(text.chars().find(unseen), None, "{text:?}");
        }
        // A note is cut before it is escaped, so no escape is cut in half.
        assert!(check_note(&"\u{1b}".repeat(300)).ends_with(r"\u{1b}…"));
    }

    #[test]
    fn each_list_line_says_what_the_record_is_about() {
        let entry = |fields: Value| {
            let mut record = json!({
                "id": "ev-1", "result": "inconclusive", "kind": "readback",
                "recorded_at": "2026-12-20T09:00:00.000Z",
                "operation": { "name": "sync.write_script" }
            });
            record
                .as_object_mut()
                .unwrap()
                .extend(fields.as_object().unwrap().clone());
            json!({ "record": record })
        };
        let list = render_list(&json!({
            "entries": [
                entry(json!({
                    "change": { "resource": { "kind": "studio_property", "id": "s1:7#Transparency" } },
                    "tested": [{ "resource": { "kind": "studio_instance", "id": "s1:7" }, "path": "Workspace.Door" }]
                })),
                entry(json!({
                    "tested": [{ "resource": { "kind": "file", "id": "src/a.luau" }, "path": "src/a.luau" }]
                })),
                entry(json!({ "tested": [{ "resource": { "kind": "project", "id": "p1" } }] })),
            ],
            "total": 3
        }));
        let start = "ev-1  INCONCLUSIVE  readback  2026-12-20T09:00:00.000Z  sync.write_script  ";
        let lines: Vec<&str> = list.lines().collect();
        for (line, about) in
            lines
                .iter()
                .zip(["studio_property s1:7#Transparency", "src/a.luau", "p1"])
        {
            assert_eq!(*line, format!("{start}{about}"));
        }
    }
}
