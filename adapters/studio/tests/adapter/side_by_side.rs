//! Calls that overlap on the one server (decision 0014 rules 1 and 2): a slow or hung call is its
//! own agent's problem, and the server is stopped only when it has gone silent.
//!
//! The fake answers the calls these scenarios name late, or never, while it goes on answering
//! others, as Studio's own server was measured to (0014's evidence).

use std::time::{Duration, Instant};

use betterstudio_adapter_studio::connection::{
    CallError, Connection, ConnectionConfig, LaunchCommand, LaunchPlan, Stage, deadline,
};
use betterstudio_adapter_studio::errors::from_call_error;
use betterstudio_adapter_studio::test_support::call;
use betterstudio_adapter_studio::{ReadRequest, StudioAdapter, StudioTool, ToolReply};
use betterstudio_protocol::{ErrorCode, OperationError, Status};
use serde_json::Map;

use crate::support::{LogDir, adapter_with_timeout, fake_args, fake_bin, process_exists};

const STUDIO: &str = "<studio-id-1>";
const BASEPLATE: &str = "Workspace.Baseplate";
const ROUND_TRIP: &str = "Workspace.FixtureLab.RoundTrip";

fn connection(scenario: &str, log: &LogDir, call_timeout: Duration) -> Connection {
    let mut config = ConnectionConfig::new(LaunchPlan::Command(
        LaunchCommand::program(fake_bin()).with_args(fake_args(scenario, log)),
    ));
    config.call_timeout = call_timeout;
    config.init_timeout = Duration::from_secs(5);
    config.min_call_time = Duration::from_millis(100);
    Connection::new(config)
}

async fn list(c: &Connection) -> Result<ToolReply, CallError> {
    call(c, StudioTool::ListRobloxStudios, Map::new()).await
}

/// How long `path` took to read, and the path the answer names.
async fn read(a: &StudioAdapter, path: &str) -> (Duration, Result<String, OperationError>) {
    let started = Instant::now();
    let request = ReadRequest {
        studio_id: STUDIO.into(),
        path: path.into(),
        properties: None,
        since_revision: None,
    };
    let output = a.read(&request).await.map(|output| output.path);
    (started.elapsed(), output)
}

