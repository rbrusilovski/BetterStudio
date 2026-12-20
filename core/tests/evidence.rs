//! Roadmap 1.8 (decision 0012 rules 4 to 7): what each changing operation records, end to end
//! through the daemon's dispatcher ([`support::harness`]) against the fake Studio MCP server.
//! The dispatcher's own rules (one record per change, `verified` needs a passing one, a record
//! that can't be saved) are tested with test-only handlers in `core/src/dispatch.rs`.
//!
//! Run them with `cargo test --workspace --locked --test evidence`.

mod support;

use std::time::Duration;

use betterstudio_adapter_filesystem::{file_revision, studio_text_revision};
use betterstudio_protocol::{
    Change, ChangeKind, ChangeState, EVIDENCE_FORMAT_VERSION, EvidenceCheck, EvidenceEnvironment,
    EvidenceId, EvidenceKind, EvidenceRecord, EvidenceResult, OperationResult, ResourceRef,
    Revision, StaleReason, Status, Tested,
};
use betterstudio_verification::{Batch, EvidenceStore, Stored};
use serde_json::{Value, json};
use support::harness::{Harness, LOGIC_SOURCE, Options, ROUND_TRIP, SCRIPT, SCRIPT_STUDIO, STUDIO};

/// The project's evidence store.
fn store(h: &Harness) -> EvidenceStore {
    h.dispatcher.state().evidence(h.session.project().as_ref())
}

/// The saved record with `id`.
fn record(h: &Harness, id: &EvidenceId) -> Stored {
    store(h)
        .get(id)
        .unwrap()
        .unwrap_or_else(|| panic!("no record {id}"))
}

/// The one record of the one change in `result`, which must list exactly that ID.
fn only_record(h: &Harness, result: &OperationResult) -> EvidenceRecord {
    assert_eq!(result.changes.len(), 1, "{result:#?}");
    assert_eq!(result.evidence_ids.len(), 1, "{result:#?}");
    assert_eq!(result.changes[0].evidence_ids, result.evidence_ids);
    let stored = record(h, &result.evidence_ids[0]);
    assert!(stored.stale.is_none());
    assert_eq!(stored.record.validate(), Ok(()));
    assert_eq!(stored.record.change.as_ref(), Some(&result.changes[0]));
    stored.record
}

fn read(h: &Harness, path: &str) -> OperationResult {
    let (result, _) = h.run("studio.read", json!({ "studio_id": STUDIO, "path": path }));
    assert_eq!(result.status, Status::Succeeded, "{result:#?}");
    result
}

fn revision_of(read: &OperationResult) -> Revision {
    Revision::parse(read.output.as_ref().unwrap()["revision"].as_str().unwrap()).unwrap()
}

/// `studio.set_properties` of `properties` on [`ROUND_TRIP`], with `expected` if given.
fn set(h: &Harness, properties: Value, expected: Option<&Revision>) -> OperationResult {
    let mut extra = json!({
        "input": { "studio_id": STUDIO, "path": ROUND_TRIP, "properties": properties }
    });
    if let Some(expected) = expected {
        extra["expected_revision"] = json!(expected.as_str());
    }
    h.run_with("studio.set_properties", extra).0
}

/// A harness on the fake in `scenario` with a world file, and the 1.7 recovery timings
/// (`conflict_reconnect.rs`).
fn world(scenario: &str) -> Harness {
    Harness::with(Options {
        scenario,
        world: true,
        configure: |config| {
            config.call_timeout = Duration::from_secs(5);
            config.recovery_budget = Duration::from_secs(10);
            config.second_readback_after = Duration::from_millis(100);
            config.settle_after = Duration::from_millis(300);
        },
        ..Options::default()
    })
}

/// A harness whose fake has the sync tool on for [`SCRIPT`], which holds the fixture's source.
fn scripts(scenario: &str) -> Harness {
    Harness::with(Options {
        scenario,
        sync: true,
        ..Options::default()
    })
}

/// `sync.write_script` of `content` to [`SCRIPT`], in [`STUDIO`] when `studio` is true.
fn write_script(h: &Harness, content: &str, studio: bool, wait_seconds: u32) -> OperationResult {
    write_script_in(h, content, studio.then_some(STUDIO), wait_seconds)
}

/// `sync.write_script` of `content` to [`SCRIPT`], in `studio_id` if given.
fn write_script_in(
    h: &Harness,
    content: &str,
    studio_id: Option<&str>,
    wait_seconds: u32,
) -> OperationResult {
    let before = file_revision(&std::fs::read(h.folder().join(SCRIPT)).unwrap());
    let mut input = json!({ "path": SCRIPT, "content": content, "wait_seconds": wait_seconds });
    if let Some(studio_id) = studio_id {
        input["studio_id"] = json!(studio_id);
    }
    h.run_with(
        "sync.write_script",
        json!({ "input": input, "expected_revision": before.as_str() }),
    )
    .0
}

