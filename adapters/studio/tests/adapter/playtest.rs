//! `studio.run_tests` against the fake Studio (roadmap 1.9, decision 0013 rules 2 to 5): the
//! fixture's own unit tests in a playtest BetterStudio starts and stops. The fake plays the replies
//! recorded on a real Studio (`playtest-windows.json` and `playtest-overlaps-windows.json` in
//! `tests/fixtures/replies/`) and judges the five tests from the text
//! `ServerScriptService.FixtureDoorLogic` holds.

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use betterstudio_adapter_studio::connection::deadline;
use betterstudio_adapter_studio::playtest::{
    CaseOutcome, PlaytestEnd, RunTestsRequest, TestsOutcome, TestsRun,
};
use betterstudio_adapter_studio::probe::{Readiness, UnavailableReason};
use betterstudio_adapter_studio::test_support::{
    connection, cut_next_call, linger, linger_no_more,
};
use betterstudio_adapter_studio::{ReadOutput, ReadRequest, StudioAdapter, StudioTool};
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

const ROUND_TRIP: &str = "Workspace.FixtureLab.RoundTrip";

/// Another agent's read.
async fn read(a: &StudioAdapter, path: &str) -> Result<ReadOutput, OperationError> {
    let request = ReadRequest {
        since_revision: None,
        studio_id: STUDIO.into(),
        path: path.into(),
        properties: None,
    };
    a.read(&request).await
}

