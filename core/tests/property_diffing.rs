//! Property-level conflicts through the daemon (roadmap 1.11, decision 0011): the write side of
//! stage 2. Each test runs the daemon's dispatcher in this process ([`support::harness`]) against
//! the fake Studio MCP server, whose `person_edit_at` option makes "a person's edit" to one
//! property just before a given `inspect_instance` of the instance.
//!
//! Every refusal proves from the fake's log that no write template was sent; every success that
//! exactly one was (decision 0011 rule 16). Every fake a test started is gone when it ends
//! ([`Harness::finish`]).
//!
//! Run them with `cargo test -p betterstudio-core --locked --test property_diffing`.

mod support;

use betterstudio_adapter_studio::revisions::InstanceKey;
use betterstudio_protocol::{
    ChangeState, ConflictReason, ConflictReport, ErrorCode, OperationResult, Revision, Status,
};
use serde_json::{Value, json};
use support::harness::{Harness, ROUND_TRIP, STUDIO};

/// What the write template's line in the fake's log looks like.
const LUAU_WRITE: &str = "luau set_properties";
/// RoundTrip's `uniqueId` in the fake's world.
const ROUND_TRIP_ID: &str = "54312ab6-a00e-6fc0-0b30-90f9000008e3";
/// The Color a person sets on RoundTrip, as the fake's option writes it and as Studio reads it.
const PERSON_COLOR: &str = "1;0;0";
const PERSON_COLOR_READ: &str = "1, 0, 0";

/// A harness whose person sets RoundTrip's `property` to `value` just before its `n`th inspect.
fn person_edits(n: usize, property: &str, value: &str) -> Harness {
    let scenario = format!("normal,person_edit_at={n}:{ROUND_TRIP}:{property}={value}");
    Harness::new(&scenario, &[])
}

fn read(h: &Harness) -> OperationResult {
    let (result, _) = h.run(
        "studio.read",
        json!({ "studio_id": STUDIO, "path": ROUND_TRIP }),
    );
    assert_eq!(result.status, Status::Succeeded, "{result:#?}");
    result
}

fn revision_of(result: &OperationResult) -> Revision {
    Revision::parse(
        result.output.as_ref().unwrap()["revision"]
            .as_str()
            .unwrap(),
    )
    .unwrap()
}

/// A `Size` to write.
fn size() -> Value {
    json!({ "Size": { "type": "Vector3", "x": 4, "y": 1, "z": 2 } })
}

/// A `Color` to write.
fn color() -> Value {
    json!({ "Color": { "type": "Color3", "r": 0, "g": 0, "b": 1 } })
}

/// Writes `properties` to RoundTrip with `expected` and `scope` if given.
fn write(
    h: &Harness,
    properties: Value,
    expected: Option<&Revision>,
    scope: Option<&str>,
    dry_run: bool,
) -> OperationResult {
    let mut input = json!({ "studio_id": STUDIO, "path": ROUND_TRIP, "properties": properties });
    if let Some(scope) = scope {
        input["conflict_scope"] = json!(scope);
    }
    let mut extra = json!({ "input": input, "dry_run": dry_run });
    if let Some(expected) = expected {
        extra["expected_revision"] = json!(expected.as_str());
    }
    h.run_with("studio.set_properties", extra).0
}

fn rebased_from(result: &OperationResult) -> Option<Revision> {
    result.output.as_ref().unwrap()["rebased_from"]
        .as_str()
        .map(|s| Revision::parse(s).unwrap())
}

/// The warnings' messages that name `property`.
fn warnings_naming<'a>(result: &'a OperationResult, property: &str) -> Vec<&'a str> {
    result
        .warnings
        .iter()
        .map(|w| w.message.as_str())
        .filter(|m| m.contains(property))
        .collect()
}

/// The one `stale_revision` error's conflict report, checked: nothing applied, not retriable.
fn conflict(result: &OperationResult) -> ConflictReport {
    assert_eq!(result.status, Status::Failed, "{result:#?}");
    let error = &result.errors[0];
    assert_eq!(error.code, ErrorCode::StaleRevision, "{result:#?}");
    assert!(!error.retriable);
    assert!(
        result
            .changes
            .iter()
            .all(|c| c.state == ChangeState::Planned),
        "{result:#?}"
    );
    let report = ConflictReport::of_error(error).expect("a conflict report");
    assert_eq!(report.reason, ConflictReason::RevisionMoved, "{report:#?}");
    report
}

