//! Roadmap 1.8 (decision 0012 rules 4 to 7): what each changing operation records, end to end
//! through the daemon's dispatcher ([`support::harness`]) against the fake Studio MCP server.
//! The dispatcher's own rules (one record per change, `verified` needs a passing one, a record
//! that can't be saved) are tested with test-only handlers in `core/src/dispatch.rs`.
//!
//! Run them with `cargo test --workspace --locked --test evidence`.

mod support;

use std::time::{Duration, SystemTime};

use betterstudio_adapter_filesystem::{file_revision, studio_text_revision};
use betterstudio_protocol::time::rfc3339;
use betterstudio_protocol::{
    Change, ChangeKind, ChangeState, EVIDENCE_FORMAT_VERSION, EvidenceCheck, EvidenceEnvironment,
    EvidenceId, EvidenceKind, EvidenceRecord, EvidenceResult, OperationResult, ResourceRef,
    Revision, StaleReason, Status, Tested,
};
use betterstudio_verification::{Batch, EvidenceStore, RunningNote, Stored};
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

// Decision 0012 rule 12: a change whose outcome was never saved, because the daemon stopped.

/// The note of the record of a change [`left_by_an_earlier_run`].
const CUT_OFF_NOTE: &str = "no outcome was saved for this change, started \
     2026-12-20T09:00:00.000Z: the daemon stopped, or couldn't save it";

/// The running note an earlier daemon run left when it stopped during `operation` (at the version
/// the registry lists) on `path`, in [`STUDIO`].
fn left_by_an_earlier_run(h: &Harness, operation: &str, path: &str) {
    let note = RunningNote {
        operation: serde_json::from_value(
            json!({ "name": operation, "version": h.version(operation) }),
        )
        .unwrap(),
        started_at: "2026-12-20T09:00:00.000Z".to_string(),
        path: Some(path.to_string()),
        studio_id: Some(STUDIO.to_string()),
    };
    store(h).begin("an-earlier-run", &note).unwrap();
}

fn sync_status(h: &Harness) -> OperationResult {
    let (result, _) = h.run("sync.status", json!({}));
    assert_eq!(result.status, Status::Succeeded, "{result:#?}");
    result
}

/// The warnings of `result` that are about the evidence store.
fn store_warnings(result: &OperationResult) -> Vec<String> {
    result
        .warnings
        .iter()
        .map(|w| w.message.clone())
        .filter(|m| m.contains("evidence"))
        .collect()
}

/// Checks `record` is the record of a change of `operation` whose outcome was never saved,
/// naming `tested`.
fn assert_cut_off(record: &EvidenceRecord, operation: &str, tested: &Tested) {
    assert_eq!(record.validate(), Ok(()));
    assert_eq!(record.result, EvidenceResult::Inconclusive);
    assert_eq!(record.operation.name.as_str(), operation);
    let change = record.change.as_ref().expect("the change");
    assert_eq!(change.state, ChangeState::Unknown);
    assert_eq!(change.resource, tested.resource);
    assert_eq!(record.tested, std::slice::from_ref(tested));
    assert_eq!(record.checks.len(), 1, "{record:#?}");
    assert_eq!(record.checks[0].name, "readback");
    assert_eq!(record.checks[0].result, EvidenceResult::Inconclusive);
    assert_eq!(record.checks[0].note.as_deref(), Some(CUT_OFF_NOTE));
}

