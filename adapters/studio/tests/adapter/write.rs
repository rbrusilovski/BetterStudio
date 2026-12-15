//! Phase 4.2: property writes against the fake server. The fake answers the write template with
//! canned JSON (it can't run Luau), so these prove the Rust side only; stage 6 proves the Luau.
//! Every result is checked with `OperationResult::validate()`.

use std::collections::BTreeMap;
use std::time::Duration;

use betterstudio_adapter_studio::luau::{PropertyValue, TypedValue};
use betterstudio_adapter_studio::{ReadRequest, SetPropertiesRequest, StudioAdapter, WriteOutcome};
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
    }
}

fn transparency(t: f64) -> SetPropertiesRequest {
    write(vec![("Transparency", PropertyValue::Number(t))])
}

async fn read(a: &StudioAdapter, path: &str) -> Revision {
    a.read(&ReadRequest {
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
    assert_eq!(details["reason"], "conflict");
    assert_eq!(details["conflicts"][0]["property"], "Transparency");
    assert_eq!(details["found_by"], "template");
    assert_eq!(states(&r), [ChangeState::Planned]);
    assert_eq!(r.revision_after, None);
    // 0007 rule 9: the baseline is gone, so the next write needs a fresh read.
    let again = checked(
        a.set_properties(&transparency(0.5), None, false).await,
        false,
    );
    assert_eq!(
        again.errors[0].details.as_ref().unwrap()["reason"],
        "no_baseline"
    );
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
    assert_eq!(r.errors[0].details.as_ref().unwrap()["found_by"], "inspect");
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
async fn write_timeout_after_sending_is_unknown_and_drops_the_baseline() {
    let log = LogDir::new();
    let a = adapter_with_timeout("write_hang", &log, Duration::from_millis(1500));
    let before = read(&a, ROUND_TRIP).await;
    let r = checked(
        a.set_properties(&transparency(0.5), None, false).await,
        false,
    );
    assert_eq!(r.status, Status::Failed);
    assert_eq!(only_error(&r), ErrorCode::Timeout);
    assert!(r.errors[0].retriable);
    assert_eq!(states(&r), [ChangeState::Unknown]);
    assert_eq!(r.revision_before, Some(before));
    assert_eq!(r.revision_after, None, "R12");
    let again = checked(
        a.set_properties(&transparency(0.5), None, false).await,
        false,
    );
    assert_eq!(
        again.errors[0].details.as_ref().unwrap()["reason"],
        "no_baseline",
        "the next write needs a fresh read"
    );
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
