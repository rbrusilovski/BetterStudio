//! Roadmap 1.8 (decision 0012 rules 9 to 11 and 13): `evidence.inspect` looks at the file and
//! Studio again before it calls a record `current`, and `evidence.list`, which reads only the
//! store, never does. End to end through the daemon's dispatcher ([`support::harness`]) against
//! the fake Studio MCP server; a person's edit in Studio is an edit of the fake's world file.
//!
//! Run them with `cargo test --workspace --locked --test evidence_inspect`.

mod support;

use std::time::{Duration, Instant};

use betterstudio_adapter_studio::revisions::InstanceKey;
use betterstudio_protocol::{
    Change, ChangeKind, ChangeState, EVIDENCE_FORMAT_VERSION, ErrorCode, EvidenceCheck,
    EvidenceEnvironment, EvidenceId, EvidenceKind, EvidenceRecord, EvidenceResult, OperationResult,
    ResourceRef, Revision, StaleMark, StaleReason, Status, Tested,
};
use betterstudio_verification::{Batch, EvidenceStore, Stored};
use serde_json::{Map, Value, json};
use support::harness::{
    DOOR, DOOR_STUDIO, Harness, Options, ROUND_TRIP, SCRIPT, SCRIPT_STUDIO, STUDIO,
};

/// RoundTrip's `uniqueId` in the fake's world.
const ROUND_TRIP_ID: &str = "54312ab6-a00e-6fc0-0b30-90f9000008e3";
/// The fake's log line for each call of these tools.
const INSPECT: &str = "tools/call inspect_instance";
const SCRIPT_READ: &str = "tools/call script_read";
const LUAU: &str = "tools/call execute_luau";

fn store(h: &Harness) -> EvidenceStore {
    h.dispatcher.state().evidence(h.session.project().as_ref())
}

fn stored(h: &Harness, id: &EvidenceId) -> Stored {
    store(h)
        .get(id)
        .unwrap()
        .unwrap_or_else(|| panic!("no record {id}"))
}

/// The one evidence ID of the one change in `result`.
fn only_id(result: &OperationResult) -> EvidenceId {
    assert_eq!(result.changes.len(), 1, "{result:#?}");
    assert_eq!(result.evidence_ids.len(), 1, "{result:#?}");
    result.evidence_ids[0].clone()
}

fn read(h: &Harness, path: &str) -> OperationResult {
    let (result, _) = h.run("studio.read", json!({ "studio_id": STUDIO, "path": path }));
    assert_eq!(result.status, Status::Succeeded, "{result:#?}");
    result
}

fn revision_of(read: &OperationResult) -> Revision {
    Revision::parse(read.output.as_ref().unwrap()["revision"].as_str().unwrap()).unwrap()
}

/// The instance `read` names, as a resource.
fn instance(read: &OperationResult) -> ResourceRef {
    serde_json::from_value(read.output.as_ref().unwrap()["resource"].clone()).unwrap()
}

/// `studio.set_properties` of `properties` on `path`, with `expected` if given.
fn set(h: &Harness, path: &str, properties: Value, expected: Option<&Revision>) -> OperationResult {
    let mut extra = json!({
        "input": { "studio_id": STUDIO, "path": path, "properties": properties }
    });
    if let Some(expected) = expected {
        extra["expected_revision"] = json!(expected.as_str());
    }
    h.run_with("studio.set_properties", extra).0
}

/// Reads [`ROUND_TRIP`] and sets its Transparency to 0.5 on that read: the change's evidence ID
/// and the read.
fn property_evidence(h: &Harness) -> (EvidenceId, OperationResult) {
    let before = read(h, ROUND_TRIP);
    let result = set(
        h,
        ROUND_TRIP,
        json!({ "Transparency": 0.5 }),
        Some(&revision_of(&before)),
    );
    assert_eq!(result.status, Status::Succeeded, "{result:#?}");
    assert_eq!(result.changes[0].state, ChangeState::Verified);
    (only_id(&result), before)
}

/// `sync.write_script` of `content` to `path` in [`STUDIO`], from the file's revision now.
fn write_script(h: &Harness, path: &str, content: &str) -> OperationResult {
    let before = betterstudio_adapter_filesystem::file_revision(
        &std::fs::read(h.folder().join(path)).unwrap(),
    );
    let (result, _) = h.run_with(
        "sync.write_script",
        json!({
            "input": { "studio_id": STUDIO, "path": path, "content": content, "wait_seconds": 10 },
            "expected_revision": before.as_str(),
        }),
    );
    assert_eq!(result.status, Status::Succeeded, "{result:#?}");
    result
}

/// A script write's evidence ID, after checking that its record passed: Studio has the text,
/// and the script is integrated.
fn script_evidence(h: &Harness, path: &str, content: &str) -> EvidenceId {
    let result = write_script(h, path, content);
    assert_eq!(
        result.changes[0].state,
        ChangeState::Integrated,
        "{result:#?}"
    );
    let id = only_id(&result);
    assert_eq!(stored(h, &id).record.result, EvidenceResult::Pass);
    id
}

/// `evidence.inspect` of `id`, which must succeed: its output.
fn inspect(h: &Harness, id: &EvidenceId) -> Value {
    let (result, _) = h.run("evidence.inspect", json!({ "id": id }));
    assert_eq!(result.status, Status::Succeeded, "{result:#?}");
    assert!(result.changes.is_empty(), "{result:#?}");
    assert!(result.evidence_ids.is_empty(), "{result:#?}");
    result.output.unwrap()
}