/// The instance [`ROUND_TRIP`] as `read` names it.
fn instance(read: &OperationResult) -> ResourceRef {
    serde_json::from_value(read.output.as_ref().unwrap()["resource"].clone()).unwrap()
}

/// The tested entry a script's record has for Studio's copy.
fn studio_copy(text: &str) -> Tested {
    Tested {
        resource: serde_json::from_value(json!({
            "kind": "studio_instance",
            "id": format!("{STUDIO}:path={SCRIPT_STUDIO}")
        }))
        .unwrap(),
        revision: Some(studio_text_revision(text)),
        studio_id: Some(STUDIO.to_string()),
        path: Some(SCRIPT_STUDIO.to_string()),
    }
}

fn check<'a>(record: &'a EvidenceRecord, name: &str) -> &'a EvidenceCheck {
    record
        .checks
        .iter()
        .find(|check| check.name == name)
        .unwrap_or_else(|| panic!("no {name} check: {record:#?}"))
}

#[test]
fn a_property_write_is_verified_by_its_own_record() {
    let h = Harness::new("normal", &[]);
    let before = read(&h, ROUND_TRIP);
    let result = set(
        &h,
        json!({ "Anchored": false, "Transparency": 0.5 }),
        Some(&revision_of(&before)),
    );
    assert_eq!(result.status, Status::Succeeded, "{result:#?}");
    let after = result.revision_after.clone().expect("a new revision");
    assert_eq!(result.evidence_ids.len(), 2, "{result:#?}");
    let output = result.output.clone().unwrap();
    for (i, change) in result.changes.iter().enumerate() {
        assert_eq!(change.state, ChangeState::Verified);
        assert_eq!(
            change.evidence_ids,
            std::slice::from_ref(&result.evidence_ids[i])
        );
        let property = output["properties"][i]["property"].as_str().unwrap();
        let stored = record(&h, &change.evidence_ids[0]);
        let record = stored.record;
        assert_eq!(record.validate(), Ok(()));
        assert_eq!(record.kind, EvidenceKind::Readback);
        assert_eq!(record.result, EvidenceResult::Pass);
        assert_eq!(record.change.as_ref(), Some(change));
        assert_eq!(
            record.tested,
            [Tested {
                resource: instance(&before),
                revision: Some(after.clone()),
                studio_id: Some(STUDIO.to_string()),
                path: Some(ROUND_TRIP.to_string()),
            }]
        );
        assert_eq!(record.checks.len(), 1);
        let check = &record.checks[0];
        assert_eq!(check.name, property);
        assert_eq!(check.result, EvidenceResult::Pass);
        let sent = if property == "Anchored" {
            json!(false)
        } else {
            json!(0.5)
        };
        assert_eq!(check.expected, Some(sent.clone()), "the value sent");
        assert_eq!(check.measured, Some(sent), "the value read back");
        assert!(stored.stale.is_none());
    }
    assert_ne!(result.evidence_ids[0], result.evidence_ids[1]);
    h.finish();
}

#[test]
fn a_readback_that_differs_is_a_failed_record() {
    let h = Harness::new("write_readback_mismatch", &[]);
    let before = read(&h, ROUND_TRIP);
    let original = before.output.as_ref().unwrap()["properties"]["Transparency"].clone();
    assert_ne!(original, json!(0.5));
    let result = set(&h, json!({ "Transparency": 0.5 }), None);
    assert_eq!(result.status, Status::Succeeded, "{result:#?}");
    assert_eq!(result.changes[0].state, ChangeState::Synced);
    let record = only_record(&h, &result);
    assert_eq!(record.result, EvidenceResult::Fail);
    let check = &record.checks[0];
    assert_eq!(check.name, "Transparency");
    assert_eq!(check.result, EvidenceResult::Fail);
    assert_eq!(check.expected, Some(json!(0.5)));
    assert_eq!(check.measured, Some(original), "the value measured");
    h.finish();
}

#[test]
fn a_settled_recovery_is_recorded() {
    let h = world("write_applies_then_hangs,restart_same_id");
    let before = read(&h, ROUND_TRIP);
    let result = set(
        &h,
        json!({ "Transparency": 0.5 }),
        Some(&revision_of(&before)),
    );
    assert_eq!(result.status, Status::PartiallyApplied, "{result:#?}");
    assert_eq!(result.changes[0].state, ChangeState::Verified);
    let record = only_record(&h, &result);
    assert_eq!(record.result, EvidenceResult::Pass);
    assert_eq!(record.checks[0].measured, Some(json!(0.5)));
    assert_eq!(record.tested[0].revision, result.revision_after);
    assert!(record.tested[0].revision.is_some());
    h.finish();
}

