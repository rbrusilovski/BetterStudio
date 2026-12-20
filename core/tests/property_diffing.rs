//! Property-level conflicts through the daemon (roadmap 1.11, decision 0011): every case of the
//! write side (stage 2), the read side (`studio.read` v2's `changed_properties` and
//! `since_revision`, stage 3.1), and an in-doubt instance still refused first. Each test runs the daemon's dispatcher in this process ([`support::harness`]) against
//! the fake Studio MCP server, whose `person_edit_at` option makes "a person's edit" to one
//! property just before a given `inspect_instance` of the instance.
//!
//! Every refusal proves from the fake's log that no write template was sent; every success that
//! exactly one was (decision 0011 rule 16). Every read proves it made exactly the two calls
//! `studio.read` v1 made (`inspect_instance`, `search_game_tree`) and no `execute_luau`. Every fake a test started is gone when it ends
//! ([`Harness::finish`]).
//!
//! Run them with `cargo test -p betterstudio-core --locked --test property_diffing`.

mod support;

use betterstudio_adapter_studio::revisions::InstanceKey;
use betterstudio_protocol::{
    ChangeState, ConflictReason, ConflictReport, ErrorCode, OperationResult, Revision, Status,
};
use serde_json::{Value, json};
use std::time::Duration;
use support::harness::{Harness, Options, ROUND_TRIP, SCRIPT_STUDIO, STUDIO};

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

// ----- Stage 3.1: `studio.read` v2, `changed_properties` and `since_revision` -----

/// A `studio.read` of `path` with `extra` input fields (`properties`, `since_revision`), checked
/// to succeed.
fn read_with(h: &Harness, path: &str, extra: Value) -> OperationResult {
    let mut input = json!({ "studio_id": STUDIO, "path": path });
    if let (Value::Object(fields), Value::Object(extra)) = (&mut input, extra) {
        fields.extend(extra);
    }
    let (result, _) = h.run("studio.read", input);
    assert_eq!(result.status, Status::Succeeded, "{result:#?}");
    result
}

fn output(result: &OperationResult) -> &Value {
    result.output.as_ref().unwrap()
}

/// The read's `changed_properties` names, or `None` when it has no list.
fn changed_names(result: &OperationResult) -> Option<Vec<String>> {
    output(result).get("changed_properties").map(|list| {
        list.as_array()
            .unwrap()
            .iter()
            .map(|p| p["property"].as_str().unwrap().to_string())
            .collect()
    })
}

/// The `changed_properties` entry for `property`.
fn change_of<'a>(result: &'a OperationResult, property: &str) -> &'a Value {
    output(result)["changed_properties"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["property"] == property)
        .unwrap_or_else(|| panic!("no change of {property}: {result:#?}"))
}

/// `reads` reads (and nothing else) made exactly the calls a read makes: one `inspect_instance`
/// and one `search_game_tree` each, and no `execute_luau` (decision 0011 rule 11: as v1).
fn read_calls_only(h: &Harness, reads: usize) {
    assert_eq!(h.log.count("tools/call inspect_instance"), reads);
    assert_eq!(h.log.count("tools/call search_game_tree"), reads);
    assert_eq!(
        h.log.count("tools/call execute_luau"),
        0,
        "{:#?}",
        h.log.lines()
    );
}

/// A first read has no list and isn't "changed"; a read that finds the same values keeps the
/// revision and has no list either.
#[test]
fn changed_properties_first_and_unchanged_reads_have_no_list() {
    let h = Harness::new("normal", &[]);
    let first = read(&h);
    assert_eq!(output(&first)["changed_since_last_read"], false);
    assert_eq!(changed_names(&first), None);
    assert!(output(&first).get("since_revision_unknown").is_none());
    let again = read(&h);
    assert_eq!(
        revision_of(&again),
        revision_of(&first),
        "same values, same revision"
    );
    assert_eq!(output(&again)["changed_since_last_read"], false);
    assert_eq!(changed_names(&again), None);
    read_calls_only(&h, 2);
    h.finish();
}