/// The freshness state `inspect` gave.
fn state(output: &Value) -> &str {
    output["freshness"]["state"].as_str().unwrap()
}

fn reason(resource: &ResourceRef, reason: &str) -> Value {
    json!({ "resource": resource, "reason": reason })
}

fn file(path: &str) -> ResourceRef {
    serde_json::from_value(json!({ "kind": "file", "id": path })).unwrap()
}

/// Studio's copy of the script at `studio_path`, as a script record names it.
fn studio_copy(studio_path: &str) -> ResourceRef {
    serde_json::from_value(json!({
        "kind": "studio_instance",
        "id": format!("{STUDIO}:path={studio_path}"),
    }))
    .unwrap()
}

/// The mark the store keeps for `id`, if any.
fn mark(h: &Harness, id: &EvidenceId) -> Option<StaleReason> {
    stored(h, id).stale.map(|mark| mark.reason)
}

/// A person sets RoundTrip's Transparency in Studio (the fake's world file).
fn person_sets_transparency(h: &Harness, value: f64) {
    h.edit_world(|world: &mut Map<String, Value>| {
        world[ROUND_TRIP][0]["properties"]["Transparency"] = json!(value);
    });
}

/// A harness on the fake in `scenario` with a world file and the 1.7 recovery timings.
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

/// A harness whose fake has the sync tool on for [`SCRIPT`] and [`DOOR`].
fn scripts(scenario: &str) -> Harness {
    Harness::with(Options {
        scenario,
        sync: true,
        door: true,
        ..Options::default()
    })
}

/// Everything the adapter keeps about one instance: revision, baseline, history and whether it
/// is in doubt.
type Kept = (Revision, Map<String, Value>, Vec<Revision>, bool);

/// What the adapter keeps about RoundTrip.
fn tracked(h: &Harness) -> Option<Kept> {
    let adapter = h.dispatcher.state().studio().adapter();
    let revisions = adapter.revisions();
    let key = InstanceKey::UniqueId(ROUND_TRIP_ID.to_string());
    let t = revisions.current(STUDIO, &key)?;
    Some((
        t.revision.clone(),
        Map::clone(&t.baseline),
        revisions.history(STUDIO, &key),
        t.in_doubt.is_some(),
    ))
}

#[test]
fn fresh_evidence_is_current() {
    let h = Harness::new("normal", &[]);
    let (id, _) = property_evidence(&h);
    let output = inspect(&h, &id);
    assert_eq!(state(&output), "current", "{output:#}");
    assert_eq!(output["freshness"]["reasons"], json!([]));
    assert!(output.get("stale").is_none(), "{output:#}");
    assert_eq!(
        output["record"],
        serde_json::to_value(stored(&h, &id).record).unwrap()
    );
    let checked_at = output["freshness"]["checked_at"].as_str().unwrap();
    assert!(
        checked_at.len() == 24 && checked_at.ends_with('Z'),
        "{checked_at}"
    );
    // Looking saved nothing, and looks again next time.
    assert_eq!(mark(&h, &id), None);
    assert_eq!(state(&inspect(&h, &id)), "current");
    h.finish();
}

#[test]
fn a_persons_studio_edit_makes_it_stale_for_good() {
    let h = world("normal");
    let (id, before) = property_evidence(&h);
    assert_eq!(state(&inspect(&h, &id)), "current");

    person_sets_transparency(&h, 0.875);
    let output = inspect(&h, &id);
    assert_eq!(state(&output), "stale", "{output:#}");
    assert_eq!(
        output["freshness"]["reasons"],
        json!([reason(&instance(&before), "changed_outside")])
    );
    assert_eq!(output["stale"]["reason"], "changed_outside", "{output:#}");
    assert_eq!(mark(&h, &id), Some(StaleReason::ChangedOutside));

    // The person puts the value back: the record stays stale, and nothing is read again.
    person_sets_transparency(&h, 0.5);
    let looked = h.log.count(INSPECT);
    let again = inspect(&h, &id);
    assert_eq!(state(&again), "stale", "{again:#}");
    assert_eq!(
        again["freshness"]["reasons"],
        json!([{ "reason": "changed_outside" }])
    );
    assert_eq!(again["stale"], output["stale"], "the first mark is kept");
    assert_eq!(
        h.log.count(INSPECT),
        looked,
        "a marked record is never read"
    );
    h.finish();
}

/// BetterStudio's reads name the `Edit` data model. If Studio still answers with an ID of zeros, as
/// the running game did for a read that named none (decision 0013), BetterStudio can't tell, and
/// marks nothing.
#[test]
fn an_all_zero_unique_id_is_unconfirmed_and_marks_nothing() {
    let h = world("normal");
    let (id, before) = property_evidence(&h);
    let set_id = |unique_id: &str| {
        h.edit_world(|world| world[ROUND_TRIP][0]["unique_id"] = json!(unique_id));
    };
    set_id("00000000-0000-0000-0000-000000000000");
    let output = inspect(&h, &id);
    assert_eq!(state(&output), "unconfirmed", "{output:#}");
    assert_eq!(
        output["freshness"]["reasons"],
        json!([reason(&instance(&before), "studio_unavailable")])
    );
    assert_eq!(mark(&h, &id), None);
    set_id(ROUND_TRIP_ID);
    assert_eq!(state(&inspect(&h, &id)), "current");
    h.finish();
}