#[test]
fn a_script_write_cut_off_by_a_crash_is_counted_until_the_file_is_written_again() {
    let h = scripts("normal");
    let older = write_script(&h, "return 1\n", true, 10);
    assert_eq!(older.evidence_ids.len(), 1, "{older:#?}");
    left_by_an_earlier_run(&h, "sync.write_script", SCRIPT);

    // sync.status turns the note into a record and counts it.
    let status = sync_status(&h);
    assert_eq!(store_warnings(&status), Vec::<String>::new());
    let unknown = status.output.as_ref().unwrap()["unknown_outcomes"].clone();
    assert_eq!(unknown["count"], 1, "{unknown}");
    let id = EvidenceId::parse(unknown["newest"][0].as_str().unwrap()).unwrap();
    let file = older.changes[0].resource.clone();
    assert_cut_off(
        &record(&h, &id).record,
        "sync.write_script",
        &Tested {
            resource: file,
            revision: None,
            studio_id: None,
            path: Some(SCRIPT.to_string()),
        },
    );
    assert_eq!(
        record_stale(&h, &older.evidence_ids[0]),
        Some(StaleReason::MayHaveChanged),
        "older evidence of the file"
    );
    // Asked again: the same one, and nothing more made.
    let again = sync_status(&h);
    assert_eq!(
        again.output.unwrap()["unknown_outcomes"],
        json!({ "count": 1, "newest": [id] })
    );

    // Writing the same file again marks it, so it is no longer counted.
    let rewritten = write_script(&h, "return 3\n", true, 10);
    assert_eq!(rewritten.status, Status::Succeeded, "{rewritten:#?}");
    assert_eq!(rewritten.evidence_ids.len(), 1, "its own record only");
    assert_eq!(record_stale(&h, &id), Some(StaleReason::ChangedByOperation));
    let cleared = sync_status(&h);
    assert_eq!(
        cleared.output.unwrap()["unknown_outcomes"],
        json!({ "count": 0, "newest": [] })
    );
    h.finish();
}

#[test]
fn a_property_write_cut_off_by_a_crash_names_the_instance_by_its_path() {
    let h = Harness::new("normal", &[]);
    let before = read(&h, ROUND_TRIP);
    let older = set(
        &h,
        json!({ "Transparency": 0.5 }),
        Some(&revision_of(&before)),
    );
    assert_eq!(older.status, Status::Succeeded, "{older:#?}");
    left_by_an_earlier_run(&h, "studio.set_properties", ROUND_TRIP);

    // evidence.list turns the note into a record before it lists.
    let (listed, _) = h.run("evidence.list", json!({ "result": "inconclusive" }));
    assert_eq!(listed.status, Status::Succeeded, "{listed:#?}");
    assert_eq!(store_warnings(&listed), Vec::<String>::new());
    let output = listed.output.unwrap();
    assert_eq!(output["total"], 1, "{output:#}");
    let made: EvidenceRecord =
        serde_json::from_value(output["entries"][0]["record"].clone()).unwrap();
    assert_cut_off(
        &made,
        "studio.set_properties",
        &Tested {
            resource: serde_json::from_value(json!({
                "kind": "studio_instance",
                "id": format!("{STUDIO}:path={ROUND_TRIP}")
            }))
            .unwrap(),
            revision: None,
            studio_id: Some(STUDIO.to_string()),
            path: Some(ROUND_TRIP.to_string()),
        },
    );
    // The older records tested the instance by its uniqueId, in the same Studio at the same path.
    assert_eq!(
        record_stale(&h, &older.evidence_ids[0]),
        Some(StaleReason::MayHaveChanged)
    );
    h.finish();
}

