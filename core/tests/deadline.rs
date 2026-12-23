//! Daemon-side deadlines (roadmap 1.7 plan, Phase 4.4; decision 0010 rule 16): the dispatcher
//! runs each operation under its deadline, and a hung or slow Studio ends in the daemon's own
//! answer by then. These run the dispatcher in this process, with the fake Studio server, short
//! deadlines (`Dispatcher::with_deadline`) and the adapter's default 30 s call cap, so each test
//! shows that the deadline, not the cap, bounds the answer. Each asserts the handler's time against
//! the deadline the operation ran under and against its descriptor's `deadline_seconds`, the whole
//! answer's against what a front door waits ([`Harness::in_time`]), and that every fake it started
//! has exited.
//!
//! Run them with `cargo test --workspace --locked deadline`.

mod support;

use std::time::{Duration, Instant};

use betterstudio_adapter_filesystem::file_revision;
use betterstudio_adapter_studio::StudioTool;
use betterstudio_adapter_studio::test_support::cut_next_call;
use betterstudio_core::registry::Registry;
use betterstudio_protocol::{ChangeState, ErrorCode, OperationResult, Status};
use serde_json::{Value, json};
use support::harness::{Harness, Options, ROUND_TRIP, SCRIPT, STUDIO};

/// A dispatcher whose Studio is the fake in `scenario`, with the adapter's default caps (30 s
/// per call) except a 1 s recovery budget and a 100 ms pause before a second readback, and
/// `deadlines` replacing the descriptors' ([`Harness::new`]).
fn harness(scenario: &str, deadlines: &[(&str, Duration)]) -> Harness {
    Harness::new(scenario, deadlines)
}

fn read_input() -> Value {
    json!({ "studio_id": STUDIO, "path": ROUND_TRIP })
}

#[test]
fn deadline_studio_read_against_a_hung_studio_is_the_daemons_answer() {
    let deadline = Duration::from_secs(2);
    let h = harness("hang", &[("studio.read", deadline)]);
    let (result, took) = h.run("studio.read", read_input());
    assert_eq!(result.status, Status::Failed, "{result:#?}");
    assert_eq!(result.errors[0].code, ErrorCode::Timeout);
    assert!(result.errors[0].retriable);
    h.in_time("studio.read", took, deadline);
    assert!(
        took >= Duration::from_millis(1500),
        "the call ran to the deadline: {took:?}"
    );
    h.finish();
}

#[test]
fn deadline_studio_read_with_slow_replies_is_the_daemons_answer() {
    // Each call waits 800 ms, so the read's two calls need 1.6 s; under a 1.2 s deadline the
    // second call isn't sent (less than 1 s left), and the read says so instead of running on.
    let h = harness(
        "normal,slow_reply_ms=800",
        &[("studio.read", Duration::from_millis(1200))],
    );
    let (result, took) = h.run("studio.read", read_input());
    assert_eq!(result.errors[0].code, ErrorCode::Timeout, "{result:#?}");
    h.in_time("studio.read", took, Duration::from_millis(1200));
    h.finish();
}

#[test]
fn deadline_set_properties_against_a_hung_template_is_the_daemons_answer() {
    // The template hangs: it gets the time until the deadline less the recovery budget, then
    // the recovery reads back within the budget, and the answer comes by the deadline.
    let deadline = Duration::from_secs(3);
    let h = harness("write_hang", &[("studio.set_properties", deadline)]);
    let (read, _) = h.run("studio.read", read_input());
    assert_eq!(read.status, Status::Succeeded, "{read:#?}");
    let (result, took) = h.run(
        "studio.set_properties",
        json!({ "studio_id": STUDIO, "path": ROUND_TRIP, "properties": { "Transparency": 0.5 } }),
    );
    assert_eq!(result.status, Status::Failed, "{result:#?}");
    assert_eq!(result.changes[0].state, ChangeState::Unknown);
    let error = &result.errors[0];
    assert_eq!(error.code, ErrorCode::Timeout);
    assert!(!error.retriable);
    let recovery = &error.details.as_ref().unwrap()["recovery"];
    assert!(recovery["state"].is_string(), "{recovery}");
    h.in_time("studio.set_properties", took, deadline);
    assert!(
        took >= Duration::from_millis(1500),
        "the template ran to the deadline less the budget: {took:?}"
    );
    assert_eq!(h.log.count("luau set_properties"), 1, "never sent twice");
    h.finish();
}

