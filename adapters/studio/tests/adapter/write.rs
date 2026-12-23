//! Phase 4.2: property writes against the fake server. The fake answers the write template with
//! canned JSON (it can't run Luau), so these prove the Rust side only; stage 6 proves the Luau.
//! Every result is checked with `OperationResult::validate()`.

use std::collections::BTreeMap;
use std::time::Duration;

use betterstudio_adapter_studio::luau::{PropertyValue, TypedValue};
use betterstudio_adapter_studio::{
    ReadRequest, ReadbackCheck, SetPropertiesRequest, StudioAdapter, WriteOutcome,
};
use betterstudio_protocol::{
    Acknowledgement, ChangeState, ErrorCode, OperationResult, Revision, Status,
};
use serde_json::json;

use crate::support::{LogDir, STUDIO, adapter, adapter_with_timeout};

const ROUND_TRIP: &str = "Workspace.FixtureLab.RoundTrip";
const LUAU_WRITE: &str = "luau set_properties";

fn write(props: Vec<(&str, PropertyValue)>) -> SetPropertiesRequest {
    SetPropertiesRequest {
        studio_id: STUDIO.into(),
        path: ROUND_TRIP.into(),
        properties: props
            .into_iter()
            .map(|(k, v)| (k.to_string(), v))
            .collect::<BTreeMap<_, _>>(),
        conflict_scope: None,
    }
}

fn transparency(t: f64) -> SetPropertiesRequest {
    write(vec![("Transparency", PropertyValue::Number(t))])
}

async fn read(a: &StudioAdapter, path: &str) -> Revision {
    a.read(&ReadRequest {
        since_revision: None,
        studio_id: STUDIO.into(),
        path: path.into(),
        properties: None,
    })
    .await
    .expect("the read works")
    .revision
}

/// The outcome as a result envelope, checked by `validate()`.
fn checked(outcome: WriteOutcome, dry_run: bool) -> OperationResult {
    let result = outcome.into_result(dry_run);
    if let Err(violations) = result.validate() {
        panic!("invalid result {violations:?}: {result:#?}");
    }
    let json = serde_json::to_string(&result).unwrap();
    OperationResult::from_json(&json).expect("the result round-trips");
    result
}

fn states(result: &OperationResult) -> Vec<ChangeState> {
    result.changes.iter().map(|c| c.state).collect()
}

fn only_error(result: &OperationResult) -> ErrorCode {
    assert_eq!(result.errors.len(), 1, "{:#?}", result.errors);
    result.errors[0].code
}

#[tokio::test]
async fn write_without_a_read_is_stale_revision_and_sends_nothing() {
    let log = LogDir::new();
    let a = adapter("normal", &log);
    let r = checked(
        a.set_properties(&transparency(0.5), None, false).await,
        false,
    );
    assert_eq!(r.status, Status::Failed);
    assert_eq!(only_error(&r), ErrorCode::StaleRevision);
    assert_eq!(
        r.errors[0].details.as_ref().unwrap()["reason"],
        "no_baseline"
    );
    no_baseline_message_says_read_again(&r.errors[0].message);
    assert!(r.changes.is_empty());
    assert_eq!(log.count("tools/call execute_luau"), 0);
    a.shutdown().await;
}

#[tokio::test]
async fn write_with_another_expected_revision_is_stale_revision_and_sends_nothing() {
    let log = LogDir::new();
    let a = adapter("normal", &log);
    let current = read(&a, ROUND_TRIP).await;
    let other = Revision::parse(format!("studio:{}:999", a.run_id())).unwrap();
    let r = checked(
        a.set_properties(&transparency(0.5), Some(&other), false)
            .await,
        false,
    );
    assert_eq!(r.status, Status::Failed);
    assert_eq!(only_error(&r), ErrorCode::StaleRevision);
    assert_eq!(states(&r), [ChangeState::Planned]);
    assert_eq!(r.revision_before.as_ref(), Some(&current));
    assert_eq!(r.revision_after, None);
    assert_eq!(log.count("tools/call execute_luau"), 0);
    // The right revision gets through.
    let r = checked(
        a.set_properties(&transparency(0.5), Some(&current), false)
            .await,
        false,
    );
    assert_eq!(r.status, Status::Succeeded);
    a.shutdown().await;
}

