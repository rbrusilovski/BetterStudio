//! In doubt and the lost list (roadmap 1.7 plan, Phase 4.2; decision 0010 rules 9–11): a write
//! whose outcome became unknown keeps the instance's baseline and revision, refuses every write
//! (dry runs too) until a read settles it, and that read says what happened. A Studio that goes
//! away moves its in-doubt records to the lost list. Every result is checked with
//! `OperationResult::validate()`, and every test checks the write was sent once and that every
//! fake it started has exited.
//!
//! Run them with `cargo test --workspace --locked in_doubt`.

use std::collections::BTreeMap;
use std::time::Duration;

use betterstudio_adapter_studio::luau::PropertyValue;
use betterstudio_adapter_studio::read::SettleOutcome;
use betterstudio_adapter_studio::revisions::{InstanceKey, LostReason};
use betterstudio_adapter_studio::test_support::{connection, kill_server, linger};
use betterstudio_adapter_studio::{
    ReadOutput, ReadRequest, SetPropertiesRequest, StudioAdapter, WriteOutcome,
};
use betterstudio_protocol::{ChangeState, ErrorCode, OperationResult, Revision, Status, Warning};
use serde_json::{Value, json};

use crate::support::{LogDir, STUDIO, cut_off_config, world_config};

const ROUND_TRIP: &str = "Workspace.FixtureLab.RoundTrip";
const ROUND_TRIP_ID: &str = "54312ab6-a00e-6fc0-0b30-90f9000008e3";
const LUAU_WRITE: &str = "luau set_properties";

/// An adapter on the fake in `scenario` with [`cut_off_config`], and short 1.7 waits:
/// `settle_after` before a read may report `not_landed`, 100 ms to a second readback.
fn adapter(scenario: &str, log: &LogDir, settle_after: Duration) -> StudioAdapter {
    let mut config = cut_off_config(scenario, log);
    config.settle_after = settle_after;
    config.second_readback_after = Duration::from_millis(100);
    config.recovery_budget = Duration::from_secs(10);
    StudioAdapter::new(config)
}

fn transparency(t: f64) -> SetPropertiesRequest {
    SetPropertiesRequest {
        studio_id: STUDIO.into(),
        path: ROUND_TRIP.into(),
        properties: BTreeMap::from([("Transparency".to_string(), PropertyValue::Number(t))]),
        conflict_scope: None,
    }
}

fn read_request(studio_id: &str) -> ReadRequest {
    ReadRequest {
        since_revision: None,
        studio_id: studio_id.into(),
        path: ROUND_TRIP.into(),
        properties: None,
    }
}

async fn read(a: &StudioAdapter) -> (ReadOutput, Vec<Warning>) {
    a.read_reporting(&read_request(STUDIO))
        .await
        .expect("the read works")
}

/// A read once Studio is back: the first try may find it still gone.
async fn read_when_back(a: &StudioAdapter) -> (ReadOutput, Vec<Warning>) {
    let mut last = None;
    for _ in 0..3 {
        match a.read_reporting(&read_request(STUDIO)).await {
            Ok(done) => return done,
            Err(e) => last = Some(e),
        }
    }
    panic!("Studio never came back: {last:?}");
}

/// The outcome as a result envelope, checked by `validate()`.
fn checked(outcome: WriteOutcome, dry_run: bool) -> OperationResult {
    let result = outcome.into_result(dry_run);
    if let Err(violations) = result.validate() {
        panic!("invalid result {violations:?}: {result:#?}");
    }
    result
}

fn states(result: &OperationResult) -> Vec<ChangeState> {
    result.changes.iter().map(|c| c.state).collect()
}

fn key() -> InstanceKey {
    InstanceKey::UniqueId(ROUND_TRIP_ID.into())
}

fn in_doubt(a: &StudioAdapter) -> bool {
    a.revisions()
        .current(STUDIO, &key())
        .is_some_and(|t| t.in_doubt.is_some())
}

/// Sends the cut-off write of Transparency 0.5 and checks what every unknown outcome shares:
/// `failed`, the change `unknown`, the error not retriable, no `revision_after`, the instance in
/// doubt with its revision kept.
async fn cut_off_write(a: &StudioAdapter, before: &Revision) -> OperationResult {
    let r = cut_off_write_to_a_gone_studio(a, before).await;
    assert!(in_doubt(a), "the instance is in doubt (0010 rule 9)");
    assert_eq!(
        a.revisions().current(STUDIO, &key()).unwrap().revision,
        *before,
        "the last known revision is kept"
    );
    r
}

/// [`cut_off_write`] where the write's own recovery readback (Phase 4.3) may already find the
/// Studio gone, so the record may already be on the lost list.
async fn cut_off_write_to_a_gone_studio(a: &StudioAdapter, before: &Revision) -> OperationResult {
    let r = checked(
        a.set_properties(&transparency(0.5), None, false).await,
        false,
    );
    assert_eq!(r.status, Status::Failed, "{r:#?}");
    assert_eq!(states(&r), [ChangeState::Unknown]);
    assert!(
        !r.errors[0].retriable,
        "never simply sent again (0010 rule 13)"
    );
    assert_eq!(r.revision_before.as_ref(), Some(before));
    assert_eq!(r.revision_after, None, "R12");
    r
}

