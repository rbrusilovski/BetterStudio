//! The recovery readback inside `studio.set_properties` (roadmap 1.7 plan, Phase 4.3; decision
//! 0010 rules 12–14): after a write whose template was sent and whose answer didn't come, the
//! same operation starts a new server if it must, reads the instance back (twice when a sent
//! value is still at its baseline), and settles what it can, keeping the original error with
//! `details.recovery`. Every test checks, from the fake's log, that the write was sent once and
//! that nothing after it called anything but `list_roblox_studios`, `inspect_instance` or
//! `search_game_tree`, and that every fake it started has exited.
//!
//! Run them with `cargo test --workspace --locked recovery`.

use std::collections::BTreeMap;
use std::time::Duration;

use betterstudio_adapter_studio::luau::PropertyValue;
use betterstudio_adapter_studio::revisions::{InstanceKey, LostReason};
use betterstudio_adapter_studio::test_support::kill_server;
use betterstudio_adapter_studio::{ReadRequest, SetPropertiesRequest, StudioAdapter};
use betterstudio_protocol::{
    Acknowledgement, ChangeState, ErrorCode, OperationResult, Revision, Status,
};
use serde_json::{Value, json};

use crate::support::{LogDir, STUDIO, cut_off_config, world_config};

const ROUND_TRIP: &str = "Workspace.FixtureLab.RoundTrip";
const ROUND_TRIP_ID: &str = "54312ab6-a00e-6fc0-0b30-90f9000008e3";
const LUAU_WRITE: &str = "luau set_properties";

