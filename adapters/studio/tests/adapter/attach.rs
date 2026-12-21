//! Waiting for Studio to attach to a server the adapter has just started (decision 0010 rule 11,
//! "Except right after a new `StudioMCP` starts"; Rik's macOS live run, step 3: a read about 1 s
//! after `StudioMCP` was killed got "No Roblox Studio instances are connected", which dropped the
//! baselines). The fake's `attach_after_ms=<n>` answers as Studio's MCP server does with nothing
//! attached for each process's first `n` ms. Every test checks, from the fake's log, that no
//! write was sent twice and that only allowlisted tools were called (reads only, apart from the
//! one write a test sends), and that every fake it started has exited.
//!
//! Run them with `cargo test -p betterstudio-adapter-studio --locked attach::`.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use betterstudio_adapter_studio::luau::PropertyValue;
use betterstudio_adapter_studio::revisions::InstanceKey;
use betterstudio_adapter_studio::test_support::kill_server;
use betterstudio_adapter_studio::{ReadRequest, SetPropertiesRequest, StudioAdapter};
use betterstudio_protocol::{ChangeState, ErrorCode, OperationResult, Status};

use crate::support::{LogDir, STUDIO, world_config};

const ROUND_TRIP: &str = "Workspace.FixtureLab.RoundTrip";
const ROUND_TRIP_ID: &str = "54312ab6-a00e-6fc0-0b30-90f9000008e3";
const LUAU_WRITE: &str = "luau set_properties";
/// How long each new fake process lists no Studio: well inside the 5 s attach wait, even on a
/// slow CI runner, and longer than one 250 ms poll.
const LATE: &str = "attach_after_ms=1000";

/// An adapter on the fake in `scenario`, with 0010's attach wait (5 s, every 250 ms), 5 s call
/// caps (commit b250203: CI's Windows runner is slow) and a 10 s recovery budget.
fn adapter(scenario: &str, log: &LogDir) -> StudioAdapter {
    let mut config = world_config(scenario, log, Duration::from_secs(5));
    config.settle_after = Duration::from_millis(300);
    config.recovery_budget = Duration::from_secs(10);
    assert_eq!(config.attach_wait, Duration::from_secs(5), "0010 rule 11");
    assert_eq!(
        config.attach_poll,
        Duration::from_millis(250),
        "0010 rule 11"
    );
    StudioAdapter::new(config)
}

fn read_request() -> ReadRequest {
    ReadRequest {
        since_revision: None,
        studio_id: STUDIO.into(),
        path: ROUND_TRIP.into(),
        properties: None,
    }
}

async fn read(a: &StudioAdapter) -> betterstudio_adapter_studio::ReadOutput {
    a.read(&read_request()).await.expect("the read works")
}

/// Writes Transparency 0.5 and returns the result envelope, checked by `validate()`.
async fn write(a: &StudioAdapter, expected: &betterstudio_protocol::Revision) -> OperationResult {
    let request = SetPropertiesRequest {
        studio_id: STUDIO.into(),
        path: ROUND_TRIP.into(),
        properties: BTreeMap::from([("Transparency".to_string(), PropertyValue::Number(0.5))]),
        conflict_scope: None,
    };
    let result = a
        .set_properties(&request, Some(expected), false)
        .await
        .into_result(false);
    if let Err(violations) = result.validate() {
        panic!("invalid result {violations:?}: {result:#?}");
    }
    result
}

fn states(result: &OperationResult) -> Vec<ChangeState> {
    result.changes.iter().map(|c| c.state).collect()
}

fn baseline_kept(a: &StudioAdapter) -> bool {
    a.revisions()
        .current(STUDIO, &InstanceKey::UniqueId(ROUND_TRIP_ID.into()))
        .is_some()
}

/// The log's lines from the `n`th process's `started` on (1 for the first).
fn from_process(log: &LogDir, n: usize) -> Vec<String> {
    let lines = log.lines();
    let start = lines
        .iter()
        .enumerate()
        .filter(|(_, l)| *l == "started")
        .nth(n - 1)
        .map(|(i, _)| i)
        .unwrap_or_else(|| panic!("no process {n}: {lines:#?}"));
    lines[start..].to_vec()
}

