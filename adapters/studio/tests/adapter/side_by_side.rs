//! Calls that overlap on the one server (decision 0014 rules 1 and 2): a slow or hung call is its
//! own agent's problem. One that runs out of time gives its server up, but cuts nobody off.
//!
//! The fake holds back the answers these scenarios name, or never gives them, while it goes on
//! answering others, as Studio's own server was measured to (0014's evidence). Where a call runs
//! out of time here, it is by its operation's deadline ([`hurried`]): a call itself may take 20 s,
//! longer than any of these tests.

use std::future::Future;
use std::time::{Duration, Instant};

use betterstudio_adapter_studio::connection::{
    CallError, Connection, ConnectionConfig, LaunchCommand, LaunchPlan, Stage, deadline,
};
use betterstudio_adapter_studio::errors::from_call_error;
use betterstudio_adapter_studio::probe::PROBE_LUAU;
use betterstudio_adapter_studio::test_support::{call, linger};
use betterstudio_adapter_studio::{ReadRequest, StudioAdapter, StudioTool, ToolReply};
use betterstudio_protocol::{ErrorCode, Status};
use serde_json::{Map, json};

use crate::support::{LogDir, fake_args, fake_bin};

const STUDIO: &str = "<studio-id-1>";
const BASEPLATE: &str = "Workspace.Baseplate";
const ROUND_TRIP: &str = "Workspace.FixtureLab.RoundTrip";
const LIST: &str = "tools/call list_roblox_studios";
const INSPECT: &str = "tools/call inspect_instance";

fn config(scenario: &str, log: &LogDir) -> ConnectionConfig {
    let mut config = ConnectionConfig::new(LaunchPlan::Command(
        LaunchCommand::program(fake_bin()).with_args(fake_args(scenario, log)),
    ));
    config.call_timeout = Duration::from_secs(20);
    config.min_call_time = Duration::from_millis(100);
    config
}

fn connection(scenario: &str, log: &LogDir) -> Connection {
    Connection::new(config(scenario, log))
}

/// `work`, in an operation that has one second for it.
async fn hurried<T>(work: impl Future<Output = T>) -> T {
    deadline::within(Instant::now() + Duration::from_secs(1), work).await
}

async fn list(c: &Connection) -> Result<ToolReply, CallError> {
    call(c, StudioTool::ListRobloxStudios, Map::new()).await
}

async fn inspect(c: &Connection) -> Result<ToolReply, CallError> {
    let arguments = json!({ "studio_id": STUDIO, "datamodel_type": "Edit", "path": BASEPLATE });
    let arguments = arguments.as_object().unwrap().clone();
    call(c, StudioTool::InspectInstance, arguments).await
}

/// The path that a read of `path` answers for.
async fn read(a: &StudioAdapter, path: &str) -> String {
    let request = ReadRequest {
        studio_id: STUDIO.into(),
        path: path.into(),
        properties: None,
        since_revision: None,
    };
    a.read(&request).await.expect("the read works").path
}