#[tokio::test]
async fn write_dry_run_plans_every_change_and_sends_nothing() {
    let log = LogDir::new();
    let a = adapter("normal", &log);
    let current = read(&a, ROUND_TRIP).await;
    let calls = log.lines().len();
    let r = checked(
        a.set_properties(
            &write(vec![
                ("Transparency", PropertyValue::Number(0.5)),
                ("Anchored", PropertyValue::Bool(false)),
            ]),
            None,
            true,
        )
        .await,
        true,
    );
    assert_eq!(r.status, Status::Succeeded);
    assert_eq!(states(&r), [ChangeState::Planned, ChangeState::Planned]);
    assert_eq!(r.revision_before, Some(current));
    assert_eq!(r.revision_after, None);
    assert_eq!(log.lines().len(), calls, "a dry run calls nothing");
    // Resources are the 0007 rule 8 forms.
    assert_eq!(r.changes[0].resource.kind.as_str(), "studio_property");
    assert_eq!(
        r.changes[0].resource.id.as_str(),
        "<studio-id-1>:54312ab6-a00e-6fc0-0b30-90f9000008e3#Anchored"
    );
    let out = r.output.unwrap();
    assert_eq!(
        out["resource"]["id"],
        "<studio-id-1>:54312ab6-a00e-6fc0-0b30-90f9000008e3"
    );
    a.shutdown().await;
}

#[tokio::test]
async fn write_all_applied_is_verified_by_an_independent_readback() {
    let log = LogDir::new();
    let a = adapter("write_ok", &log);
    let before = read(&a, ROUND_TRIP).await;
    let r = checked(
        a.set_properties(
            &write(vec![
                ("Transparency", PropertyValue::Number(0.3)),
                (
                    "Size",
                    PropertyValue::Typed(TypedValue::Vector3 {
                        x: 4.0,
                        y: 1.0,
                        z: 2.0,
                    }),
                ),
                (
                    "Color",
                    PropertyValue::Typed(TypedValue::Color3 {
                        r: 1.0,
                        g: 0.5,
                        b: 0.0,
                    }),
                ),
            ]),
            Some(&before),
            false,
        )
        .await,
        false,
    );
    assert_eq!(r.status, Status::Succeeded, "{r:#?}");
    assert_eq!(states(&r), [ChangeState::Verified; 3]);
    assert_eq!(r.acknowledgement, Acknowledgement::Readback);
    assert_eq!(r.revision_before.as_ref(), Some(&before));
    let after = r.revision_after.clone().expect("a new revision");
    assert_ne!(after, before);
    assert!(r.warnings.is_empty(), "{:?}", r.warnings);
    assert_eq!(log.count(LUAU_WRITE), 1, "one execute_luau call");
    let out = r.output.unwrap();
    assert_eq!(out["properties"][0]["property"], "Color");
    assert_eq!(out["properties"][2]["readback"], json!(0.3));
    // The new baseline is what was read back: reading again keeps the new revision.
    assert_eq!(read(&a, ROUND_TRIP).await, after);
    a.shutdown().await;
}

#[tokio::test]
async fn write_readback_mismatch_stays_synced_with_a_warning() {
    let log = LogDir::new();
    let a = adapter("write_readback_mismatch", &log);
    read(&a, ROUND_TRIP).await;
    let r = checked(
        a.set_properties(&transparency(0.5), None, false).await,
        false,
    );
    assert_eq!(r.status, Status::Succeeded);
    assert_eq!(states(&r), [ChangeState::Synced]);
    assert_eq!(r.acknowledgement, Acknowledgement::Destination);
    assert!(r.revision_after.is_some());
    assert_eq!(r.warnings.len(), 1, "{:?}", r.warnings);
    assert!(r.warnings[0].message.contains("independent read"));
    a.shutdown().await;
}

/// Decision 0012 rule 5: what the independent readback found, per property, for the evidence
/// record: `Matches` with the value read, `Differs` with the other value, `Unreadable` with why.
/// It isn't part of the operation's output.
#[tokio::test]
async fn write_checks_say_what_the_independent_readback_found() {
    for scenario in ["normal", "write_readback_mismatch", "write_readback_gone"] {
        let log = LogDir::new();
        let a = adapter(scenario, &log);
        read(&a, ROUND_TRIP).await;
        let outcome = a.set_properties(&transparency(0.5), None, false).await;
        assert_eq!(outcome.checks.len(), 1, "{scenario}: {outcome:#?}");
        match (scenario, &outcome.checks[0]) {
            ("normal", Some(ReadbackCheck::Matches(value))) => {
                assert_eq!(value, &json!(0.5), "{scenario}");
            }
            ("write_readback_mismatch", Some(ReadbackCheck::Differs(value))) => {
                assert!(value.is_number(), "{scenario}: {value}");
                assert_ne!(value, &json!(0.5), "{scenario}");
            }
            ("write_readback_gone", Some(ReadbackCheck::Unreadable(why))) => {
                assert!(why.contains("independent read"), "{scenario}: {why}");
                assert!(!why.contains(ROUND_TRIP), "no path in the note: {why}");
            }
            (_, other) => panic!("{scenario}: {other:?}"),
        }
        let r = checked(outcome, false);
        assert!(
            !r.output
                .unwrap()
                .as_object()
                .unwrap()
                .contains_key("checks"),
            "{scenario}: not in the output"
        );
        a.shutdown().await;
    }
}