fn count(lines: &[String], line: &str) -> usize {
    lines.iter().filter(|l| *l == line).count()
}

/// No write was sent more than `writes` times (0 or 1), every call named an allowlisted tool,
/// and the only one that changes anything was the test's own write; then shut down and check
/// every fake exited.
async fn finish(a: StudioAdapter, log: &LogDir, writes: usize) {
    let lines = log.lines();
    assert_eq!(
        log.count(LUAU_WRITE),
        writes,
        "never sent twice: {lines:#?}"
    );
    assert_eq!(
        log.count("tools/call execute_luau"),
        writes,
        "no other execute_luau: {lines:#?}"
    );
    for line in &lines {
        if let Some(tool) = line.strip_prefix("tools/call ") {
            assert!(
                matches!(
                    tool,
                    "list_roblox_studios"
                        | "inspect_instance"
                        | "search_game_tree"
                        | "execute_luau"
                ),
                "called {tool}: {lines:#?}"
            );
        }
    }
    a.shutdown().await;
    log.assert_all_gone();
}

#[tokio::test]
async fn attach_late_read_after_a_killed_server_keeps_the_revision() {
    // (a) The live run's step 3: read, kill StudioMCP, read again at once. The new server
    // answers "No Roblox Studio instances are connected" until Studio attaches; the adapter
    // waits for the studio_id to be listed and reads, so the baseline and revision stay.
    let log = LogDir::new();
    let a = adapter(LATE, &log);
    let first = read(&a).await;
    assert!(baseline_kept(&a));
    assert!(kill_server(&a).await.is_some());
    let asked = Instant::now();
    let again = read(&a).await;
    let took = asked.elapsed();
    assert_eq!(again.revision, first.revision, "the same revision");
    assert!(!again.changed_since_last_read);
    assert!(baseline_kept(&a), "the baseline wasn't dropped");
    assert!(
        a.revisions().lost().count() == 0,
        "nothing went to the lost list"
    );
    let second = from_process(&log, 2);
    assert!(
        count(&second, "not attached inspect_instance") == 1,
        "the read met a server Studio hadn't attached to: {second:#?}"
    );
    assert!(
        count(&second, "tools/call list_roblox_studios") >= 2,
        "the adapter asked until the Studio was listed: {second:#?}"
    );
    assert_eq!(
        count(&second, "tools/call inspect_instance"),
        2,
        "the refused read, then the read once attached: {second:#?}"
    );
    assert!(took < Duration::from_secs(5), "waited {took:?}");
    finish(a, &log, 0).await;
}

#[tokio::test]
async fn attach_late_write_on_a_new_server_waits_and_is_sent_once() {
    // A write right after the kill: its check before sending meets the new server before Studio
    // attached, waits, and the write is sent once, when Studio is attached, and lands.
    let log = LogDir::new();
    let a = adapter(LATE, &log);
    let first = read(&a).await;
    assert!(kill_server(&a).await.is_some());
    let r = write(&a, &first.revision).await;
    assert_eq!(r.status, Status::Succeeded, "{r:#?}");
    assert_eq!(states(&r), [ChangeState::Verified], "{r:#?}");
    let second = from_process(&log, 2);
    assert_eq!(
        count(&second, "not attached execute_luau"),
        0,
        "the write went only once Studio was attached: {second:#?}"
    );
    assert!(count(&second, "tools/call list_roblox_studios") >= 1);
    finish(a, &log, 1).await;
}

