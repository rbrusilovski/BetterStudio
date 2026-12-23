//! The short human text for a result: what the CLI prints without `--json`, and what the MCP
//! server returns as a tool result's text content (decision 0008 rule 14).

use std::fmt::Write;

use betterstudio_protocol::text::one_line;
use betterstudio_protocol::{EvidenceId, OperationDescriptor, OperationResult, Status};
use serde_json::Value;

/// A few lines saying how `result` ended: the operation and status, revisions, each change with
/// its evidence IDs, the output as indented JSON, warnings and errors. It says only what the
/// result says, so it never calls anything synced or verified that the result doesn't (spec §23).
pub fn summarize(result: &OperationResult) -> String {
    write_summary(result, false)
}

/// [`summarize`], for the operation `descriptor` describes. Indenting can make a long list several
/// times longer, so a tool's output is on one line when the text would otherwise be over the tool's
/// size limit.
pub fn summarize_for(result: &OperationResult, descriptor: Option<&OperationDescriptor>) -> String {
    let text = summarize(result);
    match descriptor.and_then(|d| d.tool.as_ref()) {
        Some(tool) if text.len() as u64 > tool.limits.answer_bytes => write_summary(result, true),
        _ => text,
    }
}

fn write_summary(result: &OperationResult, compact: bool) -> String {
    let mut text = String::new();
    let status = name_of(&result.status);
    let _ = write!(
        text,
        "{} v{}: {status}",
        result.operation.name.as_str(),
        result.operation.version.get()
    );
    if result.dry_run {
        text.push_str(" (dry run: nothing was applied)");
    }
    text.push('\n');
    if let Some(before) = &result.revision_before {
        let _ = writeln!(text, "revision before: {}", before.as_str());
    }
    if let Some(after) = &result.revision_after {
        let _ = writeln!(text, "revision after: {}", after.as_str());
    }
    for change in &result.changes {
        let _ = write!(
            text,
            "change: {} {} {}: {}",
            name_of(&change.kind),
            change.resource.kind.as_str(),
            change.resource.id.as_str(),
            name_of(&change.state)
        );
        if !change.evidence_ids.is_empty() {
            let _ = write!(text, " (evidence {})", ids(&change.evidence_ids));
        }
        text.push('\n');
    }
    // Evidence no change names, such as the record of an operation that stopped unexpectedly.
    let others: Vec<&EvidenceId> = result
        .evidence_ids
        .iter()
        .filter(|id| !result.changes.iter().any(|c| c.evidence_ids.contains(id)))
        .collect();
    if !others.is_empty() {
        let _ = writeln!(text, "evidence: {}", ids(others));
    }
    if let Some(output) = &result.output {
        let pretty = if compact {
            output.to_string()
        } else {
            serde_json::to_string_pretty(output).unwrap_or_else(|_| output.to_string())
        };
        text.push_str("output:\n");
        for line in pretty.lines() {
            let _ = writeln!(text, "  {line}");
        }
    }
    // On one line each, whatever they quote: a line break or an escape in a place's text must not
    // start a line that reads as BetterStudio's own.
    for warning in &result.warnings {
        let _ = writeln!(text, "warning: {}", one_line(&warning.message));
    }
    for error in &result.errors {
        let message = one_line(&error.message);
        let _ = writeln!(text, "error ({}): {message}", name_of(&error.code));
    }
    // A conflict names the read that settles it, from its report's `next` (decision 0010
    // rules 5 and 20).
    for hint in super::readback::conflict_hints(result) {
        let _ = writeln!(text, "{hint}");
    }
    if result.status == Status::PartiallyApplied
        || result
            .changes
            .iter()
            .any(|c| c.state == betterstudio_protocol::ChangeState::Unknown)
    {
        text.push_str("read the current state back before retrying or building on this\n");
    }
    text
}

/// Evidence IDs, as `betterstudio evidence inspect --id` takes them.
fn ids<'a>(ids: impl IntoIterator<Item = &'a EvidenceId>) -> String {
    let ids: Vec<&str> = ids.into_iter().map(EvidenceId::as_str).collect();
    ids.join(", ")
}

/// The `snake_case` name a value serializes as.
fn name_of<T: serde::Serialize>(value: &T) -> String {
    match serde_json::to_value(value) {
        Ok(Value::String(name)) => name,
        _ => "unknown".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_summary_names_status_changes_and_errors() {
        let text = r#"{"envelope_version":1,"operation":{"name":"studio.set_properties","version":2},
            "status":"partially_applied","revision_before":"r1","revision_after":"r2",
            "acknowledgement":"readback",
            "changes":[{"resource":{"kind":"studio_instance","id":"a"},"kind":"modified","state":"verified"},
                       {"resource":{"kind":"studio_instance","id":"b"},"kind":"modified","state":"planned"}],
            "errors":[{"code":"invalid_request","message":"no such property"}]}"#;
        let result = OperationResult::from_json(text).unwrap();
        let summary = summarize(&result);
        assert!(
            summary.starts_with("studio.set_properties v2: partially_applied\n"),
            "{summary}"
        );
        assert!(
            summary.contains("change: modified studio_instance a: verified"),
            "{summary}"
        );
        assert!(
            summary.contains("error (invalid_request): no such property"),
            "{summary}"
        );
        assert!(summary.contains("read the current state back"), "{summary}");
        assert!(!summary.contains("evidence"), "{summary}");
    }

    #[test]
    fn a_summary_names_the_evidence_of_each_change() {
        let text = r#"{"envelope_version":1,"operation":{"name":"studio.set_properties","version":2},
            "status":"succeeded","revision_after":"r2","acknowledgement":"readback",
            "changes":[{"resource":{"kind":"studio_property","id":"a#X"},"kind":"modified","state":"verified",
                        "evidence_ids":["ev-1"]},
                       {"resource":{"kind":"studio_property","id":"a#Y"},"kind":"modified","state":"synced",
                        "evidence_ids":["ev-2"]}],
            "evidence_ids":["ev-1","ev-2"]}"#;
        let summary = summarize(&OperationResult::from_json(text).unwrap());
        for line in [
            "change: modified studio_property a#X: verified (evidence ev-1)",
            "change: modified studio_property a#Y: synced (evidence ev-2)",
        ] {
            assert!(summary.lines().any(|l| l == line), "{line}: {summary}");
        }
        assert!(!summary.contains("evidence:"), "{summary}");

        // An operation that stopped unexpectedly lists its record on the result alone.
        let text = r#"{"envelope_version":1,"operation":{"name":"sync.write_script","version":2},
            "status":"failed","acknowledgement":"none","evidence_ids":["ev-3"],
            "errors":[{"code":"internal","message":"stopped unexpectedly"}]}"#;
        let summary = summarize(&OperationResult::from_json(text).unwrap());
        assert!(summary.lines().any(|l| l == "evidence: ev-3"), "{summary}");
    }

    /// The text goes to a person's terminal, and to a model as BetterStudio's words.
    #[test]
    fn a_warning_or_an_error_stays_on_its_own_line() {
        let text = r#"{"envelope_version":1,"operation":{"name":"studio.read","version":2},
            "status":"failed","acknowledgement":"none","changes":[],
            "warnings":[{"message":"a\nwarning: b\u001b[2K"}],
            "errors":[{"code":"invalid_request","message":"no\r\nerror (internal): c"}]}"#;
        let summary = summarize(&OperationResult::from_json(text).unwrap());
        assert_eq!(
            summary,
            "studio.read v2: failed\nwarning: a warning: b [2K\nerror (invalid_request): no  \
             error (internal): c\n"
        );
    }
}