/// The same for a script: a copy with an ID of zeros, disabled there, isn't taken for the place's.
#[test]
fn a_script_with_an_all_zero_unique_id_is_unconfirmed_and_marks_nothing() {
    let h = Harness::with(Options {
        world: true,
        sync: true,
        door: true,
        ..Options::default()
    });
    let id = script_evidence(&h, DOOR, "print('from the agent')\n");
    assert_eq!(state(&inspect(&h, &id)), "current");

    let mut original = Value::Null;
    h.edit_world(|world| {
        let door = &mut world[DOOR_STUDIO][0];
        original = door.clone();
        door["unique_id"] = json!("00000000-0000-0000-0000-000000000000");
        door["properties"]["Enabled"] = json!(false);
    });
    let output = inspect(&h, &id);
    assert_eq!(state(&output), "unconfirmed", "{output:#}");
    assert_eq!(
        output["freshness"]["reasons"],
        json!([reason(&studio_copy(DOOR_STUDIO), "studio_unavailable")])
    );
    assert_eq!(mark(&h, &id), None);
    h.edit_world(|world| world[DOOR_STUDIO][0] = original);
    assert_eq!(state(&inspect(&h, &id)), "current");
    h.finish();
}

/// A change that marks the record while `evidence.inspect` waits for Studio: the look found it the
/// same, but the mark counts.
#[test]
fn a_mark_saved_during_the_look_makes_it_stale() {
    // How many inspects there are before the look, so that the look's own is the late one.
    let h = Harness::new("normal", &[]);
    property_evidence(&h);
    let earlier = h.log.count(INSPECT);
    h.finish();

    let late = format!("normal,answer_late={}:inspect_instance:cue", earlier + 1);
    let h = Harness::new(&late, &[]);
    let (id, _) = property_evidence(&h);
    assert_eq!(h.log.count(INSPECT), earlier);
    let output = std::thread::scope(|scope| {
        let looking = scope.spawn(|| inspect(&h, &id));
        let until = Instant::now() + Duration::from_secs(20);
        while h.log.count(INSPECT) == earlier {
            assert!(Instant::now() < until, "it never asked Studio");
            std::thread::sleep(Duration::from_millis(2));
        }
        let mark = StaleMark {
            reason: StaleReason::ChangedByOperation,
            at: "2026-12-22T10:00:00.000Z".into(),
            operation: None,
        };
        let marked = store(&h).mark_stale(&id, &mark);
        h.log.cue();
        marked.unwrap();
        looking.join().unwrap()
    });
    assert_eq!(state(&output), "stale", "{output:#}");
    assert_eq!(output["stale"]["reason"], "changed_by_operation");
    assert_eq!(
        output["freshness"]["reasons"],
        json!([{ "reason": "changed_by_operation" }])
    );
    h.finish();
}

#[test]
fn a_file_edited_by_hand_is_stale() {
    let h = scripts("normal");
    let id = script_evidence(&h, SCRIPT, "return 'from the agent'\n");
    assert_eq!(state(&inspect(&h, &id)), "current");

    std::fs::write(h.folder().join(SCRIPT), "return 'typed by hand'\n").unwrap();
    let output = inspect(&h, &id);
    assert_eq!(state(&output), "stale", "{output:#}");
    let reasons = output["freshness"]["reasons"].as_array().unwrap();
    assert_eq!(reasons[0], reason(&file(SCRIPT), "changed_outside"));
    assert_eq!(mark(&h, &id), Some(StaleReason::ChangedOutside));

    // A later write, then the file deleted: gone. Studio keeps the text, so only the file is.
    let id = script_evidence(&h, SCRIPT, "return 'again'\n");
    std::fs::remove_file(h.folder().join(SCRIPT)).unwrap();
    let output = inspect(&h, &id);
    assert_eq!(state(&output), "stale", "{output:#}");
    assert_eq!(
        output["freshness"]["reasons"],
        json!([reason(&file(SCRIPT), "gone")])
    );
    assert_eq!(mark(&h, &id), Some(StaleReason::Gone));
    h.finish();
}

#[test]
fn a_mark_that_cant_be_saved_still_answers_stale_with_a_warning() {
    let h = scripts("normal");
    let id = script_evidence(&h, SCRIPT, "return 'from the agent'\n");
    std::fs::write(h.folder().join(SCRIPT), "return 'typed by hand'\n").unwrap();
    // Another connection holds the store's write lock: reading still works, and saving the mark
    // gives up after its 2 s wait.
    let holder = rusqlite::Connection::open(h.folder().join(".betterstudio/evidence.db")).unwrap();
    holder.execute_batch("BEGIN IMMEDIATE").unwrap();
    let (result, took) = h.run("evidence.inspect", json!({ "id": id }));
    holder.execute_batch("ROLLBACK").unwrap();
    drop(holder);
    assert_eq!(result.status, Status::Succeeded, "{result:#?}");
    let output = result.output.clone().unwrap();
    assert_eq!(state(&output), "stale", "{output:#}");
    assert!(
        output.get("stale").is_none(),
        "no mark was saved: {output:#}"
    );
    assert_eq!(result.warnings.len(), 1, "{:?}", result.warnings);
    let message = &result.warnings[0].message;
    assert!(
        message.contains("couldn't be saved") && message.contains(".betterstudio/evidence.db"),
        "{message}"
    );
    assert!(took < Duration::from_secs(10), "{took:?}");
    assert_eq!(mark(&h, &id), None);
    // The next look saves it.
    let again = inspect(&h, &id);
    assert_eq!(again["stale"]["reason"], "changed_outside", "{again:#}");
    assert_eq!(mark(&h, &id), Some(StaleReason::ChangedOutside));
    h.finish();
}