/// A person's edit to two properties: the next read lists both, sorted, with each one's value
/// before (the previous baseline) and after (what Studio has now), even when the request asks
/// for another property only: the revision covers the whole instance.
#[test]
fn changed_properties_a_persons_edit_to_two_properties_lists_both() {
    let scenario = format!(
        "normal,person_edit_at=2:{ROUND_TRIP}:Size=8;1;2,person_edit_at=2:{ROUND_TRIP}:Color={PERSON_COLOR}"
    );
    let h = Harness::new(&scenario, &[]);
    let first = read(&h);
    let then = output(&first)["properties"].clone();
    let second = read_with(&h, ROUND_TRIP, json!({ "properties": ["Transparency"] }));
    assert_eq!(output(&second)["changed_since_last_read"], true);
    assert_ne!(revision_of(&second), revision_of(&first));
    assert_eq!(
        output(&second)["properties"].as_object().unwrap().len(),
        1,
        "the requested property only"
    );
    assert_eq!(changed_names(&second).unwrap(), ["Color", "Size"]);
    let color = change_of(&second, "Color");
    assert_eq!(color["before"], then["Color"]);
    assert_eq!(color["after"], json!(PERSON_COLOR_READ));
    let size = change_of(&second, "Size");
    assert_eq!(size["before"], then["Size"]);
    assert_eq!(size["after"], json!("8, 1, 2"));
    // Nothing changed since: the next read has no list.
    assert_eq!(changed_names(&read(&h)), None);
    read_calls_only(&h, 3);
    h.finish();
}

/// `since_revision` two revisions back lists the union of both edits, each with its value at
/// that revision; without it the read lists only the latest edit. Naming the current revision
/// lists nothing and isn't unknown.
#[test]
fn changed_properties_since_revision_two_back_lists_the_union() {
    let scenario = format!(
        "normal,person_edit_at=2:{ROUND_TRIP}:Color={PERSON_COLOR},person_edit_at=3:{ROUND_TRIP}:Size=8;1;2,person_edit_at=4:{ROUND_TRIP}:Name=Moved"
    );
    let h = Harness::new(&scenario, &[]);
    let first = read(&h);
    let then = output(&first)["properties"].clone();
    let r1 = revision_of(&first);
    let second = read(&h);
    assert_eq!(changed_names(&second).unwrap(), ["Color"]);
    let third = read_with(&h, ROUND_TRIP, json!({ "since_revision": r1.as_str() }));
    assert_eq!(output(&third)["changed_since_last_read"], true);
    assert_eq!(changed_names(&third).unwrap(), ["Color", "Size"]);
    assert_eq!(change_of(&third, "Color")["before"], then["Color"]);
    assert_eq!(change_of(&third, "Size")["before"], then["Size"]);
    assert_eq!(change_of(&third, "Size")["after"], json!("8, 1, 2"));
    assert!(output(&third).get("since_revision_unknown").is_none());
    // Without since_revision: only what changed since the last read.
    let fourth = read(&h);
    assert_eq!(changed_names(&fourth).unwrap(), ["Name"]);
    // The current revision: nothing changed since it.
    let current = revision_of(&fourth);
    let fifth = read_with(
        &h,
        ROUND_TRIP,
        json!({ "since_revision": current.as_str() }),
    );
    assert_eq!(revision_of(&fifth), current);
    assert_eq!(changed_names(&fifth), None);
    assert!(output(&fifth).get("since_revision_unknown").is_none());
    read_calls_only(&h, 5);
    h.finish();
}

/// A `since_revision` the history doesn't hold is a normal answer, `since_revision_unknown:
/// true` and no list, never an error: aged out (16 newer revisions), another daemon run's,
/// another instance's, and one named on a first read.
#[test]
fn changed_properties_an_unknown_since_revision_is_an_answer_not_an_error() {
    let h = Harness::new("normal", &[]);
    let baseplate = revision_of(&read_with(&h, "Workspace.Baseplate", json!({})));
    let first = read_with(
        &h,
        ROUND_TRIP,
        json!({ "since_revision": baseplate.as_str() }),
    );
    assert_eq!(
        output(&first)["since_revision_unknown"],
        true,
        "a first read"
    );
    assert_eq!(changed_names(&first), None);
    let r1 = revision_of(&first);
    for i in 0..16 {
        let t = f64::from(i + 1) / 32.0;
        succeeded(&write(&h, json!({ "Transparency": t }), None, None, false));
    }
    let other_run = "studio:0123456789abcdef0123456789abcdef:1";
    for (since, what) in [
        (r1.as_str(), "aged out"),
        (other_run, "another daemon run's"),
        (baseplate.as_str(), "another instance's"),
    ] {
        let result = read_with(&h, ROUND_TRIP, json!({ "since_revision": since }));
        assert_eq!(output(&result)["since_revision_unknown"], true, "{what}");
        assert_eq!(changed_names(&result), None, "{what}");
        assert!(result.errors.is_empty(), "{what}: {result:#?}");
    }
    assert_eq!(h.log.count(LUAU_WRITE), 16, "the reads sent no write");
    h.finish();
}

