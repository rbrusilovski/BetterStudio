//! `studio.run_tests` against the fake Studio (roadmap 1.9, decision 0013 rules 2 to 5): the
//! fixture's own unit tests in a playtest BetterStudio starts and always stops. The fake plays the
//! replies recorded on a real Studio (`tests/fixtures/replies/playtest-windows.json`) and judges the
//! five tests from the text `ServerScriptService.FixtureDoorLogic` holds.

use std::time::{Duration, Instant};

use betterstudio_adapter_studio::StudioAdapter;
use betterstudio_adapter_studio::playtest::{
    CaseOutcome, PlaytestEnd, RunTestsRequest, TestsOutcome, TestsRun,
};
use betterstudio_adapter_studio::probe::{Readiness, UnavailableReason};
use betterstudio_protocol::{ErrorCode, OperationError};
use serde_json::{Value, json};

use crate::support::{
    LogDir, STUDIO, adapter, adapter_with_sync, adapter_with_timeout, fixtures, world_config,
};

const BOUNDARY: &str = "FixtureDoorLogic_Test > canUse allows the boundary distance";

async fn run(a: &StudioAdapter) -> Result<TestsRun, OperationError> {
    let request = RunTestsRequest {
        studio_id: STUDIO.into(),
    };
    a.run_tests(&request, false).await
}

fn reason(err: &OperationError) -> &str {
    err.details.as_ref().unwrap()["reason"].as_str().unwrap()
}

/// The lines the fake logged that show the order of work: its tool calls, the tests, and each
/// real change of mode.
fn steps(log: &LogDir) -> Vec<String> {
    log.lines()
        .into_iter()
        .filter(|l| {
            l.starts_with("tools/call ") || l.starts_with("luau ") || l.starts_with("play ")
        })
        .collect()
}

/// The fixture's own `FixtureDoorLogic` source, as recorded.
fn door_logic() -> String {
    let file = fixtures().join("replies/inspect-scripts-macos.json");
    let recorded: Value = serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
    recorded["replies"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| serde_json::from_str::<Value>(r["text"].as_str().unwrap()).unwrap())
        .find(|v| v["path"] == "ServerScriptService.FixtureDoorLogic")
        .unwrap()["properties"]["Source"]
        .as_str()
        .unwrap()
        .to_string()
}

/// An adapter whose fake Studio got `source` as `FixtureDoorLogic` from its sync tool.
fn adapter_with_door_logic(source: &str, log: &LogDir, dir: &tempfile::TempDir) -> StudioAdapter {
    std::fs::write(dir.path().join("FixtureDoorLogic.luau"), source).unwrap();
    let mapping = dir.path().join("sync.json");
    let scripts = json!([{ "studio_path": "ServerScriptService.FixtureDoorLogic",
                           "file": "FixtureDoorLogic.luau", "class_name": "ModuleScript" }]);
    let text = json!({ "project": dir.path(), "scripts": scripts }).to_string();
    std::fs::write(&mapping, text).unwrap();
    adapter_with_sync("normal", log, &mapping)
}

#[tokio::test]
async fn the_fixtures_tests_pass_and_studio_is_back_in_edit() {
    let log = LogDir::new();
    let a = adapter("normal", &log);
    let done = run(&a).await.unwrap();
    let out = &done.output;
    assert_eq!(out.outcome, TestsOutcome::Pass);
    assert_eq!((out.run, out.passed, out.failed), (5, 5, 0));
    assert_eq!(out.cases.len(), 5);
    assert!(out.cases.iter().all(|c| c.outcome == CaseOutcome::Pass));
    assert_eq!(out.cases[2].name, BOUNDARY);
    assert_eq!(out.cases[2].message, None);
    assert_eq!(out.place_name.as_deref(), Some("fixture-run-a.rbxlx"));
    assert_eq!(out.fixture_version.as_deref(), Some("fixture-place/1"));
    assert_eq!(out.playtest, PlaytestEnd::Stopped);
    assert!(done.warnings.is_empty(), "{:?}", done.warnings);
    // The checks come before the start, and Studio is asked for its mode after the stop. (The
    // list may be asked twice in a row at first: a new server process is asked whether Studio has
    // attached before its first execute_luau, decision 0010 rule 11.)
    let mut order = steps(&log);
    order.dedup();
    assert_eq!(
        order,
        [
            "tools/call list_roblox_studios",
            "tools/call execute_luau",
            "tools/call start_stop_play",
            "play started",
            "tools/call execute_luau",
            "luau run_tests",
            "tools/call start_stop_play",
            "play stopped",
            "tools/call list_roblox_studios",
        ]
    );
    a.shutdown().await;
}