/// A property that wasn't applied has no readback check.
#[tokio::test]
async fn write_checks_are_none_for_properties_not_applied() {
    let log = LogDir::new();
    let a = adapter("write_partial", &log);
    read(&a, ROUND_TRIP).await;
    let outcome = a
        .set_properties(
            &write(vec![
                ("Anchored", PropertyValue::Bool(false)),
                ("Reflectance", PropertyValue::Number(0.25)),
                ("Transparency", PropertyValue::Number(0.5)),
            ]),
            None,
            false,
        )
        .await;
    assert_eq!(
        outcome.checks,
        [Some(ReadbackCheck::Matches(json!(false))), None, None],
        "{outcome:#?}"
    );
    a.shutdown().await;
}

#[tokio::test]
async fn write_conflict_in_the_template_is_stale_revision_and_drops_the_baseline() {
    let log = LogDir::new();
    let a = adapter("write_conflict", &log);
    read(&a, ROUND_TRIP).await;
    let r = checked(
        a.set_properties(&transparency(0.5), None, false).await,
        false,
    );
    assert_eq!(r.status, Status::Failed);
    assert_eq!(only_error(&r), ErrorCode::StaleRevision);
    let details = r.errors[0].details.clone().unwrap();
    assert_eq!(details["reason"], "values_changed");
    assert_eq!(details["properties"][0]["property"], "Transparency");
    assert_eq!(details["cause"], "template");
    assert_eq!(states(&r), [ChangeState::Planned]);
    assert_eq!(r.revision_after, None);
    // 0007 rule 9: the baseline is gone, so the next write needs a fresh read, and its message
    // says so rather than that the instance was never read (Rik's macOS live run, step 1).
    let again = checked(
        a.set_properties(&transparency(0.5), None, false).await,
        false,
    );
    assert_eq!(
        again.errors[0].details.as_ref().unwrap()["reason"],
        "no_baseline"
    );
    no_baseline_message_says_read_again(&again.errors[0].message);
    a.shutdown().await;
}

#[tokio::test]
async fn write_after_someone_else_changed_it_stops_before_sending() {
    // The fake's Baseplate reads Transparency 0.5 from its second inspect on: the write's own
    // check before sending sees it differ from the read.
    let log = LogDir::new();
    let a = adapter("changing_values", &log);
    read(&a, "Workspace.Baseplate").await;
    let mut request = transparency(0.25);
    request.path = "Workspace.Baseplate".into();
    let r = checked(a.set_properties(&request, None, false).await, false);
    assert_eq!(only_error(&r), ErrorCode::StaleRevision);
    assert_eq!(r.errors[0].details.as_ref().unwrap()["cause"], "inspect");
    assert_eq!(states(&r), [ChangeState::Planned]);
    assert_eq!(log.count("tools/call execute_luau"), 0, "nothing sent");
    a.shutdown().await;
}

#[tokio::test]
async fn write_partial_is_partially_applied_with_the_rest_planned() {
    let log = LogDir::new();
    let a = adapter("write_partial", &log);
    let before = read(&a, ROUND_TRIP).await;
    let r = checked(
        a.set_properties(
            &write(vec![
                ("Anchored", PropertyValue::Bool(false)),
                ("Reflectance", PropertyValue::Number(0.25)),
                ("Transparency", PropertyValue::Number(0.5)),
            ]),
            None,
            false,
        )
        .await,
        false,
    );
    assert_eq!(r.status, Status::PartiallyApplied);
    assert_eq!(
        states(&r),
        [
            ChangeState::Verified,
            ChangeState::Planned,
            ChangeState::Planned
        ]
    );
    // 0005 rule 5: partial failure is a status plus the stopping step's error.
    assert_eq!(only_error(&r), ErrorCode::InvalidRequest);
    let details = r.errors[0].details.clone().unwrap();
    assert_eq!(details["property"], "Reflectance");
    assert_eq!(details["reason"], "step_failed");
    assert_eq!(r.revision_before, Some(before.clone()));
    let after = r.revision_after.clone().expect("something landed");
    assert_ne!(after, before);
    a.shutdown().await;
}

#[tokio::test]
async fn write_missing_property_midway_is_partially_applied() {
    // Without a write scenario the fake fails a property the instance doesn't have.
    let log = LogDir::new();
    let a = adapter("normal", &log);
    read(&a, ROUND_TRIP).await;
    let r = checked(
        a.set_properties(
            &write(vec![
                ("Anchored", PropertyValue::Bool(false)),
                ("BogusProperty", PropertyValue::Number(1.0)),
                ("Transparency", PropertyValue::Number(0.5)),
            ]),
            None,
            false,
        )
        .await,
        false,
    );
    assert_eq!(r.status, Status::PartiallyApplied);
    assert_eq!(
        states(&r),
        [
            ChangeState::Verified,
            ChangeState::Planned,
            ChangeState::Planned
        ]
    );
    assert_eq!(only_error(&r), ErrorCode::InvalidRequest);
    assert_eq!(
        r.errors[0].details.as_ref().unwrap()["property"],
        "BogusProperty"
    );
    // No baseline to compare BogusProperty with: said so.
    assert!(
        r.warnings
            .iter()
            .any(|w| w.message.contains("BogusProperty"))
    );
    a.shutdown().await;
}