#[test]
fn sync_status_counts_unknown_outcomes_of_the_last_7_days_only() {
    let h = scripts("normal");
    let days_ago = |days: u64| {
        let day = Duration::from_secs(24 * 60 * 60);
        rfc3339(SystemTime::now() - day * u32::try_from(days).unwrap())
    };
    let ids = [8, 6].map(|days| {
        let resource: ResourceRef =
            serde_json::from_value(json!({ "kind": "file", "id": format!("src/{days}.luau") }))
                .unwrap();
        let record = EvidenceRecord {
            format_version: EVIDENCE_FORMAT_VERSION,
            id: EvidenceId::parse(format!("ev-{days:032}")).unwrap(),
            recorded_at: days_ago(days),
            kind: EvidenceKind::Readback,
            result: EvidenceResult::Inconclusive,
            operation: serde_json::from_value(json!({ "name": "sync.write_script", "version": 2 }))
                .unwrap(),
            change: Some(Change {
                resource: resource.clone(),
                kind: ChangeKind::Modified,
                state: ChangeState::Unknown,
                evidence_ids: Vec::new(),
            }),
            tested: vec![Tested {
                resource,
                revision: None,
                studio_id: None,
                path: None,
            }],
            checks: vec![EvidenceCheck {
                name: "readback".to_string(),
                result: EvidenceResult::Inconclusive,
                expected: None,
                measured: None,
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
                operation: record.operation.clone(),
                at: record.recorded_at.clone(),
                touched: Vec::new(),
                records: vec![record.clone()],
                finished: None,
            })
            .unwrap();
        record.id
    });
    assert_eq!(
        sync_status(&h).output.unwrap()["unknown_outcomes"],
        json!({ "count": 1, "newest": [ids[1]] })
    );
    h.finish();
}

#[test]
fn sync_status_with_an_unreadable_store_leaves_out_unknown_outcomes_and_says_why() {
    let h = Harness::new("normal", &[]);
    let file = h.folder().join(".betterstudio/evidence.db");
    // Not a database, and longer than SQLite's 100-byte header.
    std::fs::write(&file, "not a database ".repeat(10)).unwrap();
    let before = std::fs::read(&file).unwrap();
    let status = sync_status(&h);
    let output = status.output.clone().unwrap();
    assert!(output.get("unknown_outcomes").is_none(), "{output:#}");
    assert_eq!(
        output["scripts"]["state"], "available",
        "the rest still answers"
    );
    let warnings = store_warnings(&status);
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(
        warnings[0].contains(".betterstudio/evidence.db"),
        "{}",
        warnings[0]
    );
    let folder = h.folder().to_string_lossy().into_owned();
    assert!(!warnings[0].contains(&folder), "{}", warnings[0]);
    assert_eq!(std::fs::read(&file).unwrap(), before, "left as it was");
    h.finish();
}

#[test]
fn sync_status_leaves_out_unknown_outcomes_while_a_note_cant_become_a_record() {
    let h = Harness::new("normal", &[]);
    left_by_an_earlier_run(&h, "sync.write_script", SCRIPT);
    let raw = rusqlite::Connection::open(h.folder().join(".betterstudio/evidence.db")).unwrap();

    // The record can't be saved: another connection holds the write lock. The store can still be
    // read, and a count of 0 would say there is no unknown change.
    raw.execute_batch("BEGIN IMMEDIATE").unwrap();
    let status = sync_status(&h);
    raw.execute_batch("ROLLBACK").unwrap();
    let left_out = |status: &OperationResult| {
        let output = status.output.as_ref().unwrap();
        assert!(output.get("unknown_outcomes").is_none(), "{output:#}");
        let warnings = store_warnings(status);
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(
            warnings[0].contains(".betterstudio/evidence.db")
                && warnings[0].ends_with("So unknown_outcomes is left out."),
            "{}",
            warnings[0]
        );
        warnings[0].clone()
    };
    assert!(left_out(&status).contains("busy"));

    // A note that can't be read: the readable one becomes a record, and the count is still left
    // out, because the other change may be unknown too.
    raw.execute(
        "INSERT INTO running (daemon_run, note) VALUES ('an-earlier-run', 'not json')",
        [],
    )
    .unwrap();
    let message = left_out(&sync_status(&h));
    assert!(message.contains("couldn't be read"), "{message}");
    let (listed, _) = h.run("evidence.list", json!({}));
    assert_eq!(listed.output.unwrap()["total"], 1);

    // With the bad note gone, everything is known again.
    raw.execute("DELETE FROM running", []).unwrap();
    let status = sync_status(&h);
    assert_eq!(
        status.output.as_ref().unwrap()["unknown_outcomes"]["count"],
        1
    );
    assert_eq!(store_warnings(&status), Vec::<String>::new());
    h.finish();
}