#[test]
fn an_unknown_outcome_is_recorded_and_stales_older_evidence() {
    let h = world("write_dies_before_apply,restart_same_id");
    let before = read(&h, ROUND_TRIP);
    // Older evidence about the instance, saved as an earlier write's record would be.
    let older = EvidenceRecord {
        format_version: EVIDENCE_FORMAT_VERSION,
        id: EvidenceId::parse("ev-0123456789abcdef0123456789abcdef").unwrap(),
        recorded_at: "2026-12-20T09:00:00.000Z".to_string(),
        kind: EvidenceKind::Readback,
        result: EvidenceResult::Pass,
        operation: serde_json::from_value(json!({ "name": "studio.set_properties", "version": 2 }))
            .unwrap(),
        change: Some(Change {
            resource: instance(&before),
            kind: ChangeKind::Modified,
            state: ChangeState::Verified,
            evidence_ids: Vec::new(),
        }),
        tested: vec![Tested {
            resource: instance(&before),
            revision: Some(revision_of(&before)),
            studio_id: Some(STUDIO.to_string()),
            path: Some(ROUND_TRIP.to_string()),
        }],
        checks: vec![EvidenceCheck {
            name: "Transparency".to_string(),
            result: EvidenceResult::Pass,
            expected: Some(json!(0.25)),
            measured: Some(json!(0.25)),
            note: None,
        }],
        environment: EvidenceEnvironment {
            daemon_run: h.daemon_run(),
            betterstudio_version: "0.0.0".to_string(),
            os: std::env::consts::OS.to_string(),
        },
    };
    store(&h)
        .record(&Batch {
            operation: older.operation.clone(),
            at: older.recorded_at.clone(),
            touched: Vec::new(),
            records: vec![older.clone()],
            finished: None,
        })
        .unwrap();

    let result = set(
        &h,
        json!({ "Transparency": 0.5 }),
        Some(&revision_of(&before)),
    );
    assert_eq!(result.status, Status::Failed, "{result:#?}");
    assert_eq!(result.changes[0].state, ChangeState::Unknown);
    let record = only_record(&h, &result);
    assert_eq!(record.result, EvidenceResult::Inconclusive);
    assert_eq!(record.checks[0].result, EvidenceResult::Inconclusive);
    assert_eq!(record.tested[0].revision, None, "no revision while unknown");
    assert_eq!(record.tested[0].resource, instance(&before));
    let mark = record_stale(&h, &older.id);
    assert_eq!(mark, Some(StaleReason::MayHaveChanged));
    h.finish();
}

fn record_stale(h: &Harness, id: &EvidenceId) -> Option<StaleReason> {
    record(h, id).stale.map(|mark| mark.reason)
}

#[test]
fn a_synced_script_records_both_revisions_and_is_never_verified() {
    let h = scripts("normal");
    let content = "--!strict\n-- a line only the file should hold\nreturn {}\n";
    let result = write_script(&h, content, true, 10);
    assert_eq!(result.status, Status::Succeeded, "{result:#?}");
    let state = result.changes[0].state;
    assert!(
        matches!(state, ChangeState::Synced | ChangeState::Integrated),
        "{result:#?}"
    );
    let record = only_record(&h, &result);
    assert_eq!(record.kind, EvidenceKind::Readback);
    assert_eq!(record.tested.len(), 2, "{record:#?}");
    assert_eq!(
        record.tested[0],
        Tested {
            resource: result.changes[0].resource.clone(),
            revision: result.revision_after.clone(),
            studio_id: None,
            path: Some(SCRIPT.to_string()),
        }
    );
    assert_eq!(record.tested[1], studio_copy(content));
    let text = check(&record, "studio_text");
    assert_eq!(text.result, EvidenceResult::Pass);
    assert_eq!(
        text.expected,
        Some(json!({ "revision": result.revision_after.clone().unwrap() }))
    );
    assert_eq!(
        text.measured,
        Some(json!({ "revision": studio_text_revision(content) }))
    );
    let integration = check(&record, "integration");
    let expected_result = if state == ChangeState::Integrated {
        EvidenceResult::Pass
    } else {
        EvidenceResult::Fail
    };
    assert_eq!(integration.result, expected_result, "{record:#?}");
    assert_eq!(record.result, expected_result);
    // Never the script's text, never an absolute path.
    let saved = serde_json::to_string(&record).unwrap();
    assert!(!saved.contains("only the file should hold"), "{saved}");
    let folder = h.folder().to_string_lossy().into_owned();
    assert!(!saved.contains(&folder), "{saved}");
    h.finish();
}