/// The refusal of a write to an instance in doubt (0010 rules 4 (a) and 9).
fn assert_refused_in_doubt(r: &OperationResult, kept: &Revision) {
    assert_eq!(r.status, Status::Failed);
    assert_eq!(states(r), [ChangeState::Planned]);
    assert_eq!(r.errors.len(), 1, "{:#?}", r.errors);
    let e = &r.errors[0];
    assert_eq!(e.code, ErrorCode::StaleRevision);
    let report = e.details.as_ref().unwrap();
    assert_eq!(report["reason"], "in_doubt");
    assert_eq!(report["current_revision"], json!(kept));
    assert_eq!(report["properties"][0]["property"], "Transparency");
    assert_eq!(report["properties"][0]["sent"], json!(0.5));
    assert!(report["properties"][0]["baseline"].is_number(), "{report}");
    assert_eq!(report["next"]["operation"], "studio.read");
    assert_eq!(report["next"]["input"]["path"], ROUND_TRIP);
}

async fn assert_mark_and_refusal(scenario: &str, code: ErrorCode) {
    let log = LogDir::new();
    let a = adapter(scenario, &log, Duration::from_secs(30));
    let (first, _) = read(&a).await;
    let r = cut_off_write(&a, &first.revision).await;
    assert_eq!(r.errors[0].code, code);
    let sent_before = log.count(LUAU_WRITE);
    let again = checked(
        a.set_properties(&transparency(0.25), Some(&first.revision), false)
            .await,
        false,
    );
    assert_refused_in_doubt(&again, &first.revision);
    let dry = checked(
        a.set_properties(&transparency(0.25), None, true).await,
        true,
    );
    assert_refused_in_doubt(&dry, &first.revision);
    assert_eq!(
        log.count(LUAU_WRITE),
        sent_before,
        "the refusals sent nothing"
    );
    assert_eq!(log.count(LUAU_WRITE), 1, "never sent twice");
    a.shutdown().await;
    log.assert_all_gone();
}

#[tokio::test]
async fn in_doubt_after_a_write_that_hangs() {
    assert_mark_and_refusal("write_hang", ErrorCode::Timeout).await;
}

#[tokio::test]
async fn in_doubt_after_a_write_whose_server_dies() {
    assert_mark_and_refusal("write_dies", ErrorCode::NotConnected).await;
}

#[tokio::test]
async fn in_doubt_after_a_write_whose_answer_is_garbage() {
    assert_mark_and_refusal("write_garbage", ErrorCode::Internal).await;
}

/// One settled property, checked against what the write sent and the baseline.
fn settled_one(output: &ReadOutput, outcome: &str, live: Value) {
    let settled = serde_json::to_value(output.settled.as_ref().expect("settled")).unwrap();
    assert_eq!(settled["operation"], "studio.set_properties");
    assert!(settled["since"].as_str().unwrap().ends_with('Z'));
    assert!(settled["error"]["code"].is_string());
    let p = &settled["properties"][0];
    assert_eq!(p["property"], "Transparency");
    assert_eq!(p["sent"], json!(0.5));
    assert!(p["baseline"].is_number());
    assert_eq!(p["live"], live);
    assert_eq!(p["outcome"], outcome, "{settled}");
}

#[tokio::test]
async fn in_doubt_read_settles_landed() {
    // R4's shape: the write applied, but Studio was gone when the write (or its recovery) looked
    // again. A read once it is back finds the sent value.
    let log = LogDir::new();
    let a = adapter(
        "write_applies_then_hangs,down_in=2",
        &log,
        Duration::from_secs(30),
    );
    let (first, _) = read(&a).await;
    cut_off_write(&a, &first.revision).await;
    let (back, warnings) = read_when_back(&a).await;
    settled_one(&back, "landed", json!(0.5));
    assert!(warnings.is_empty(), "{warnings:?}");
    assert!(!in_doubt(&a), "the read cleared the mark");
    assert!(back.changed_since_last_read);
    assert_ne!(
        back.revision, first.revision,
        "a new revision for the new values"
    );
    // The read's revision is a baseline a write can build on.
    let next = checked(
        a.set_properties(&transparency(0.25), Some(&back.revision), false)
            .await,
        false,
    );
    assert_eq!(next.status, Status::Succeeded, "{next:#?}");
    assert_eq!(
        log.count(LUAU_WRITE),
        2,
        "the cut-off write once, the next once"
    );
    a.shutdown().await;
    log.assert_all_gone();
}