/// Waits until the fake has logged `line` `n` times.
async fn logged(log: &LogDir, line: &str, n: usize) {
    let until = Instant::now() + Duration::from_secs(10);
    while log.count(line) < n {
        assert!(Instant::now() < until, "{n} × {line:?}: {:?}", log.lines());
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

/// Waits until the `n`th server process, counted from 1, has gone.
async fn gone(log: &LogDir, n: usize) {
    let pid = log.pids()[n - 1];
    let until = Instant::now() + Duration::from_secs(10);
    while log.runs(pid) {
        assert!(Instant::now() < until, "server {n} is still running");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

fn ran_out(answer: Result<ToolReply, CallError>) {
    assert!(
        matches!(answer, Err(CallError::Timeout { .. })),
        "{answer:?}"
    );
}

#[tokio::test]
async fn side_by_side_a_slow_read_doesnt_hold_up_another() {
    // Rule 1: the first read's inspect is answered only once a second agent's read is done. Each
    // gets its own answer, on the one server.
    let log = LogDir::new();
    let scenario = "normal,answer_late=1:inspect_instance:cue";
    let a = StudioAdapter::new(config(scenario, &log));
    let second = async {
        logged(&log, INSPECT, 1).await;
        let path = read(&a, ROUND_TRIP).await;
        log.cue();
        path
    };
    let (first, second) = tokio::join!(read(&a, BASEPLATE), second);
    assert_eq!((first.as_str(), second.as_str()), (BASEPLATE, ROUND_TRIP));
    assert_eq!(a.server_starts(), 1);
    a.shutdown().await;
    log.assert_all_gone();
}

#[tokio::test]
async fn side_by_side_a_read_doesnt_wait_for_an_edit() {
    // Rule 1: a live edit's template is answered only once a read of another instance is done, and
    // the edit is whole.
    use betterstudio_adapter_studio::SetPropertiesRequest;
    use betterstudio_adapter_studio::luau::PropertyValue;
    let log = LogDir::new();
    let scenario = "normal,answer_late=1:execute_luau:cue";
    let a = StudioAdapter::new(config(scenario, &log));
    read(&a, ROUND_TRIP).await;
    let edit = SetPropertiesRequest {
        studio_id: STUDIO.into(),
        path: ROUND_TRIP.into(),
        properties: [("Transparency".to_string(), PropertyValue::Number(0.5))].into(),
        conflict_scope: None,
    };
    let beside = async {
        logged(&log, "luau set_properties", 1).await;
        let path = read(&a, BASEPLATE).await;
        log.cue();
        path
    };
    let (edited, other) = tokio::join!(a.set_properties(&edit, None, false), beside);
    assert_eq!(edited.status(), Status::Succeeded, "{edited:#?}");
    assert_eq!(other, BASEPLATE);
    a.shutdown().await;
    log.assert_all_gone();
}

#[tokio::test]
async fn side_by_side_a_call_that_runs_out_of_time_cuts_nobody_off() {
    // Rule 2: agent A's call is never answered and runs out of time. Its server is given up on, but
    // agent B is still waiting for an answer there, so it stays until B has it. Agent C's call,
    // sent meanwhile, goes to a new server.
    let log = LogDir::new();
    let scenario =
        "normal,never_answer=1:list_roblox_studios,answer_late=2:list_roblox_studios:cue";
    let c = connection(scenario, &log);
    c.server_info().await.unwrap();
    let a_then_c = async {
        ran_out(hurried(list(&c)).await);
        assert!(!inspect(&c).await.unwrap().is_error);
        assert_eq!(c.starts(), 2);
        assert!(log.runs(log.pids()[0]), "B still waits on it");
        log.cue();
    };
    let b = async {
        logged(&log, LIST, 1).await;
        list(&c).await
    };
    let ((), b) = tokio::join!(a_then_c, b);
    assert!(b.expect("its answer").text.contains(STUDIO));
    gone(&log, 1).await;
    assert!(!inspect(&c).await.unwrap().is_error);
    assert_eq!(c.starts(), 2, "the new server stays");
    assert!(c.shutdown().await.exited);
    log.assert_all_gone();
}

#[tokio::test]
async fn side_by_side_a_dead_server_holds_up_only_the_calls_it_has() {
    // Rule 2: the server has stopped answering `list_roblox_studios`. A runs out of time; B, which
    // asked it the same, runs out by itself later, as it would alone. Between the two, a call that
    // is sent anew goes to a new server and is answered.
    let log = LogDir::new();
    let c = connection("normal,never_answer=*:list_roblox_studios", &log);
    c.server_info().await.unwrap();
    let b_ends = Instant::now() + Duration::from_secs(5);
    let a_then_c = async {
        ran_out(hurried(list(&c)).await);
        assert!(!inspect(&c).await.unwrap().is_error);
        assert_eq!(c.starts(), 2);
        assert!(Instant::now() < b_ends, "while B still waits");
    };
    let ((), b) = tokio::join!(a_then_c, deadline::within(b_ends, list(&c)));
    ran_out(b);
    gone(&log, 1).await;
    assert!(c.shutdown().await.exited);
    log.assert_all_gone();
}

#[tokio::test]
async fn side_by_side_calls_that_run_out_together_leave_no_server_behind() {
    // Rule 2: two calls with one deadline on a server that answers neither. Whoever gives up first,
    // nobody waits on it afterwards, so it goes, with no further call to notice it.
    let log = LogDir::new();
    let c = connection("normal,never_answer=*:list_roblox_studios", &log);
    c.server_info().await.unwrap();
    let (one, two) = hurried(async { tokio::join!(list(&c), list(&c)) }).await;
    ran_out(one);
    ran_out(two);
    gone(&log, 1).await;
    assert!(!inspect(&c).await.unwrap().is_error);
    assert_eq!(c.starts(), 2);
    assert!(c.shutdown().await.exited);
    log.assert_all_gone();
}

#[tokio::test]
async fn side_by_side_a_tool_list_that_never_comes_leaves_the_calls_that_wait() {
    // Rule 2: while agent A's call waits, the server says its tools changed. The next request asks
    // for the new list (0007 rule 5), never gets it, and gives the server up. A still gets its
    // answer there, and nothing goes out unchecked: the request after that starts a new server,
    // whose tools are listed first.
    let log = LogDir::new();
    let scenario = "list_changed,answer_late=1:list_roblox_studios:cue,never_answer=2:tools/list";
    let c = connection(scenario, &log);
    assert!(c.contract().await.unwrap().disabled.is_empty());
    let others = async {
        logged(&log, LIST, 1).await;
        // The first request that has heard the news asks for the list.
        let no_list = loop {
            match hurried(c.contract()).await {
                Ok(_) => tokio::time::sleep(Duration::from_millis(5)).await,
                Err(e) => break e,
            }
        };
        assert!(
            matches!(
                no_list,
                CallError::Timeout {
                    stage: Stage::ListTools,
                    ..
                }
            ),
            "{no_list:?}"
        );
        assert!(c.contract().await.unwrap().disabled.is_empty());
        assert_eq!(c.starts(), 2);
        log.cue();
    };
    let (patient, ()) = tokio::join!(list(&c), others);
    assert!(patient.expect("its answer").text.contains(STUDIO));
    assert_eq!(log.count("tools/list"), 3);
    assert!(c.shutdown().await.exited);
    log.assert_all_gone();
}

#[tokio::test]
async fn side_by_side_a_server_given_up_on_under_another_request_is_replaced() {
    // Rule 2: a call runs out of time while another request has the connection's lock, because it
    // waits for the server's new tool list. Nobody can let the server go just then, so the next
    // request does, and starts another.
    let log = LogDir::new();
    let scenario = "list_changed,never_answer=1:list_roblox_studios,answer_late=2:tools/list:cue";
    let c = connection(scenario, &log);
    c.contract().await.unwrap();
    let news = async {
        // The first request that has heard the news waits for the list until the cue.
        while log.count("tools/list") < 2 {
            c.contract().await.unwrap();
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    let hung = async {
        ran_out(hurried(list(&c)).await);
        logged(&log, "tools/list", 2).await;
        log.cue();
    };
    tokio::join!(news, hung);
    assert!(inspect(&c).await.is_ok());
    assert_eq!(c.starts(), 2);
    assert!(c.shutdown().await.exited);
    log.assert_all_gone();
}

#[tokio::test]
async fn side_by_side_luau_waits_for_the_server_that_replaced_the_one_it_waited_on() {
    // Rule 2, "Luau waits for its Studio": it waits for the first server to list the Studio. That
    // answer comes on the test's cue, after another call ran out of time there, so the Luau goes to
    // the next server, and only once that one lists the Studio too.
    let log = LogDir::new();
    let scenario = "normal,answer_late=1:list_roblox_studios:cue,never_answer=1:inspect_instance";
    let c = connection(scenario, &log);
    let luau = json!({ "studio_id": STUDIO, "datamodel_type": "Edit", "code": PROBE_LUAU });
    let luau = call(
        &c,
        StudioTool::ExecuteLuau,
        luau.as_object().unwrap().clone(),
    );
    let beside = async {
        logged(&log, LIST, 1).await;
        ran_out(hurried(inspect(&c)).await);
        log.cue();
    };
    let (answer, ()) = tokio::join!(luau, beside);
    assert!(answer.unwrap().text.contains("probe/1"));
    assert_eq!(c.starts(), 2);
    let lines = log.lines();
    let second = lines.iter().rposition(|l| l == "started").unwrap();
    let calls = lines[second..]
        .iter()
        .filter(|l| l.starts_with("tools/call "));
    let calls: Vec<&String> = calls.collect();
    assert_eq!(calls, [LIST, "tools/call execute_luau"], "{lines:#?}");
    assert!(c.shutdown().await.exited);
    log.assert_all_gone();
}

#[tokio::test]
async fn side_by_side_an_answer_nobody_can_read_fails_only_its_own_call() {
    // Rule 2: the server answered, with a kind of content that rmcp doesn't know. That is no reason
    // to give it up: the call beside it still gets its answer.
    let log = LogDir::new();
    let scenario =
        "normal,answer_late=1:list_roblox_studios:cue,answer_unreadable=1:inspect_instance";
    let c = connection(scenario, &log);
    let odd = async {
        logged(&log, LIST, 1).await;
        let odd = inspect(&c).await;
        log.cue();
        odd.unwrap_err()
    };
    let (patient, odd) = tokio::join!(list(&c), odd);
    assert!(patient.expect("its answer").text.contains(STUDIO));
    let error = from_call_error(&odd);
    assert_eq!(error.code, ErrorCode::CapabilityUnavailable, "{error:?}");
    assert!(!error.retriable);
    assert_eq!(error.details.unwrap()["reason"], "unreadable_answer");
    assert!(!inspect(&c).await.unwrap().is_error);
    assert_eq!(c.starts(), 1);
    assert!(c.shutdown().await.exited);
    log.assert_all_gone();
}

#[tokio::test]
async fn side_by_side_shutdown_cuts_every_call_short() {
    // Stopping is final for every call in flight, on the server and on one that was given up on:
    // each fails as a lost connection at once, both servers are gone, and nothing starts again.
    let log = LogDir::new();
    let c = connection("normal,never_answer=*:list_roblox_studios", &log);
    c.server_info().await.unwrap();
    let stop = async {
        ran_out(hurried(list(&c)).await);
        let on_the_new_one = async {
            // Three on the server A gave up on, A's included, and then two on the new one.
            logged(&log, LIST, 5).await;
            let started = Instant::now();
            (c.shutdown().await, started.elapsed())
        };
        let (one, two, stopped) = tokio::join!(list(&c), list(&c), on_the_new_one);
        ([one, two], stopped)
    };
    let early = async {
        logged(&log, LIST, 1).await;
        tokio::join!(list(&c), list(&c))
    };
    let ((late, (report, took)), (one, two)) = tokio::join!(stop, early);
    for cut in late.into_iter().chain([one, two]) {
        assert!(
            matches!(cut, Err(CallError::Disconnected { .. })),
            "{cut:?}"
        );
    }
    assert!(took < Duration::from_secs(5), "{took:?}");
    assert!(report.exited);
    assert_eq!(c.starts(), 2);
    for pid in log.pids() {
        assert!(!log.runs(pid), "gone when shutdown returns");
    }
    assert!(list(&c).await.is_err());
    assert_eq!(c.starts(), 2, "nothing starts again");
}

#[tokio::test]
async fn side_by_side_the_last_call_on_a_server_slow_to_exit_says_that_it_still_runs() {
    // Rule 2: agent A's call runs out of time while agent B's still waits on the same server, so
    // the server stays for B. When B's call ends too, out of time, with its answer or with one that
    // nobody can read, the server is to go, but it is slow to exit: B's answer comes in time all the same, and says that it still runs.
    let late = "answer_late=2:list_roblox_studios:cue";
    let unreadable = format!("{late},answer_unreadable=2:list_roblox_studios");
    for b_gets in ["never_answer=2:list_roblox_studios", late, &unreadable] {
        let log = LogDir::new();
        let scenario = format!("normal,never_answer=1:list_roblox_studios,{b_gets}");
        let c = connection(&scenario, &log);
        c.server_info().await.unwrap();
        linger(&c, Duration::from_secs(4));
        let pid = log.pids()[0];
        let a = async {
            ran_out(hurried(list(&c)).await);
            assert!(c.slow_to_exit().is_empty(), "B still uses it");
            log.cue();
        };
        let b = async {
            logged(&log, LIST, 1).await;
            let end = Instant::now() + Duration::from_secs(2);
            let answer = deadline::within(end, list(&c)).await;
            assert_eq!(c.slow_to_exit(), [pid], "said with B's answer");
            assert!(log.runs(pid));
            assert!(Instant::now() < end + Duration::from_millis(800));
            answer
        };
        let ((), b) = tokio::join!(a, b);
        match b {
            Ok(_) => assert_eq!(b_gets, late),
            Err(CallError::Unreadable { .. }) => assert_eq!(b_gets, unreadable),
            Err(e) => assert!(
                matches!(e, CallError::Timeout { .. }) && b_gets != late,
                "{e:?}"
            ),
        }
        gone(&log, 1).await;
        assert!(c.shutdown().await.left_running.is_empty());
        log.assert_all_gone();
    }
}

#[tokio::test]
async fn side_by_side_nobody_waits_long_for_a_server_that_wasnt_told_to_go() {
    // Agent A's call runs out of time, with time left in its operation, while another request holds
    // the same server: it asks for the new tool list, which never comes. Until that is over nobody
    // can stop the server, so A doesn't wait for it to exit.
    let log = LogDir::new();
    let scenario = "list_changed,never_answer=1:list_roblox_studios,never_answer=2:tools/list";
    let mut config = config(scenario, &log);
    config.call_timeout = Duration::from_secs(2);
    let c = Connection::new(config);
    c.contract().await.unwrap();
    let relist = async {
        logged(&log, LIST, 1).await;
        while log.count("tools/list") < 2 {
            let end = Instant::now() + Duration::from_secs(6);
            let _ = deadline::within(end, c.contract()).await;
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    let a = async {
        let started = Instant::now();
        ran_out(list(&c).await);
        started.elapsed()
    };
    let ((), took) = tokio::join!(relist, a);
    assert!(took < Duration::from_secs(3), "took {took:?}");
    c.shutdown().await;
    log.assert_all_gone();
}