#[test]
fn deadline_set_properties_with_no_time_left_to_send_sends_nothing() {
    // Each call waits 700 ms. Under a 2 s deadline with a 1 s recovery budget, the calls before
    // the template have until 1 s: the check before sending takes 700 ms, so the template, with
    // less than 1 s left, isn't sent: failed, timeout, retriable, the change planned.
    let deadline = Duration::from_secs(2);
    let h = harness(
        "normal,slow_reply_ms=700",
        &[("studio.set_properties", deadline)],
    );
    let (read, _) = h.run("studio.read", read_input());
    assert_eq!(read.status, Status::Succeeded, "{read:#?}");
    let (result, took) = h.run(
        "studio.set_properties",
        json!({ "studio_id": STUDIO, "path": ROUND_TRIP, "properties": { "Transparency": 0.5 } }),
    );
    assert_eq!(result.status, Status::Failed, "{result:#?}");
    assert_eq!(result.changes[0].state, ChangeState::Planned);
    let error = &result.errors[0];
    assert_eq!(error.code, ErrorCode::Timeout);
    assert!(error.retriable);
    assert_eq!(error.details.as_ref().unwrap()["reason"], "deadline");
    assert_eq!(h.log.count("luau set_properties"), 0, "nothing sent");
    h.in_time("studio.set_properties", took, deadline);
    h.finish();
}

#[test]
fn deadline_sync_write_script_against_a_hung_studio_is_the_daemons_answer() {
    // Studio hangs for the check before the write and for the poll after it: the file is written,
    // and the answer, partially_applied with timeout, comes by the deadline. The check may take
    // 10 s, so the deadline leaves 5 s after it, as the real one does at least (25 s, less 10 s
    // for the file's turn and 10 s for the check). A shorter one would be over when the check is,
    // and the file written only then.
    let deadline = Duration::from_secs(15);
    let h = harness("hang", &[("sync.write_script", deadline)]);
    let expected = betterstudio_adapter_filesystem::file_revision(b"return {}\n");
    let (result, took) = h.run_with(
        "sync.write_script",
        json!({
            "expected_revision": expected.as_str(),
            "input": {
                "studio_id": STUDIO,
                "path": SCRIPT,
                "content": "return { changed = true }\n",
                "wait_seconds": 30
            }
        }),
    );
    h.in_time("sync.write_script", took, deadline);
    assert_eq!(
        h.log.count("started"),
        2,
        "the check's server, then the poll's"
    );
    assert_eq!(result.status, Status::PartiallyApplied, "{result:#?}");
    assert_eq!(result.changes[0].state, ChangeState::Written);
    assert_eq!(result.errors[0].code, ErrorCode::Timeout);
    h.finish();
}

#[test]
fn deadline_run_tests_that_hang_is_the_daemons_answer_and_the_playtest_stops() {
    // The tests hang: they get the time until the deadline less the time kept for stopping, then
    // the playtest is stopped through a new server, and the answer comes by the deadline. The probe
    // starts the first server, so a slow machine's start isn't taken from the tests.
    let deadline = Duration::from_secs(10);
    let h = Harness::with(Options {
        scenario: "normal,playtest=hang",
        deadlines: &[("studio.run_tests", deadline)],
        world: true,
        configure: |config| config.playtest_stop_budget = Duration::from_secs(4),
        ..Options::default()
    });
    h.run("studio.probe", json!({ "studio_id": STUDIO }));
    let (result, took) = h.run("studio.run_tests", json!({ "studio_id": STUDIO }));
    assert_eq!(result.status, Status::Failed, "{result:#?}");
    let error = &result.errors[0];
    assert_eq!(error.code, ErrorCode::Timeout);
    let details = error.details.as_ref().unwrap();
    assert_eq!(details["reason"], "tests_timed_out");
    assert!(details.get("playtest").is_none(), "it stopped: {details}");
    h.in_time("studio.run_tests", took, deadline);
    assert!(
        took >= Duration::from_millis(5500),
        "the tests ran to the deadline less the budget: {took:?}"
    );
    assert_eq!(h.log.count("luau run_tests"), 1, "never run twice");
    assert_eq!(h.log.count("play stopped"), 1);
    h.finish();
}