#[tokio::test]
async fn write_first_step_failure_is_failed_with_everything_planned() {
    let log = LogDir::new();
    let a = adapter("write_first_fails", &log);
    let before = read(&a, ROUND_TRIP).await;
    let r = checked(
        a.set_properties(
            &write(vec![
                ("Anchored", PropertyValue::Bool(false)),
                ("Transparency", PropertyValue::Number(0.5)),
            ]),
            None,
            false,
        )
        .await,
        false,
    );
    assert_eq!(r.status, Status::Failed);
    assert_eq!(states(&r), [ChangeState::Planned, ChangeState::Planned]);
    assert_eq!(only_error(&r), ErrorCode::InvalidRequest);
    assert_eq!(r.revision_after, None);
    assert_eq!(r.acknowledgement, Acknowledgement::None);
    // Nothing landed, so the baseline still holds.
    assert_eq!(read(&a, ROUND_TRIP).await, before);
    a.shutdown().await;
}

#[tokio::test]
async fn write_timeout_after_sending_is_unknown_and_keeps_the_instance_in_doubt() {
    let log = LogDir::new();
    let a = adapter_with_timeout("write_hang", &log, Duration::from_millis(1500));
    let before = read(&a, ROUND_TRIP).await;
    let r = checked(
        a.set_properties(&transparency(0.5), None, false).await,
        false,
    );
    assert_eq!(r.status, Status::Failed);
    assert_eq!(r.errors[0].code, ErrorCode::Timeout);
    assert!(
        !r.errors[0].retriable,
        "a write that may have landed is never simply sent again (0010 rule 13)"
    );
    assert_eq!(states(&r), [ChangeState::Unknown]);
    assert_eq!(r.revision_before, Some(before));
    assert_eq!(r.revision_after, None, "R12");
    let again = checked(
        a.set_properties(&transparency(0.5), None, false).await,
        false,
    );
    assert_eq!(
        again.errors[0].details.as_ref().unwrap()["reason"],
        "in_doubt",
        "the next write waits for a read that settles the first (0010 rule 9)"
    );
    assert_eq!(log.count(LUAU_WRITE), 1, "never sent twice");
    a.shutdown().await;
}

#[tokio::test]
async fn write_lost_connection_after_sending_is_unknown() {
    let log = LogDir::new();
    let a = adapter("write_dies", &log);
    read(&a, ROUND_TRIP).await;
    let r = checked(
        a.set_properties(&transparency(0.5), None, false).await,
        false,
    );
    assert_eq!(r.status, Status::Failed);
    assert_eq!(only_error(&r), ErrorCode::NotConnected);
    assert_eq!(states(&r), [ChangeState::Unknown]);
    assert_eq!(r.revision_after, None);
    a.shutdown().await;
}

#[tokio::test]
async fn write_unreadable_answer_is_unknown() {
    let log = LogDir::new();
    let a = adapter("write_garbage", &log);
    read(&a, ROUND_TRIP).await;
    let r = checked(
        a.set_properties(&transparency(0.5), None, false).await,
        false,
    );
    assert_eq!(r.status, Status::Failed);
    assert_eq!(only_error(&r), ErrorCode::Internal);
    assert_eq!(states(&r), [ChangeState::Unknown]);
    assert_eq!(
        r.errors[0].details.as_ref().unwrap()["studio_text"],
        "this is not the template's JSON"
    );
    a.shutdown().await;
}

#[tokio::test]
async fn write_not_connected_before_running_is_planned_and_retriable() {
    // Studio answers the write with "studio_id is not connected": it never ran the chunk.
    let log = LogDir::new();
    let a = adapter("write_studio_gone", &log);
    read(&a, ROUND_TRIP).await;
    let r = checked(
        a.set_properties(&transparency(0.5), None, false).await,
        false,
    );
    assert_eq!(r.status, Status::Failed);
    assert_eq!(only_error(&r), ErrorCode::NotConnected);
    assert!(r.errors[0].retriable);
    assert_eq!(states(&r), [ChangeState::Planned]);
    assert!(
        a.revisions().is_empty(),
        "that Studio's baselines are dropped"
    );
    a.shutdown().await;
}

