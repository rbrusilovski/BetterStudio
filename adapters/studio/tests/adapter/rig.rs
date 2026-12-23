//! `rig.inspect`'s Studio side against the fake Studio (roadmap 2A). What the fake answers is in
//! `tests/support/fake_rig.rs`; what a rig's faults are is tested in `toolkit/src/rig/tests.rs`.

use std::path::Path;
use std::time::{Duration, Instant};

use betterstudio_adapter_studio::rig::{RigRead, RigRequest};
use betterstudio_adapter_studio::test_support::{connection, cut_next_call, linger};
use betterstudio_adapter_studio::{StudioAdapter, StudioTool};
use betterstudio_protocol::{ErrorCode, OperationError, digest::sha256_hex};
use betterstudio_toolkit::rig::{FaultKind, JointType, Rig};

use crate::support::{LogDir, STUDIO, adapter, adapter_with_timeout, patient_adapter};

const CRANE: &str = "Workspace.BetterStudioTestRigs.クレーン v1.2";

fn at(path: &str) -> RigRequest {
    RigRequest {
        studio_id: STUDIO.into(),
        path: path.into(),
    }
}

async fn read(a: &StudioAdapter, path: &str) -> Result<(RigRead, Rig), OperationError> {
    let read = a.inspect_rig(&at(path), &|| false).await?;
    let rig = read.judge(&at(path))?;
    Ok((read, rig))
}

/// The error's reason, or "" for one without, such as a call that ran out of time.
fn reason(err: &OperationError) -> &str {
    let details = err.details.as_ref();
    details.and_then(|d| d["reason"].as_str()).unwrap_or("")
}

#[tokio::test]
async fn a_rig_is_read_in_one_call_and_named_with_its_place() {
    let log = LogDir::new();
    let a = patient_adapter("cloud", &log);
    let (crane, rig) = read(&a, CRANE).await.unwrap();
    assert_eq!(crane.path, CRANE);
    assert_eq!(crane.class_name, "Model");
    assert_eq!(crane.place.name, "fixture-run-a.rbxlx");
    assert_eq!(crane.place.place_id, Some(123_456_789));
    assert_eq!(crane.studio_build.as_deref(), Some("0.751.0.7511598"));
    assert!(crane.read_at.ends_with('Z'));
    assert!(!crane.in_playtest);
    assert!(rig.is_rig && rig.faults.is_empty());
    let types: Vec<_> = rig.joints.iter().map(|j| j.kind).collect();
    assert_eq!(types.len(), 3);
    assert!(types.contains(&JointType::AnimationConstraint));
    // One call, so all of it was true at one moment.
    assert_eq!(log.count("tools/call execute_luau"), 1);

    let broken = "Workspace.BetterStudioTestRigs.Broken.wrong_parts";
    let faults = read(&a, broken).await.unwrap().1.faults;
    assert!(faults.iter().any(|f| f.kind == FaultKind::WrongParts));
    a.shutdown().await;
}

#[tokio::test]
async fn a_playtest_doesnt_change_which_place_is_read_and_is_said() {
    let log = LogDir::new();
    let a = patient_adapter("playtest=already", &log);
    let (crane, rig) = read(&a, CRANE).await.unwrap();
    assert!(crane.in_playtest && rig.is_rig);
    a.shutdown().await;
}

#[tokio::test]
async fn what_it_cant_read_is_refused_or_fails_with_its_reason() {
    let refused = ErrorCode::InvalidRequest;
    let unable = ErrorCode::CapabilityUnavailable;
    for (scenario, path, code, why) in [
        ("normal", "Workspace.Nowhere", refused, "not_found"),
        ("rig=ambiguous", CRANE, refused, "ambiguous_path"),
        ("rig=too_large", CRANE, refused, "too_large"),
        ("rig=too_long", CRANE, refused, "too_long"),
        ("rig=not_edit", CRANE, unable, "unexpected_reply"),
        ("rig=error", CRANE, unable, "unexpected_reply"),
        ("rig=garbled", CRANE, unable, "unexpected_reply"),
        ("playtest=silent", CRANE, unable, "studio_busy"),
        (
            "no_studios",
            CRANE,
            ErrorCode::NotConnected,
            "studio_not_listed",
        ),
    ] {
        let log = LogDir::new();
        let a = patient_adapter(scenario, &log);
        let err = read(&a, path).await.expect_err(scenario);
        assert_eq!((err.code, reason(&err)), (code, why), "{scenario}: {err:?}");
        // The place's and Studio's words are data: never in the message.
        for word in ["クレーン", "Nowhere", "The fake"] {
            assert!(!err.message.contains(word), "{scenario}: {err:?}");
        }
        a.shutdown().await;
    }
}