#[tokio::test]
async fn attach_late_recovery_readback_still_settles() {
    // (b) R1's shape: the write applies and its answer never comes; the recovery starts a new
    // server that Studio attaches to late. The readback waits for the attach and settles the
    // write as verified, not studio_gone.
    let log = LogDir::new();
    let a = adapter(&format!("write_applies_then_hangs,{LATE}"), &log);
    let first = read(&a).await;
    let r = write(&a, &first.revision).await;
    assert_eq!(states(&r), [ChangeState::Verified], "{r:#?}");
    assert_eq!(r.status, Status::PartiallyApplied, "{r:#?}");
    assert_eq!(
        r.errors[0].code,
        ErrorCode::Timeout,
        "the original error is kept"
    );
    let rec = &r.errors[0].details.as_ref().expect("details")["recovery"];
    assert_eq!(rec["state"], "settled", "{rec}");
    assert_eq!(rec["server_restarted"], true, "{rec}");
    assert_eq!(a.revisions().lost().count(), 0);
    let second = from_process(&log, 2);
    assert!(
        count(&second, "not attached inspect_instance") >= 1,
        "the readback met a server Studio hadn't attached to: {second:#?}"
    );
    finish(a, &log, 1).await;
}

#[tokio::test]
async fn attach_never_read_is_not_connected_and_drops_the_baseline() {
    // (c) A new server Studio never attaches to (its MCP server turned off): after the wait the
    // reply is handled as before: not_connected, retriable, the baseline dropped. The read is
    // made again only if the Studio is listed, so it went once.
    let log = LogDir::new();
    let mut config = world_config("no_studio_connected_in=2", &log, Duration::from_secs(5));
    config.attach_wait = Duration::from_secs(1);
    let a = StudioAdapter::new(config);
    read(&a).await;
    assert!(kill_server(&a).await.is_some());
    let asked = Instant::now();
    let off = a.read(&read_request()).await.unwrap_err();
    let took = asked.elapsed();
    assert_eq!(off.code, ErrorCode::NotConnected);
    assert!(off.retriable);
    assert_eq!(
        off.details.as_ref().unwrap()["reply"],
        "no_studio_connected"
    );
    assert!(!baseline_kept(&a), "the baseline was dropped (0007 rule 6)");
    assert!(took >= Duration::from_millis(700), "it waited: {took:?}");
    let second = from_process(&log, 2);
    assert_eq!(
        count(&second, "tools/call inspect_instance"),
        1,
        "{second:#?}"
    );
    assert!(
        count(&second, "tools/call list_roblox_studios") >= 2,
        "{second:#?}"
    );
    finish(a, &log, 0).await;
}

#[tokio::test]
async fn attach_never_write_is_not_sent_and_fails_not_connected() {
    // (c) A write right after the kill, on a server Studio never attaches to: its check before
    // sending waits, then gets not_connected, so the write is never sent: failed, planned,
    // retriable, the baseline dropped, nothing in doubt or lost.
    let log = LogDir::new();
    let mut config = world_config("no_studio_connected_in=2", &log, Duration::from_secs(5));
    config.attach_wait = Duration::from_secs(1);
    let a = StudioAdapter::new(config);
    let first = read(&a).await;
    assert!(kill_server(&a).await.is_some());
    let r = write(&a, &first.revision).await;
    assert_eq!(r.status, Status::Failed, "{r:#?}");
    assert_eq!(states(&r), [ChangeState::Planned], "{r:#?}");
    assert_eq!(r.errors[0].code, ErrorCode::NotConnected, "{r:#?}");
    assert!(r.errors[0].retriable);
    assert!(!baseline_kept(&a));
    assert_eq!(a.revisions().lost().count(), 0, "nothing was in doubt");
    let second = from_process(&log, 2);
    assert!(
        count(&second, "tools/call list_roblox_studios") >= 2,
        "{second:#?}"
    );
    finish(a, &log, 0).await;
}