#[test]
fn deadline_run_tests_that_hang_in_a_playtest_that_wont_stop_is_still_in_time() {
    // Nothing goes well: the tests hang, and Studio refuses every stop. Stopping is tried until its
    // time is over, not longer, and the answer says what a person must do.
    let deadline = Duration::from_secs(9);
    let h = Harness::with(Options {
        scenario: "normal,playtest=hang,playtest=stop_fails",
        deadlines: &[("studio.run_tests", deadline)],
        world: true,
        configure: |config| config.playtest_stop_budget = Duration::from_secs(3),
        ..Options::default()
    });
    h.run("studio.probe", json!({ "studio_id": STUDIO }));
    let (result, took) = h.run("studio.run_tests", json!({ "studio_id": STUDIO }));
    assert_eq!(result.errors[0].code, ErrorCode::Timeout, "{result:#?}");
    let details = result.errors[0].details.as_ref().unwrap();
    assert_eq!(details["reason"], "tests_timed_out");
    assert_eq!(details["playtest"], "left_running");
    assert!(result.errors[0].message.contains("press Stop"));
    h.in_time("studio.run_tests", took, deadline);
    assert!(h.log.count("asked to stop") >= 2, "tried again");
    h.finish();
}

/// Decision 0013 rule 4: a test run keeps every other call out of Studio, for up to 50 s when the
/// tests hang. A script write that never gets to look at Studio in that time writes nothing: Studio
/// can be reached, and here it holds a person's edit that the write would replace.
#[test]
fn deadline_a_script_write_beside_a_hanging_test_run_writes_nothing() {
    let h = Harness::with(Options {
        scenario: "normal,playtest=hang,studio_edit=ServerScriptService.FixtureDoorLogic",
        deadlines: &[
            ("studio.run_tests", Duration::from_secs(16)),
            ("sync.write_script", Duration::from_secs(4)),
        ],
        world: true,
        sync: true,
        configure: |config| config.playtest_stop_budget = Duration::from_secs(4),
        ..Options::default()
    });
    let before = std::fs::read(h.folder().join(SCRIPT)).unwrap();
    let write = json!({
        "expected_revision": file_revision(&before),
        "input": { "studio_id": STUDIO, "path": SCRIPT, "content": "return { changed = true }\n" }
    });
    // By itself the write is refused for the person's edit.
    let (alone, _) = h.run_with("sync.write_script", write.clone());
    assert_eq!(alone.errors[0].code, ErrorCode::StaleRevision, "{alone:#?}");
    std::thread::scope(|threads| {
        let tests = threads.spawn(|| h.run("studio.run_tests", json!({ "studio_id": STUDIO })));
        let deadline = Instant::now() + Duration::from_secs(10);
        while h.log.count("luau run_tests") == 0 {
            assert!(Instant::now() < deadline, "the tests never started");
            std::thread::sleep(Duration::from_millis(20));
        }
        let (beside, took) = h.run_with("sync.write_script", write);
        assert_eq!(beside.status, Status::Failed, "{beside:#?}");
        assert_eq!(beside.changes[0].state, ChangeState::Planned);
        let error = &beside.errors[0];
        assert_eq!(error.code, ErrorCode::CapabilityUnavailable);
        assert_eq!(error.details.as_ref().unwrap()["reason"], "studio_busy");
        assert!(error.retriable);
        h.in_time("sync.write_script", took, Duration::from_secs(4));
        let (tests, _) = tests.join().unwrap();
        assert_eq!(tests.errors[0].code, ErrorCode::Timeout, "{tests:#?}");
    });
    assert_eq!(std::fs::read(h.folder().join(SCRIPT)).unwrap(), before);
    h.finish();
}

#[test]
fn deadline_every_builtin_operation_declares_one() {
    // Decision 0010 rule 16 asks it of every changing operation; 1.7 gives every operation one,
    // so a front door never has to guess.
    for d in Registry::builtin().list() {
        assert!(
            d.deadline_seconds.is_some_and(|s| s > 0),
            "{} has no deadline",
            d.name.as_str()
        );
    }
    let declared = |name: &str| {
        Registry::builtin()
            .list()
            .into_iter()
            .find(|d| d.name.as_str() == name)
            .and_then(|d| d.deadline_seconds)
    };
    assert_eq!(declared("studio.set_properties"), Some(60));
    assert_eq!(declared("sync.write_script"), Some(55));
    // Decision 0013 rule 2: inside the 60 s Codex waits for a tool by default.
    assert_eq!(declared("studio.run_tests"), Some(50));
    assert_eq!(declared("daemon.shutdown"), Some(15));
}

/// Whether `result` says that a server may still be running.
fn says_one_still_runs(result: &OperationResult) -> bool {
    let mut warnings = result.warnings.iter();
    warnings.any(|w| w.message.contains("hasn't exited yet"))
}

fn slow_to_exit(h: &Harness) -> Vec<u32> {
    h.dispatcher
        .state()
        .studio()
        .adapter()
        .servers_slow_to_exit()
}