fn succeeded(result: &OperationResult) {
    assert_eq!(result.status, Status::Succeeded, "{result:#?}");
    assert!(
        result
            .changes
            .iter()
            .all(|c| c.state == ChangeState::Verified),
        "{result:#?}"
    );
}

/// Stage 2 case (a): a person changes `Color`, a read sees it, and a write to `Size` on the
/// first revision goes ahead on the current one, says so in `rebased_from`, and names `Color`.
#[test]
fn property_scope_a_write_on_an_older_revision_rebases_past_an_unrelated_change() {
    let h = person_edits(2, "Color", PERSON_COLOR);
    let first = revision_of(&read(&h));
    let second = read(&h);
    assert_eq!(
        second.output.as_ref().unwrap()["changed_since_last_read"],
        true
    );
    let second = revision_of(&second);
    assert_ne!(second, first);

    let result = write(&h, size(), Some(&first), None, false);
    succeeded(&result);
    assert_eq!(rebased_from(&result), Some(first));
    assert_eq!(result.revision_before, Some(second));
    assert!(result.revision_after.is_some());
    let named = warnings_naming(&result, "Color");
    assert_eq!(named.len(), 1, "{:#?}", result.warnings);
    assert_eq!(h.log.count(LUAU_WRITE), 1, "sent once");
    h.finish();
}

/// Stage 2 case (c): the same with `conflict_scope` `instance` is refused as v1 did, nothing
/// sent; the baseline stays.
#[test]
fn property_scope_instance_scope_refuses_any_change_since_the_revision() {
    let h = person_edits(2, "Color", PERSON_COLOR);
    let first = revision_of(&read(&h));
    let second = revision_of(&read(&h));
    let result = write(&h, size(), Some(&first), Some("instance"), false);
    let report = conflict(&result);
    assert_eq!(report.cause.as_deref(), Some("revision_mismatch"));
    assert_eq!(report.expected_revision.as_ref(), Some(&first));
    assert_eq!(report.current_revision.as_ref(), Some(&second));
    assert_eq!(report.other_changed, ["Color"], "decision 0011 rule 10");
    assert_eq!(h.log.count(LUAU_WRITE), 0, "nothing sent");
    // Nothing dropped: the current revision still writes.
    let again = write(&h, size(), Some(&second), Some("instance"), false);
    succeeded(&again);
    assert_eq!(h.log.count(LUAU_WRITE), 1);
    h.finish();
}

/// An unknown `conflict_scope` is refused by the input schema; nothing starts.
#[test]
fn property_scope_an_unknown_scope_is_invalid_request() {
    let h = Harness::new("normal", &[]);
    let result = write(&h, size(), None, Some("everything"), false);
    assert_eq!(result.status, Status::Failed, "{result:#?}");
    assert_eq!(
        result.errors[0].code,
        ErrorCode::InvalidRequest,
        "{result:#?}"
    );
    assert_eq!(h.log.count("tools/call inspect_instance"), 0);
    h.finish();
}

/// Stage 2 case (e): a person's edit to `Color` that no read has seen doesn't stop a write to
/// `Size`: the check before sending records it as an observed revision, names it in a warning,
/// and the write builds on it, so the observed revision's map holds the new `Color` and the
/// written `Size` at the value this run read.
#[test]
fn property_scope_an_unseen_unrelated_edit_becomes_an_observed_revision() {
    let h = person_edits(2, "Color", PERSON_COLOR);
    let read_first = read(&h);
    let first = revision_of(&read_first);
    let size_read = read_first.output.as_ref().unwrap()["properties"]["Size"].clone();

    let result = write(&h, size(), Some(&first), None, false);
    succeeded(&result);
    assert_eq!(
        warnings_naming(&result, "Color").len(),
        1,
        "{:#?}",
        result.warnings
    );
    assert_eq!(
        rebased_from(&result),
        Some(first.clone()),
        "built on the observed revision, not the one expected"
    );
    assert_eq!(result.revision_before.as_ref(), Some(&first));
    assert_eq!(h.log.count(LUAU_WRITE), 1, "sent once");

    let adapter = h.dispatcher.state().studio().adapter();
    let revisions = adapter.revisions();
    let key = InstanceKey::UniqueId(ROUND_TRIP_ID.into());
    let history = revisions.history(STUDIO, &key);
    let after = result.revision_after.clone().unwrap();
    assert_eq!(history.len(), 3, "read, observed, written: {history:?}");
    assert_eq!(history[0], first);
    assert_eq!(history[2], after);
    let observed = revisions.map_at(STUDIO, &key, &history[1]).unwrap();
    assert_eq!(observed["Color"], json!(PERSON_COLOR_READ));
    assert_eq!(
        observed["Size"], size_read,
        "the written property keeps its read value"
    );
    let written = revisions.map_at(STUDIO, &key, &after).unwrap();
    assert_eq!(
        written["Color"],
        json!(PERSON_COLOR_READ),
        "the write's revision too"
    );
    let size_now: Vec<f64> = written["Size"]
        .as_str()
        .unwrap()
        .split(',')
        .map(|x| x.trim().parse().unwrap())
        .collect();
    assert_eq!(size_now, [4.0, 1.0, 2.0]);
    drop(revisions);
    h.finish();
}