#[tokio::test]
async fn it_stops_when_asked_while_studio_is_still_silent() {
    let log = LogDir::new();
    let a = adapter("never_answer=1:execute_luau", &log);
    let started = Instant::now();
    let asked = || log.count("luau inspect_rig") > 0;
    let err = a.inspect_rig(&at(CRANE), &asked).await.unwrap_err();
    assert_eq!(err.code, ErrorCode::Cancelled, "{err:?}");
    assert!(started.elapsed() < Duration::from_secs(4));
    a.shutdown().await;
}

/// The readings the tests use must be what this template, these rigs and this stand-in give. When this
/// fails, make them again: `fixtures/rigs/README.md` says how.
#[test]
fn the_readings_are_from_the_template_as_it_is_now() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let read = |file: &str| std::fs::read_to_string(root.join(file)).unwrap();
    let sources: serde_json::Value =
        serde_json::from_str(&read("fixtures/rigs/sources.json")).unwrap();
    for file in [
        "adapters/studio/luau/inspect_rig.luau",
        "fixtures/rigs/build-test-rigs.luau",
        "fixtures/rigs/standin.luau",
    ] {
        let sum = sha256_hex(read(file).replace("\r\n", "\n").as_bytes());
        let name = file.rsplit('/').next().unwrap();
        assert_eq!(
            sources[name], sum,
            "{file} changed after the readings were made"
        );
    }
}

/// An answer names a server that BetterStudio no longer uses and that still runs, also when it was
/// starting for the call that was cancelled.
#[tokio::test]
async fn a_read_cancelled_while_its_server_starts_warns_of_it() {
    let log = LogDir::new();
    let a = adapter_with_timeout("slow_start_ms=60000", &log, Duration::from_secs(60));
    linger(connection(&a), Duration::from_secs(4));
    let started = || log.count("initialize") == 1;
    let err = a.inspect_rig(&at(CRANE), &started).await.unwrap_err();
    assert_eq!(reason(&err), "inspect_stopped", "{err:?}");
    assert_eq!(a.servers_slow_to_exit(), [log.pids()[0]]);
    a.shutdown().await;
}

/// Its first call loses the server, and it waits for the exit when it is cancelled.
#[tokio::test]
async fn a_read_cancelled_while_its_server_exits_warns_of_it() {
    let log = LogDir::new();
    let a = adapter_with_timeout("normal", &log, Duration::from_secs(60));
    connection(&a).server_info().await.unwrap();
    linger(connection(&a), Duration::from_secs(4));
    cut_next_call(&a, StudioTool::ListRobloxStudios, Duration::ZERO);
    let lost = std::cell::OnceCell::new();
    let stopped = || {
        log.count("tools/call list_roblox_studios") == 1
            && lost.get_or_init(Instant::now).elapsed() > Duration::from_millis(200)
    };
    let err = a.inspect_rig(&at(CRANE), &stopped).await.unwrap_err();
    assert_eq!(reason(&err), "inspect_stopped", "{err:?}");
    assert_eq!(a.servers_slow_to_exit(), [log.pids()[0]]);
    a.shutdown().await;
}

#[tokio::test]
async fn a_cancelled_read_warns_of_no_server_that_goes_at_once() {
    // On a busy machine one can take over 0.1 s now and then.
    for tries_left in (0..5).rev() {
        let log = LogDir::new();
        let a = adapter_with_timeout("slow_start_ms=60000", &log, Duration::from_secs(60));
        linger(connection(&a), Duration::from_millis(20));
        let started = || log.count("initialize") == 1;
        a.inspect_rig(&at(CRANE), &started).await.unwrap_err();
        if a.servers_slow_to_exit().is_empty() {
            assert!(!log.runs(log.pids()[0]), "nothing said that it still runs");
            return;
        }
        assert!(tries_left > 0, "it always warned");
    }
}