#[tokio::test]
async fn in_doubt_read_settles_nothing_while_the_old_server_is_slow_to_exit() {
    // Decision 0014 rule 2: until the server the write was sent to has really gone, the write may
    // still be on its way to Studio, however long that takes. Here it runs for 9 s more, longer
    // than anyone waits for it, and `settle_after` is over long before.
    let log = LogDir::new();
    let a = adapter("write_hang", &log, Duration::from_millis(100));
    let (first, _) = read(&a).await;
    linger(connection(&a), Duration::from_secs(9));
    let cut = tokio::time::Instant::now();
    cut_off_write(&a, &first.revision).await;
    // Its own 5 s of waiting for an answer, then more than the 5 s anyone waits for the exit.
    tokio::time::sleep_until(cut + Duration::from_millis(11_500)).await;
    let (back, warnings) = read(&a).await;
    assert!(log.runs(log.pids()[0]), "the first server still runs");
    assert!(back.settled.is_none(), "{back:?}");
    assert!(warnings[0].message.contains("in doubt"), "{warnings:?}");
    assert!(in_doubt(&a));
    while !a.servers_slow_to_exit().is_empty() {
        assert!(cut.elapsed() < Duration::from_secs(40), "it never went");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    tokio::time::sleep(Duration::from_millis(200)).await;
    let (back, _) = read(&a).await;
    let baseline = first.properties["Transparency"].clone();
    settled_one(&back, "not_landed", baseline);
    assert_eq!(log.count(LUAU_WRITE), 1, "sent once");
    a.shutdown().await;
    log.assert_all_gone();
}

#[tokio::test]
async fn in_doubt_read_settles_not_landed() {
    // R3's shape: the write died before Studio applied it; a read at least `settle_after` after
    // the cut-off finds the baseline and says so.
    let log = LogDir::new();
    let a = adapter("write_dies_before_apply", &log, Duration::from_millis(300));
    let (first, _) = read(&a).await;
    cut_off_write(&a, &first.revision).await;
    tokio::time::sleep(Duration::from_millis(400)).await;
    let (back, warnings) = read(&a).await;
    let baseline = first.properties["Transparency"].clone();
    settled_one(&back, "not_landed", baseline);
    assert!(warnings.is_empty(), "{warnings:?}");
    assert!(!in_doubt(&a));
    assert!(!back.changed_since_last_read);
    assert_eq!(
        back.revision, first.revision,
        "the same values keep the revision"
    );
    let next = checked(
        a.set_properties(&transparency(0.5), Some(&back.revision), false)
            .await,
        false,
    );
    assert_eq!(next.status, Status::Succeeded, "{next:#?}");
    assert_eq!(log.count(LUAU_WRITE), 2);
    a.shutdown().await;
    log.assert_all_gone();
}

#[tokio::test]
async fn in_doubt_read_too_early_settles_nothing() {
    // Decision 0010 rule 10 (D4): a sent value still at its baseline sooner than 5 s after the
    // cut-off may yet land, so the read settles nothing and warns.
    let log = LogDir::new();
    let a = adapter("write_dies_before_apply", &log, Duration::from_secs(30));
    let (first, _) = read(&a).await;
    cut_off_write(&a, &first.revision).await;
    let (back, warnings) = read(&a).await;
    assert!(back.settled.is_none());
    assert_eq!(back.revision, first.revision, "the kept revision stands");
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].message.contains("stays in doubt"));
    assert!(in_doubt(&a), "still in doubt");
    let again = checked(
        a.set_properties(&transparency(0.5), Some(&back.revision), false)
            .await,
        false,
    );
    assert_refused_in_doubt(&again, &first.revision);
    assert_eq!(log.count(LUAU_WRITE), 1);
    a.shutdown().await;
    log.assert_all_gone();
}

#[tokio::test]
async fn in_doubt_read_settles_changed_by_someone_else() {
    // R5's shape: a person's value lands between the cut-off and the next process's first read.
    let log = LogDir::new();
    let a = adapter(
        "write_dies_before_apply,edit_during_recovery",
        &log,
        Duration::from_secs(30),
    );
    let (first, _) = read(&a).await;
    cut_off_write(&a, &first.revision).await;
    let (back, _) = read(&a).await;
    settled_one(&back, "changed_by_someone_else", json!(0.875));
    assert!(!in_doubt(&a));
    assert!(back.changed_since_last_read);
    assert_eq!(log.count(LUAU_WRITE), 1);
    a.shutdown().await;
    log.assert_all_gone();
}

#[tokio::test]
async fn in_doubt_records_move_to_the_lost_list_after_restart_new_id() {
    // R6's shape: the place was reopened, so the Studio is new (D3); the old studio_id answers
    // "not connected", and its in-doubt write is lost, never settled by the new Studio.
    let log = LogDir::new();
    let a = adapter(
        "write_dies_before_apply,restart_new_id",
        &log,
        Duration::from_millis(1),
    );
    let (first, _) = read(&a).await;
    cut_off_write_to_a_gone_studio(&a, &first.revision).await;
    let gone = a.read_reporting(&read_request(STUDIO)).await;
    assert_eq!(gone.unwrap_err().code, ErrorCode::NotConnected);
    {
        let revisions = a.revisions();
        let lost: Vec<_> = revisions.lost().collect();
        assert_eq!(lost.len(), 1, "{lost:?}");
        assert_eq!(lost[0].studio_id, STUDIO);
        assert_eq!(lost[0].path, ROUND_TRIP);
        assert_eq!(lost[0].unique_id, ROUND_TRIP_ID);
        assert_eq!(lost[0].reason, LostReason::StudioGone);
        assert_eq!(lost[0].record.properties[0].property, "Transparency");
        assert!(
            revisions.current(STUDIO, &key()).is_none(),
            "baselines dropped"
        );
    }
    // The reopened place has the same uniqueId, but it is another Studio: a first read, nothing
    // settled, the lost entry stays.
    let (fresh, _) = a
        .read_reporting(&read_request("<studio-id-2>"))
        .await
        .expect("the new Studio reads");
    assert!(fresh.settled.is_none());
    assert_eq!(a.revisions().lost().count(), 1);
    assert_eq!(log.count(LUAU_WRITE), 1);
    a.shutdown().await;
    log.assert_all_gone();
}