#[tokio::test]
async fn write_recording_unavailable_applies_nothing() {
    let log = LogDir::new();
    let a = adapter("write_recording_unavailable", &log);
    read(&a, ROUND_TRIP).await;
    let r = checked(
        a.set_properties(&transparency(0.5), None, false).await,
        false,
    );
    assert_eq!(r.status, Status::Failed);
    assert_eq!(only_error(&r), ErrorCode::CapabilityUnavailable);
    assert_eq!(
        r.errors[0].details.as_ref().unwrap()["reason"],
        "recording_unavailable"
    );
    assert_eq!(states(&r), [ChangeState::Planned]);
    a.shutdown().await;
}

#[tokio::test]
async fn write_in_the_templates_own_recording_reports_the_same() {
    // With no per-call recording open (`write_no_wrapper`), the template opens its own; the
    // result is the same as with Studio's recording (`write_ok`).
    for scenario in ["write_ok", "write_no_wrapper"] {
        let log = LogDir::new();
        let a = adapter(scenario, &log);
        let before = read(&a, ROUND_TRIP).await;
        let r = checked(
            a.set_properties(&transparency(0.5), Some(&before), false)
                .await,
            false,
        );
        assert_eq!(r.status, Status::Succeeded, "{scenario}: {r:#?}");
        assert_eq!(states(&r), [ChangeState::Verified], "{scenario}");
        assert!(r.revision_after.is_some(), "{scenario}");
        let r = checked(
            a.set_properties(
                &write(vec![("NotARealProperty", PropertyValue::Number(1.0))]),
                None,
                false,
            )
            .await,
            false,
        );
        assert_eq!(r.status, Status::Failed, "{scenario}: {r:#?}");
        assert_eq!(states(&r), [ChangeState::Planned], "{scenario}");
        a.shutdown().await;
    }
}

#[tokio::test]
async fn write_without_execute_luau_is_capability_unavailable() {
    let log = LogDir::new();
    let a = adapter("tool_missing", &log);
    read(&a, ROUND_TRIP).await;
    let r = checked(
        a.set_properties(&transparency(0.5), None, false).await,
        false,
    );
    assert_eq!(only_error(&r), ErrorCode::CapabilityUnavailable);
    let details = r.errors[0].details.clone().unwrap();
    assert_eq!(details["reason"], "contract");
    assert_eq!(details["tools"][0]["tool"], "execute_luau");
    assert_eq!(states(&r), [ChangeState::Planned]);
    a.shutdown().await;
}

#[tokio::test]
async fn write_refuses_bad_input_before_anything() {
    let log = LogDir::new();
    let a = adapter("normal", &log);
    read(&a, ROUND_TRIP).await;
    for request in [
        write(vec![]),
        write(vec![("Name", PropertyValue::String("a\0b".into()))]),
        write(vec![("Bad\nName", PropertyValue::Number(1.0))]),
    ] {
        let r = checked(a.set_properties(&request, None, false).await, false);
        assert_eq!(only_error(&r), ErrorCode::InvalidRequest, "{request:?}");
    }
    assert_eq!(log.count("tools/call execute_luau"), 0);
    a.shutdown().await;
}

#[tokio::test]
async fn write_to_the_ambiguous_twins_needs_a_read_that_is_refused() {
    let log = LogDir::new();
    let a = adapter("normal", &log);
    let mut request = transparency(0.5);
    request.path = "Workspace.FixtureLab.Twins.Twin".into();
    let r = checked(a.set_properties(&request, None, false).await, false);
    assert_eq!(only_error(&r), ErrorCode::StaleRevision);
    a.shutdown().await;
}

// ---------------------------------------------------------------------------------------------
// The instance changed under the write (0007 rules 8–11). Before sending, nothing is sent; once
// the template refused, nothing was applied; a failed readback leaves the changes synced.
// ---------------------------------------------------------------------------------------------

/// Reads RoundTrip, writes Transparency 0.5, and checks the write failed with `code` and
/// `reason` (for `stale_revision`, the conflict report's `cause`, its reason
/// `instance_replaced`), every change `planned` and no `revision_after`.
async fn refused_write(
    scenario: &str,
    code: ErrorCode,
    reason: &str,
    luau_calls: usize,
) -> (LogDir, StudioAdapter) {
    let log = LogDir::new();
    let a = adapter(scenario, &log);
    let before = read(&a, ROUND_TRIP).await;
    let r = checked(
        a.set_properties(&transparency(0.5), Some(&before), false)
            .await,
        false,
    );
    assert_eq!(r.status, Status::Failed, "{scenario}: {r:#?}");
    assert_eq!(only_error(&r), code, "{scenario}");
    let details = r.errors[0].details.as_ref().unwrap();
    if code == ErrorCode::StaleRevision {
        assert_eq!(details["reason"], "instance_replaced", "{scenario}");
        assert_eq!(details["cause"], reason, "{scenario}");
    } else {
        assert_eq!(details["reason"], reason, "{scenario}");
    }
    assert_eq!(states(&r), [ChangeState::Planned], "{scenario}");
    assert_eq!(r.revision_before, Some(before), "{scenario}");
    assert_eq!(r.revision_after, None, "{scenario}");
    assert_eq!(r.acknowledgement, Acknowledgement::None, "{scenario}");
    assert_eq!(log.count(LUAU_WRITE), luau_calls, "{scenario}");
    assert_eq!(
        log.count("tools/call execute_luau"),
        luau_calls,
        "{scenario}"
    );
    (log, a)
}