#[test]
fn a_script_edited_or_disabled_in_studio_is_stale() {
    // A person types a line into the script in Studio just before its third `script_read`:
    // after the write's check and its one wait, so on inspect's read.
    let h = scripts(&format!("studio_edit_at=3:{SCRIPT_STUDIO}"));
    let id = script_evidence(&h, SCRIPT, "return 'from the agent'\n");
    assert_eq!(h.log.count(SCRIPT_READ), 2, "{:?}", h.log.lines());
    let output = inspect(&h, &id);
    assert!(
        h.log.count(&format!("studio edited {SCRIPT_STUDIO}")) >= 1,
        "{:?}",
        h.log.lines()
    );
    assert_eq!(state(&output), "stale", "{output:#}");
    assert_eq!(
        output["freshness"]["reasons"],
        json!([reason(&studio_copy(SCRIPT_STUDIO), "changed_outside")])
    );
    assert_eq!(mark(&h, &id), Some(StaleReason::ChangedOutside));

    // Disabling the door script through studio.set_properties marks its text's evidence.
    let id = script_evidence(&h, DOOR, "local door = script.Parent\nprint('open')\n");
    assert_eq!(state(&inspect(&h, &id)), "current");
    let door = read(&h, DOOR_STUDIO);
    let disabled = set(
        &h,
        DOOR_STUDIO,
        json!({ "Disabled": true }),
        Some(&revision_of(&door)),
    );
    assert_eq!(disabled.status, Status::Succeeded, "{disabled:#?}");
    let output = inspect(&h, &id);
    assert_eq!(state(&output), "stale", "{output:#}");
    assert_eq!(output["stale"]["reason"], "changed_by_operation");
    assert_eq!(
        output["stale"]["operation"]["name"],
        "studio.set_properties"
    );
    assert_eq!(
        output["freshness"]["reasons"],
        json!([{ "reason": "changed_by_operation" }])
    );
    h.finish();

    // A person disables the door in Studio: its text is the same, but the integration its
    // record passed no longer holds.
    let h = Harness::with(Options {
        world: true,
        sync: true,
        door: true,
        ..Options::default()
    });
    let id = script_evidence(&h, DOOR, "local door = script.Parent\nprint('open')\n");
    assert_eq!(state(&inspect(&h, &id)), "current");
    h.edit_world(|world: &mut Map<String, Value>| {
        world[DOOR_STUDIO][0]["properties"]["Enabled"] = json!(false);
    });
    let output = inspect(&h, &id);
    assert_eq!(state(&output), "stale", "{output:#}");
    assert_eq!(
        output["freshness"]["reasons"],
        json!([reason(&studio_copy(DOOR_STUDIO), "changed_outside")])
    );
    assert_eq!(mark(&h, &id), Some(StaleReason::ChangedOutside));
    h.finish();
}

#[test]
fn after_a_daemon_restart_a_property_is_unconfirmed_and_a_script_is_current() {
    let h = scripts("normal");
    let (property, before) = property_evidence(&h);
    let script = script_evidence(&h, SCRIPT, "return 'kept'\n");
    let first_run = h.daemon_run();
    let folder = h.stop();

    let h = Harness::with(Options {
        sync: true,
        door: true,
        project: Some(folder),
        ..Options::default()
    });
    assert_ne!(h.daemon_run(), first_run);
    let output = inspect(&h, &property);
    assert_eq!(state(&output), "unconfirmed", "{output:#}");
    assert_eq!(
        output["freshness"]["reasons"],
        json!([reason(&instance(&before), "daemon_restarted")])
    );
    assert!(
        h.log.lines().is_empty(),
        "the revision's run settles it: Studio isn't asked"
    );

    let output = inspect(&h, &script);
    assert_eq!(state(&output), "current", "{output:#}");
    assert_eq!(output["freshness"]["reasons"], json!([]));
    assert_eq!(mark(&h, &property), None);
    assert_eq!(mark(&h, &script), None);
    h.finish();
}

#[test]
fn with_studio_gone_it_is_unconfirmed_never_current() {
    // From the second server process on, Studio is turned off: every call answers "No Roblox
    // Studio instances are connected".
    let h = Harness::with(Options {
        scenario: "normal,no_studio_connected_in=2",
        world: true,
        sync: true,
        configure: |config| {
            config.call_timeout = Duration::from_secs(5);
            config.attach_wait = Duration::from_millis(200);
        },
        ..Options::default()
    });
    let (property, before) = property_evidence(&h);
    let script = script_evidence(&h, SCRIPT, "return 'kept'\n");
    let kept = tracked(&h).expect("RoundTrip is tracked");
    h.kill_server();

    let output = inspect(&h, &property);
    assert_eq!(state(&output), "unconfirmed", "{output:#}");
    assert_eq!(
        output["freshness"]["reasons"],
        json!([reason(&instance(&before), "studio_unavailable")])
    );
    assert_eq!(tracked(&h), Some(kept), "inspect dropped nothing");

    let output = inspect(&h, &script);
    assert_eq!(state(&output), "unconfirmed", "{output:#}");
    assert_eq!(
        output["freshness"]["reasons"],
        json!([reason(&studio_copy(SCRIPT_STUDIO), "studio_unavailable")])
    );
    assert_eq!(mark(&h, &property), None);
    assert_eq!(mark(&h, &script), None);
    h.finish();
}

/// A record saved straight into the store, as a write's would be, testing RoundTrip at
/// `revision`. No change touches anything, so nothing is marked.
fn saved_by_hand(h: &Harness, before: &OperationResult, revision: &Revision) -> EvidenceId {
    let tested = Tested {
        resource: instance(before),
        revision: Some(revision.clone()),
        studio_id: Some(STUDIO.to_string()),
        path: Some(ROUND_TRIP.to_string()),
    };
    let change = Change {
        resource: instance(before),
        kind: ChangeKind::Modified,
        state: ChangeState::Verified,
        evidence_ids: Vec::new(),
    };
    save_by_hand(h, Some(change), vec![tested])
}