#[tokio::test]
async fn in_doubt_no_studio_connected_loses_the_record_and_the_same_studio_settles_it() {
    // Decision 0010 rule 11 (D2): with Studio's MCP server turned off, every call answers "No
    // Roblox Studio instances are connected": not_connected, retriable, the record lost. Turned
    // on again, the same studio_id and uniqueId come back, and a read settles the lost entry.
    let log = LogDir::new();
    let a = adapter(
        "write_dies_before_apply,no_studio_connected_in=2",
        &log,
        Duration::from_millis(1),
    );
    let (first, _) = read(&a).await;
    cut_off_write_to_a_gone_studio(&a, &first.revision).await;
    // The write's recovery may already have seen the server off (Phase 4.3); a read surely does.
    let off = a.read_reporting(&read_request(STUDIO)).await.unwrap_err();
    assert_eq!(off.code, ErrorCode::NotConnected);
    assert!(off.retriable);
    assert_eq!(
        off.details.as_ref().unwrap()["reply"],
        "no_studio_connected"
    );
    {
        let revisions = a.revisions();
        let lost: Vec<_> = revisions.lost().collect();
        assert_eq!(lost.len(), 1, "{lost:?}");
        assert_eq!(lost[0].reason, LostReason::StudioGone);
    }
    // The server is turned on again: a new process, the same Studio.
    assert!(kill_server(&a).await.is_some());
    let (back, _) = read_when_back(&a).await;
    let baseline = first.properties["Transparency"].clone();
    settled_one(&back, "not_landed", baseline);
    assert_eq!(
        a.revisions().lost().count(),
        0,
        "the read settled the lost entry"
    );
    assert!(!in_doubt(&a));
    assert_eq!(log.count(LUAU_WRITE), 1);
    a.shutdown().await;
    log.assert_all_gone();
}

#[tokio::test]
async fn in_doubt_instance_replaced_moves_to_the_lost_list() {
    // R7's shape, and 0010 rule 10's last sentence: a read that finds another uniqueId at the
    // path can't settle the write; the record is lost as instance_replaced, and the new instance
    // is a first read.
    let log = LogDir::new();
    let a = adapter(
        "write_dies_before_apply,restart_new_unique_id",
        &log,
        Duration::from_millis(1),
    );
    let (first, _) = read(&a).await;
    cut_off_write(&a, &first.revision).await;
    let (back, warnings) = read(&a).await;
    assert_ne!(back.unique_id.as_deref(), Some(ROUND_TRIP_ID));
    assert!(back.settled.is_none());
    assert!(
        warnings.iter().any(|w| w.message.contains("lost list")),
        "{warnings:?}"
    );
    {
        let revisions = a.revisions();
        let lost: Vec<_> = revisions.lost().collect();
        assert_eq!(lost.len(), 1, "{lost:?}");
        assert_eq!(lost[0].reason, LostReason::InstanceReplaced);
        assert_eq!(lost[0].unique_id, ROUND_TRIP_ID);
        assert!(revisions.current(STUDIO, &key()).is_none());
    }
    assert_eq!(log.count(LUAU_WRITE), 1);
    a.shutdown().await;
    log.assert_all_gone();
}