/// Waits until the fake has logged `line` `n` times.
async fn logged(log: &LogDir, line: &str, n: usize) {
    let until = Instant::now() + Duration::from_secs(5);
    while log.count(line) < n {
        assert!(
            Instant::now() < until,
            "never {n} × {line:?}: {log:?}",
            log = log.lines()
        );
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

const INSPECT: &str = "tools/call inspect_instance";

#[tokio::test]
async fn side_by_side_a_slow_read_doesnt_hold_up_another() {
    // Rule 1: the first read's inspect is answered 1.5 s late. A second agent's read, sent while
    // the first is waiting, goes out at once and is done long before it. Each gets its own answer.
    let log = LogDir::new();
    let scenario = "normal,answer_late=1:inspect_instance:1500";
    let a = adapter_with_timeout(scenario, &log, Duration::from_secs(10));
    let second = async {
        logged(&log, INSPECT, 1).await;
        read(&a, ROUND_TRIP).await
    };
    let ((slow, first), (quick, second)) = tokio::join!(read(&a, BASEPLATE), second);
    assert_eq!(first.unwrap(), BASEPLATE);
    assert_eq!(second.unwrap(), ROUND_TRIP);
    assert!(slow >= Duration::from_millis(1500), "{slow:?}");
    assert!(quick < Duration::from_millis(1000), "it waited: {quick:?}");
    assert_eq!(a.server_starts(), 1);
    a.shutdown().await;
    log.assert_all_gone();
}

#[tokio::test]
async fn side_by_side_a_read_doesnt_wait_for_an_edit() {
    // Rule 1: a live edit's template is answered 1.5 s late; a read of another instance, sent
    // meanwhile, doesn't wait for it, and the edit is whole.
    use betterstudio_adapter_studio::SetPropertiesRequest;
    use betterstudio_adapter_studio::luau::PropertyValue;
    let log = LogDir::new();
    let scenario = "normal,answer_late=1:execute_luau:1500";
    let a = adapter_with_timeout(scenario, &log, Duration::from_secs(10));
    read(&a, ROUND_TRIP).await.1.unwrap();
    let edit = SetPropertiesRequest {
        studio_id: STUDIO.into(),
        path: ROUND_TRIP.into(),
        properties: [("Transparency".to_string(), PropertyValue::Number(0.5))].into(),
        conflict_scope: None,
    };
    let beside = async {
        logged(&log, "luau set_properties", 1).await;
        read(&a, BASEPLATE).await
    };
    let (edited, (quick, other)) = tokio::join!(a.set_properties(&edit, None, false), beside);
    assert_eq!(edited.status(), Status::Succeeded, "{edited:#?}");
    assert_eq!(other.unwrap(), BASEPLATE);
    assert!(quick < Duration::from_millis(1000), "it waited: {quick:?}");
    a.shutdown().await;
    log.assert_all_gone();
}

#[tokio::test]
async fn side_by_side_a_hung_call_leaves_a_server_that_answers_others() {
    // Rule 2: the first call is never answered and runs out of its 1.5 s. The server has answered
    // another call since, and a third is still waiting for its answer (it comes 1 s late): only
    // the hung call fails, and the third gets its answer from the same server.
    let log = LogDir::new();
    let scenario = "normal,never_answer=1:inspect_instance,answer_late=3:inspect_instance:1000";
    let a = adapter_with_timeout(scenario, &log, Duration::from_millis(1500));
    let others = async {
        logged(&log, INSPECT, 1).await;
        tokio::time::sleep(Duration::from_millis(500)).await;
        let answered = read(&a, ROUND_TRIP).await.1;
        tokio::time::sleep(Duration::from_millis(400)).await;
        (answered, read(&a, ROUND_TRIP).await.1)
    };
    let ((took, hung), (second, third)) = tokio::join!(read(&a, BASEPLATE), others);
    let hung = hung.unwrap_err();
    assert_eq!(hung.code, ErrorCode::Timeout, "{hung:?}");
    assert!(hung.retriable);
    assert!(took >= Duration::from_millis(1500), "{took:?}");
    assert_eq!(second.unwrap(), ROUND_TRIP);
    assert_eq!(
        third.unwrap(),
        ROUND_TRIP,
        "cut off by another agent's timeout"
    );
    assert_eq!(a.server_starts(), 1, "the server was never replaced");
    a.shutdown().await;
    log.assert_all_gone();
}

#[tokio::test]
async fn side_by_side_a_server_silent_for_a_whole_call_timeout_is_stopped() {
    // Rule 2: the server answers nobody. When the first call runs out of its 1 s, the server has
    // owed an answer for all of it, so it is stopped although a second call, sent 0.6 s later, is
    // still waiting; that one fails with it at once instead of waiting out its own 1 s. The next
    // call starts a new server.
    let log = LogDir::new();
    let c = connection("hang", &log, Duration::from_secs(1));
    c.server_info().await.unwrap();
    let second = async {
        logged(&log, "tools/call list_roblox_studios", 1).await;
        tokio::time::sleep(Duration::from_millis(600)).await;
        let started = Instant::now();
        (list(&c).await.unwrap_err(), started.elapsed())
    };
    let (first, (second, took)) = tokio::join!(list(&c), second);
    assert!(matches!(first, Err(CallError::Timeout { .. })), "{first:?}");
    assert!(
        matches!(second, CallError::Disconnected { .. }),
        "{second:?}"
    );
    assert!(took < Duration::from_millis(900), "{took:?}");
    assert_eq!(from_call_error(&second).code, ErrorCode::NotConnected);
    assert!(from_call_error(&second).retriable);
    c.server_info().await.unwrap();
    assert_eq!(c.starts(), 2, "the next call started a new server");
    assert!(c.shutdown().await.exited);
    log.assert_all_gone();
}

#[tokio::test]
async fn side_by_side_a_short_deadline_doesnt_cut_off_another_operations_call() {
    // Rule 2, and decision 0010 rule 16: an operation with 0.5 s left makes a call that is never
    // answered. It gives up by its own deadline, and the other operation's call, still waiting
    // after 0.5 s of its 10, gets its answer: the server hasn't been silent for a call's whole cap.
    let log = LogDir::new();
    let scenario =
        "normal,answer_late=1:list_roblox_studios:1500,never_answer=2:list_roblox_studios";
    let c = connection(scenario, &log, Duration::from_secs(10));
    c.server_info().await.unwrap();
    let hurried = async {
        logged(&log, "tools/call list_roblox_studios", 1).await;
        let started = Instant::now();
        let end = started + Duration::from_millis(500);
        let gave_up = deadline::within(end, list(&c)).await.unwrap_err();
        (gave_up, started.elapsed())
    };
    let (patient, (gave_up, took)) = tokio::join!(list(&c), hurried);
    assert!(
        matches!(
            gave_up,
            CallError::Timeout {
                stage: Stage::Call(StudioTool::ListRobloxStudios),
                ..
            }
        ),
        "{gave_up:?}"
    );
    assert!(took < Duration::from_millis(900), "{took:?}");
    assert!(patient.unwrap().text.contains(STUDIO), "its own answer");
    assert_eq!(c.starts(), 1);
    assert!(c.shutdown().await.exited);
    log.assert_all_gone();
}

#[tokio::test]
async fn side_by_side_a_tool_list_that_never_comes_leaves_the_calls_that_wait() {
    // Rule 2: while a call waits for its answer (2 s late), the server says its tools changed. The
    // next request asks for the new list, never gets it and gives up after 0.6 s; the server stays
    // for the call that waits. The list is still owed a check (0007 rule 5), so the request after
    // that asks again and finds what changed.
    let log = LogDir::new();
    let scenario = "list_changed,answer_late=1:list_roblox_studios:2000,never_answer=2:tools/list";
    let c = connection(scenario, &log, Duration::from_secs(10));
    assert!(c.contract().await.unwrap().disabled.is_empty());
    let others = async {
        logged(&log, "tools/call list_roblox_studios", 1).await;
        // The notification goes out right after that line.
        tokio::time::sleep(Duration::from_millis(200)).await;
        let end = Instant::now() + Duration::from_millis(600);
        let no_list = deadline::within(end, c.contract()).await;
        (no_list, c.contract().await)
    };
    let (patient, (no_list, checked)) = tokio::join!(list(&c), others);
    assert!(
        matches!(
            no_list,
            Err(CallError::Timeout {
                stage: Stage::ListTools,
                ..
            })
        ),
        "{no_list:?}"
    );
    assert!(patient.unwrap().text.contains(STUDIO), "cut off");
    assert!(!checked.unwrap().disabled.is_empty(), "never checked again");
    assert_eq!(log.count("tools/list"), 3);
    assert_eq!(c.starts(), 1);
    assert!(c.shutdown().await.exited);
    log.assert_all_gone();
}

#[tokio::test]
async fn side_by_side_shutdown_cuts_every_call_short() {
    // Stopping is final for every call in flight: each fails as a lost connection at once, the one
    // server is gone, and nothing starts again.
    let log = LogDir::new();
    let c = connection("hang", &log, Duration::from_secs(30));
    c.server_info().await.unwrap();
    let stop = async {
        logged(&log, "tools/call list_roblox_studios", 1).await;
        // The fake reads its next message only after it has logged this one, so give the other
        // two time to be written.
        tokio::time::sleep(Duration::from_millis(300)).await;
        let started = Instant::now();
        (c.shutdown().await, started.elapsed())
    };
    let (one, two, three, (report, took)) = tokio::join!(list(&c), list(&c), list(&c), stop);
    for cut in [one, two, three] {
        assert!(
            matches!(cut, Err(CallError::Disconnected { .. })),
            "{cut:?}"
        );
    }
    assert!(took < Duration::from_secs(5), "{took:?}");
    assert!(report.exited);
    let pid = report.pid.expect("shutdown stopped the server itself");
    assert!(!process_exists(pid));
    assert_eq!(c.starts(), 1);
    assert!(list(&c).await.is_err());
    assert_eq!(c.starts(), 1, "nothing starts again");
    log.assert_all_gone();
}