/// Waits until the fake has logged `line` `n` times.
async fn logged(log: &LogDir, line: &str, n: usize) {
    let until = Instant::now() + Duration::from_secs(20);
    while log.count(line) < n {
        assert!(Instant::now() < until, "{n} × {line:?}: {:?}", log.lines());
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

fn reason(err: &OperationError) -> &str {
    err.details.as_ref().unwrap()["reason"].as_str().unwrap()
}

/// An adapter whose fake Studio keeps its world when its server dies, with 5 s for each call: a CI
/// runner on Windows can take over a second to start a process (commit b250203).
fn adapter_in_a_world(scenario: &str, log: &LogDir) -> StudioAdapter {
    StudioAdapter::new(world_config(scenario, log, Duration::from_secs(5)))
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
            // Asked again, so nothing but the start comes after the last look at the mode.
            "tools/call list_roblox_studios",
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
    assert_eq!(*warning, format!("1 of 5 tests failed: \"{BOUNDARY}\"."));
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
    assert!(err.details.as_ref().unwrap().get("playtest").is_none());
    let asked = steps(&log);
    let only_the_list = |line: &String| line == "tools/call list_roblox_studios";
    assert!(asked.iter().all(only_the_list), "{asked:?}");
    a.shutdown().await;
}

/// The mode is looked at again after the place was read, so a person who presses Play meanwhile
/// keeps their playtest: it isn't tested in, and it isn't stopped.
#[tokio::test]
async fn a_person_who_presses_play_during_the_checks_keeps_their_playtest() {
    let log = LogDir::new();
    let a = adapter("normal,playtest=person_plays", &log);
    let err = run(&a).await.unwrap_err();
    assert_eq!(reason(&err), "playtest_running");
    assert_eq!(log.count("a person pressed Play"), 1);
    assert_eq!(log.count("tools/call start_stop_play"), 0);
    a.shutdown().await;
}

/// Studio refuses a start while a person's own is still going. That playtest is theirs.
#[tokio::test]
async fn a_person_whose_playtest_is_still_starting_keeps_it() {
    let log = LogDir::new();
    let a = adapter("normal,playtest=person_starting", &log);
    let err = run(&a).await.unwrap_err();
    assert_eq!(reason(&err), "playtest_running");
    assert!(err.retriable, "nothing of BetterStudio's ran");
    assert_eq!(log.count("asked to start"), 1);
    assert_eq!(log.count("asked to stop"), 0);
    a.shutdown().await;
}

/// Late in a start Studio doesn't answer, and is listed by its name alone: no mode, and nothing that
/// says it is a local file. A run asks again until it answers, and so does a probe, which is what a
/// lost test run's answer attaches.
#[tokio::test]
async fn a_studio_that_doesnt_answer_while_a_playtest_starts_is_asked_again() {
    for runs in [true, false] {
        let log = LogDir::new();
        // From the first process's start: 1.5 s in Edit, then 1.5 s without an answer.
        let a = adapter("normal,playtest=starting,start_ms=3000", &log);
        a.probe(None).await;
        tokio::time::sleep(Duration::from_millis(1700)).await;
        if runs {
            let err = run(&a).await.unwrap_err();
            assert_eq!(reason(&err), "playtest_running", "{err:?}");
            assert_eq!(err.details.as_ref().unwrap()["mode"], "Play");
        } else {
            let report = a.probe(Some(STUDIO)).await;
            let studio = &report.instances.value.as_ref().unwrap()[0];
            assert_eq!(studio.mode.as_deref(), Some("Play"));
            let tests = report.operations.last().unwrap();
            assert_eq!(tests.reason, Some(UnavailableReason::Playing));
        }
        assert_eq!(log.count("asked to start"), 0);
        assert_eq!(log.count("asked to stop"), 0);
        a.shutdown().await;
    }
}

/// One that never answers isn't called a real game, or a playtest: nobody can say.
#[tokio::test]
async fn a_studio_that_never_answers_is_said_to_be_busy() {
    let log = LogDir::new();
    let mut config = world_config("normal,playtest=silent", &log, Duration::from_secs(5));
    config.attach_wait = Duration::from_secs(1);
    let a = StudioAdapter::new(config);
    let err = run(&a).await.unwrap_err();
    assert_eq!(err.code, ErrorCode::CapabilityUnavailable);
    assert_eq!(reason(&err), "studio_busy");
    assert!(err.retriable);
    // That is no reason not to wait for one's turn: another run may just be starting there.
    let request = RunTestsRequest {
        studio_id: STUDIO.into(),
    };
    assert_eq!(a.refuse_tests_early(&request).await, Ok(()));
    let report = a.probe(Some(STUDIO)).await;
    let tests = report.operations.last().unwrap();
    assert_eq!(tests.reason, Some(UnavailableReason::Busy));
    // The other operations go on as before: Studio answers those once it can.
    assert_eq!(report.operations[1].status, Readiness::Ready);
    assert_eq!(log.count("asked to start"), 0);
    a.shutdown().await;
}

/// The checks used the time up, so no start was sent: a playtest that runs there now is a person's.
#[tokio::test]
async fn a_start_that_was_never_sent_is_never_followed_by_a_stop() {
    let log = LogDir::new();
    let mut config = world_config("normal,slow_reply_ms=600", &log, Duration::from_secs(5));
    config.playtest_stop_budget = Duration::from_secs(2);
    let a = StudioAdapter::new(config);
    // 6 s for the checks and the start, and a start needs 5.
    let end = Instant::now() + Duration::from_secs(8);
    let err = deadline::within(end, run(&a)).await.unwrap_err();
    assert_eq!(err.code, ErrorCode::Timeout);
    assert_eq!(reason(&err), "deadline");
    assert!(err.details.as_ref().unwrap().get("playtest").is_none());
    assert_eq!(log.count("tools/call start_stop_play"), 0);
    a.shutdown().await;
}

#[tokio::test]
async fn only_a_fixture_copy_is_ever_played() {
    // Another game; the fixture's original, which nobody may test in; a game that only took a
    // copy's name; and a copy stored on Roblox, whose scripts could reach live data.
    for scenario in [
        "not_fixture",
        "normal,place=fixture-place.rbxlx",
        "normal,marker=my-game/1",
        "normal,cloud",
    ] {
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

/// A server that has just started lists no Studio until Studio attaches to it (decision 0010 rule
/// 11), which is no reason to say that the person closed it.
#[tokio::test]
async fn the_first_run_waits_for_studio_to_attach() {
    let log = LogDir::new();
    let a = adapter("normal,attach_after_ms=2500", &log);
    let done = run(&a).await.unwrap();
    assert_eq!(done.output.outcome, TestsOutcome::Pass);
    assert!(log.count("not attached list_roblox_studios") > 0);
    // The same for a probe that names the Studio, which is what follows a lost test run.
    let late = LogDir::new();
    let b = adapter("normal,attach_after_ms=1000", &late);
    let instances = b.probe(Some(STUDIO)).await.instances.value.unwrap();
    assert_eq!(instances.len(), 1);
    a.shutdown().await;
    b.shutdown().await;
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
    let a = adapter_in_a_world("normal,playtest=hang", &log);
    let err = run(&a).await.unwrap_err();
    assert_eq!(err.code, ErrorCode::Timeout);
    assert_eq!(reason(&err), "tests_timed_out");
    assert!(!err.retriable, "the tests did run");
    assert!(err.details.as_ref().unwrap().get("playtest").is_none());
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
    let a = adapter_in_a_world("normal,playtest=die", &log);
    let err = run(&a).await.unwrap_err();
    assert_eq!(err.code, ErrorCode::NotConnected);
    assert!(!err.retriable, "the tests may have run");
    assert_eq!(log.count("play stopped"), 1);
    assert_eq!(log.count("luau run_tests"), 1, "never run twice");
    a.shutdown().await;
    log.assert_all_gone();
}

/// Studio carries a start out even when the server that sent it is gone. Until it has, it refuses
/// every stop and may still list Edit, so Edit alone would be taken for the end.
#[tokio::test]
async fn a_start_whose_answer_was_lost_is_stopped_once_studio_has_finished_it() {
    for (how, code) in [
        ("start_dies", ErrorCode::NotConnected),
        ("start_hangs", ErrorCode::Timeout),
    ] {
        let log = LogDir::new();
        let scenario = format!("normal,start_ms=1500,playtest={how}");
        let a = adapter_in_a_world(&scenario, &log);
        let err = run(&a).await.unwrap_err();
        assert_eq!(err.code, code, "{how}");
        assert!(!err.retriable, "{how}: a playtest did start");
        let details = err.details.as_ref().unwrap();
        assert!(details.get("playtest").is_none(), "{how}: {details}");
        assert_eq!(log.count("play started"), 1, "{how}");
        assert_eq!(log.count("play stopped"), 1, "{how}");
        assert_eq!(
            log.lines().last().unwrap(),
            "tools/call list_roblox_studios"
        );
        assert_eq!(log.count("luau run_tests"), 0, "{how}");
        a.shutdown().await;
        log.assert_all_gone();
    }
}

#[tokio::test]
async fn a_stop_studio_takes_its_time_over_is_waited_for() {
    let log = LogDir::new();
    let a = adapter("normal,stop_ms=2500", &log);
    let done = run(&a).await.unwrap();
    assert_eq!(done.output.playtest, PlaytestEnd::Stopped);
    assert_eq!(log.count("play stopped"), 1);
    a.shutdown().await;
}

#[tokio::test]
async fn a_stop_that_is_never_answered_is_sent_again() {
    let log = LogDir::new();
    // With the 30 s a call really gets, one stop could use up all the time there is for stopping.
    let config = world_config("normal,playtest=stop_hangs", &log, Duration::from_secs(30));
    let a = StudioAdapter::new(config);
    let done = run(&a).await.unwrap();
    assert_eq!(done.output.outcome, TestsOutcome::Pass);
    assert_eq!(done.output.playtest, PlaytestEnd::Stopped);
    assert_eq!(log.count("asked to stop"), 2);
    assert_eq!(log.count("started"), 2, "through a new server");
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
    assert!(
        !err.retriable,
        "they stopped it: it must not come back by itself"
    );
    // BetterStudio's playtest is over, so a stop could only end one of theirs.
    assert_eq!(log.count("asked to stop"), 0);
    a.shutdown().await;
}

#[tokio::test]
async fn a_playtest_that_wont_stop_is_reported() {
    let giving_up_soon = |scenario: &str, log: &LogDir| {
        let mut config = world_config(scenario, log, Duration::from_secs(5));
        config.playtest_stop_budget = Duration::from_secs(4);
        StudioAdapter::new(config)
    };
    // Studio's own "Game Stopped" doesn't settle it: the mode does too.
    for how in ["stop_fails", "stop_ignored"] {
        let log = LogDir::new();
        let a = giving_up_soon(&format!("normal,playtest={how}"), &log);
        let done = run(&a).await.unwrap();
        assert_eq!(done.output.outcome, TestsOutcome::Pass, "{how}");
        assert_eq!(done.output.playtest, PlaytestEnd::LeftRunning, "{how}");
        let said = done
            .warnings
            .iter()
            .any(|w| w.message.contains("press Stop"));
        assert!(said, "{how}: {:?}", done.warnings);
        assert!(log.count("asked to stop") >= 2, "tried again");
        // The next run can't tell whether it is still the same playtest, so it leaves it alone and
        // says what a person has to do.
        let err = run(&a).await.unwrap_err();
        assert_eq!(reason(&err), "playtest_running", "{how}");
        assert_eq!(err.details.as_ref().unwrap()["playtest"], "left_running");
        assert!(err.message.contains("press Stop"), "{}", err.message);
        assert!(a.may_have_left_a_playtest());
        a.shutdown().await;
    }
    // Once a person has pressed Stop, any look at Studio settles it.
    let log = LogDir::new();
    let a = giving_up_soon(
        "normal,playtest=stop_fails,playtest=person_stops_later",
        &log,
    );
    let done = run(&a).await.unwrap();
    assert_eq!(done.output.playtest, PlaytestEnd::LeftRunning);
    tokio::time::sleep(Duration::from_millis(700)).await;
    a.probe(None).await;
    assert!(!a.may_have_left_a_playtest());
    a.shutdown().await;
    // The same when the run itself failed: the error says so too.
    let log = LogDir::new();
    let a = giving_up_soon("normal,playtest=runner_errors,playtest=stop_fails", &log);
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
    // It is BetterStudio's own, so nobody is told to press Stop on it.
    assert!(!refused.message.contains("Stop"), "{}", refused.message);
    assert_eq!(log.count("play started"), 1);
    // Once the first is done, the next runs.
    assert!(run(&a).await.is_ok());
    a.shutdown().await;
}

/// Another agent's read waits until the playtest is over (decision 0014 rule 4).
#[tokio::test]
async fn nothing_else_reaches_studio_during_a_run() {
    let log = LogDir::new();
    let a = adapter("normal,start_ms=700", &log);
    let read = async {
        logged(&log, "asked to start", 1).await;
        read(&a, ROUND_TRIP).await
    };
    let (done, read) = tokio::join!(run(&a), read);
    assert_eq!(done.unwrap().output.outcome, TestsOutcome::Pass);
    assert!(read.is_ok(), "{read:?}");
    let lines = log.lines();
    let at = |line: &str| lines.iter().position(|l| l == line).unwrap();
    assert!(
        at("tools/call inspect_instance") > at("play stopped"),
        "{lines:?}"
    );
    a.shutdown().await;
}

/// Calls overlap (decision 0014 rule 1), so a run waits for those that are out, on a server that was
/// given up on too: Studio could answer one of them during the playtest. Whoever comes later waits
/// for the run.
#[tokio::test]
async fn a_run_waits_for_the_calls_that_are_out() {
    let log = LogDir::new();
    // The first read is answered on the test's cue. The second never is: when its time is over, it
    // gives their server up, which is kept for the first.
    let scenario = "normal,answer_late=1:inspect_instance:cue,never_answer=2:inspect_instance";
    let mut config = world_config(scenario, &log, Duration::from_secs(20));
    config.min_call_time = Duration::from_millis(100);
    let a = StudioAdapter::new(config);
    let others = async {
        logged(&log, "tools/call inspect_instance", 1).await;
        let soon = Instant::now() + Duration::from_secs(1);
        let hung = deadline::within(soon, read(&a, ROUND_TRIP)).await;
        assert_eq!(hung.unwrap_err().code, ErrorCode::Timeout);
        let calls = || {
            let lines = log.lines();
            lines
                .iter()
                .filter(|l| l.starts_with("tools/call "))
                .count()
        };
        let sent = calls();
        let later = async {
            tokio::time::sleep(Duration::from_millis(200)).await;
            read(&a, "Workspace.Baseplate").await
        };
        let cue = async {
            tokio::time::sleep(Duration::from_millis(400)).await;
            // (The later read may have started the next server already.)
            assert_eq!(calls(), sent, "the run and the later read wait");
            log.cue();
        };
        tokio::join!(run(&a), later, cue)
    };
    let (first, (done, later, ())) = tokio::join!(read(&a, ROUND_TRIP), others);
    assert_eq!(done.unwrap().output.outcome, TestsOutcome::Pass);
    assert!(first.is_ok() && later.is_ok(), "{first:?} {later:?}");
    let lines = log.lines();
    let at = |line: &str| lines.iter().position(|l| l == line).unwrap();
    let last = |line: &str| lines.iter().rposition(|l| l == line).unwrap();
    assert!(
        at("answered late inspect_instance") < at("asked to start"),
        "{lines:?}"
    );
    for read in ["inspect_instance", "search_game_tree"] {
        let sent = last(&format!("tools/call {read}"));
        assert!(sent > at("play stopped"), "{read}: {lines:?}");
    }
    a.shutdown().await;
    log.assert_all_gone();
}

/// It waits 5 s for them at most: a call that takes longer hangs. Then nothing is started, and those
/// that came after the run go on at once, although that call is still out.
#[tokio::test]
async fn a_run_that_gives_up_waiting_holds_nobody_up() {
    let log = LogDir::new();
    let scenario = "normal,answer_late=1:inspect_instance:cue";
    let a = StudioAdapter::new(world_config(scenario, &log, Duration::from_secs(20)));
    let others = async {
        logged(&log, "tools/call inspect_instance", 1).await;
        let asked = Instant::now();
        let later = async {
            tokio::time::sleep(Duration::from_millis(200)).await;
            read(&a, "Workspace.Baseplate").await
        };
        let (busy, later) = tokio::join!(run(&a), later);
        assert!(later.is_ok(), "{later:?}");
        assert!(asked.elapsed() < Duration::from_secs(9), "{asked:?}");
        let err = busy.unwrap_err();
        assert_eq!(err.code, ErrorCode::CapabilityUnavailable);
        assert_eq!(reason(&err), "studio_busy");
        assert!(err.retriable, "nothing was started");
        assert_eq!(log.count("answered late inspect_instance"), 0);
        log.cue();
    };
    let (first, ()) = tokio::join!(read(&a, ROUND_TRIP), others);
    assert!(first.is_ok(), "{first:?}");
    assert_eq!(log.count("asked to start"), 0);
    a.shutdown().await;
}

/// Only its own Studio is the run's. It doesn't wait for a call to another one, however long that
/// takes, and while it plays, a read there and a list of the open Studios are answered.
#[tokio::test]
async fn a_run_leaves_the_other_studios_alone() {
    let log = LogDir::new();
    // The first read hangs until the first cue, and the tests run until the second.
    let scenario = "normal,two_studios,answer_late=1:inspect_instance:cue,\
                    answer_late=2:execute_luau:cue";
    let a = StudioAdapter::new(world_config(scenario, &log, Duration::from_secs(20)));
    let elsewhere = |path: &'static str| {
        let request = ReadRequest {
            since_revision: None,
            studio_id: "<studio-id-2>".into(),
            path: path.into(),
            properties: None,
        };
        let a = &a;
        async move { a.read(&request).await }
    };
    let others = async {
        logged(&log, "tools/call inspect_instance", 1).await;
        let meanwhile = async {
            logged(&log, "luau run_tests", 1).await;
            let read = elsewhere("Workspace.Baseplate").await;
            let listed = a.probe(None).await.instances.value.unwrap();
            log.cue();
            log.cue();
            (read, listed)
        };
        tokio::join!(run(&a), meanwhile)
    };
    let (hung, (done, (read, listed))) = tokio::join!(elsewhere(ROUND_TRIP), others);
    assert_eq!(done.unwrap().output.outcome, TestsOutcome::Pass);
    assert!(hung.is_ok() && read.is_ok(), "{hung:?} {read:?}");
    let own = listed.iter().find(|s| s.studio_id == STUDIO).unwrap();
    assert_eq!(own.mode.as_deref(), Some("Play"), "asked while it played");
    a.shutdown().await;
}

/// What a run says that was stopped before its playtest, and one whose tests had started.
const NOT_STARTED: &str = "didn't start the tests";
const ENDED: &str = "ended the tests before they finished";

/// That `err` says that the daemon is stopping, and `what` became of the tests.
#[track_caller]
fn assert_stopping(err: &OperationError, what: &str) {
    assert_eq!(reason(err), "daemon_stopping");
    assert!(err.message.contains(what), "{err:?}");
}

/// The daemon is asked to stop while the place is still being checked: nothing is started.
#[tokio::test]
async fn a_run_cut_short_during_its_checks_starts_nothing() {
    let log = LogDir::new();
    let a = adapter("normal,slow_reply_ms=300", &log);
    let stop = async {
        while log.count("tools/call execute_luau") == 0 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        a.wind_down_handle()();
    };
    let (cut, ()) = tokio::join!(run(&a), stop);
    assert_stopping(&cut.unwrap_err(), NOT_STARTED);
    assert_eq!(log.count("asked to start"), 0);
    assert_eq!(log.count("asked to stop"), 0);
    a.shutdown().await;
}

/// The daemon is asked to stop while Studio's server is still starting for the checks, those before
/// the run has its turn or its own: it isn't waited for.
#[tokio::test]
async fn a_run_cut_short_while_its_server_starts_ends_at_once() {
    for early in [true, false] {
        let log = LogDir::new();
        let a = adapter_with_timeout("slow_start_ms=60000", &log, Duration::from_secs(60));
        let stop = async {
            logged(&log, "initialize", 1).await;
            a.wind_down_handle()();
            Instant::now()
        };
        let cut = async {
            let request = RunTestsRequest {
                studio_id: STUDIO.into(),
            };
            let err = if early {
                a.refuse_tests_early(&request).await.unwrap_err()
            } else {
                run(&a).await.unwrap_err()
            };
            (err, Instant::now())
        };
        let ((err, ended), asked) = tokio::join!(cut, stop);
        assert_stopping(&err, NOT_STARTED);
        let took = ended.saturating_duration_since(asked);
        assert!(took < Duration::from_secs(3), "{took:?}");
        a.shutdown().await;
        log.assert_all_gone();
    }
}

/// The daemon is asked to stop while another agent's call has Studio: the run waiting for its turn
/// ends at once instead of starting a playtest later.
#[tokio::test]
async fn a_run_waiting_for_its_turn_is_cut_short_at_once() {
    let log = LogDir::new();
    let a = adapter_in_a_world("hang", &log);
    let hung = read(&a, ROUND_TRIP);
    let cut = async {
        while !log.lines().iter().any(|l| l.starts_with("tools/call")) {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let asked = Instant::now();
        let stop = async {
            tokio::time::sleep(Duration::from_millis(200)).await;
            a.wind_down_handle()();
        };
        let (err, ()) = tokio::join!(run(&a), stop);
        assert_stopping(&err.unwrap_err(), NOT_STARTED);
        assert!(asked.elapsed() < Duration::from_secs(2));
    };
    let _ = tokio::join!(hung, cut);
    assert_eq!(log.count("asked to start"), 0);
    a.shutdown().await;
}

/// A start Studio's server never answers can outlast the time a stopping daemon waits for a run.
/// Then the connection is closed under it, no stop can be sent any more, and nothing goes on trying.
#[tokio::test]
async fn a_daemon_that_closes_the_connection_under_a_run_isnt_held_up() {
    let log = LogDir::new();
    let mut config = world_config("normal,playtest=start_hangs", &log, Duration::from_secs(30));
    config.playtest_stop_budget = Duration::from_secs(5);
    let a = StudioAdapter::new(config);
    let stop = async {
        while log.count("asked to start") == 0 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let asked = Instant::now();
        a.shutdown().await;
        asked.elapsed()
    };
    let (run, took) = tokio::join!(run(&a), stop);
    // The 5 s it waits for the run, and not another 4 s of stops that can't be sent.
    assert!(took < Duration::from_secs(7), "{took:?}");
    let err = run.unwrap_err();
    assert_eq!(err.details.as_ref().unwrap()["playtest"], "left_running");
    assert!(
        a.may_have_left_a_playtest(),
        "what the daemon's log goes by"
    );
}

/// The daemon is asked to stop while the tests run: they end there, the playtest is stopped, and
/// only then does the server go.
#[tokio::test]
async fn a_run_cut_short_by_a_stopping_daemon_still_stops_its_playtest() {
    let log = LogDir::new();
    let a = adapter_in_a_world("normal,playtest=hang", &log);
    let stop = async {
        while log.count("luau run_tests") == 0 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        a.shutdown().await
    };
    let (cut, stopped) = tokio::join!(run(&a), stop);
    let err = cut.unwrap_err();
    assert_stopping(&err, ENDED);
    assert!(!err.retriable);
    assert_eq!(log.count("play stopped"), 1);
    assert_eq!(log.count("started"), 1, "the same server took the stop");
    assert!(stopped.exited);
    assert!(!a.may_have_left_a_playtest());
    // And no new run starts.
    assert_stopping(&run(&a).await.unwrap_err(), NOT_STARTED);
    assert_eq!(log.count("play started"), 1);
    log.assert_all_gone();
}

/// Runs the tests on a server that is lost as they start and is slow to exit. BetterStudio is asked
/// to stop meanwhile, and the server goes a moment after that if `goes`. Returns why the run failed, the servers its
/// answer warns of, and those that any answer given meanwhile would have.
async fn cut_short_as_its_server_goes(
    a: &StudioAdapter,
    log: &LogDir,
    goes: bool,
) -> (OperationError, Vec<u32>, BTreeSet<u32>) {
    let stop = async {
        // The first call to `execute_luau` reads the place. The next one runs the tests.
        logged(log, "tools/call execute_luau", 1).await;
        linger(connection(a), Duration::from_secs(15));
        cut_next_call(a, StudioTool::ExecuteLuau, Duration::ZERO);
        logged(log, "luau run_tests", 1).await;
        tokio::time::sleep(Duration::from_millis(200)).await;
        a.wind_down_handle()();
        if !goes {
            return Vec::new();
        }
        // It still runs for a clear moment, well within the 0.1 s that it has to go in. Whoever
        // would warn at once has by now, however slow the machine is.
        tokio::time::sleep(Duration::from_millis(30)).await;
        let too_soon = a.servers_slow_to_exit();
        linger_no_more(connection(a));
        too_soon
    };
    let mut meanwhile = BTreeSet::new();
    let look = async {
        loop {
            meanwhile.extend(a.servers_slow_to_exit());
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    let cut = async {
        let err = tokio::select! {
            run = run(a) => run.unwrap_err(),
            () = look => unreachable!("it looks for ever"),
        };
        (err, a.servers_slow_to_exit())
    };
    let ((err, warned), too_soon) = tokio::join!(cut, stop);
    meanwhile.extend(too_soon);
    linger_no_more(connection(a));
    linger(connection(a), Duration::ZERO);
    a.shutdown().await;
    (err, warned, meanwhile)
}

/// The run waits for the server it lost to exit when the daemon is asked to stop. That ends the
/// wait, but the answer still says that the server may be running.
#[tokio::test]
async fn a_run_cut_short_while_its_server_exits_warns_of_it() {
    let log = LogDir::new();
    let a = adapter_in_a_world("normal,slow_reply_ms=100", &log);
    let (err, warned, _) = cut_short_as_its_server_goes(&a, &log, false).await;
    assert_stopping(&err, ENDED);
    assert_eq!(warned, [log.pids()[0]]);
}

#[tokio::test]
async fn a_run_cut_short_warns_of_no_server_that_goes_at_once() {
    // On a busy machine one can take over 0.1 s now and then.
    for tries_left in (0..5).rev() {
        let log = LogDir::new();
        let a = adapter_in_a_world("normal,slow_reply_ms=100", &log);
        let (err, _, meanwhile) = cut_short_as_its_server_goes(&a, &log, true).await;
        assert_stopping(&err, ENDED);
        // By the run's own answer it has long gone, since the playtest is stopped first.
        if meanwhile.is_empty() {
            return;
        }
        assert!(tries_left > 0, "it always warned");
    }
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

    // Whether or not the probe names the Studio: a real game, a copy that isn't one, and a
    // playtest already running.
    for (scenario, why) in [
        ("not_fixture", UnavailableReason::NotAFixture),
        ("normal,cloud", UnavailableReason::NotAFixture),
        ("normal,playtest=already", UnavailableReason::Playing),
    ] {
        let log = LogDir::new();
        let a = adapter(scenario, &log);
        let off = (Readiness::Unavailable, Some(why));
        assert_eq!(of(&a.probe(None).await), off, "{scenario}");
        assert_eq!(of(&a.probe(Some(STUDIO)).await), off, "{scenario}");
        a.shutdown().await;
    }
    // Only a probe that reads the place sees that its marker is missing.
    let log = LogDir::new();
    let a = adapter("normal,marker=my-game/1", &log);
    assert_eq!(of(&a.probe(None).await), (Readiness::Ready, None));
    assert_eq!(
        of(&a.probe(Some(STUDIO)).await),
        (Readiness::Unavailable, Some(UnavailableReason::NotAFixture))
    );
    a.shutdown().await;
}