/// Decision 0011 rule 12: a value over 1 KiB in `changed_properties` is its SHA-256 digest and
/// length, never the text; a short value on the other side is itself.
#[test]
fn changed_properties_a_long_value_is_a_digest() {
    let long = "z".repeat(2000);
    let scenario = format!("normal,person_edit_at=2:{ROUND_TRIP}:MaterialVariant={long}");
    let h = Harness::new(&scenario, &[]);
    read(&h);
    let second = read(&h);
    let change = change_of(&second, "MaterialVariant");
    assert_eq!(change["before"], json!(""));
    let after = &change["after"];
    assert_eq!(after["bytes"], json!(2002), "{after}");
    let sha = after["sha256"].as_str().expect("a sha256 digest");
    assert_eq!(sha.len(), 64, "{sha}");
    assert_eq!(after.as_object().map(|o| o.len()), Some(2), "{after}");
    let list = serde_json::to_string(&output(&second)["changed_properties"]).unwrap();
    assert!(!list.contains(&"z".repeat(100)), "{list}");
    read_calls_only(&h, 2);
    h.finish();
}

/// Phase 3.1's completion check: a read of a script instance whose `Source` a person replaced
/// lists `Source` in `changed_properties` as a digest only, so no script text beyond the digest
/// rule reaches the new field.
#[test]
fn changed_properties_a_scripts_source_is_never_listed_as_text() {
    let text = format!("-- a person's script\n{}", "local x = 1\n".repeat(200));
    let scenario = format!("normal,person_edit_at=2:{SCRIPT_STUDIO}:Source={text}");
    let h = Harness::new(&scenario, &[]);
    read_with(&h, SCRIPT_STUDIO, json!({}));
    let second = read_with(&h, SCRIPT_STUDIO, json!({}));
    assert_eq!(changed_names(&second).unwrap(), ["Source"]);
    let change = change_of(&second, "Source");
    assert!(change["after"]["sha256"].is_string(), "{change}");
    let list = serde_json::to_string(&output(&second)["changed_properties"]).unwrap();
    assert!(!list.contains("local x = 1"), "{list}");
    assert!(!list.contains("a person's script"), "{list}");
    read_calls_only(&h, 2);
    h.finish();
}

// ----- 0010 rule 4's order: in doubt is still checked first -----

/// Decision 0011 rule 16 and 0010 rule 4 (a): an instance in doubt refuses every write as
/// `in_doubt` before the per-property check, whether that check would rebase the write (an
/// unrelated property) or refuse it as `properties_changed` (a property changed since). Nothing
/// is sent after the cut-off write.
#[test]
fn in_doubt_is_still_refused_before_the_per_property_check() {
    let scenario = format!(
        "write_applies_then_hangs,down_in=2,person_edit_at=2:{ROUND_TRIP}:Color={PERSON_COLOR}"
    );
    let h = Harness::with(Options {
        scenario: &scenario,
        world: true,
        configure: |config| {
            config.call_timeout = Duration::from_secs(5);
            config.recovery_budget = Duration::from_secs(10);
            config.second_readback_after = Duration::from_millis(100);
            config.settle_after = Duration::from_millis(300);
        },
        ..Options::default()
    });
    let first = revision_of(&read(&h));
    let second = revision_of(&read(&h));
    assert_ne!(first, second, "the person's Color edit moved it");
    let cut_off = write(
        &h,
        json!({ "Transparency": 0.5 }),
        Some(&second),
        None,
        false,
    );
    assert_eq!(
        cut_off.changes[0].state,
        ChangeState::Unknown,
        "{cut_off:#?}"
    );
    assert_eq!(h.log.count(LUAU_WRITE), 1);

    for (properties, would_be) in [(size(), "rebased"), (color(), "properties_changed")] {
        let result = write(&h, properties, Some(&first), None, false);
        assert_eq!(result.status, Status::Failed, "{would_be}: {result:#?}");
        let report = ConflictReport::of_error(&result.errors[0]).expect("a conflict report");
        assert_eq!(
            report.reason,
            ConflictReason::InDoubt,
            "{would_be}: {report:#?}"
        );
        assert_eq!(
            report.current_revision.as_ref(),
            Some(&second),
            "{would_be}"
        );
    }
    assert_eq!(
        h.log.count(LUAU_WRITE),
        1,
        "nothing sent after the cut-off write"
    );
    h.finish();
}