/// A record of `change`, testing `tested` with one passing check, saved straight into the store.
fn save_by_hand(h: &Harness, change: Option<Change>, tested: Vec<Tested>) -> EvidenceId {
    let id = EvidenceId::parse(format!("ev-{}", uuid::Uuid::new_v4().simple())).unwrap();
    let record = EvidenceRecord {
        format_version: EVIDENCE_FORMAT_VERSION,
        id: id.clone(),
        recorded_at: "2026-12-20T09:00:00.000Z".to_string(),
        kind: EvidenceKind::Readback,
        result: EvidenceResult::Pass,
        operation: serde_json::from_value(json!({ "name": "studio.set_properties", "version": 2 }))
            .unwrap(),
        change,
        tested,
        checks: vec![EvidenceCheck {
            name: "Transparency".to_string(),
            result: EvidenceResult::Pass,
            expected: Some(json!(0.0)),
            measured: Some(json!(0.0)),
            note: None,
        }],
        environment: EvidenceEnvironment {
            daemon_run: h.daemon_run(),
            betterstudio_version: "0.0.0".to_string(),
            os: std::env::consts::OS.to_string(),
        },
    };
    store(h)
        .record(&Batch {
            operation: record.operation.clone(),
            at: record.recorded_at.clone(),
            touched: Vec::new(),
            records: vec![record],
            finished: None,
        })
        .unwrap();
    id
}

#[test]
fn inspect_leaves_the_baseline_and_an_in_doubt_write_alone() {
    // A person's edit that inspect finds: the adapter's baseline is still the old one, so the
    // next studio.read still reports the change.
    let h = world("normal");
    let (id, _) = property_evidence(&h);
    let kept = tracked(&h).expect("RoundTrip is tracked");
    person_sets_transparency(&h, 0.875);
    assert_eq!(state(&inspect(&h, &id)), "stale");
    assert_eq!(
        tracked(&h),
        Some(kept),
        "inspect changed nothing the adapter keeps"
    );
    let after = read(&h, ROUND_TRIP);
    let output = after.output.unwrap();
    assert_eq!(output["changed_since_last_read"], true, "{output:#}");
    assert_eq!(
        output["changed_properties"],
        json!([{ "property": "Transparency", "before": 0.5, "after": 0.875 }])
    );
    h.finish();

    // A write cut off before Studio applied it: RoundTrip is in doubt until a read settles it.
    let h = world("write_dies_before_apply,restart_same_id");
    let before = read(&h, ROUND_TRIP);
    let at = revision_of(&before);
    let cut_off = set(&h, ROUND_TRIP, json!({ "Transparency": 0.5 }), Some(&at));
    assert_eq!(
        cut_off.changes[0].state,
        ChangeState::Unknown,
        "{cut_off:#?}"
    );
    let kept = tracked(&h).expect("RoundTrip is tracked");
    assert!(kept.3, "in doubt");
    let id = saved_by_hand(&h, &before, &at);
    let looked = h.log.count(INSPECT);
    let output = inspect(&h, &id);
    assert_eq!(state(&output), "unconfirmed", "{output:#}");
    assert_eq!(
        output["freshness"]["reasons"],
        json!([reason(&instance(&before), "in_doubt")])
    );
    assert_eq!(
        h.log.count(INSPECT),
        looked,
        "an instance in doubt isn't read"
    );
    assert_eq!(tracked(&h), Some(kept), "still in doubt, nothing moved");
    // The next read, once a cut-off write can't land any more, still settles it.
    std::thread::sleep(Duration::from_millis(400));
    let settled = read(&h, ROUND_TRIP);
    let output = settled.output.unwrap();
    assert_eq!(
        output["settled"]["properties"][0]["outcome"], "not_landed",
        "{output:#}"
    );
    h.finish();
}

#[test]
fn inspect_never_runs_luau() {
    let h = scripts("normal");
    let (property, _) = property_evidence(&h);
    let script = script_evidence(&h, SCRIPT, "return 'kept'\n");
    let luau = h.log.count(LUAU);
    assert_eq!(
        luau,
        1,
        "the property write's template: {:?}",
        h.log.lines()
    );
    for id in [&property, &script] {
        assert_eq!(state(&inspect(&h, id)), "current");
    }
    assert_eq!(h.log.count(LUAU), luau, "{:?}", h.log.lines());
    h.finish();
}

fn list(h: &Harness, input: Value) -> OperationResult {
    h.run("evidence.list", input).0
}

