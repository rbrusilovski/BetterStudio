//! Phase 2.3: launch, timeouts, restart and shutdown, against the fake server.

use std::time::{Duration, Instant};

use betterstudio_adapter_studio::StudioTool;
use betterstudio_adapter_studio::connection::{
    CallError, Connection, ConnectionConfig, LaunchCommand, LaunchPlan, Stage, deadline,
};
use betterstudio_adapter_studio::errors::from_call_error;
use betterstudio_adapter_studio::test_support::{self, call, cut_next_call, linger};
use betterstudio_protocol::ErrorCode;
use serde_json::Map;

use crate::support::{LogDir, PATIENT, adapter_with_timeout, fake_args, fake_bin};

pub fn connection(scenario: &str, log: &LogDir) -> Connection {
    connection_with_timeout(scenario, log, PATIENT)
}

/// [`connection`], with this cap on each `tools/call`.
fn connection_with_timeout(scenario: &str, log: &LogDir, call_timeout: Duration) -> Connection {
    let mut config = ConnectionConfig::new(LaunchPlan::Command(
        LaunchCommand::program(fake_bin()).with_args(fake_args(scenario, log)),
    ));
    config.call_timeout = call_timeout;
    config.init_timeout = PATIENT;
    Connection::new(config)
}

async fn list(c: &Connection) -> Result<betterstudio_adapter_studio::ToolReply, CallError> {
    call(c, StudioTool::ListRobloxStudios, Map::new()).await
}

#[tokio::test]
async fn connects_once_and_reuses_the_connection() {
    let log = LogDir::new();
    let c = connection("normal", &log);
    assert_eq!(c.pid().await, None, "nothing starts before the first call");
    for _ in 0..3 {
        let reply = list(&c).await.unwrap();
        assert!(!reply.is_error);
        assert!(reply.text.contains("\"studios\""));
    }
    assert_eq!(log.count("initialize"), 1);
    assert_eq!(log.count("tools/list"), 1);
    assert_eq!(log.count("tools/call list_roblox_studios"), 3);
    assert_eq!(c.starts(), 1);
    assert_eq!(
        c.server_info().await.unwrap().name,
        "RobloxStudio",
        "initialize's serverInfo"
    );
    assert!(c.shutdown().await.exited);
}

/// On macOS a server could keep the pipe of a program that starts just then.
#[cfg(unix)]
#[tokio::test]
async fn a_server_starts_only_when_nothing_else_does() {
    use betterstudio_toolkit::process::{LONGEST_TURN, one_at_a_time};

    let log = LogDir::new();
    let c = connection("normal", &log);
    let started = log.path().to_path_buf();
    let (begun, wait) = std::sync::mpsc::channel();
    let other = std::thread::spawn(move || {
        let since = Instant::now();
        one_at_a_time(|| {
            begun.send(()).unwrap();
            std::thread::sleep(LONGEST_TURN / 4);
            // Unless this thread was held up for so long that its turn was over.
            started.exists() && since.elapsed() < LONGEST_TURN
        })
    });
    wait.recv().unwrap();
    list(&c).await.unwrap();
    assert!(!other.join().unwrap(), "it started during another start");
    assert_eq!(log.pids().len(), 1, "it logs that it started");
    assert!(c.shutdown().await.exited);
}

#[tokio::test]
async fn a_hung_call_times_out_and_the_child_is_stopped() {
    let log = LogDir::new();
    let c = connection_with_timeout("hang", &log, Duration::from_secs(2));
    // Start it first so the timing below covers only the call.
    c.server_info().await.unwrap();
    let pid = c.pid().await.unwrap();
    let started = Instant::now();
    let err = list(&c).await.unwrap_err();
    let took = started.elapsed();
    assert_eq!(
        err,
        CallError::Timeout {
            stage: Stage::Call(StudioTool::ListRobloxStudios),
            after: Duration::from_secs(2)
        }
    );
    assert!(took < Duration::from_secs(3), "took {took:?}");
    assert_eq!(from_call_error(&err).code, ErrorCode::Timeout);
    assert!(from_call_error(&err).retriable);
    assert_eq!(
        c.pid().await,
        None,
        "the hung child is gone from the connection"
    );
    assert!(!log.runs(pid), "the hung child was killed");
}