fn adapter(scenario: &str, log: &LogDir) -> StudioAdapter {
    let mut config = cut_off_config(scenario, log);
    config.second_readback_after = Duration::from_millis(100);
    config.settle_after = Duration::from_millis(300);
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

async fn read(a: &StudioAdapter) -> betterstudio_adapter_studio::ReadOutput {
    a.read(&ReadRequest {
        since_revision: None,
        studio_id: STUDIO.into(),
        path: ROUND_TRIP.into(),
        properties: None,
    })
    .await
    .expect("the read works")
}

/// Writes Transparency 0.5 and returns the result envelope, checked by `validate()`.
async fn write(a: &StudioAdapter, expected: Option<&Revision>) -> OperationResult {
    let result = a
        .set_properties(&transparency(0.5), expected, false)
        .await
        .into_result(false);
    if let Err(violations) = result.validate() {
        panic!("invalid result {violations:?}: {result:#?}");
    }
    result
}

fn states(result: &OperationResult) -> Vec<ChangeState> {
    result.changes.iter().map(|c| c.state).collect()
}

fn recovery(result: &OperationResult) -> &Value {
    &result.errors[0].details.as_ref().expect("details")["recovery"]
}

fn key() -> InstanceKey {
    InstanceKey::UniqueId(ROUND_TRIP_ID.into())
}

fn in_doubt(a: &StudioAdapter) -> bool {
    a.revisions()
        .current(STUDIO, &key())
        .is_some_and(|t| t.in_doubt.is_some())
}

/// The write was sent once, and nothing after it called a tool other than the three read-only
/// ones the recovery may use (decision 0010 rules 12 and 22).
fn assert_sent_once_and_read_only_after(log: &LogDir) {
    let lines = log.lines();
    assert_eq!(log.count(LUAU_WRITE), 1, "never sent twice: {lines:#?}");
    let cut = lines.iter().position(|l| l == LUAU_WRITE).unwrap();
    for line in &lines[cut + 1..] {
        if let Some(tool) = line.strip_prefix("tools/call ") {
            assert!(
                matches!(
                    tool,
                    "list_roblox_studios" | "inspect_instance" | "search_game_tree"
                ),
                "the recovery called {tool}: {lines:#?}"
            );
        }
    }
}

/// How many `inspect_instance` calls came after the write.
fn readbacks_after_the_write(log: &LogDir) -> usize {
    let lines = log.lines();
    let cut = lines.iter().position(|l| l == LUAU_WRITE).unwrap();
    lines[cut + 1..]
        .iter()
        .filter(|l| *l == "tools/call inspect_instance")
        .count()
}

async fn finish(a: StudioAdapter, log: &LogDir) {
    assert_sent_once_and_read_only_after(log);
    a.shutdown().await;
    log.assert_all_gone();
}

/// R1 and R2: a write that applied and whose answer never came is settled by the readback.
async fn settled_after(scenario: &str, code: ErrorCode) {
    let log = LogDir::new();
    let a = adapter(scenario, &log);
    let first = read(&a).await;
    let r = write(&a, Some(&first.revision)).await;
    assert_eq!(states(&r), [ChangeState::Verified], "{r:#?}");
    assert_eq!(
        r.status,
        Status::PartiallyApplied,
        "0005 R3: verified with an error"
    );
    assert_eq!(r.errors.len(), 1, "{:#?}", r.errors);
    assert_eq!(r.errors[0].code, code, "the original error is kept");
    assert!(!r.errors[0].retriable);
    let rec = recovery(&r);
    assert_eq!(rec["state"], "settled", "{rec}");
    assert!(rec.get("reason").is_none(), "{rec}");
    assert_eq!(rec["server_restarted"], true, "{rec}");
    assert!(rec["readback_ms"].is_u64(), "{rec}");
    assert_eq!(r.acknowledgement, Acknowledgement::Readback);
    let after = r.revision_after.clone().expect("revision_after");
    assert_ne!(after, first.revision);
    assert!(!in_doubt(&a), "settled, not in doubt");
    assert_eq!(readbacks_after_the_write(&log), 1);
    // The new revision is what a read now reports, and a write can build on it.
    let back = read(&a).await;
    assert_eq!(back.revision, after);
    assert!(!back.changed_since_last_read);
    finish(a, &log).await;
}

#[tokio::test]
async fn recovery_write_applies_then_hangs_is_settled() {
    settled_after(
        "write_applies_then_hangs,restart_same_id",
        ErrorCode::Timeout,
    )
    .await;
}

#[tokio::test]
async fn recovery_write_applies_then_dies_is_settled() {
    settled_after(
        "write_applies_then_dies,restart_same_id",
        ErrorCode::NotConnected,
    )
    .await;
}

#[tokio::test]
async fn recovery_write_that_lands_after_the_first_readback_is_settled_by_the_second() {
    // D4: the first readback, right after the cut-off, finds the baseline; the write lands
    // afterwards, and the second readback finds it.
    let log = LogDir::new();
    let a = adapter("write_lands_late,restart_same_id", &log);
    let first = read(&a).await;
    let r = write(&a, Some(&first.revision)).await;
    assert_eq!(states(&r), [ChangeState::Verified], "{r:#?}");
    assert_eq!(recovery(&r)["state"], "settled");
    assert!(r.revision_after.is_some());
    assert_eq!(readbacks_after_the_write(&log), 2);
    assert!(log.lines().iter().any(|l| l == "late write landed"));
    finish(a, &log).await;
}

/// The last readback counts (decision 0010 rule 13), also when a value is still at its baseline in
/// both: the first one finds Reflectance as it was sent, and a person sets it back before the
/// second.
#[tokio::test]
async fn recovery_goes_by_the_second_readback_when_the_two_differ() {
    let log = LogDir::new();
    let person = |n, value| format!("person_edit_at={n}:{ROUND_TRIP}:Reflectance={value}");
    let scenario = format!(
        "write_dies_before_apply,restart_same_id,{},{}",
        person(1, 0.5),
        person(2, 0.75)
    );
    let a = adapter(&scenario, &log);
    // Both edits happen in the first server too, so its third read has the write's baseline.
    read(&a).await;
    read(&a).await;
    let first = read(&a).await;
    let mut request = transparency(0.5);
    let reflectance = ("Reflectance".to_string(), PropertyValue::Number(0.5));
    request.properties.extend([reflectance]);
    let r = a.set_properties(&request, Some(&first.revision), false);
    let r = r.await.into_result(false);
    assert_eq!(readbacks_after_the_write(&log), 2);
    assert_eq!(states(&r), [ChangeState::Unknown; 2], "{r:#?}");
    assert_eq!(recovery(&r)["reason"], "not_landed_yet", "{r:#?}");
    finish(a, &log).await;
}

#[tokio::test]
async fn recovery_write_dies_before_apply_stays_unknown_and_in_doubt() {
    // R3 as decision 0010 rule 13 now says (D4): two readbacks at the baseline prove nothing,
    // so the change stays unknown, never planned, never retriable, and a read 5 s (here 300 ms)
    // later settles it as not_landed; the same request then succeeds.
    let log = LogDir::new();
    let a = adapter("write_dies_before_apply,restart_same_id", &log);
    let first = read(&a).await;
    let r = write(&a, Some(&first.revision)).await;
    assert_eq!(states(&r), [ChangeState::Unknown], "{r:#?}");
    assert_eq!(r.status, Status::Failed);
    assert_eq!(r.errors.len(), 1, "{:#?}", r.errors);
    assert_eq!(r.errors[0].code, ErrorCode::NotConnected);
    assert!(!r.errors[0].retriable);
    let rec = recovery(&r);
    assert_eq!(rec["state"], "in_doubt", "{rec}");
    assert_eq!(rec["reason"], "not_landed_yet", "{rec}");
    assert_eq!(r.revision_after, None);
    assert_eq!(
        readbacks_after_the_write(&log),
        2,
        "a second readback 3 s later"
    );
    assert!(in_doubt(&a));
    assert_sent_once_and_read_only_after(&log);
    tokio::time::sleep(Duration::from_millis(400)).await;
    let back = read(&a).await;
    let settled = serde_json::to_value(back.settled.expect("settled")).unwrap();
    assert_eq!(settled["properties"][0]["outcome"], "not_landed");
    let again = write(&a, Some(&back.revision)).await;
    assert_eq!(again.status, Status::Succeeded, "{again:#?}");
    assert_eq!(log.count(LUAU_WRITE), 2, "the first once, the second once");
    a.shutdown().await;
    log.assert_all_gone();
}

#[tokio::test]
async fn recovery_with_studio_never_back_keeps_the_instance_in_doubt() {
    // R4: the new server dies at once, so no readback runs; the instance stays in doubt, the
    // next write is refused, and a read once Studio is back settles it as landed.
    let log = LogDir::new();
    let a = adapter("write_applies_then_hangs,down_in=2", &log);
    let first = read(&a).await;
    let r = write(&a, Some(&first.revision)).await;
    assert_eq!(states(&r), [ChangeState::Unknown], "{r:#?}");
    assert_eq!(r.status, Status::Failed);
    assert_eq!(r.errors[0].code, ErrorCode::Timeout);
    let rec = recovery(&r);
    assert_eq!(rec["state"], "not_attempted", "{rec}");
    assert_eq!(rec["reason"], "not_connected", "{rec}");
    assert!(rec.get("readback_ms").is_none(), "{rec}");
    assert!(in_doubt(&a));
    assert_sent_once_and_read_only_after(&log);
    let refused = write(&a, Some(&first.revision)).await;
    assert_eq!(
        refused.errors[0].details.as_ref().unwrap()["reason"],
        "in_doubt"
    );
    let back = read(&a).await;
    let settled = serde_json::to_value(back.settled.expect("settled")).unwrap();
    assert_eq!(settled["properties"][0]["outcome"], "landed");
    finish(a, &log).await;
}

#[tokio::test]
async fn recovery_finds_a_persons_edit_values_changed() {
    // R5: a person's value lands between the cut-off and the readback: unknown, a second error
    // `values_changed` with cause `recovery`, in doubt; a read settles changed_by_someone_else.
    let log = LogDir::new();
    let a = adapter("write_dies_before_apply,edit_during_recovery", &log);
    let first = read(&a).await;
    let r = write(&a, Some(&first.revision)).await;
    assert_eq!(states(&r), [ChangeState::Unknown], "{r:#?}");
    assert_eq!(r.errors.len(), 2, "{:#?}", r.errors);
    let rec = recovery(&r);
    assert_eq!(rec["state"], "in_doubt", "{rec}");
    assert_eq!(rec["reason"], "values_changed", "{rec}");
    let conflict = &r.errors[1];
    assert_eq!(conflict.code, ErrorCode::StaleRevision);
    let report = conflict.details.as_ref().unwrap();
    assert_eq!(report["reason"], "values_changed");
    assert_eq!(report["cause"], "recovery");
    let p = &report["properties"][0];
    assert_eq!(p["property"], "Transparency");
    assert_eq!(p["sent"], json!(0.5));
    assert_eq!(p["live"], json!(0.875));
    assert_eq!(p["baseline"], first.properties["Transparency"]);
    assert_eq!(report["next"]["operation"], "studio.read");
    assert_eq!(
        readbacks_after_the_write(&log),
        1,
        "no second readback for other values"
    );
    assert!(in_doubt(&a));
    let back = read(&a).await;
    let settled = serde_json::to_value(back.settled.expect("settled")).unwrap();
    assert_eq!(
        settled["properties"][0]["outcome"],
        "changed_by_someone_else"
    );
    finish(a, &log).await;
}

#[tokio::test]
async fn recovery_after_restart_new_id_loses_the_record() {
    // R6: the place was reopened, so the old studio_id is gone (D3): no readback in another
    // Studio, the record on the lost list, and the new Studio has no baseline.
    let log = LogDir::new();
    let a = adapter("write_applies_then_hangs,restart_new_id", &log);
    let first = read(&a).await;
    let r = write(&a, Some(&first.revision)).await;
    assert_eq!(states(&r), [ChangeState::Unknown], "{r:#?}");
    let rec = recovery(&r);
    assert_eq!(rec["state"], "not_attempted", "{rec}");
    assert_eq!(rec["reason"], "studio_gone", "{rec}");
    {
        let revisions = a.revisions();
        let lost: Vec<_> = revisions.lost().collect();
        assert_eq!(lost.len(), 1, "{lost:?}");
        assert_eq!(lost[0].reason, LostReason::StudioGone);
        assert_eq!(lost[0].unique_id, ROUND_TRIP_ID);
        assert!(revisions.tracked(Some("<studio-id-2>")).is_empty());
        assert!(revisions.tracked(Some(STUDIO)).is_empty());
    }
    finish(a, &log).await;
}

#[tokio::test]
async fn recovery_after_restart_new_unique_id_is_instance_replaced() {
    // R7: another uniqueId at the path: nothing settled, the instance in doubt.
    let log = LogDir::new();
    let a = adapter("write_applies_then_hangs,restart_new_unique_id", &log);
    let first = read(&a).await;
    let r = write(&a, Some(&first.revision)).await;
    assert_eq!(states(&r), [ChangeState::Unknown], "{r:#?}");
    let rec = recovery(&r);
    assert_eq!(rec["state"], "in_doubt", "{rec}");
    assert_eq!(rec["reason"], "instance_replaced", "{rec}");
    assert!(in_doubt(&a));
    assert_eq!(r.revision_after, None);
    finish(a, &log).await;
}

#[tokio::test]
async fn recovery_when_no_studio_is_connected_loses_the_record() {
    // Decision 0010 rule 11 (D2): Studio's MCP server turned off during the recovery.
    let log = LogDir::new();
    let a = adapter("write_applies_then_hangs,no_studio_connected_in=2", &log);
    let first = read(&a).await;
    let r = write(&a, Some(&first.revision)).await;
    let rec = recovery(&r);
    assert_eq!(rec["state"], "not_attempted", "{rec}");
    assert_eq!(rec["reason"], "studio_gone", "{rec}");
    assert_eq!(a.revisions().lost().count(), 1);
    // Turned on again: the same Studio, and a read settles the lost entry as landed.
    assert!(kill_server(&a).await.is_some());
    let back = read(&a).await;
    let settled = serde_json::to_value(back.settled.expect("settled")).unwrap();
    assert_eq!(settled["properties"][0]["outcome"], "landed");
    assert_eq!(a.revisions().lost().count(), 0);
    finish(a, &log).await;
}

#[tokio::test]
async fn recovery_has_nothing_to_do_for_a_write_that_failed_before_sending() {
    // R3's second half: the server can't start for the write, so nothing was sent: planned,
    // retriable, no recovery.
    let log = LogDir::new();
    let a = adapter("down_in=2", &log);
    let first = read(&a).await;
    assert!(kill_server(&a).await.is_some());
    let r = write(&a, Some(&first.revision)).await;
    assert_eq!(states(&r), [ChangeState::Planned], "{r:#?}");
    assert_eq!(r.status, Status::Failed);
    assert!(r.errors[0].retriable);
    let details = r.errors[0].details.as_ref().unwrap();
    assert!(details.get("recovery").is_none(), "{details}");
    assert_eq!(log.count(LUAU_WRITE), 0);
    assert!(!in_doubt(&a));
    a.shutdown().await;
    log.assert_all_gone();
}

#[tokio::test]
async fn recovery_with_no_budget_is_not_attempted() {
    // Decision 0010 rule 16: a recovery with no time left sends nothing and says so.
    let log = LogDir::new();
    let mut config = world_config("write_hang", &log, Duration::from_secs(5));
    config.recovery_budget = Duration::ZERO;
    let a = StudioAdapter::new(config);
    let first = read(&a).await;
    let r = write(&a, Some(&first.revision)).await;
    let rec = recovery(&r);
    assert_eq!(rec["state"], "not_attempted", "{rec}");
    assert_eq!(rec["reason"], "deadline", "{rec}");
    assert_eq!(rec["server_restarted"], false, "{rec}");
    assert_eq!(readbacks_after_the_write(&log), 0);
    assert!(in_doubt(&a));
    finish(a, &log).await;
}

#[tokio::test]
async fn recovery_isnt_held_up_or_ended_by_another_agents_call() {
    // Decision 0014 rule 2: A's write lands and is never answered, and agent B's read hangs on the
    // same server. A's timeout gives the server up, so A's recovery reads on a new one, while B is
    // still waiting on the old. There the server dies under the recovery's own read, as when
    // another agent's call takes it down: with time left, it reads once more.
    use betterstudio_adapter_studio::connection::deadline;
    let log = LogDir::new();
    // tools/call 1-2: the first read; 3: B's; 4: A's check; 5: its template; 6: its readback.
    let scenario = "write_applies_then_hangs,never_answer=2:inspect_instance,die_on_call=6";
    let mut config = world_config(scenario, &log, Duration::from_secs(20));
    config.min_call_time = Duration::from_millis(100);
    config.recovery_budget = Duration::from_secs(10);
    let a = StudioAdapter::new(config);
    let first = read(&a).await;
    let within = |time: u64| std::time::Instant::now() + Duration::from_secs(time);
    let mut other = ReadRequest {
        since_revision: None,
        studio_id: STUDIO.into(),
        path: "Workspace.Baseplate".into(),
        properties: None,
    };
    other.properties = Some(vec!["Transparency".into()]);
    let b = deadline::within(within(6), a.read(&other));
    let cut = async {
        while log.count("tools/call inspect_instance") < 2 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        deadline::within(within(12), write(&a, Some(&first.revision))).await
    };
    let (b, cut) = tokio::join!(b, cut);
    assert_eq!(b.unwrap_err().code, ErrorCode::Timeout, "its own");
    assert_eq!(cut.changes[0].state, ChangeState::Verified, "{cut:#?}");
    assert_eq!(cut.status, Status::PartiallyApplied);
    let recovery = &cut.errors[0].details.as_ref().unwrap()["recovery"];
    assert_eq!(recovery["state"], "settled", "{recovery}");
    assert_eq!(log.count(LUAU_WRITE), 1);
    assert_eq!(a.server_starts(), 3);
    a.shutdown().await;
    log.assert_all_gone();
}
