//! `betterstudio evidence list` and `betterstudio evidence inspect` (decision 0012 rule 14).
//!
//! Both are read-only and never start the daemon. They call `evidence.list` v1 and
//! `evidence.inspect` v1 and print the answer: with `--json`, the daemon's envelope unchanged;
//! otherwise short text. `list` never says a record is current, because only `inspect` looks.

use betterstudio_protocol::AccessLevel;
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
        Some(output) => out.human(&render(output)),
        None => out.human(&summarize(&raw.result)),
    }
    Ok(code)
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or("?")
}

/// The word for a result: `PASS`, `FAIL`, `NOT_RUN`, `BLOCKED` or `INCONCLUSIVE`.
fn result_word(value: &Value) -> String {
    text(value, "result").to_uppercase()
}

/// One line per record, newest first, `stale` where marked, then the line that says what the
/// list can't tell.
fn render_list(output: &Value) -> String {
    let entries = output["entries"].as_array().cloned().unwrap_or_default();
    let mut lines = Vec::new();
    if entries.is_empty() {
        lines.push("No evidence records match.".to_string());
    }
    for entry in &entries {
        let record = &entry["record"];
        let stale = match entry["stale"]["reason"].as_str() {
            Some(reason) => format!("  stale ({reason})"),
            None => String::new(),
        };
        lines.push(format!(
            "{}  {}  {}  {}  {}{}",
            text(record, "id"),
            result_word(record),
            text(record, "kind"),
            text(record, "recorded_at"),
            text(&record["operation"], "name"),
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
                line.push_str(&format!(", {key} {}", short(value)));
            }
        }
        if let Some(note) = check["note"].as_str() {
            let cut: String = note.chars().take(200).collect();
            let dots = if note.chars().count() > 200 {
                "\u{2026}"
            } else {
                ""
            };
            line.push_str(&format!(" ({cut}{dots})"));
        }
        lines.push(line);
    }
    for tested in record["tested"].as_array().into_iter().flatten() {
        let name = tested["path"]
            .as_str()
            .or_else(|| tested["resource"]["id"].as_str())
            .unwrap_or("?");
        let at = match tested["revision"].as_str() {
            Some(revision) => format!(" at {revision}"),
            None => " (no revision)".to_string(),
        };
        lines.push(format!("Tested: {name}{at}"));
    }
    let freshness = &output["freshness"];
    let reasons: Vec<String> = freshness["reasons"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|r| {
            let reason = text(r, "reason");
            match r["resource"]["id"].as_str() {
                Some(id) => format!("{id}: {reason}"),
                None => reason.to_string(),
            }
        })
        .collect();
    lines.push(match text(freshness, "state") {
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
}
