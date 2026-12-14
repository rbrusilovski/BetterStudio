//! The golden examples in `sdk/protocol/examples/` pass and fail exactly as their names say.
//!
//! `*.valid.json` must parse and pass `validate`. `*.invalid.json` must fail for the reason
//! [`INVALID`] names, so a file that fails for some other reason is caught too.

use std::fs;
use std::path::Path;

use betterstudio_protocol::{EnvelopeError, OperationResult, Request};

/// Why an invalid example must fail.
enum Expect {
    /// Parsing fails, with an error message containing this text.
    Parse(&'static str),
    /// Parsing succeeds and `validate` reports exactly this one rule (`RuleViolation::name`).
    Rule(&'static str),
    /// Parsing succeeds and `validate` reports exactly these rules, in this order. For examples
    /// that can't break one rule alone.
    Rules(&'static [&'static str]),
}

use Expect::{Parse, Rule, Rules};

/// Every invalid example and why it must fail. A file in the folder that isn't listed here, or
/// a listed file that isn't in the folder, fails the test.
const INVALID: &[(&str, Expect)] = &[
    // Requests.
    (
        "request-unknown-field.invalid.json",
        Parse("unknown field `dryrun`"),
    ),
    (
        "request-bad-operation-name.invalid.json",
        Parse("invalid OperationName"),
    ),
    (
        "request-zero-operation-version.invalid.json",
        Parse("invalid OperationVersion"),
    ),
    (
        "request-bad-project-id.invalid.json",
        Parse("invalid ProjectId"),
    ),
    (
        "request-missing-session.invalid.json",
        Parse("missing field `session`"),
    ),
    (
        "request-duplicate-scope.invalid.json",
        Rule("duplicate_scope_entry"),
    ),
    (
        "request-unsupported-envelope-version.invalid.json",
        Rule("unsupported_envelope_version"),
    ),
    // Results, at least one per rule R1-R12 in decision 0005 rule 4.
    (
        "result-succeeded-with-errors.invalid.json",
        Rule("succeeded_with_errors"),
    ),
    (
        "result-failed-without-errors.invalid.json",
        Rule("inconsistent_failure"),
    ),
    (
        "result-failed-with-applied-change.invalid.json",
        Rule("inconsistent_failure"),
    ),
    (
        "result-partial-without-errors.invalid.json",
        Rule("inconsistent_partial"),
    ),
    (
        "result-partial-without-applied-change.invalid.json",
        Rule("inconsistent_partial"),
    ),
    (
        "result-dry-run-applied.invalid.json",
        Rule("dry_run_applied"),
    ),
    // A dry run's revision_after also breaks R11 (or R6 with acknowledgement `none`).
    (
        "result-dry-run-with-revision-after.invalid.json",
        Rules(&["dry_run_applied", "acknowledged_without_applied_change"]),
    ),
    (
        "result-succeeded-with-planned-change.invalid.json",
        Rule("succeeded_with_planned_changes"),
    ),
    (
        "result-unacknowledged-revision.invalid.json",
        Rule("unacknowledged_revision"),
    ),
    (
        "result-verified-without-confirmation.invalid.json",
        Rule("verified_without_confirmation"),
    ),
    (
        "result-duplicate-evidence-id.invalid.json",
        Rule("duplicate_evidence_id"),
    ),
    (
        "result-stale-revision-not-stopped.invalid.json",
        // A succeeded result with any error breaks R1 as well.
        Rules(&["succeeded_with_errors", "stale_revision_not_stopped"]),
    ),
    (
        "result-unsupported-envelope-version.invalid.json",
        Rule("unsupported_envelope_version"),
    ),
    (
        "result-failed-with-revision-after.invalid.json",
        Rule("acknowledged_without_applied_change"),
    ),
    (
        "result-dry-run-acknowledged.invalid.json",
        Rule("acknowledged_without_applied_change"),
    ),
    (
        "result-succeeded-with-unknown-change.invalid.json",
        Rule("unreported_unknown_change"),
    ),
    (
        "result-unknown-with-revision-after.invalid.json",
        Rule("revision_after_with_unknown_change"),
    ),
    (
        "result-unknown-status.invalid.json",
        Parse("unknown variant `conflict`"),
    ),
];

/// Parses `json` as a request or a result, by the file name's prefix, and validates it.
fn check(name: &str, json: &str) -> Result<(), EnvelopeError> {
    if name.starts_with("request-") {
        Request::from_json(json).map(drop)
    } else if name.starts_with("result-") {
        OperationResult::from_json(json).map(drop)
    } else {
        panic!("{name}: example names start with request- or result-");
    }
}

/// The example files, sorted by name.
fn example_files() -> Vec<(String, String)> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples");
    let mut files: Vec<(String, String)> = fs::read_dir(&dir)
        .unwrap_or_else(|err| panic!("cannot read {}: {err}", dir.display()))
        .map(|entry| {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_str().unwrap().to_string();
            let json = fs::read_to_string(&path).unwrap();
            (name, json)
        })
        .collect();
    files.sort();
    files
}

#[test]
fn examples_pass_and_fail_as_named() {
    let mut valid = 0;
    let mut invalid = 0;
    for (name, json) in example_files() {
        if name.ends_with(".valid.json") {
            if let Err(err) = check(&name, &json) {
                panic!("{name} must be valid: {err}");
            }
            valid += 1;
        } else if name.ends_with(".invalid.json") {
            let (_, expect) = INVALID
                .iter()
                .find(|(listed, _)| *listed == name)
                .unwrap_or_else(|| panic!("{name} is not listed in INVALID"));
            match (expect, check(&name, &json)) {
                (_, Ok(())) => panic!("{name} must be invalid, but passed"),
                (Parse(text), Err(EnvelopeError::Json(err))) => assert!(
                    err.to_string().contains(text),
                    "{name} must fail to parse with {text:?}, got: {err}"
                ),
                (Rule(rule), Err(EnvelopeError::Rules(violations))) => {
                    let names: Vec<&str> = violations.iter().map(|v| v.name()).collect();
                    assert_eq!(names, [*rule], "{name} must break exactly {rule}");
                }
                (Rules(rules), Err(EnvelopeError::Rules(violations))) => {
                    let names: Vec<&str> = violations.iter().map(|v| v.name()).collect();
                    assert_eq!(names, *rules, "{name} must break exactly {rules:?}");
                }
                (_, Err(err)) => panic!("{name} failed for the wrong reason: {err}"),
            }
            invalid += 1;
        } else {
            panic!("{name}: example files end in .valid.json or .invalid.json");
        }
    }
    println!("checked {valid} valid and {invalid} invalid examples");
    assert!(valid >= 6, "only {valid} valid examples");
    assert!(invalid >= 12, "only {invalid} invalid examples");
    assert_eq!(
        invalid,
        INVALID.len(),
        "INVALID lists a file that doesn't exist"
    );
}