#[tokio::test]
async fn attach_late_execute_luau_waits_first_and_goes_once() {
    // execute_luau is never made twice: on a server not yet seen attached to its Studio, the
    // wait runs before it is sent, so Studio never refuses it and it goes once.
    use betterstudio_adapter_studio::test_support::call;
    use betterstudio_adapter_studio::{Connection, StudioTool};
    use serde_json::{Map, json};
    let log = LogDir::new();
    let c = Connection::new(world_config(LATE, &log, Duration::from_secs(5)));
    let args = Map::from_iter([
        ("studio_id".to_string(), json!(STUDIO)),
        ("datamodel_type".to_string(), json!("Edit")),
        ("code".to_string(), json!("return 1")),
    ]);
    let reply = call(&c, StudioTool::ExecuteLuau, args)
        .await
        .expect("an answer");
    assert!(
        !reply
            .text
            .starts_with("No Roblox Studio instances are connected"),
        "{reply:?}"
    );
    let lines = log.lines();
    assert_eq!(count(&lines, "not attached execute_luau"), 0, "{lines:#?}");
    assert!(
        count(&lines, "tools/call list_roblox_studios") >= 2,
        "{lines:#?}"
    );
    let first_luau = lines.iter().position(|l| l == "tools/call execute_luau");
    let last_list = lines
        .iter()
        .rposition(|l| l == "tools/call list_roblox_studios");
    assert!(
        last_list < first_luau,
        "listed before it was sent: {lines:#?}"
    );
    // Not the write template: finish's write count is for set_properties only.
    assert_eq!(log.count(LUAU_WRITE), 0);
    assert_eq!(
        log.count("tools/call execute_luau"),
        1,
        "sent once: {lines:#?}"
    );
    c.shutdown().await;
    log.assert_all_gone();
}

