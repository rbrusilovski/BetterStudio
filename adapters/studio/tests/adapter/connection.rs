//! Phase 2.3: launch, timeouts, restart and shutdown, against the fake server.

use std::time::{Duration, Instant};

use betterstudio_adapter_studio::StudioTool;
use betterstudio_adapter_studio::connection::{
    CallError, Connection, ConnectionConfig, LaunchCommand, LaunchPlan, Stage,
};
use betterstudio_adapter_studio::errors::from_call_error;
use betterstudio_adapter_studio::test_support::call;
use betterstudio_protocol::ErrorCode;
use serde_json::Map;

use crate::support::{LogDir, fake_args, fake_bin, process_exists};

pub fn connection(scenario: &str, log: &LogDir) -> Connection {
    let mut config = ConnectionConfig::new(LaunchPlan::Command(
        LaunchCommand::program(fake_bin()).with_args(fake_args(scenario, log)),
    ));
    config.call_timeout = Duration::from_secs(2);
    config.init_timeout = Duration::from_secs(5);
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

#[tokio::test]
async fn a_hung_call_times_out_and_the_child_is_stopped() {
    let log = LogDir::new();
    let c = connection("hang", &log);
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
    assert!(!process_exists(pid), "the hung child was killed");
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
    assert!(process_exists(pid));
    let report = c.shutdown().await;
    assert_eq!(report.pid, Some(pid));
    assert!(report.exited, "try_wait saw the exit");
    assert!(!report.killed, "the fake exits when its stdin closes");
    assert!(!process_exists(pid));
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
    let deadline = Instant::now() + Duration::from_secs(5);
    while log.count("tools/call list_roblox_studios") == 0 {
        assert!(Instant::now() < deadline, "the call never arrived");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    // (Not c.pid(): it waits for the lock the call in flight holds.)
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
        assert!(!process_exists(pid));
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