#[tokio::test]
async fn a_failed_test_is_a_fail_that_names_its_case() {
    let (log, dir) = (LogDir::new(), tempfile::tempdir().unwrap());
    let source = door_logic();
    let bug = source.replace("<= maxDistance", "< maxDistance");
    assert_ne!(bug, source, "the bug is planted");
    let a = adapter_with_door_logic(&bug, &log, &dir);
    let done = run(&a).await.unwrap();
    let out = &done.output;
    assert_eq!(out.outcome, TestsOutcome::Fail);
    assert_eq!((out.run, out.passed, out.failed), (5, 4, 1));
    let failed: Vec<_> = out
        .cases
        .iter()
        .filter(|c| c.outcome == CaseOutcome::Fail)
        .collect();
    assert_eq!(failed.len(), 1);
    assert_eq!(failed[0].name, BOUNDARY);
    let message = failed[0].message.as_deref().unwrap();
    assert!(message.ends_with("expected a truthy value, got false"));
    assert_eq!(done.warnings.len(), 1, "{:?}", done.warnings);
    let warning = &done.warnings[0].message;
    assert!(warning.contains("1 of 5 tests failed"), "{warning}");
    assert!(warning.contains(BOUNDARY), "{warning}");
    assert_eq!(out.playtest, PlaytestEnd::Stopped);
    a.shutdown().await;
}

#[tokio::test]
async fn a_script_that_doesnt_load_is_a_fail() {
    let (log, dir) = (LogDir::new(), tempfile::tempdir().unwrap());
    let a = adapter_with_door_logic("this isn't Luau", &log, &dir);
    let out = run(&a).await.unwrap().output;
    assert_eq!(out.outcome, TestsOutcome::Fail);
    assert_eq!(out.cases[0].name, "FixtureDoorLogic_Test > (loading)");
    a.shutdown().await;
}

#[tokio::test]
async fn a_playtest_someone_else_started_is_refused_and_left_alone() {
    let log = LogDir::new();
    let a = adapter("normal,playtest=already", &log);
    let err = run(&a).await.unwrap_err();
    assert_eq!(err.code, ErrorCode::CapabilityUnavailable);
    assert_eq!(reason(&err), "playtest_running");
    assert!(err.retriable);
    assert_eq!(steps(&log), ["tools/call list_roblox_studios"]);
    a.shutdown().await;
}

#[tokio::test]
async fn only_a_fixture_copy_is_ever_played() {
    // Another game; the fixture's original, which nobody may test in; and a game that only took a
    // copy's name.
    for scenario in ["not_fixture", "normal,place=fixture-place.rbxlx"] {
        let log = LogDir::new();
        let a = adapter(scenario, &log);
        let err = run(&a).await.unwrap_err();
        assert_eq!(err.code, ErrorCode::PermissionDenied, "{scenario}");
        assert_eq!(reason(&err), "not_a_fixture", "{scenario}");
        assert!(!err.retriable);
        assert_eq!(log.count("tools/call start_stop_play"), 0, "{scenario}");
        a.shutdown().await;
    }
}

#[tokio::test]
async fn a_studio_that_isnt_open_is_not_connected() {
    for (scenario, id) in [("no_studios", STUDIO), ("normal", "no-such-studio")] {
        let log = LogDir::new();
        let a = adapter(scenario, &log);
        let request = RunTestsRequest {
            studio_id: id.into(),
        };
        let err = a.run_tests(&request, false).await.unwrap_err();
        assert_eq!(err.code, ErrorCode::NotConnected, "{scenario} {id}");
        assert_eq!(log.count("tools/call start_stop_play"), 0);
        a.shutdown().await;
    }
}