#[tokio::test]
async fn a_child_that_dies_mid_call_is_restarted_on_the_next_call() {
    let log = LogDir::new();
    let c = connection("die_mid_call", &log);
    let err = list(&c).await.unwrap_err();
    assert!(
        matches!(
            err,
            CallError::Disconnected {
                stage: Stage::Call(_),
                ..
            }
        ),
        "{err:?}"
    );
    let mapped = from_call_error(&err);
    assert_eq!(mapped.code, ErrorCode::NotConnected);
    assert!(mapped.retriable);
    let reply = list(&c).await.unwrap();
    assert!(!reply.is_error);
    assert_eq!(c.starts(), 2);
    assert_eq!(log.count("initialize"), 2);
    assert!(c.shutdown().await.exited);
}

#[tokio::test]
async fn a_child_that_dies_after_initialize_is_not_connected() {
    let log = LogDir::new();
    let c = connection("die_after_initialize", &log);
    let err = list(&c).await.unwrap_err();
    assert!(matches!(err, CallError::Disconnected { .. }), "{err:?}");
    assert_eq!(from_call_error(&err).code, ErrorCode::NotConnected);
    assert_eq!(c.pid().await, None);
}

#[tokio::test]
async fn a_missing_binary_is_not_connected_and_names_the_path() {
    let missing = std::env::temp_dir()
        .join("betterstudio-no-such-dir")
        .join("StudioMCP");
    let c = Connection::new(ConnectionConfig::new(LaunchPlan::Command(
        LaunchCommand::program(&missing),
    )));
    let err = list(&c).await.unwrap_err();
    assert!(matches!(err, CallError::LaunchFailed { .. }), "{err:?}");
    let mapped = from_call_error(&err);
    assert_eq!(mapped.code, ErrorCode::NotConnected);
    assert!(!mapped.retriable);
    assert!(
        mapped.message.contains(&missing.display().to_string()),
        "{}",
        mapped.message
    );
    assert_eq!(c.starts(), 0);
}

#[tokio::test]
async fn garbage_lines_are_skipped_never_a_panic() {
    let log = LogDir::new();
    let c = connection("garbage", &log);
    // rmcp drops a line that isn't JSON; the real answer after it still arrives.
    assert!(!list(&c).await.unwrap().is_error);
    assert!(c.shutdown().await.exited);

    let log = LogDir::new();
    let c = connection("garbage_then_exit", &log);
    let err = list(&c).await.unwrap_err();
    assert_eq!(
        from_call_error(&err).code,
        ErrorCode::NotConnected,
        "{err:?}"
    );
}

#[tokio::test]
async fn unsupported_os_and_misconfigured_launch_start_nothing() {
    let c = Connection::new(ConnectionConfig::new(LaunchPlan::Unsupported));
    let err = list(&c).await.unwrap_err();
    let mapped = from_call_error(&err);
    assert_eq!(mapped.code, ErrorCode::CapabilityUnavailable);
    assert_eq!(mapped.details.unwrap()["reason"], "os");

    let c = Connection::new(ConnectionConfig::new(LaunchPlan::Misconfigured(
        "LOCALAPPDATA isn't set".into(),
    )));
    let err = list(&c).await.unwrap_err();
    assert_eq!(from_call_error(&err).code, ErrorCode::NotConnected);
    assert_eq!(c.starts(), 0);
}

#[tokio::test]
async fn shutdown_confirms_the_child_exited() {
    let log = LogDir::new();
    let c = connection("normal", &log);
    list(&c).await.unwrap();
    let pid = c.pid().await.expect("a running child");
    assert!(log.runs(pid));
    let report = c.shutdown().await;
    assert_eq!(report.pid, Some(pid));
    assert!(report.exited, "try_wait saw the exit");
    assert!(!report.killed, "the fake exits when its stdin closes");
    assert!(!log.runs(pid));
    // A second shutdown has nothing to stop.
    assert_eq!(c.shutdown().await.pid, None);
}