/// The next write gets `no_baseline`: the baseline was dropped (0007 rule 9).
async fn baseline_dropped(a: &StudioAdapter) {
    let again = checked(
        a.set_properties(&transparency(0.5), None, false).await,
        false,
    );
    assert_eq!(
        again.errors[0].details.as_ref().unwrap()["reason"],
        "no_baseline"
    );
    no_baseline_message_says_read_again(&again.errors[0].message);
}

/// The `no_baseline` message covers a dropped baseline as well as no read at all, and says to
/// read again (Rik's macOS live run, step 1 note: "hasn't read … yet" after a conflict misled).
fn no_baseline_message_says_read_again(message: &str) {
    assert!(!message.contains("yet"), "{message}");
    assert!(
        message.contains("hasn't read it in this daemon run"),
        "{message}"
    );
    assert!(
        message.contains("dropped that read after a conflict or after losing the Studio"),
        "{message}"
    );
    assert!(
        message.contains("Read it again with studio.read"),
        "{message}"
    );
}

#[tokio::test]
async fn write_to_a_recreated_instance_is_unique_id_changed_and_sends_nothing() {
    // Same path and class, another uniqueId: the only guard against writing to a re-created
    // instance, since the template finds it by path and class.
    let (_log, a) = refused_write(
        "write_recreated",
        ErrorCode::StaleRevision,
        "unique_id_changed",
        0,
    )
    .await;
    baseline_dropped(&a).await;
    a.shutdown().await;
}

#[tokio::test]
async fn write_to_an_instance_of_another_class_is_class_changed_and_sends_nothing() {
    let (_log, a) = refused_write(
        "write_class_changed",
        ErrorCode::StaleRevision,
        "class_changed",
        0,
    )
    .await;
    baseline_dropped(&a).await;
    a.shutdown().await;
}

#[tokio::test]
async fn write_to_a_deleted_instance_is_instance_gone_and_sends_nothing() {
    let (_log, a) = refused_write(
        "write_instance_gone",
        ErrorCode::StaleRevision,
        "instance_gone",
        0,
    )
    .await;
    baseline_dropped(&a).await;
    a.shutdown().await;
}

#[tokio::test]
async fn write_to_an_instance_without_a_unique_id_is_not_writable_and_sends_nothing() {
    let log = LogDir::new();
    let a = adapter("no_unique_id", &log);
    let read = a
        .read(&ReadRequest {
            since_revision: None,
            studio_id: STUDIO.into(),
            path: ROUND_TRIP.into(),
            properties: None,
        })
        .await
        .expect("an instance without a uniqueId can still be read");
    assert_eq!(read.unique_id, None);
    assert_eq!(
        read.resource.id.as_str(),
        "<studio-id-1>:path=Workspace.FixtureLab.RoundTrip"
    );
    let calls = log.lines().len();
    let r = checked(
        a.set_properties(&transparency(0.5), None, false).await,
        false,
    );
    assert_eq!(r.status, Status::Failed);
    assert_eq!(only_error(&r), ErrorCode::InvalidRequest);
    assert_eq!(
        r.errors[0].details.as_ref().unwrap()["reason"],
        "no_unique_id"
    );
    assert!(r.changes.is_empty(), "no studio_property resource to name");
    assert_eq!(r.revision_before, None);
    assert_eq!(log.lines().len(), calls, "nothing sent at all");
    a.shutdown().await;
}

#[tokio::test]
async fn write_the_template_refuses_applies_nothing() {
    for (scenario, code, reason) in [
        (
            "write_refuses_not_found",
            ErrorCode::StaleRevision,
            "not_found",
        ),
        (
            "write_refuses_class_mismatch",
            ErrorCode::StaleRevision,
            "class_mismatch",
        ),
        (
            "write_refuses_ambiguous",
            ErrorCode::StaleRevision,
            "ambiguous",
        ),
    ] {
        let (_log, a) = refused_write(scenario, code, reason, 1).await;
        baseline_dropped(&a).await;
        a.shutdown().await;
    }
}