#[tokio::test]
async fn a_start_that_fails_is_followed_by_a_stop() {
    let log = LogDir::new();
    let a = adapter("normal,playtest=never_starts", &log);
    let err = run(&a).await.unwrap_err();
    assert_eq!(err.code, ErrorCode::CapabilityUnavailable);
    assert_eq!(log.count("luau run_tests"), 0);
    assert_eq!(log.count("tools/call start_stop_play"), 2);
    a.shutdown().await;
}

#[tokio::test]
async fn tests_that_hang_time_out_and_the_playtest_is_stopped() {
    let log = LogDir::new();
    let config = world_config("normal,playtest=hang", &log, Duration::from_secs(1));
    let a = StudioAdapter::new(config);
    let started = Instant::now();
    let err = run(&a).await.unwrap_err();
    assert_eq!(err.code, ErrorCode::Timeout);
    assert_eq!(reason(&err), "tests_timed_out");
    assert!(err.retriable);
    assert!(err.details.as_ref().unwrap().get("playtest").is_none());
    assert!(started.elapsed() < Duration::from_secs(5));
    // The hung server was stopped with the playtest still on; a new one stopped it.
    assert_eq!(log.count("started"), 2);
    assert_eq!(log.count("play stopped"), 1);
    assert_eq!(log.count("luau run_tests"), 1, "never run twice");
    a.shutdown().await;
    log.assert_all_gone();
}

#[tokio::test]
async fn studios_server_dying_mid_run_still_stops_the_playtest() {
    let log = LogDir::new();
    let config = world_config("normal,playtest=die", &log, Duration::from_secs(5));
    let a = StudioAdapter::new(config);
    let err = run(&a).await.unwrap_err();
    assert_eq!(err.code, ErrorCode::NotConnected);
    assert_eq!(log.count("play stopped"), 1);
    assert_eq!(log.count("luau run_tests"), 1, "never run twice");
    a.shutdown().await;
    log.assert_all_gone();
}

#[tokio::test]
async fn a_person_pressing_stop_is_said_to_be_that() {
    let log = LogDir::new();
    let a = adapter("normal,playtest=person_stops", &log);
    let err = run(&a).await.unwrap_err();
    assert_eq!(err.code, ErrorCode::CapabilityUnavailable);
    assert_eq!(reason(&err), "playtest_ended");
    assert!(err.retriable);
    a.shutdown().await;
}

#[tokio::test]
async fn a_playtest_that_wont_stop_is_reported() {
    // Studio's own "Game Stopped" doesn't settle it: the mode does.
    for how in ["stop_fails", "stop_ignored"] {
        let log = LogDir::new();
        let a = adapter(&format!("normal,playtest={how}"), &log);
        let done = run(&a).await.unwrap();
        assert_eq!(done.output.outcome, TestsOutcome::Pass, "{how}");
        assert_eq!(done.output.playtest, PlaytestEnd::LeftRunning, "{how}");
        let said = done
            .warnings
            .iter()
            .any(|w| w.message.contains("press Stop"));
        assert!(said, "{how}: {:?}", done.warnings);
        assert!(log.count("tools/call start_stop_play") >= 3, "tried again");
        a.shutdown().await;
    }
    // The same when the run itself failed: the error says so too.
    let log = LogDir::new();
    let a = adapter("normal,playtest=runner_errors,playtest=stop_fails", &log);
    let err = run(&a).await.unwrap_err();
    assert_eq!(err.details.as_ref().unwrap()["playtest"], "left_running");
    assert!(err.message.contains("press Stop"), "{}", err.message);
    a.shutdown().await;
}