#[test]
fn a_script_studio_hasnt_got_is_inconclusive() {
    let h = scripts("sync_never");
    let result = write_script(&h, "return 2\n", true, 0);
    assert_eq!(result.status, Status::PartiallyApplied, "{result:#?}");
    assert_eq!(result.changes[0].state, ChangeState::Written);
    let record = only_record(&h, &result);
    assert_eq!(record.result, EvidenceResult::Inconclusive);
    assert_eq!(record.checks.len(), 1, "no integration check: {record:#?}");
    let text = check(&record, "studio_text");
    assert_eq!(text.result, EvidenceResult::Inconclusive);
    // Studio was read: it still holds the fixture's text.
    assert_eq!(record.tested.len(), 2, "{record:#?}");
    assert_eq!(record.tested[1], studio_copy(LOGIC_SOURCE));
    assert_eq!(
        text.measured,
        Some(json!({ "revision": studio_text_revision(LOGIC_SOURCE) }))
    );
    h.finish();
}

#[test]
fn a_script_with_no_studio_is_not_run() {
    let h = scripts("normal");
    let result = write_script(&h, "return 2\n", false, 0);
    assert_eq!(result.status, Status::PartiallyApplied, "{result:#?}");
    assert_eq!(result.changes[0].state, ChangeState::Written);
    let record = only_record(&h, &result);
    assert_eq!(record.result, EvidenceResult::NotRun);
    assert_eq!(record.checks.len(), 1);
    assert_eq!(check(&record, "studio_text").result, EvidenceResult::NotRun);
    assert_eq!(record.tested.len(), 1, "only the file: {record:#?}");
    assert_eq!(record.tested[0].revision, result.revision_after);
    assert_eq!(record.tested[0].path.as_deref(), Some(SCRIPT));
    h.finish();
}

#[test]
fn a_script_edited_in_studio_while_waiting_is_a_failed_record() {
    // script_read 1: the write's Studio check; 2: the wait's first readback, just before which
    // a person types in Studio.
    let h = scripts(&format!(
        "normal,sync_never,studio_edit_at=2:{SCRIPT_STUDIO}"
    ));
    let content = "return 2\n";
    let result = write_script(&h, content, true, 5);
    assert_eq!(result.status, Status::PartiallyApplied, "{result:#?}");
    assert_eq!(result.changes[0].state, ChangeState::Written);
    let record = only_record(&h, &result);
    assert_eq!(record.result, EvidenceResult::Fail);
    assert_eq!(record.checks.len(), 1, "no integration check: {record:#?}");
    let text = check(&record, "studio_text");
    assert_eq!(text.result, EvidenceResult::Fail);
    // Studio's copy at the person's text: neither the file's nor the text it replaced.
    let measured = text.measured.clone().expect("Studio's revision");
    for other in [content, LOGIC_SOURCE] {
        assert_ne!(measured, json!({ "revision": studio_text_revision(other) }));
    }
    assert_eq!(record.tested.len(), 2, "{record:#?}");
    assert_eq!(
        json!({ "revision": record.tested[1].revision.clone().unwrap() }),
        measured
    );
    h.finish();
}

#[test]
fn a_script_whose_studio_cant_be_read_is_blocked() {
    // Studio answers that this studio_id isn't connected: a reply, not a broken connection.
    let h = scripts("normal");
    let result = write_script_in(&h, "return 2\n", Some("<no-such-studio>"), 5);
    assert_eq!(result.status, Status::PartiallyApplied, "{result:#?}");
    assert_eq!(result.changes[0].state, ChangeState::Written);
    let record = only_record(&h, &result);
    assert_eq!(record.result, EvidenceResult::Blocked);
    assert_eq!(
        check(&record, "studio_text").result,
        EvidenceResult::Blocked
    );
    assert_eq!(record.tested.len(), 1, "Studio was never read: {record:#?}");
    h.finish();
}

#[test]
fn a_script_whose_studio_stays_unreachable_is_blocked() {
    // Every call outlasts a 500 ms cap, so every read of Studio ends with its connection
    // broken: Studio couldn't be read, which isn't the same as not having the text yet.
    let h = Harness::with(Options {
        scenario: "normal,slow_reply_ms=3000",
        sync: true,
        configure: |config| config.call_timeout = Duration::from_millis(500),
        ..Options::default()
    });
    let result = write_script(&h, "return 2\n", true, 1);
    assert_eq!(result.status, Status::PartiallyApplied, "{result:#?}");
    assert_eq!(result.changes[0].state, ChangeState::Written);
    let record = only_record(&h, &result);
    assert_eq!(record.result, EvidenceResult::Blocked, "{record:#?}");
    assert_eq!(
        check(&record, "studio_text").result,
        EvidenceResult::Blocked
    );
    assert_eq!(record.tested.len(), 1, "Studio was never read: {record:#?}");
    h.finish();
}