/// Waits up to 5 s until the fake has logged `line` at least once.
async fn logged(log: &LogDir, line: &str) {
    let until = std::time::Instant::now() + Duration::from_secs(5);
    while log.count(line) == 0 {
        assert!(
            std::time::Instant::now() < until,
            "the fake never logged {line:?}"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test]
async fn in_doubt_a_concurrent_write_during_a_cut_off_write_is_refused() {
    // Review fix 3 and re-review fix 2 (decision 0010 rule 9): a second write to the same
    // instance starts while the first one's template is in flight, so the instance isn't in
    // doubt yet. It is still refused before any Studio call: its early check finds the first
    // write's claim, reason in_doubt, cause write_in_flight, listing what the first is sending.
    let log = LogDir::new();
    let a = adapter("write_hang", &log, Duration::from_secs(30));
    let (first, _) = read(&a).await;
    let half = transparency(0.5);
    let first_write = a.set_properties(&half, Some(&first.revision), false);
    let second_write = async {
        logged(&log, LUAU_WRITE).await;
        assert!(
            a.revisions().write_in_flight(STUDIO, &key()),
            "the first write holds its claim while its template is out"
        );
        assert!(!in_doubt(&a), "not yet in doubt: the early check passes");
        a.set_properties(&transparency(0.25), Some(&first.revision), false)
            .await
    };
    let (one, two) = tokio::join!(first_write, second_write);
    let one = checked(one, false);
    assert_eq!(one.status, Status::Failed, "{one:#?}");
    assert_eq!(states(&one), [ChangeState::Unknown], "cut off");
    let two = checked(two, false);
    assert_refused_in_doubt(&two, &first.revision);
    assert_eq!(
        two.errors[0].details.as_ref().unwrap()["cause"],
        "write_in_flight"
    );
    assert_eq!(log.count(LUAU_WRITE), 1, "the template was sent once");
    assert!(in_doubt(&a), "the first write's mark stays");
    assert!(
        !a.revisions().write_in_flight(STUDIO, &key()),
        "no claim is left behind"
    );
    a.shutdown().await;
    log.assert_all_gone();
}

#[tokio::test]
async fn in_doubt_a_write_while_another_is_in_flight_is_refused() {
    // Review fix 3 and re-review fix 2: a write to an instance whose claim another write holds
    // is refused before any Studio call, reason in_doubt, cause write_in_flight, listing what
    // that write is sending; once the claim ends, the same write goes through.
    let log = LogDir::new();
    let a = adapter("write_ok", &log, Duration::from_secs(30));
    let (first, _) = read(&a).await;
    let held = betterstudio_adapter_studio::revisions::SentProperty {
        property: "Transparency".into(),
        sent: PropertyValue::Number(0.75),
        baseline: Some(first.properties["Transparency"].clone()),
    };
    a.revisions()
        .begin_write(STUDIO, &key(), &first.revision, vec![held])
        .expect("the claim is free");
    let r = checked(
        a.set_properties(&transparency(0.25), Some(&first.revision), false)
            .await,
        false,
    );
    assert_eq!(r.status, Status::Failed);
    assert_eq!(states(&r), [ChangeState::Planned]);
    assert_eq!(r.errors.len(), 1, "{:#?}", r.errors);
    let e = &r.errors[0];
    assert_eq!(e.code, ErrorCode::StaleRevision);
    let report = e.details.as_ref().unwrap();
    assert_eq!(report["reason"], "in_doubt", "{report}");
    assert_eq!(report["cause"], "write_in_flight", "{report}");
    assert_eq!(report["current_revision"], json!(first.revision));
    assert_eq!(report["properties"][0]["property"], "Transparency");
    assert_eq!(report["properties"][0]["sent"], json!(0.75));
    assert_eq!(report["next"]["operation"], "studio.read");
    let dry = checked(
        a.set_properties(&transparency(0.25), None, true).await,
        true,
    );
    assert_eq!(dry.status, Status::Failed, "{dry:#?}");
    let report = dry.errors[0].details.as_ref().unwrap();
    assert_eq!(
        report["cause"], "write_in_flight",
        "a dry run too: {report}"
    );
    assert_eq!(log.count(LUAU_WRITE), 0, "nothing was sent");
    assert_eq!(
        log.count("tools/call inspect_instance"),
        1,
        "only the first read called Studio"
    );
    a.revisions().end_write(STUDIO, &key());
    let next = checked(
        a.set_properties(&transparency(0.25), Some(&first.revision), false)
            .await,
        false,
    );
    assert_eq!(next.status, Status::Succeeded, "{next:#?}");
    assert_eq!(log.count(LUAU_WRITE), 1);
    assert!(!a.revisions().write_in_flight(STUDIO, &key()), "released");
    a.shutdown().await;
    log.assert_all_gone();
}

#[tokio::test]
async fn in_doubt_a_dropped_write_leaves_no_claim() {
    // Review fix 3: the claim is a guard, so a write whose future is dropped while its template
    // is out can't leave the instance blocked. This checks the claim only: the dropped write
    // doesn't mark the instance in doubt. In the daemon a write future is dropped only when the
    // runtime shuts down (core runs each handler to completion with `block_on`), and every
    // in-memory mark goes then anyway (decision 0010 rule 21); see `WriteClaim`'s doc.
    let log = LogDir::new();
    let a = adapter("write_hang", &log, Duration::from_secs(30));
    let (first, _) = read(&a).await;
    {
        let half = transparency(0.5);
        let write = a.set_properties(&half, Some(&first.revision), false);
        tokio::select! {
            _ = write => panic!("the hanging write answered"),
            _ = logged(&log, LUAU_WRITE) => {}
        }
        // `logged` finished first, but the template may still be on its way: either way the
        // write future is dropped here, holding its claim until now.
    }
    assert!(
        !a.revisions().write_in_flight(STUDIO, &key()),
        "the dropped write released its claim"
    );
    a.shutdown().await;
    log.assert_all_gone();
}

#[tokio::test]
async fn in_doubt_a_second_write_that_finds_the_first_ones_value_is_refused_and_drops_nothing() {
    // Re-review fix 2 (decision 0010 rule 9): write B looks before write A claims the instance,
    // so B's early checks pass. Studio gets to B's inspect only after it applied A's template,
    // whose answer never comes, so B finds A's value at the instance. B must not drop the
    // instance (that moved A's record to the lost list as `instance_replaced`): it is refused,
    // reason `in_doubt`, cause `write_in_flight`, and A's recovery settles A's own record. Through
    // the daemon this can't happen, since the two take turns (decision 0014 rule 4); the claim is
    // the net under that.
    let log = LogDir::new();
    let a = adapter(
        "write_applies_then_hangs,restart_same_id,work_late=3:inspect_instance:cue",
        &log,
        Duration::from_secs(30),
    );
    let (first, _) = read(&a).await;
    let half = transparency(0.5);
    let quarter = transparency(0.25);
    let applied = async {
        while log.count(LUAU_WRITE) == 0 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        log.cue();
    };
    let (one, two, ()) = tokio::join!(
        a.set_properties(&half, Some(&first.revision), false),
        a.set_properties(&quarter, Some(&first.revision), false),
        applied,
    );
    let one = checked(one, false);
    assert_eq!(one.status, Status::PartiallyApplied, "{one:#?}");
    assert_eq!(one.errors[0].code, ErrorCode::Timeout, "{one:#?}");
    assert_eq!(one.errors.len(), 1, "no values_changed: {:#?}", one.errors);
    assert_eq!(
        states(&one),
        [ChangeState::Verified],
        "A's recovery settled it"
    );
    assert!(one.revision_after.is_some(), "{one:#?}");

    let two = checked(two, false);
    assert_eq!(two.status, Status::Failed, "{two:#?}");
    assert_eq!(states(&two), [ChangeState::Planned]);
    assert_eq!(two.errors.len(), 1, "{:#?}", two.errors);
    let e = &two.errors[0];
    assert_eq!(e.code, ErrorCode::StaleRevision);
    let report = e.details.as_ref().unwrap();
    assert_eq!(report["reason"], "in_doubt", "not values_changed: {report}");
    assert_eq!(report["cause"], "write_in_flight", "{report}");
    assert_eq!(
        report["current_revision"],
        json!(first.revision),
        "{report}"
    );
    assert_eq!(report["properties"][0]["property"], "Transparency");
    assert_eq!(report["properties"][0]["sent"], json!(0.5), "A's value");

    {
        let revisions = a.revisions();
        assert_eq!(
            revisions.lost().count(),
            0,
            "A's record never went to the lost list: {:?}",
            revisions.lost().collect::<Vec<_>>()
        );
        let tracked = revisions.current(STUDIO, &key()).expect("still tracked");
        assert!(tracked.in_doubt.is_none(), "settled by A's recovery");
        assert_eq!(Some(&tracked.revision), one.revision_after.as_ref());
        assert!(!revisions.write_in_flight(STUDIO, &key()), "no claim left");
    }
    assert_eq!(log.count(LUAU_WRITE), 1, "the template was sent once");
    a.shutdown().await;
    log.assert_all_gone();
}

/// The `tools/call` the fake answers "No Roblox Studio instances are connected" in
/// [`cut_off_after_its_baseline_went`]: read R's `inspect_instance`.
const R_INSPECT_CALL: usize = 5;

/// Write A (Transparency 0.5 under `write_applies_then_hangs`, so its template applies and
/// never answers) is cut off after its Studio's baselines were dropped while A held its claim
/// (re-review should-fix 1, decision 0010 rule 11): A claims the instance (`begin_write`) and
/// sends its template. Then a `studio.read` R of the same path is answered as with Studio's MCP
/// server off for one call (`no_studio_connected_on_call`), and drops the Studio: nothing has been
/// heard from it since R was sent. A's `cut_off` then finds no baseline and puts its record on the
/// lost list as `studio_gone`.
///
/// `restart` is the restart option for A's recovery readback, in the fake's next process.
async fn cut_off_after_its_baseline_went(
    restart: &str,
) -> (StudioAdapter, LogDir, OperationResult) {
    let log = LogDir::new();
    let a = adapter(
        &format!("write_applies_then_hangs,{restart},no_studio_connected_on_call={R_INSPECT_CALL}"),
        &log,
        Duration::from_secs(30),
    );
    let (first, _) = read(&a).await;
    let half = transparency(0.5);
    let same = read_request(STUDIO);
    let read_r = async {
        while log.count(LUAU_WRITE) == 0 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        a.read_reporting(&same).await
    };
    let (write, r) = tokio::join!(
        a.set_properties(&half, Some(&first.revision), false),
        read_r,
    );
    let gone = r.expect_err("R found the Studio gone");
    assert_eq!(gone.code, ErrorCode::NotConnected, "{gone:?}");
    assert_eq!(
        gone.details.as_ref().unwrap()["reply"],
        "no_studio_connected",
        "{gone:?}"
    );
    let lines = log.lines();
    let calls = lines.iter().filter_map(|l| l.strip_prefix("tools/call "));
    assert_eq!(
        calls.take(R_INSPECT_CALL).collect::<Vec<_>>(),
        [
            "inspect_instance", // the first read
            "search_game_tree", // its uniqueness check
            "inspect_instance", // A's check before its claim
            "execute_luau",     // A's template, sent while A held its claim
            "inspect_instance", // R: Studio gone, the Studio's baselines dropped
        ],
        "{lines:?}"
    );
    let result = checked(write, false);
    assert_eq!(result.errors[0].code, ErrorCode::Timeout, "{result:#?}");
    assert!(!result.errors[0].retriable, "{result:#?}");
    assert_eq!(result.revision_before.as_ref(), Some(&first.revision));
    let warned = result
        .warnings
        .iter()
        .filter(|w| w.message.contains("was forgotten while the write ran"))
        .collect::<Vec<_>>();
    assert_eq!(warned.len(), 1, "{:#?}", result.warnings);
    assert!(
        warned[0].message.starts_with(&format!(
            "{ROUND_TRIP} was forgotten while the write ran (studio_gone)"
        )),
        "names the path and the reason: {:?}",
        warned[0].message
    );
    assert_eq!(log.count(LUAU_WRITE), 1, "the template was sent once");
    (a, log, result)
}

#[tokio::test]
async fn in_doubt_a_cut_off_write_whose_studio_was_dropped_is_settled_by_its_recovery() {
    // The same Studio comes back for A's recovery readback, which finds A's value: the
    // readback settles A, and with it the lost entry A's cut-off just made (`take_lost`).
    let (a, log, result) = cut_off_after_its_baseline_went("restart_same_id").await;
    assert_eq!(result.status, Status::PartiallyApplied, "{result:#?}");
    assert_eq!(states(&result), [ChangeState::Verified]);
    assert_eq!(
        result.errors[0].details.as_ref().unwrap()["recovery"]["state"],
        "settled",
        "{result:#?}"
    );
    assert!(result.revision_after.is_some(), "{result:#?}");
    {
        let revisions = a.revisions();
        assert_eq!(
            revisions.lost().count(),
            0,
            "the settled recovery took the lost entry: {:?}",
            revisions.lost().collect::<Vec<_>>()
        );
        let tracked = revisions
            .current(STUDIO, &key())
            .expect("tracked again from the readback");
        assert!(tracked.in_doubt.is_none());
        assert_eq!(Some(&tracked.revision), result.revision_after.as_ref());
        assert!(!revisions.write_in_flight(STUDIO, &key()), "no claim left");
    }
    a.shutdown().await;
    log.assert_all_gone();
}

/// The Studio's baselines go while the recovery runs, so the write's record is on the lost list by
/// the time a readback finds everything it sent. That settles it all the same: a write reported
/// `verified` is on no list.
#[tokio::test]
async fn in_doubt_a_write_that_was_lost_during_its_recovery_is_settled_by_it() {
    let log = LogDir::new();
    // Calls 1 and 2: the read. 3: the write's check. 4: its template, which lands late. 5: the
    // recovery's first readback, which finds the old value. 6: another read, answered as with
    // Studio's server off. Then the second readback finds the value sent.
    let scenario = "write_lands_late,no_studio_connected_on_call=6";
    let mut config = world_config(scenario, &log, Duration::from_secs(5));
    config.second_readback_after = Duration::from_secs(2);
    config.recovery_budget = Duration::from_secs(10);
    let a = StudioAdapter::new(config);
    let (first, _) = read(&a).await;
    let meanwhile = async {
        while log.count("tools/call inspect_instance") < 3 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
        let gone = a.read(&read_request(STUDIO)).await.unwrap_err();
        assert_eq!(gone.code, ErrorCode::NotConnected);
        assert_eq!(a.revisions().lost().count(), 1);
    };
    let request = transparency(0.5);
    let write = a.set_properties(&request, Some(&first.revision), false);
    let (cut, ()) = tokio::join!(write, meanwhile);
    let cut = checked(cut, false);
    assert_eq!(states(&cut), [ChangeState::Verified], "{cut:#?}");
    assert_eq!(a.revisions().lost().count(), 0, "{cut:#?}");
    assert_eq!(log.count(LUAU_WRITE), 1);
    a.shutdown().await;
    log.assert_all_gone();
}

/// A stopping daemon has no time for the second readback: what the first one found is still said.
#[tokio::test]
async fn in_doubt_a_stopping_daemon_keeps_what_the_first_readback_found() {
    let log = LogDir::new();
    let mut config = world_config("write_lands_late", &log, Duration::from_secs(5));
    config.second_readback_after = Duration::from_secs(20);
    config.recovery_budget = Duration::from_secs(60);
    let a = StudioAdapter::new(config);
    let (first, _) = read(&a).await;
    a.wind_down_handle()();
    let request = transparency(0.5);
    let cut = a.set_properties(&request, Some(&first.revision), false);
    let cut = checked(cut.await, false);
    assert_eq!(states(&cut), [ChangeState::Unknown], "{cut:#?}");
    let recovery = &cut.errors[0].details.as_ref().unwrap()["recovery"];
    assert_eq!(recovery["state"], "in_doubt", "{cut:#?}");
    assert_eq!(recovery["reason"], "deadline", "{cut:#?}");
    assert!(recovery["readback_ms"].is_u64(), "{cut:#?}");
    a.shutdown().await;
    log.assert_all_gone();
}

/// That a stopping daemon's write says it wasn't sent, as it wasn't.
fn assert_not_sent(result: &OperationResult, log: &LogDir) {
    assert_eq!(states(result), [ChangeState::Planned], "{result:#?}");
    let error = &result.errors[0];
    assert_eq!(error.code, ErrorCode::CapabilityUnavailable, "{result:#?}");
    let details = error.details.as_ref().unwrap();
    assert_eq!(details["reason"], "daemon_stopping", "{result:#?}");
    assert!(error.retriable, "{result:#?}");
    assert_eq!(log.count(LUAU_WRITE), 0);
}

/// An edit in a stopping daemon doesn't wait long for a server that has to be started first.
#[tokio::test]
async fn in_doubt_a_stopping_daemons_write_isnt_sent_to_a_server_that_starts_slowly() {
    let log = LogDir::new();
    let config = world_config("slow_start_ms=8000", &log, Duration::from_secs(5));
    let a = StudioAdapter::new(config);
    let (first, _) = read(&a).await;
    betterstudio_adapter_studio::test_support::kill_server(&a).await;
    a.wind_down_handle()();
    let request = transparency(0.5);
    let asked = std::time::Instant::now();
    let write = a.set_properties(&request, Some(&first.revision), false);
    assert_not_sent(&checked(write.await, false), &log);
    let took = asked.elapsed();
    assert!(
        took < Duration::from_millis(7500),
        "it waited for the server: {took:?}"
    );
    a.shutdown().await;
    log.assert_all_gone();
}

/// Nor when the server is lost between the edit's checks and the edit. Another agent's call runs
/// out of time, so the server is given up on, and stays only until it has answered the check.
#[tokio::test]
async fn in_doubt_a_stopping_daemons_write_whose_server_goes_after_the_checks_isnt_sent() {
    let log = LogDir::new();
    // The next server's Studio attaches at the first cue, which never comes.
    let scenario = "normal,attach_on_cue,never_answer=2:inspect_instance,\
                    answer_late=3:inspect_instance:6500";
    let mut config = world_config(scenario, &log, Duration::from_secs(8));
    config.attach_wait = Duration::from_secs(60);
    let a = StudioAdapter::new(config);
    let (first, _) = read(&a).await;
    let others = async {
        let hung = a.read(&read_request(STUDIO)).await.unwrap_err();
        assert_eq!(hung.code, ErrorCode::Timeout);
        a.wind_down_handle()();
    };
    let write = async {
        while log.count("tools/call inspect_instance") < 2 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        tokio::time::sleep(Duration::from_secs(3)).await;
        let request = transparency(0.5);
        a.set_properties(&request, Some(&first.revision), false)
            .await
    };
    let ((), write) = tokio::join!(others, write);
    assert_not_sent(&checked(write, false), &log);
    a.shutdown().await;
    log.assert_all_gone();
}

#[tokio::test]
async fn in_doubt_a_cut_off_write_whose_studio_was_dropped_stays_lost_when_its_recovery_cant_settle_it()
 {
    // The place comes back as another Studio (`restart_new_id`), so A's recovery readback of
    // the old studio_id finds it gone and settles nothing: A's lost entry stays, `studio_gone`.
    let (a, log, result) = cut_off_after_its_baseline_went("restart_new_id").await;
    assert_eq!(result.status, Status::Failed, "{result:#?}");
    assert_eq!(states(&result), [ChangeState::Unknown]);
    assert_eq!(result.revision_after, None, "R12");
    assert_ne!(
        result.errors[0].details.as_ref().unwrap()["recovery"]["state"],
        "settled",
        "{result:#?}"
    );
    {
        let revisions = a.revisions();
        let lost: Vec<_> = revisions.lost().collect();
        assert_eq!(lost.len(), 1, "{lost:?}");
        assert_eq!(lost[0].studio_id, STUDIO);
        assert_eq!(lost[0].path, ROUND_TRIP);
        assert_eq!(lost[0].unique_id, ROUND_TRIP_ID);
        assert_eq!(lost[0].reason, LostReason::StudioGone);
        assert_eq!(lost[0].record.properties[0].property, "Transparency");
        assert_eq!(lost[0].record.properties[0].sent.to_json(), json!(0.5));
        assert!(revisions.current(STUDIO, &key()).is_none(), "not tracked");
        assert!(!revisions.write_in_flight(STUDIO, &key()), "no claim left");
    }
    a.shutdown().await;
    log.assert_all_gone();
}

#[tokio::test]
async fn in_doubt_a_write_isnt_said_not_to_have_landed_while_its_server_still_runs() {
    // 0010 rule 10 with 0014 rule 2: A's write runs out of time before Studio has got to it. Its
    // server is given up on but stays, because B still waits on it, and may yet hand the write to
    // Studio. So however long ago the write was cut off, a read that finds the old value settles
    // nothing. Once B has its answer the server goes, and `settle_after` later, not before, a read
    // can say it.
    use betterstudio_adapter_studio::connection::deadline;
    let log = LogDir::new();
    let settle_after = Duration::from_secs(1);
    // B's is the 6th inspect, so that the next server, which counts from 1, holds none back.
    let scenario = "normal,answer_late=6:inspect_instance:cue,work_late=1:execute_luau:cue";
    let mut config = world_config(scenario, &log, Duration::from_secs(20));
    config.settle_after = settle_after;
    config.min_call_time = Duration::from_millis(100);
    config.recovery_budget = Duration::from_secs(1);
    let a = StudioAdapter::new(config);
    for _ in 0..4 {
        read(&a).await;
    }
    let first = read(&a).await.0;
    let b_waits = async {
        let mut request = read_request(STUDIO);
        request.path = "Workspace.Baseplate".into();
        a.read(&request).await
    };
    let rest = async {
        while log.count("tools/call inspect_instance") < 6 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let end = std::time::Instant::now() + Duration::from_secs(3);
        let cut = transparency(0.5);
        let cut = a.set_properties(&cut, Some(&first.revision), false);
        let cut = checked(deadline::within(end, cut).await, false);
        assert_eq!(cut.changes[0].state, ChangeState::Unknown, "{cut:#?}");
        tokio::time::sleep(settle_after * 2).await;
        let (seen, warnings) = read(&a).await;
        assert!(seen.settled.is_none(), "{:?}", seen.settled);
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        log.cue();
    };
    let (b, ()) = tokio::join!(b_waits, rest);
    b.expect("B's answer, from the server given up on");
    assert!(read(&a).await.0.settled.is_none(), "it has only just gone");
    let until = std::time::Instant::now() + Duration::from_secs(10);
    let settled = loop {
        tokio::time::sleep(settle_after / 4).await;
        if let Some(settled) = read(&a).await.0.settled {
            break settled;
        }
        assert!(std::time::Instant::now() < until, "never settled");
    };
    assert_eq!(settled.properties[0].outcome, SettleOutcome::NotLanded);
    a.shutdown().await;
    log.assert_all_gone();
}