/// Decision 0011 rule 14: two agents that read at the same revision and write different
/// properties both succeed in turn; the second is rebased onto the first's revision and named
/// what the first wrote.
#[test]
fn property_scope_two_agents_writing_different_properties_from_one_read_both_succeed() {
    let h = Harness::new("normal", &[]);
    let shared = revision_of(&read(&h));
    let a = write(&h, size(), Some(&shared), None, false);
    succeeded(&a);
    assert_eq!(rebased_from(&a), None);
    let b = write(&h, color(), Some(&shared), None, false);
    succeeded(&b);
    assert_eq!(rebased_from(&b), Some(shared));
    assert_eq!(b.revision_before, a.revision_after);
    assert_eq!(warnings_naming(&b, "Size").len(), 1, "{:#?}", b.warnings);
    assert_eq!(h.log.count(LUAU_WRITE), 2, "each sent once");
    h.finish();
}

/// Decision 0011 rule 6: a dry run on an older revision makes the same decision without
/// calling Studio: rebased with its warning, or refused.
#[test]
fn property_scope_a_dry_run_on_an_older_revision_decides_the_same_without_calling_studio() {
    let h = person_edits(2, "Color", PERSON_COLOR);
    let first = revision_of(&read(&h));
    revision_of(&read(&h));
    let calls = h.log.lines().len();

    let rebased = write(&h, size(), Some(&first), None, true);
    assert_eq!(rebased.status, Status::Succeeded, "{rebased:#?}");
    assert!(rebased.dry_run);
    assert_eq!(rebased_from(&rebased), Some(first.clone()));
    assert_eq!(warnings_naming(&rebased, "Color").len(), 1);
    assert!(
        rebased
            .changes
            .iter()
            .all(|c| c.state == ChangeState::Planned),
        "{rebased:#?}"
    );
    let refused = write(&h, color(), Some(&first), None, true);
    let report = conflict(&refused);
    assert_eq!(report.cause.as_deref(), Some("properties_changed"));
    assert_eq!(
        h.log.lines().len(),
        calls,
        "no Studio call: {:#?}",
        h.log.lines()
    );
    h.finish();
}