#[tokio::test]
async fn write_with_no_step_applied_or_failed_is_internal_and_keeps_the_baseline() {
    let (log, a) = refused_write("write_no_steps", ErrorCode::Internal, "no_steps", 1).await;
    // Nothing landed, so the baseline still holds and the next write goes through to Studio.
    let again = checked(
        a.set_properties(&transparency(0.5), None, false).await,
        false,
    );
    assert_ne!(
        again.errors[0].details.as_ref().unwrap()["reason"],
        "no_baseline"
    );
    assert_eq!(log.count(LUAU_WRITE), 2, "the second write was sent");
    assert_eq!(log.count("tools/call execute_luau"), 2);
    a.shutdown().await;
}

#[tokio::test]
async fn write_whose_readback_fails_or_finds_another_instance_stays_synced() {
    for (scenario, says) in [
        ("write_readback_gone", "failed"),
        ("write_readback_other", "found another instance"),
    ] {
        let log = LogDir::new();
        let a = adapter(scenario, &log);
        let before = read(&a, ROUND_TRIP).await;
        let r = checked(
            a.set_properties(&transparency(0.5), Some(&before), false)
                .await,
            false,
        );
        // The template applied it and read it back: synced, never verified (0007 rule 11).
        assert_eq!(r.status, Status::Succeeded, "{scenario}: {r:#?}");
        assert_eq!(states(&r), [ChangeState::Synced], "{scenario}");
        assert_eq!(
            r.acknowledgement,
            Acknowledgement::Destination,
            "{scenario}"
        );
        assert!(r.revision_after.is_some(), "{scenario}");
        assert_eq!(r.warnings.len(), 1, "{scenario}: {:?}", r.warnings);
        assert!(r.warnings[0].message.contains(says), "{scenario}");
        assert_eq!(log.count(LUAU_WRITE), 1, "{scenario}");
        assert_eq!(log.count("tools/call inspect_instance"), 3, "{scenario}");
        a.shutdown().await;
    }
}

#[tokio::test]
async fn write_with_the_value_precheck_skipped_is_caught_by_the_template() {
    // What live_template_conflict does on real Studio: the Baseplate changes in the world after
    // the read, the write's own value check is skipped, so the template's baseline check finds
    // it (the fake emulates that check). Nothing is applied.
    let log = LogDir::new();
    let a = adapter("changing_values", &log);
    read(&a, "Workspace.Baseplate").await;
    betterstudio_adapter_studio::test_support::skip_value_precheck(&a, true);
    let mut request = transparency(0.25);
    request.path = "Workspace.Baseplate".into();
    let r = checked(a.set_properties(&request, None, false).await, false);
    assert_eq!(r.status, Status::Failed);
    assert_eq!(only_error(&r), ErrorCode::StaleRevision);
    let details = r.errors[0].details.clone().unwrap();
    assert_eq!(details["cause"], "template");
    assert_eq!(details["properties"][0]["live"], json!(0.5));
    assert_eq!(states(&r), [ChangeState::Planned]);
    assert_eq!(log.count(LUAU_WRITE), 1);
    a.shutdown().await;
}

#[tokio::test]
async fn a_typed_property_changed_since_the_read_is_a_conflict() {
    // The fake's Baseplate gets another Size and CFrame position from its second inspect on.
    // With the adapter's check before sending, that check finds it and nothing is sent; with
    // the check skipped, the template's baseline check (emulated by the fake) finds it.
    let size = PropertyValue::Typed(TypedValue::Vector3 {
        x: 4.0,
        y: 4.0,
        z: 4.0,
    });
    let cframe = PropertyValue::Typed(TypedValue::CFrame {
        position: [0.0, 10.0, 0.0],
        rotation: [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0],
    });
    let size_live = json!({ "type": "Vector3", "x": 2048.0, "y": 20.0, "z": 2048.0 });
    let cframe_live = json!({
        "type": "CFrame",
        "position": [0.0, -6.0, 0.0],
        "rotation": [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0],
    });
    for (property, value, live) in [("Size", size, size_live), ("CFrame", cframe, cframe_live)] {
        for (skip, found_by, luau_calls) in [(false, "inspect", 0), (true, "template", 1)] {
            let label = format!("{property}, found by {found_by}");
            let log = LogDir::new();
            let a = adapter("changing_values", &log);
            read(&a, "Workspace.Baseplate").await;
            betterstudio_adapter_studio::test_support::skip_value_precheck(&a, skip);
            let mut request = write(vec![(property, value.clone())]);
            request.path = "Workspace.Baseplate".into();
            let r = checked(a.set_properties(&request, None, false).await, false);
            assert_eq!(r.status, Status::Failed, "{label}: {r:#?}");
            assert_eq!(only_error(&r), ErrorCode::StaleRevision, "{label}");
            let details = r.errors[0].details.clone().unwrap();
            assert_eq!(details["reason"], "values_changed", "{label}");
            assert_eq!(details["cause"], found_by, "{label}");
            assert_eq!(details["properties"][0]["property"], property, "{label}");
            assert!(
                betterstudio_adapter_studio::luau::same(&details["properties"][0]["live"], &live),
                "{label}: {details:#}"
            );
            assert_eq!(states(&r), [ChangeState::Planned], "{label}");
            assert_eq!(r.revision_after, None, "{label}");
            assert_eq!(log.count(LUAU_WRITE), luau_calls, "{label}");
            assert_eq!(log.count("tools/call execute_luau"), luau_calls, "{label}");
            a.shutdown().await;
        }
    }
}