#[tokio::test]
async fn shutdown_cuts_a_call_in_flight_short_and_is_final() {
    let log = LogDir::new();
    let mut config = ConnectionConfig::new(LaunchPlan::Command(
        LaunchCommand::program(fake_bin()).with_args(fake_args("hang", &log)),
    ));
    config.call_timeout = Duration::from_secs(30);
    let c = std::sync::Arc::new(Connection::new(config));
    let caller = std::sync::Arc::clone(&c);
    let call = tokio::spawn(async move { list(&caller).await });
    // Wait until the call is in flight.
    let deadline = Instant::now() + PATIENT;
    while log.count("tools/call list_roblox_studios") == 0 {
        assert!(Instant::now() < deadline, "the call never arrived");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let started = Instant::now();
    let report = c.shutdown().await;
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "the hung call didn't hold shutdown for its 30 s"
    );
    assert!(report.exited);
    let err = call.await.unwrap().unwrap_err();
    assert!(
        matches!(err, CallError::Disconnected { .. }),
        "the cut call is a lost connection: {err:?}"
    );
    if let Some(pid) = report.pid {
        assert!(!log.runs(pid));
    }
    // Final: nothing starts again.
    assert!(c.is_stopping());
    assert!(matches!(
        list(&c).await.unwrap_err(),
        CallError::Disconnected {
            stage: Stage::Launch,
            ..
        }
    ));
    assert_eq!(c.starts(), 1);
}