/// Runs `write` on its own thread and, once the fake has received the `n`th
/// `inspect_instance` (the write's check before sending, answered slowly), records `landed` as
/// another write to RoundTrip that landed meanwhile: the revision moves between the write's
/// first check and its claim (decision 0011 rules 6 and 9).
fn with_a_write_landing_during_the_check(
    h: &Harness,
    n: usize,
    landed: serde_json::Map<String, Value>,
    write: impl FnOnce() -> OperationResult + Send,
) -> (OperationResult, Revision) {
    std::thread::scope(|scope| {
        let writer = scope.spawn(write);
        let started = std::time::Instant::now();
        while h.log.count("tools/call inspect_instance") < n {
            assert!(started.elapsed().as_secs() < 20, "{:#?}", h.log.lines());
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        let key = InstanceKey::UniqueId(ROUND_TRIP_ID.into());
        let moved = h
            .dispatcher
            .state()
            .studio()
            .adapter()
            .revisions()
            .record_write(STUDIO, &key, landed)
            .expect("tracked and not in doubt");
        (writer.join().unwrap(), moved)
    })
}

/// A write that lands while another write is checking (after its first check, before its
/// claim) is seen at the claim: rule 6's check runs again against the then-current revision.
/// An unrelated property: the write is rebased onto it, and the live map its check read (older
/// than that revision) isn't recorded. The written property: refused, nothing sent, nothing
/// dropped.
#[test]
fn property_scope_a_write_landing_during_the_check_is_seen_at_the_claim() {
    for (landed, refused) in [
        (json!({ "Transparency": 0.75 }), false),
        (json!({ "Size": "9, 9, 9" }), true),
    ] {
        let h = Harness::new("normal,slow_reply_ms=300", &[]);
        let first = revision_of(&read(&h));
        let landed = landed.as_object().unwrap().clone();
        let (result, moved) = with_a_write_landing_during_the_check(&h, 2, landed, || {
            write(&h, size(), Some(&first), None, false)
        });
        let key = InstanceKey::UniqueId(ROUND_TRIP_ID.into());
        if refused {
            let report = conflict(&result);
            assert_eq!(report.cause.as_deref(), Some("properties_changed"));
            assert_eq!(report.current_revision.as_ref(), Some(&moved));
            assert_eq!(report.properties.len(), 1, "{report:#?}");
            assert_eq!(report.properties[0].property, "Size");
            assert_eq!(h.log.count(LUAU_WRITE), 0, "nothing sent");
            let adapter = h.dispatcher.state().studio().adapter();
            let kept = adapter.revisions().history(STUDIO, &key);
            assert_eq!(kept, [first.clone(), moved], "nothing dropped");
        } else {
            succeeded(&result);
            assert_eq!(rebased_from(&result), Some(first.clone()));
            assert_eq!(
                warnings_naming(&result, "Transparency").len(),
                1,
                "{:#?}",
                result.warnings
            );
            assert_eq!(h.log.count(LUAU_WRITE), 1, "sent once");
            let adapter = h.dispatcher.state().studio().adapter();
            let kept = adapter.revisions().history(STUDIO, &key);
            assert_eq!(
                kept,
                [first.clone(), moved, result.revision_after.clone().unwrap()],
                "no observed revision from the older live map"
            );
        }
        h.finish();
    }
}

/// Decision 0011 rule 9 under `conflict_scope` `instance`: an unseen edit to another property,
/// found by the check before sending, refuses the write as `revision_mismatch` with the observed
/// revision as the current one. Nothing sent.
#[test]
fn property_scope_instance_scope_refuses_an_unseen_unrelated_edit() {
    let h = person_edits(2, "Color", PERSON_COLOR);
    let first = revision_of(&read(&h));
    let result = write(&h, size(), Some(&first), Some("instance"), false);
    let report = conflict(&result);
    assert_eq!(report.cause.as_deref(), Some("revision_mismatch"));
    assert_eq!(report.expected_revision.as_ref(), Some(&first));
    let key = InstanceKey::UniqueId(ROUND_TRIP_ID.into());
    let adapter = h.dispatcher.state().studio().adapter();
    let history = adapter.revisions().history(STUDIO, &key);
    assert_eq!(history.len(), 2, "read and observed: {history:?}");
    assert_eq!(report.current_revision.as_ref(), Some(&history[1]));
    assert_eq!(report.other_changed, ["Color"]);
    assert_eq!(h.log.count(LUAU_WRITE), 0, "nothing sent");
    h.finish();
}

/// Stage 2 case (b): a person changes `Size` (and `Color`), a read sees it, and a write to
/// `Size` on the first revision is refused: `revision_moved`, `properties_changed`, the report
/// naming `Size` with its value at each revision and `Color` in `other_changed`. Nothing sent,
/// and the report round-trips.
#[test]
fn revision_moved_a_written_property_changed_since_is_refused_with_both_values() {
    let scenario = format!(
        "normal,person_edit_at=2:{ROUND_TRIP}:Size=8;1;2,person_edit_at=2:{ROUND_TRIP}:Color={PERSON_COLOR}"
    );
    let h = Harness::new(&scenario, &[]);
    let first = read(&h);
    let size_then = first.output.as_ref().unwrap()["properties"]["Size"].clone();
    let first = revision_of(&first);
    let second = revision_of(&read(&h));

    let result = write(&h, size(), Some(&first), None, false);
    let report = conflict(&result);
    assert_eq!(report.cause.as_deref(), Some("properties_changed"));
    assert_eq!(report.expected_revision.as_ref(), Some(&first));
    assert_eq!(report.current_revision.as_ref(), Some(&second));
    assert_eq!(report.properties.len(), 1, "{report:#?}");
    let p = &report.properties[0];
    assert_eq!(p.property, "Size");
    let numbers = |v: &Value| [v["x"].as_f64(), v["y"].as_f64(), v["z"].as_f64()];
    let then: Vec<f64> = size_then
        .as_str()
        .unwrap()
        .split(',')
        .map(|x| x.trim().parse().unwrap())
        .collect();
    assert_eq!(
        numbers(p.baseline.as_ref().unwrap()),
        [Some(then[0]), Some(then[1]), Some(then[2])]
    );
    assert_eq!(
        numbers(p.live.as_ref().unwrap()),
        [Some(8.0), Some(1.0), Some(2.0)]
    );
    assert_eq!(p.sent, None);
    assert_eq!(report.other_changed, ["Color"]);
    let details = result.errors[0].details.as_ref().unwrap();
    assert_eq!(ConflictReport::from_details(details).unwrap(), report);
    assert_eq!(h.log.count(LUAU_WRITE), 0, "nothing sent");
    assert_eq!(h.log.count("tools/call execute_luau"), 0);
    // Nothing dropped: the current revision writes.
    succeeded(&write(&h, size(), Some(&second), None, false));
    h.finish();
}

/// Stage 2 case (d): an `expected_revision` aged out of the history (16 newer revisions) is
/// `revision_moved` with `cause` `history_gone`, no properties and nothing sent.
#[test]
fn revision_moved_an_aged_out_revision_is_history_gone() {
    let h = Harness::new("normal", &[]);
    let first = revision_of(&read(&h));
    for i in 0..16 {
        let t = f64::from(i + 1) / 32.0;
        succeeded(&write(&h, json!({ "Transparency": t }), None, None, false));
    }
    assert_eq!(h.log.count(LUAU_WRITE), 16);
    let result = write(&h, size(), Some(&first), None, false);
    let report = conflict(&result);
    assert_eq!(report.cause.as_deref(), Some("history_gone"));
    assert_eq!(report.expected_revision.as_ref(), Some(&first));
    assert!(report.properties.is_empty() && report.other_changed.is_empty());
    assert_eq!(h.log.count(LUAU_WRITE), 16, "nothing sent");
    h.finish();
}

/// Decision 0011 rule 14: two agents writing the same property from one read: the second is
/// refused, naming the property with the value it read and the first agent's value.
#[test]
fn revision_moved_two_agents_writing_the_same_property_conflict() {
    let h = Harness::new("normal", &[]);
    let shared = revision_of(&read(&h));
    succeeded(&write(
        &h,
        json!({ "Transparency": 0.25 }),
        Some(&shared),
        None,
        false,
    ));
    let second = write(
        &h,
        json!({ "Transparency": 0.75 }),
        Some(&shared),
        None,
        false,
    );
    let report = conflict(&second);
    assert_eq!(report.cause.as_deref(), Some("properties_changed"));
    let p = &report.properties[0];
    assert_eq!(p.property, "Transparency");
    assert_eq!(p.baseline, Some(json!(0)));
    assert_eq!(p.live, Some(json!(0.25)));
    assert_eq!(h.log.count(LUAU_WRITE), 1, "the second was never sent");
    h.finish();
}

/// Decision 0011 rule 12: a value over 1 KiB in a `revision_moved` report is never repeated in
/// full: it becomes the SHA-256 of its compact serialisation and that length in bytes.
#[test]
fn revision_moved_a_long_value_in_the_report_is_not_its_text() {
    let long = "z".repeat(2000);
    let scenario = format!("normal,person_edit_at=2:{ROUND_TRIP}:MaterialVariant={long}");
    let h = Harness::new(&scenario, &[]);
    let first = revision_of(&read(&h));
    revision_of(&read(&h));
    let result = write(
        &h,
        json!({ "MaterialVariant": "short" }),
        Some(&first),
        None,
        false,
    );
    let report = conflict(&result);
    assert_eq!(report.cause.as_deref(), Some("properties_changed"));
    let p = &report.properties[0];
    assert_eq!(p.baseline, Some(json!("")));
    let live = p.live.as_ref().expect("the live value is in the report");
    assert_eq!(live["bytes"], json!(2002), "{live}");
    let sha = live["sha256"].as_str().expect("a sha256 digest");
    assert_eq!(sha.len(), 64, "{sha}");
    assert!(
        sha.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')),
        "64 lowercase hex digits: {sha}"
    );
    assert_eq!(live.as_object().map(|o| o.len()), Some(2), "{live}");
    let text = serde_json::to_string(&result).unwrap();
    assert!(
        !text.contains(&"z".repeat(100)),
        "no long text anywhere in the result"
    );
    assert_eq!(h.log.count(LUAU_WRITE), 0, "nothing sent");
    h.finish();
}