/// Asserts `r` is the refusal of a script's `Source` or `LinkedSource` (Rik's call,
/// 2026-12-15): `failed`, `permission_denied`, naming the property and the reason.
fn source_refused(r: &OperationResult, property: &str) {
    assert_eq!(r.status, Status::Failed, "{r:#?}");
    assert_eq!(only_error(r), ErrorCode::PermissionDenied);
    assert!(!r.errors[0].retriable);
    assert!(
        r.errors[0].message.contains("sync.write_script"),
        "{}",
        r.errors[0].message
    );
    let details = r.errors[0].details.as_ref().unwrap();
    assert_eq!(details["reason"], "script_source_until_1_6");
    assert_eq!(details["property"], property);
    assert_eq!(details["path"], ROUND_TRIP);
    assert_eq!(r.revision_after, None);
}

#[tokio::test]
async fn write_naming_source_is_permission_denied_and_calls_nothing() {
    let log = LogDir::new();
    let a = adapter("normal", &log);
    let current = read(&a, ROUND_TRIP).await;
    let calls = log.lines().len();
    let request = write(vec![
        ("Source", PropertyValue::String("print('hi')".into())),
        ("Transparency", PropertyValue::Number(0.5)),
    ]);
    for dry_run in [false, true] {
        let r = checked(a.set_properties(&request, None, dry_run).await, dry_run);
        source_refused(&r, "Source");
        // Every change is planned: nothing was sent, so nothing landed.
        assert_eq!(states(&r), [ChangeState::Planned, ChangeState::Planned]);
        assert_eq!(r.revision_before.as_ref(), Some(&current));
    }
    // Any spelling of the name is refused the same way.
    let r = checked(
        a.set_properties(
            &write(vec![("source", PropertyValue::String(String::new()))]),
            None,
            false,
        )
        .await,
        false,
    );
    source_refused(&r, "source");
    // No inspect_instance, no execute_luau: not one request after the read.
    assert_eq!(log.lines().len(), calls, "{:#?}", log.lines());
    // The baseline is untouched, so the same instance still writes.
    let r = checked(
        a.set_properties(&transparency(0.5), Some(&current), false)
            .await,
        false,
    );
    assert_eq!(r.status, Status::Succeeded, "{r:#?}");
    a.shutdown().await;
}

#[tokio::test]
async fn write_naming_source_without_a_read_is_permission_denied_and_starts_nothing() {
    let log = LogDir::new();
    let a = adapter("normal", &log);
    let r = checked(
        a.set_properties(
            &write(vec![("Source", PropertyValue::String("--".into()))]),
            None,
            false,
        )
        .await,
        false,
    );
    source_refused(&r, "Source");
    assert!(r.changes.is_empty(), "no instance known, so no change");
    assert!(log.lines().is_empty(), "{:#?}", log.lines());
    a.shutdown().await;
}

#[tokio::test]
async fn write_naming_linked_source_is_permission_denied_and_calls_nothing() {
    // Rik's call (2026-12-15): LinkedSource is refused like Source until script sync (1.6).
    let log = LogDir::new();
    let a = adapter("normal", &log);
    let current = read(&a, ROUND_TRIP).await;
    let calls = log.lines().len();
    let request = write(vec![
        (
            "LinkedSource",
            PropertyValue::String("rbxassetid://1".into()),
        ),
        ("Transparency", PropertyValue::Number(0.5)),
    ]);
    for dry_run in [false, true] {
        let r = checked(a.set_properties(&request, None, dry_run).await, dry_run);
        source_refused(&r, "LinkedSource");
        // Every change is planned: nothing was sent, so nothing landed.
        assert_eq!(states(&r), [ChangeState::Planned, ChangeState::Planned]);
        assert_eq!(r.revision_before.as_ref(), Some(&current));
    }
    // Any spelling of the name is refused the same way.
    let r = checked(
        a.set_properties(
            &write(vec![("linkedsource", PropertyValue::String(String::new()))]),
            None,
            false,
        )
        .await,
        false,
    );
    source_refused(&r, "linkedsource");
    // No inspect_instance, no execute_luau: not one request after the read.
    assert_eq!(log.lines().len(), calls, "{:#?}", log.lines());
    // The baseline is untouched, so the same instance still writes.
    let r = checked(
        a.set_properties(&transparency(0.5), Some(&current), false)
            .await,
        false,
    );
    assert_eq!(r.status, Status::Succeeded, "{r:#?}");
    a.shutdown().await;
}