#[test]
fn list_never_says_current() {
    let h = scripts("normal");
    let (first, _) = property_evidence(&h);
    let script = script_evidence(&h, SCRIPT, "return 'kept'\n");
    let second = set(&h, ROUND_TRIP, json!({ "Transparency": 0.25 }), None);
    let second = only_id(&second);
    assert_eq!(mark(&h, &first), Some(StaleReason::ChangedByOperation));

    let result = list(&h, json!({}));
    assert_eq!(result.status, Status::Succeeded, "{result:#?}");
    assert!(result.changes.is_empty() && result.evidence_ids.is_empty());
    let output = result.output.unwrap();
    assert_eq!(output["total"], 3);
    let ids: Vec<&str> = output["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["record"]["id"].as_str().unwrap())
        .collect();
    assert_eq!(
        ids,
        [second.as_str(), script.as_str(), first.as_str()],
        "newest first"
    );
    let entries = output["entries"].as_array().unwrap();
    assert!(entries[0].get("stale").is_none());
    assert_eq!(entries[2]["stale"]["reason"], "changed_by_operation");
    assert_eq!(
        entries[1]["record"],
        serde_json::to_value(stored(&h, &script).record).unwrap()
    );
    let text = output.to_string();
    assert!(!text.contains("current"), "{text}");

    // Filters: a file, a result word, a limit.
    let by_file = list(&h, json!({ "file": SCRIPT })).output.unwrap();
    assert_eq!(by_file["total"], 1);
    assert_eq!(by_file["entries"][0]["record"]["id"], script.as_str());
    // The same file by its absolute path, which the records don't hold.
    let absolute = h.folder().join(SCRIPT);
    let by_absolute = list(&h, json!({ "file": absolute.to_str().unwrap() }));
    assert_eq!(by_absolute.output.as_ref(), Some(&by_file));
    let failed = list(&h, json!({ "result": "fail" })).output.unwrap();
    assert_eq!(failed, json!({ "entries": [], "total": 0 }));
    let one = list(&h, json!({ "limit": 1 })).output.unwrap();
    assert_eq!(one["total"], 3);
    assert_eq!(one["entries"].as_array().unwrap().len(), 1);
    assert_eq!(one["entries"][0]["record"]["id"], second.as_str());
    for limit in [0, 201] {
        let refused = list(&h, json!({ "limit": limit }));
        assert_eq!(refused.status, Status::Failed, "{refused:#?}");
        assert_eq!(refused.errors[0].code, ErrorCode::InvalidRequest);
    }
    h.finish();
}

#[test]
fn an_unknown_id_is_invalid_request() {
    let h = Harness::new("normal", &[]);
    let unknown = |h: &Harness, id: &str| {
        let (result, _) = h.run("evidence.inspect", json!({ "id": id }));
        assert_eq!(result.status, Status::Failed, "{result:#?}");
        let error = &result.errors[0];
        assert_eq!(error.code, ErrorCode::InvalidRequest, "{result:#?}");
        error.details.clone()
    };
    let id = "ev-0123456789abcdef0123456789abcdef";
    // No evidence.db yet; reading doesn't make one.
    let details = unknown(&h, id).unwrap();
    assert_eq!(details["reason"], "unknown_evidence");
    assert!(!h.folder().join(".betterstudio/evidence.db").exists());
    let listed = list(&h, json!({})).output.unwrap();
    assert_eq!(listed, json!({ "entries": [], "total": 0 }));
    assert!(!h.folder().join(".betterstudio/evidence.db").exists());
    // With a record saved, another ID is still unknown, and a malformed one is refused too.
    property_evidence(&h);
    assert_eq!(unknown(&h, id).unwrap()["reason"], "unknown_evidence");
    unknown(&h, "not an id");
    h.finish();
}

#[test]
fn an_unusable_store_is_internal_evidence_store() {
    let h = Harness::new("normal", &[]);
    let file = h.folder().join(".betterstudio/evidence.db");
    std::fs::write(&file, "not a database, and longer than the header's hundred bytes ........................................................").unwrap();
    let before = std::fs::read(&file).unwrap();
    let folder = h.folder().to_string_lossy().into_owned();
    for (name, input) in [
        ("evidence.list", json!({})),
        (
            "evidence.inspect",
            json!({ "id": "ev-0123456789abcdef0123456789abcdef" }),
        ),
    ] {
        let (result, _) = h.run(name, input);
        assert_eq!(result.status, Status::Failed, "{result:#?}");
        let error = &result.errors[0];
        assert_eq!(error.code, ErrorCode::Internal, "{result:#?}");
        assert_eq!(error.details.as_ref().unwrap()["reason"], "evidence_store");
        assert!(
            error.message.contains(".betterstudio/evidence.db"),
            "{}",
            error.message
        );
        assert!(!error.message.contains(&folder), "{}", error.message);
    }
    assert_eq!(std::fs::read(&file).unwrap(), before, "left as it was");
    h.finish();
}

/// A record in the project's store by hand, as one that came with the project folder or from a
/// later version: a good record's JSON with `edit` applied, saved under its own ID.
fn plant(h: &Harness, edit: impl FnOnce(&mut Value)) -> EvidenceId {
    let id = EvidenceId::parse(format!("ev-{}", uuid::Uuid::new_v4().simple())).unwrap();
    let mut record = json!({
        "format_version": 1,
        "id": id,
        "recorded_at": "2026-12-20T09:00:00.000Z",
        "kind": "readback",
        "result": "pass",
        "operation": { "name": "sync.write_script", "version": 2 },
        "tested": [{ "resource": { "kind": "file", "id": SCRIPT }, "path": SCRIPT }],
        "checks": [{ "name": "studio_text", "result": "pass" }],
        "environment": { "daemon_run": "elsewhere", "betterstudio_version": "9.0.0", "os": "windows" }
    });
    edit(&mut record);
    let raw = rusqlite::Connection::open(h.folder().join(".betterstudio/evidence.db")).unwrap();
    raw.execute(
        "INSERT INTO evidence (id, result, record) VALUES (?1, 'pass', ?2)",
        [id.as_str(), &record.to_string()],
    )
    .unwrap();
    id
}

#[test]
fn a_record_this_version_cant_read_hides_no_other_and_is_never_shown() {
    let h = Harness::new("normal", &[]);
    let (good, _) = property_evidence(&h);
    // A later version's record with one more field: read, the field ignored (0005 rule 7).
    let later = plant(&h, |record| record["seen_by"] = json!("a later version"));
    let (listed, _) = h.run("evidence.list", json!({}));
    assert_eq!(listed.status, Status::Succeeded, "{listed:#?}");
    assert!(listed.warnings.is_empty(), "{listed:#?}");
    let (status, _) = h.run("sync.status", json!({}));
    assert_eq!(status.output.unwrap()["unknown_outcomes"]["count"], 0);

    // One that tested nothing and says it passed though its check failed, one in another
    // format, and one under another ID.
    let bad = [
        plant(&h, |record| {
            record["tested"] = json!([]);
            record["checks"][0]["result"] = json!("fail");
        }),
        plant(&h, |record| record["format_version"] = json!(7)),
        plant(&h, |record| record["id"] = json!(good)),
    ];
    let about_them = |result: &OperationResult| {
        let messages: Vec<&str> = result
            .warnings
            .iter()
            .map(|w| w.message.as_str())
            .filter(|m| m.contains(".betterstudio/evidence.db"))
            .collect();
        let [message] = messages[..] else {
            panic!("one warning about the store: {messages:?}");
        };
        assert!(message.starts_with("3 evidence record(s)"), "{message}");
        message.to_string()
    };
    let (listed, _) = h.run("evidence.list", json!({}));
    assert_eq!(listed.status, Status::Succeeded, "{listed:#?}");
    about_them(&listed);
    let output = listed.output.unwrap();
    assert_eq!(output["total"], 2, "{output:#}");
    let ids: Vec<&Value> = output["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| &entry["record"]["id"])
        .collect();
    assert_eq!(ids, [&json!(later), &json!(good)]);

    for id in &bad {
        let (result, _) = h.run("evidence.inspect", json!({ "id": id }));
        assert_eq!(result.status, Status::Failed, "{result:#?}");
        let error = &result.errors[0];
        assert_eq!(error.code, ErrorCode::Internal, "{result:#?}");
        assert_eq!(error.details.as_ref().unwrap()["reason"], "evidence_store");
        assert!(!error.retriable);
        assert!(
            error.message.contains(".betterstudio/evidence.db")
                && !error.message.contains("store can't be used"),
            "{}",
            error.message
        );
    }
    assert_eq!(state(&inspect(&h, &good)), "current");

    // Any of them may be an unknown change, so the count would be incomplete.
    let (status, _) = h.run("sync.status", json!({}));
    assert_eq!(status.status, Status::Succeeded, "{status:#?}");
    let message = about_them(&status);
    assert!(
        message.ends_with("So unknown_outcomes is left out."),
        "{message}"
    );
    let output = status.output.unwrap();
    assert!(output.get("unknown_outcomes").is_none(), "{output:#}");
    h.finish();
}

/// A tested file: `path`, relative to the project folder, at `revision`.
fn tested_file(path: &str, revision: Revision) -> Tested {
    Tested {
        resource: file(path),
        revision: Some(revision),
        studio_id: None,
        path: Some(path.to_string()),
    }
}

/// The revision of the file at `path` now.
fn file_revision_of(h: &Harness, path: &str) -> Revision {
    betterstudio_adapter_filesystem::file_revision(&std::fs::read(h.folder().join(path)).unwrap())
}

/// The reasons `inspect` gave.
fn reasons(output: &Value) -> &Value {
    &output["freshness"]["reasons"]
}

#[test]
fn a_file_in_a_nested_extra_root_is_never_read_as_a_project_folder_file() {
    // An extra root inside the project folder, holding a file named like one in the folder.
    let project = tempfile::tempdir().unwrap();
    std::fs::create_dir(project.path().join("vendor")).unwrap();
    let options = betterstudio_core::project::InitOptions {
        roots: vec!["vendor".to_string()],
        max_access: betterstudio_protocol::AccessLevel::ReadWrite,
    };
    betterstudio_core::project::Project::init(project.path(), options).unwrap();
    std::fs::write(project.path().join("x.luau"), "return 'project folder'\n").unwrap();
    std::fs::write(
        project.path().join("vendor/x.luau"),
        "return 'extra root'\n",
    )
    .unwrap();
    let h = Harness::with(Options {
        project: Some(project),
        ..Options::default()
    });
    // Records name files from the project folder, and one there is read.
    let revision = file_revision_of(&h, "x.luau");
    let ours = save_by_hand(&h, None, vec![tested_file("x.luau", revision)]);
    assert_eq!(state(&inspect(&h, &ours)), "current");
    // One that resolves into the extra root isn't, even at that file's own revision.
    let revision = file_revision_of(&h, "vendor/x.luau");
    let nested = save_by_hand(&h, None, vec![tested_file("vendor/x.luau", revision)]);
    let output = inspect(&h, &nested);
    assert_eq!(state(&output), "unconfirmed", "{output:#}");
    assert_eq!(
        reasons(&output),
        &json!([reason(&file("vendor/x.luau"), "out_of_scope")])
    );
    h.finish();
}

#[test]
fn a_file_outside_the_scope_or_unreadable_is_unconfirmed() {
    let h = scripts("normal");
    let id = script_evidence(&h, SCRIPT, "return 'kept'\n");
    // A request scope that leaves the script file out: it isn't read. Studio's copy still is.
    let (result, _) = h.run_with(
        "evidence.inspect",
        json!({ "input": { "id": id }, "scope": [{ "kind": "file", "id": "elsewhere" }] }),
    );
    assert_eq!(result.status, Status::Succeeded, "{result:#?}");
    let output = result.output.unwrap();
    assert_eq!(state(&output), "unconfirmed", "{output:#}");
    assert_eq!(
        reasons(&output),
        &json!([reason(&file(SCRIPT), "out_of_scope")])
    );
    // A folder where the file was: it can't be read as a file.
    std::fs::remove_file(h.folder().join(SCRIPT)).unwrap();
    std::fs::create_dir(h.folder().join(SCRIPT)).unwrap();
    let output = inspect(&h, &id);
    assert_eq!(state(&output), "unconfirmed", "{output:#}");
    assert_eq!(
        reasons(&output),
        &json!([reason(&file(SCRIPT), "file_unreadable")])
    );
    assert_eq!(mark(&h, &id), None);
    h.finish();
}

#[test]
fn an_instance_studio_dropped_is_not_tracked_and_one_deleted_is_gone() {
    // From the second server process on, Studio is turned off; a read then drops the lost
    // Studio's baselines.
    let h = Harness::with(Options {
        scenario: "normal,no_studio_connected_in=2",
        world: true,
        configure: |config| {
            config.call_timeout = Duration::from_secs(5);
            config.attach_wait = Duration::from_millis(200);
        },
        ..Options::default()
    });
    let (id, before) = property_evidence(&h);
    h.kill_server();
    let (lost, _) = h.run(
        "studio.read",
        json!({ "studio_id": STUDIO, "path": ROUND_TRIP }),
    );
    assert_eq!(lost.status, Status::Failed, "{lost:#?}");
    assert_eq!(tracked(&h), None, "the read dropped RoundTrip's baseline");
    let output = inspect(&h, &id);
    assert_eq!(state(&output), "unconfirmed", "{output:#}");
    assert_eq!(
        reasons(&output),
        &json!([reason(&instance(&before), "not_tracked")])
    );
    h.finish();

    // A person deletes RoundTrip in Studio.
    let h = world("normal");
    let (id, before) = property_evidence(&h);
    h.edit_world(|world: &mut Map<String, Value>| {
        world.remove(ROUND_TRIP);
    });
    let output = inspect(&h, &id);
    assert_eq!(state(&output), "stale", "{output:#}");
    assert_eq!(
        reasons(&output),
        &json!([reason(&instance(&before), "gone")])
    );
    assert_eq!(mark(&h, &id), Some(StaleReason::Gone));
    h.finish();
}

#[test]
fn an_unknown_change_has_no_revision_to_look_at() {
    let h = world("write_dies_before_apply,restart_same_id");
    let before = read(&h, ROUND_TRIP);
    let result = set(
        &h,
        ROUND_TRIP,
        json!({ "Transparency": 0.5 }),
        Some(&revision_of(&before)),
    );
    assert_eq!(result.changes[0].state, ChangeState::Unknown, "{result:#?}");
    let id = only_id(&result);
    let looked = h.log.count(INSPECT);
    let output = inspect(&h, &id);
    assert_eq!(state(&output), "unconfirmed", "{output:#}");
    assert_eq!(
        reasons(&output),
        &json!([reason(&instance(&before), "no_revision")])
    );
    assert_eq!(h.log.count(INSPECT), looked, "nothing to look at");
    h.finish();
}

#[test]
fn a_non_script_at_a_scripts_path_is_gone_and_two_scripts_there_are_ambiguous() {
    let h = Harness::with(Options {
        world: true,
        sync: true,
        door: true,
        ..Options::default()
    });
    let logic = script_evidence(&h, SCRIPT, "return 'kept'\n");
    let door = script_evidence(&h, DOOR, "local door = script.Parent\nprint('open')\n");
    // A person replaces the module script with a Part, and duplicates the door script.
    h.edit_world(|world: &mut Map<String, Value>| {
        world[SCRIPT_STUDIO][0]["class"] = json!("Part");
        let mut twin = world[DOOR_STUDIO][0].clone();
        twin["unique_id"] = json!("54312ab6-a00e-6fc0-0b30-90f900000fff");
        world[DOOR_STUDIO].as_array_mut().unwrap().push(twin);
    });
    let output = inspect(&h, &logic);
    assert_eq!(state(&output), "stale", "{output:#}");
    assert_eq!(
        reasons(&output),
        &json!([reason(&studio_copy(SCRIPT_STUDIO), "gone")])
    );
    assert_eq!(mark(&h, &logic), Some(StaleReason::Gone));
    let output = inspect(&h, &door);
    assert_eq!(state(&output), "unconfirmed", "{output:#}");
    assert_eq!(
        reasons(&output),
        &json!([reason(&studio_copy(DOOR_STUDIO), "studio_ambiguous")])
    );
    assert_eq!(mark(&h, &door), None);
    h.finish();
}

#[test]
fn a_script_whose_enabled_state_cant_be_read_is_unconfirmed() {
    let h = Harness::with(Options {
        world: true,
        sync: true,
        door: true,
        ..Options::default()
    });
    let door = script_evidence(&h, DOOR, "local door = script.Parent\nprint('open')\n");
    // Its integration passed; now Studio reports neither Enabled nor Disabled.
    h.edit_world(|world: &mut Map<String, Value>| {
        let properties = world[DOOR_STUDIO][0]["properties"].as_object_mut().unwrap();
        properties.remove("Enabled");
        properties.remove("Disabled");
    });
    let output = inspect(&h, &door);
    assert_eq!(state(&output), "unconfirmed", "{output:#}");
    assert_eq!(
        reasons(&output),
        &json!([reason(&studio_copy(DOOR_STUDIO), "studio_unavailable")])
    );
    assert_eq!(mark(&h, &door), None);
    h.finish();
}