fn wait_until_none_runs(h: &Harness) {
    let until = Instant::now() + Duration::from_secs(20);
    while !slow_to_exit(h).is_empty() {
        assert!(Instant::now() < until, "it never went");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Checks that `result` says that the one server stopped so far may still be running, that it
/// does, and that later answers say so too, until it has gone.
fn says_what_still_runs(h: &Harness, result: &OperationResult) {
    let status = || h.run("daemon.status", json!({})).0;
    assert!(says_one_still_runs(result), "{result:#?}");
    assert_eq!(slow_to_exit(h).len(), 1);
    assert!(says_one_still_runs(&status()));
    wait_until_none_runs(h);
    assert!(!says_one_still_runs(&status()));
}

/// How much longer than its deadline a server that is slow to exit runs in the tests below: more
/// than any answer may be late.
const LINGERS: Duration = Duration::from_secs(5);

#[test]
fn deadline_studio_read_isnt_late_for_a_server_slow_to_exit() {
    let deadline = Duration::from_secs(2);
    let h = harness("hang", &[("studio.read", deadline)]);
    h.linger(LINGERS);
    let (result, took) = h.run("studio.read", read_input());
    h.in_time("studio.read", took, deadline);
    assert_eq!(result.errors[0].code, ErrorCode::Timeout, "{result:#?}");
    says_what_still_runs(&h, &result);
    h.finish();
}

#[test]
fn deadline_set_properties_isnt_late_for_a_server_slow_to_exit() {
    let deadline = Duration::from_secs(4);
    let h = harness("write_hang", &[("studio.set_properties", deadline)]);
    h.run("studio.read", read_input());
    h.linger(LINGERS);
    let (result, took) = h.run(
        "studio.set_properties",
        json!({ "studio_id": STUDIO, "path": ROUND_TRIP, "properties": { "Transparency": 0.5 } }),
    );
    h.in_time("studio.set_properties", took, deadline);
    assert_eq!(result.changes[0].state, ChangeState::Unknown, "{result:#?}");
    says_what_still_runs(&h, &result);
    h.finish();
}

#[test]
fn deadline_sync_write_script_isnt_late_for_a_server_slow_to_exit() {
    let deadline = Duration::from_secs(3);
    let h = harness("hang", &[("sync.write_script", deadline)]);
    h.linger(LINGERS);
    let (result, took) = h.run_with(
        "sync.write_script",
        json!({
            "expected_revision": file_revision(b"return {}\n").as_str(),
            "input": {
                "studio_id": STUDIO,
                "path": SCRIPT,
                "content": "return { changed = true }\n",
                "wait_seconds": 30
            }
        }),
    );
    h.in_time("sync.write_script", took, deadline);
    assert_eq!(result.changes[0].state, ChangeState::Written, "{result:#?}");
    says_what_still_runs(&h, &result);
    h.finish();
}

#[test]
fn deadline_a_repeated_request_says_what_still_runs_now() {
    // The MCP server repeats a request, with its key, when its connection to the daemon broke
    // (decision 0010 rule 19). It gets the first result back, but with the servers that are slow to
    // exit now, not those that were then.
    // The read has time for a server that is slow to start too, and the one it loses runs for longer
    // than that.
    let h = harness(
        "write_hang",
        &[
            ("studio.set_properties", Duration::from_secs(4)),
            ("studio.read", Duration::from_secs(8)),
        ],
    );
    let write = || {
        let input = json!({
            "studio_id": STUDIO, "path": ROUND_TRIP, "properties": { "Transparency": 0.5 }
        });
        let request = json!({ "idempotency_key": "slow-to-exit", "input": input });
        let (result, _) = h.run_with("studio.set_properties", request);
        assert_eq!(result.changes[0].state, ChangeState::Unknown, "{result:#?}");
        result
    };
    h.run("studio.read", read_input());
    h.linger(LINGERS);
    assert!(says_one_still_runs(&write()));
    wait_until_none_runs(&h);
    assert!(!says_one_still_runs(&write()), "it has gone since");
    // Another server is lost, and is slow to exit too.
    let adapter = h.dispatcher.state().studio().adapter();
    h.linger(Duration::from_secs(10));
    cut_next_call(adapter, StudioTool::InspectInstance, Duration::ZERO);
    h.run("studio.read", read_input());
    assert!(says_one_still_runs(&write()), "one runs now");
    wait_until_none_runs(&h);
    assert_eq!(h.log.count("luau set_properties"), 1, "never sent twice");
    h.finish();
}