#[tokio::test]
async fn a_runner_that_is_missing_or_broken_is_an_error_never_a_pass() {
    for (how, code, why) in [
        ("no_runner", ErrorCode::InvalidRequest, "no_test_runner"),
        (
            "runner_errors",
            ErrorCode::CapabilityUnavailable,
            "test_runner_failed",
        ),
        (
            "bad_counts",
            ErrorCode::CapabilityUnavailable,
            "test_runner_failed",
        ),
    ] {
        let log = LogDir::new();
        let a = adapter(&format!("normal,playtest={how}"), &log);
        let err = run(&a).await.unwrap_err();
        assert_eq!((err.code, reason(&err)), (code, why), "{how}");
        assert_eq!(log.count("play stopped"), 1, "{how}");
        a.shutdown().await;
    }
}

#[tokio::test]
async fn no_test_run_is_not_run_never_a_pass() {
    let log = LogDir::new();
    let a = adapter("normal,playtest=none", &log);
    let done = run(&a).await.unwrap();
    assert_eq!(done.output.outcome, TestsOutcome::NotRun);
    assert_eq!(done.output.run, 0);
    assert!(done.warnings[0].message.contains("No test ran"));
    a.shutdown().await;
}

#[tokio::test]
async fn lost_lines_leave_the_counts_standing_with_a_warning() {
    let log = LogDir::new();
    let a = adapter("normal,playtest=unmarked", &log);
    let done = run(&a).await.unwrap();
    assert_eq!(done.output.outcome, TestsOutcome::Pass);
    assert_eq!(done.output.run, 5);
    assert!(done.output.cases.is_empty());
    assert!(done.warnings[0].message.contains("cases"));
    a.shutdown().await;
}

#[tokio::test]
async fn a_dry_run_calls_nothing() {
    let log = LogDir::new();
    let a = adapter("normal", &log);
    let request = RunTestsRequest {
        studio_id: STUDIO.into(),
    };
    let done = a.run_tests(&request, true).await.unwrap();
    assert_eq!(done.output.outcome, TestsOutcome::NotRun);
    assert_eq!(done.output.playtest, PlaytestEnd::NotStarted);
    assert_eq!(a.server_starts(), 0);
}

#[tokio::test]
async fn two_runs_at_once_start_one_playtest() {
    let log = LogDir::new();
    let a = adapter_with_timeout("normal,slow_reply_ms=50", &log, Duration::from_secs(5));
    let (one, two) = tokio::join!(run(&a), run(&a));
    let (done, refused) = match (one, two) {
        (Ok(done), Err(refused)) | (Err(refused), Ok(done)) => (done, refused),
        other => panic!("one runs and one is refused: {other:?}"),
    };
    assert_eq!(done.output.outcome, TestsOutcome::Pass);
    assert_eq!(reason(&refused), "playtest_running");
    assert_eq!(log.count("play started"), 1);
    // Once the first is done, the next runs.
    assert!(run(&a).await.is_ok());
    a.shutdown().await;
}

#[tokio::test]
async fn it_is_off_without_its_tools_and_the_probe_says_where_it_can_run() {
    let of = |report: &betterstudio_adapter_studio::ProbeReport| {
        let found = report
            .operations
            .iter()
            .find(|o| o.operation == "studio.run_tests")
            .unwrap();
        (found.status, found.reason)
    };
    let log = LogDir::new();
    let a = adapter("tool_missing", &log);
    let err = run(&a).await.unwrap_err();
    assert_eq!(err.code, ErrorCode::CapabilityUnavailable);
    assert_eq!(reason(&err), "contract");
    assert_eq!(
        of(&a.probe(None).await),
        (Readiness::Unavailable, Some(UnavailableReason::Contract))
    );
    a.shutdown().await;

    let log = LogDir::new();
    let a = adapter("normal", &log);
    assert_eq!(of(&a.probe(Some(STUDIO)).await), (Readiness::Ready, None));
    a.shutdown().await;

    // Only a probe that reads the place can tell it isn't a fixture.
    let log = LogDir::new();
    let a = adapter("not_fixture", &log);
    assert_eq!(of(&a.probe(None).await), (Readiness::Ready, None));
    assert_eq!(
        of(&a.probe(Some(STUDIO)).await),
        (Readiness::Unavailable, Some(UnavailableReason::NotAFixture))
    );
    a.shutdown().await;
}