#[tokio::test]
async fn a_request_waiting_for_a_server_to_start_keeps_its_deadline() {
    // Review fix 4 (decision 0010 rules 16 and 18): one operation starts the server, which takes
    // 3 s; another operation with 1.5 s left (and 1 s kept for a request) waits for it only 0.5 s,
    // then answers NoTimeLeft without sending anything, long before the server is up. (A call
    // holds nobody up: `side_by_side.rs`.)
    let log = LogDir::new();
    let mut config = ConnectionConfig::new(LaunchPlan::Command(
        LaunchCommand::program(fake_bin()).with_args(fake_args("slow_start_ms=3000", &log)),
    ));
    config.call_timeout = Duration::from_secs(10);
    config.init_timeout = PATIENT;
    config.min_call_time = Duration::from_secs(1);
    let c = Connection::new(config);
    let first = list(&c);
    let second = async {
        let until = Instant::now() + PATIENT;
        while log.count("initialize") == 0 {
            assert!(Instant::now() < until, "the server never started");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let started = Instant::now();
        let end = started + Duration::from_millis(1500);
        let (call_err, contract_err, info_err) = deadline::within(end, async {
            (
                list(&c).await.unwrap_err(),
                c.contract().await.unwrap_err(),
                c.server_info().await.unwrap_err(),
            )
        })
        .await;
        (started.elapsed(), call_err, contract_err, info_err)
    };
    let (first, (took, call_err, contract_err, info_err)) = tokio::join!(first, second);
    assert!(!first.unwrap().is_error, "the first call answers in full");
    assert!(
        matches!(
            call_err,
            CallError::NoTimeLeft {
                stage: Stage::Call(StudioTool::ListRobloxStudios)
            }
        ),
        "{call_err:?}"
    );
    assert!(
        matches!(
            contract_err,
            CallError::NoTimeLeft {
                stage: Stage::ListTools
            }
        ),
        "{contract_err:?}"
    );
    assert!(
        matches!(
            info_err,
            CallError::NoTimeLeft {
                stage: Stage::Initialize
            }
        ),
        "{info_err:?}"
    );
    assert!(
        took < Duration::from_millis(1500),
        "every request gave up by its deadline, not once the server was up: {took:?}"
    );
    let e = from_call_error(&call_err);
    assert_eq!(e.code, ErrorCode::Timeout);
    assert_eq!(e.details.as_ref().unwrap()["reason"], "deadline");
    assert_eq!(
        log.count("tools/call list_roblox_studios"),
        1,
        "the waiting request was never sent"
    );
    // Free again, a request in a fresh phase goes through.
    let end = Instant::now() + Duration::from_secs(8);
    let reply = deadline::within(end, list(&c)).await.unwrap();
    assert!(!reply.is_error);
    assert_eq!(log.count("tools/call list_roblox_studios"), 2);
    assert!(c.shutdown().await.exited);
}

/// Waits until `pid` has gone and `c` knows it.
async fn gone(c: &Connection, log: &LogDir, pid: u32) {
    let until = Instant::now() + Duration::from_secs(20);
    while log.runs(pid) || c.slow_to_exit().contains(&pid) {
        assert!(Instant::now() < until, "server {pid} is still running");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[tokio::test]
async fn a_server_slow_to_exit_makes_no_answer_late_and_counts_until_it_has_gone() {
    // Decision 0010 rule 16: the call has 1.5 s, and the server it gives up on runs for 4 s more.
    // The answer doesn't wait for that, and nor does the next call, on a new server.
    let log = LogDir::new();
    let c = connection("hang", &log);
    c.server_info().await.unwrap();
    let pid = c.pid().await.unwrap();
    linger(&c, Duration::from_secs(4));
    let started = Instant::now();
    let err = deadline::within(started + Duration::from_millis(1500), list(&c)).await;
    let took = started.elapsed();
    assert!(matches!(err, Err(CallError::Timeout { .. })), "{err:?}");
    assert!(took < Duration::from_millis(2500), "took {took:?}");
    assert!(log.runs(pid), "it is still running");
    assert_eq!(c.slow_to_exit(), [pid], "and counts as running");
    c.server_info().await.unwrap();
    assert_eq!(c.starts(), 2);
    gone(&c, &log, pid).await;
    let report = c.shutdown().await;
    assert!(report.exited && report.left_running.is_empty());
    log.assert_all_gone();
}

#[tokio::test]
async fn a_server_that_never_starts_up_and_is_slow_to_exit_makes_no_answer_late() {
    for (scenario, asked) in [
        ("slow_start_ms=60000", Stage::Initialize),
        ("never_answer=*:tools/list", Stage::ListTools),
    ] {
        let log = LogDir::new();
        let c = connection(scenario, &log);
        linger(&c, Duration::from_secs(4));
        let started = Instant::now();
        let end = started + Duration::from_secs(3);
        let err = deadline::within(end, list(&c)).await.unwrap_err();
        let took = started.elapsed();
        assert!(
            matches!(&err, CallError::Timeout { stage, .. } if *stage == asked),
            "{err:?}"
        );
        assert!(took < Duration::from_secs(4), "{scenario} took {took:?}");
        let pid = log.pids()[0];
        assert!(log.runs(pid), "it is still running");
        assert_eq!(c.slow_to_exit(), [pid]);
        gone(&c, &log, pid).await;
    }
}

#[tokio::test]
async fn shutdown_waits_for_a_server_slow_to_exit_and_names_one_that_doesnt() {
    for (lingers, left) in [(3, false), (60, true)] {
        let log = LogDir::new();
        let c = connection("hang", &log);
        c.server_info().await.unwrap();
        let pid = c.pid().await.unwrap();
        linger(&c, Duration::from_secs(lingers));
        let end = Instant::now() + Duration::from_millis(1500);
        deadline::within(end, list(&c)).await.unwrap_err();
        let started = Instant::now();
        let report = c.shutdown().await;
        assert!(started.elapsed() < Duration::from_secs(8));
        assert_eq!(log.runs(pid), left);
        assert_eq!(report.left_running, if left { vec![pid] } else { vec![] });
    }
}

#[tokio::test]
async fn shutdown_gives_the_live_server_and_the_earlier_ones_the_same_time() {
    // One server is still going after it was given up on, and the live one ignores its stdin
    // closing for the 5 s it gets: together they take no longer than the live one alone.
    let log = LogDir::new();
    let a = adapter_with_timeout("ignore_stdin_close", &log, Duration::from_secs(5));
    let c = test_support::connection(&a);
    c.server_info().await.unwrap();
    linger(c, Duration::from_secs(60));
    let pid = c.pid().await.unwrap();
    cut_next_call(&a, StudioTool::ListRobloxStudios, Duration::ZERO);
    let end = Instant::now() + Duration::from_millis(1500);
    deadline::within(end, list(c)).await.unwrap_err();
    c.server_info().await.unwrap();
    let started = Instant::now();
    let report = c.shutdown().await;
    let took = started.elapsed();
    assert!(took < Duration::from_secs(8), "took {took:?}");
    assert!(report.killed && report.exited);
    assert_eq!(report.left_running, [pid]);
}