/// Waits until the fake has logged `line` `n` times.
async fn logged(log: &LogDir, line: &str, n: usize) {
    let until = Instant::now() + Duration::from_secs(10);
    while log.count(line) < n {
        assert!(Instant::now() < until, "{line}: {:#?}", log.lines());
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

#[tokio::test]
async fn attach_a_late_no_studio_answer_isnt_taken_for_a_closed_studio() {
    // Two agents read on a new server before Studio has attached to it (decision 0014 rule 1: their
    // calls overlap). Both are told that nothing is connected. Agent B's answer arrives only after
    // agent A has seen Studio attach: it is old news, not a Studio that went away, so B's read is
    // made again and nobody's baseline is dropped.
    let log = LogDir::new();
    let a = adapter(
        "normal,attach_after_ms=1000,answer_late=1:inspect_instance:cue",
        &log,
    );
    let request = read_request();
    let other = async {
        logged(&log, "tools/call inspect_instance", 1).await;
        let seen = read(&a).await;
        log.cue();
        seen
    };
    let (late, seen) = tokio::join!(a.read(&request), other);
    let late = late.expect("asked again");
    assert_eq!(late.revision, seen.revision);
    assert!(baseline_kept(&a));
    assert_eq!(a.server_starts(), 1);
    finish(a, &log, 0).await;
}

#[tokio::test]
async fn attach_a_probe_meanwhile_drops_nobodys_baseline() {
    // Agent A has a baseline, and its server is killed. While A's next read waits for Studio to
    // attach to the new one, agent B probes and is told that no Studio is open. That may only mean
    // "not yet", so nothing is forgotten, and A's edit goes through.
    let log = LogDir::new();
    let a = adapter("normal,attach_on_cue", &log);
    let before = read(&a).await;
    kill_server(&a).await;
    let list = "tools/call list_roblox_studios";
    let asked = log.count(list);
    let probe = async {
        logged(&log, "started", 2).await;
        logged(&log, list, asked + 1).await;
        let report = a.probe(None).await;
        assert_eq!(report.instances.value, Some(vec![]), "nothing attached yet");
        assert!(baseline_kept(&a), "still known");
        log.cue();
    };
    let (after, ()) = tokio::join!(read(&a), probe);
    assert_eq!(after.revision, before.revision);
    let result = write(&a, &before.revision).await;
    assert_eq!(states(&result), [ChangeState::Verified], "{result:#?}");
    assert_eq!(a.revisions().lost().count(), 0);
    finish(a, &log, 1).await;
}

#[tokio::test]
async fn attach_a_probe_that_names_a_studio_waits_for_it() {
    // A probe of a named Studio as the first call on a new server: like every call that names one
    // (0010 rule 11), it waits for that Studio to attach before it says whether it is there.
    let log = LogDir::new();
    let a = adapter(&format!("normal,{LATE}"), &log);
    let report = a.probe(Some(STUDIO)).await;
    let studio = report.studio.expect("asked for");
    assert!(studio.error.is_none(), "{:?}", studio.error);
    a.shutdown().await;
    log.assert_all_gone();
}

#[tokio::test]
async fn attach_a_list_answered_late_forgets_no_studio_that_answered_since() {
    // Studio's MCP server is off for a moment, just when agent B's probe asks for the open Studios.
    // The empty list arrives after agent A's read of the same Studio was answered. A's answer is
    // the newer one, so its baseline stays.
    let log = LogDir::new();
    let mut config = world_config(
        "normal,no_studio_connected_on_call=3,answer_late=1:list_roblox_studios:cue",
        &log,
        Duration::from_secs(5),
    );
    // Not a server that has just started: that is the case above.
    config.attach_wait = Duration::ZERO;
    let a = StudioAdapter::new(config);
    read(&a).await;
    let other = async {
        logged(&log, "tools/call list_roblox_studios", 1).await;
        read(&a).await;
        log.cue();
    };
    let (report, ()) = tokio::join!(a.probe(None), other);
    assert_eq!(report.instances.value, Some(vec![]));
    assert!(baseline_kept(&a));
    finish(a, &log, 0).await;
}

/// The second review round, 1: a server that dies whenever it is asked for the open Studios is
/// started again twice at most for a call that has to wait for its Studio, and nothing it couldn't
/// send is taken for sent.
#[tokio::test]
async fn attach_a_server_that_dies_of_being_asked_isnt_started_for_ever() {
    let log = LogDir::new();
    let a = adapter("normal,die_on=list_roblox_studios", &log);
    let report = a.probe(Some(STUDIO)).await;
    let error = report.studio.expect("it was asked for").error;
    assert_eq!(error.expect("unknown").code, ErrorCode::NotConnected);
    // Waiting for it to attach, twice; its list; and twice for its details.
    assert_eq!(a.server_starts(), 5);
    a.shutdown().await;
    log.assert_all_gone();

    // An edit whose server is given up on between its check and its template: agent B's read never
    // gets an answer there. The template then has to wait on a new server, and is never sent.
    let log = LogDir::new();
    let scenario = "normal,die_on=list_roblox_studios,answer_late=2:inspect_instance:cue,\
                    never_answer=3:inspect_instance";
    let mut config = world_config(scenario, &log, Duration::from_secs(20));
    config.min_call_time = Duration::from_millis(100);
    let a = StudioAdapter::new(config);
    let first = read(&a).await;
    let others = async {
        use betterstudio_adapter_studio::connection::deadline;
        logged(&log, "tools/call inspect_instance", 2).await;
        let soon = Instant::now() + Duration::from_secs(1);
        let request = read_request();
        let hung = deadline::within(soon, a.read(&request)).await;
        assert_eq!(hung.unwrap_err().code, ErrorCode::Timeout);
        log.cue();
    };
    let (r, ()) = tokio::join!(write(&a, &first.revision), others);
    assert_eq!(states(&r), [ChangeState::Planned], "{r:#?}");
    assert_eq!(r.errors[0].code, ErrorCode::NotConnected, "{r:#?}");
    assert!(r.errors[0].retriable && r.errors.len() == 1, "{r:#?}");
    assert_eq!(log.count("tools/call execute_luau"), 0);
    assert!(baseline_kept(&a));
    assert_eq!(a.server_starts(), 3);
    a.shutdown().await;
    log.assert_all_gone();
}

/// 0014 rule 2, "old answers don't pass for new ones": agent B's read is told that no Studio is
/// connected, and hears it only after that Studio was heard from again, by agent A's later read or
/// in a probe's list. B's read fails, and nothing is forgotten.
#[tokio::test]
async fn attach_an_old_answer_forgets_no_studio_heard_from_since() {
    for probes in [false, true] {
        let log = LogDir::new();
        let scenario = "normal,no_studio_connected_on_call=3,answer_late=2:inspect_instance:cue";
        let a = adapter(scenario, &log);
        let first = read(&a).await;
        let request = read_request();
        let later = async {
            logged(&log, "tools/call inspect_instance", 2).await;
            if probes {
                let listed = a.probe(None).await.instances.value.unwrap();
                assert_eq!(listed[0].studio_id, STUDIO);
            } else {
                assert_eq!(read(&a).await.revision, first.revision);
            }
            log.cue();
        };
        let (old, ()) = tokio::join!(a.read(&request), later);
        let error = old.unwrap_err();
        assert_eq!(error.details.unwrap()["reply"], "no_studio_connected");
        assert!(baseline_kept(&a), "it was heard from since");
        finish(a, &log, 0).await;
    }
}

/// The same when the Studio was heard from through another server: a probe's list, without any
/// Studio in it, comes from a server that was given up on, after a read through the next one.
#[tokio::test]
async fn attach_an_old_list_forgets_no_studio_heard_from_through_a_new_server() {
    use betterstudio_adapter_studio::connection::deadline;
    let log = LogDir::new();
    let scenario = "normal,no_studio_connected_on_call=3,answer_late=1:list_roblox_studios:cue,\
                    never_answer=2:inspect_instance";
    let mut config = world_config(scenario, &log, Duration::from_secs(20));
    config.min_call_time = Duration::from_millis(100);
    let a = StudioAdapter::new(config);
    let first = read(&a).await;
    let others = async {
        logged(&log, "tools/call list_roblox_studios", 1).await;
        let soon = Instant::now() + Duration::from_secs(1);
        let request = read_request();
        deadline::within(soon, a.read(&request)).await.unwrap_err();
        let seen = read(&a).await;
        assert_eq!(a.server_starts(), 2);
        log.cue();
        seen
    };
    let (report, seen) = tokio::join!(a.probe(None), others);
    assert_eq!(report.instances.value, Some(vec![]));
    assert_eq!(seen.revision, first.revision);
    assert!(baseline_kept(&a), "it answered since");
    finish(a, &log, 0).await;
}

/// A server that goes away while a read waits for Studio to attach to it, perhaps of another
/// agent's call: the read waits for the next one, instead of taking the first answer for final.
#[tokio::test]
async fn attach_a_wait_that_loses_its_server_goes_on_with_the_next() {
    let log = LogDir::new();
    // Calls 1 and 2: the first read. 3: the read on the second server, which dies of the 4th, the
    // list that the read waits on.
    let a = adapter("normal,attach_on_cue,die_on_call=4", &log);
    let first = read(&a).await;
    kill_server(&a).await;
    let attach = async {
        logged(&log, "started", 3).await;
        log.cue();
    };
    let (again, ()) = tokio::join!(read(&a), attach);
    assert_eq!(again.revision, first.revision);
    assert!(baseline_kept(&a));
    assert_eq!(a.server_starts(), 3);
    a.shutdown().await;
    log.assert_all_gone();
}

/// The server goes away between two looks at its list: the next one is waited for as long as if it
/// were the first, not only for what is left of that time.
#[tokio::test]
async fn attach_a_server_that_takes_anothers_place_gets_its_own_time() {
    let log = LogDir::new();
    let mut config = world_config("normal,attach_after_ms=2000", &log, Duration::from_secs(5));
    config.attach_wait = Duration::from_secs(3);
    let a = StudioAdapter::new(config);
    let gone = async {
        logged(&log, "tools/call list_roblox_studios", 1).await;
        // The next server's Studio attaches more than 3 s after the wait began.
        tokio::time::sleep(Duration::from_millis(1200)).await;
        kill_server(&a).await;
    };
    let (report, ()) = tokio::join!(a.probe(Some(STUDIO)), gone);
    let studio = report.studio.expect("it was asked for");
    assert!(studio.error.is_none(), "{:?}", studio.error);
    assert_eq!(a.server_starts(), 2);
    a.shutdown().await;
    log.assert_all_gone();
}
