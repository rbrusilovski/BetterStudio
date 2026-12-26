//! The Studio adapter hosted in the real `betterstudio-daemon`, driven through
//! `betterstudio_sdk::client` against the fake Studio MCP server (roadmap 1.3, stage 5; decision
//! 0007 rules 1, 7 and 12). Nothing here starts the real `StudioMCP`: the daemon starts the fake
//! through `BETTERSTUDIO_STUDIO_MCP`, with its scenario and request log in
//! `BETTERSTUDIO_FAKE_SCENARIO` and `BETTERSTUDIO_FAKE_LOG`.
//!
//! - `lifecycle_*`: the server starts only for a `studio.*` operation, once, is shared by every
//!   session, and is gone when the daemon stops.
//! - `e2e_*`: each of §23's five failure kinds reaches a client as a different result.
//!
//! Every daemon is killed by its drop guard, and every fake server still running when a test
//! ends is killed by [`FakeLog`]'s, so a failing test leaves nothing behind. Every result is read
//! with `OperationResult::from_json`, which runs `validate()`.

mod support;

use std::ffi::OsString;
use std::time::{Duration, Instant};

use betterstudio_protocol::{
    AccessLevel, Acknowledgement, ChangeState, ConflictReason, ConflictReport, ErrorCode,
    NextOperation, OperationResult, Revision, Status,
};
use betterstudio_sdk::client::{Client, ControlClient};
use serde_json::{Value, json};
use support::*;
use tempfile::TempDir;

/// The fake's one Studio and the fixture part the tests write.
const STUDIO: &str = "<studio-id-1>";
const ROUND_TRIP: &str = "Workspace.FixtureLab.RoundTrip";

/// A daemon whose Studio server is the fake in `scenario`, logging to `log`.
async fn daemon(address: &TestAddress, scenario: &str, log: &FakeLog) -> Daemon {
    let fake = env!("CARGO_BIN_EXE_betterstudio-core-fake-studio-mcp");
    Daemon::start_with_env(
        address,
        &[
            ("BETTERSTUDIO_STUDIO_MCP", OsString::from(fake)),
            ("BETTERSTUDIO_FAKE_SCENARIO", OsString::from(scenario)),
            ("BETTERSTUDIO_FAKE_LOG", log.path().into_os_string()),
        ],
    )
    .await
}

/// As [`daemon`], with a world file in `holder`, so a new fake server after a kill finds Studio as
/// the last one left it.
async fn daemon_in_a_world(
    address: &TestAddress,
    scenario: &str,
    log: &FakeLog,
    holder: &TempDir,
) -> Daemon {
    let fake = env!("CARGO_BIN_EXE_betterstudio-core-fake-studio-mcp");
    let world = holder.path().join("world.json").into_os_string();
    Daemon::start_with_env(
        address,
        &[
            ("BETTERSTUDIO_STUDIO_MCP", OsString::from(fake)),
            ("BETTERSTUDIO_FAKE_SCENARIO", OsString::from(scenario)),
            ("BETTERSTUDIO_FAKE_LOG", log.path().into_os_string()),
            ("BETTERSTUDIO_FAKE_STATE", world),
        ],
    )
    .await
}

async fn client(address: &TestAddress, project: &TempDir, access: AccessLevel) -> Client {
    connect(address, project, access).await.unwrap()
}

async fn control(address: &TestAddress) -> ControlClient {
    connect_control(address).await.unwrap()
}

async fn read(client: &mut Client, studio_id: &str, path: &str) -> OperationResult {
    call_version(
        client,
        "studio.read",
        2,
        json!({ "studio_id": studio_id, "path": path }),
    )
    .await
}

fn transparency(t: f64) -> Value {
    json!({ "studio_id": STUDIO, "path": ROUND_TRIP, "properties": { "Transparency": t } })
}

/// The read's revision, from its output.
fn revision_of(read: &OperationResult) -> Revision {
    assert_eq!(read.status, Status::Succeeded, "{read:#?}");
    let output = read.output.as_ref().unwrap();
    Revision::parse(output["revision"].as_str().unwrap()).unwrap()
}

fn states(result: &OperationResult) -> Vec<ChangeState> {
    result.changes.iter().map(|c| c.state).collect()
}

/// The (status, code) pair a failure kind shows a client.
fn kind(result: &OperationResult) -> (Status, ErrorCode) {
    assert_eq!(result.errors.len(), 1, "{result:#?}");
    (result.status, result.errors[0].code)
}

async fn shutdown(address: &TestAddress, daemon: &mut Daemon) {
    let mut control = control(address).await;
    let request = control.request("daemon.shutdown", 1, json!({}));
    let result = control.call(&request).await.unwrap();
    assert_eq!(result.status, Status::Succeeded, "{result:?}");
    let status = daemon.exited_within(STOPPING).await;
    assert_eq!(status.code(), Some(0), "{}", daemon.stderr());
}

// ---------------------------------------------------------------------------------------------
// Lifecycle (decision 0007 rule 1, 0003 rule 4)
// ---------------------------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread")]
async fn lifecycle_daemon_status_starts_no_studio_server() {
    let address = TestAddress::new();
    let log = FakeLog::new();
    let mut daemon = daemon(&address, "normal", &log).await;
    let project = project_dir(AccessLevel::ReadWrite);
    let mut c = client(&address, &project, AccessLevel::ReadOnly).await;
    let status = call(&mut c, "daemon.status", json!({})).await;
    assert_eq!(status.status, Status::Succeeded, "{status:?}");
    let info = call(&mut c, "project.info", json!({})).await;
    assert_eq!(info.status, Status::Succeeded, "{info:?}");
    assert_eq!(log.count("started"), 0, "{:?}", log.lines());
    assert!(!log.path().exists(), "the fake never ran");
    drop(c);
    shutdown(&address, &mut daemon).await;
    assert!(!daemon.stderr().contains("MCP server"), "nothing to stop");
}

#[tokio::test(flavor = "multi_thread")]
async fn lifecycle_the_first_probe_starts_the_server_once() {
    let address = TestAddress::new();
    let log = FakeLog::new();
    let _daemon = daemon(&address, "normal", &log).await;
    let project = project_dir(AccessLevel::ReadWrite);
    let mut c = client(&address, &project, AccessLevel::ReadOnly).await;
    let probe = call(&mut c, "studio.probe", json!({})).await;
    assert_eq!(probe.status, Status::Succeeded, "{probe:?}");
    let output = probe.output.unwrap();
    assert_eq!(output["server"]["value"]["name"], "RobloxStudio");
    assert_eq!(output["instances"]["value"][0]["studio_id"], STUDIO);
    let ready: Vec<&str> = output["operations"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|o| o["status"] == "ready")
        .map(|o| o["operation"].as_str().unwrap())
        .collect();
    assert_eq!(
        ready,
        [
            "studio.probe",
            "studio.read",
            "studio.set_properties",
            "studio.run_tests"
        ]
    );
    assert_eq!(log.count("started"), 1);
    let again = call(&mut c, "studio.probe", json!({ "studio_id": STUDIO })).await;
    assert_eq!(again.status, Status::Succeeded, "{again:?}");
    let studio = &again.output.unwrap()["studio"]["value"];
    assert_eq!(studio["fixture_version"], "fixture-place/1");
    assert_eq!(log.count("started"), 1, "the same server");
}

#[tokio::test(flavor = "multi_thread")]
async fn lifecycle_two_sessions_share_one_server() {
    let address = TestAddress::new();
    let log = FakeLog::new();
    let _daemon = daemon(&address, "normal", &log).await;
    let project = project_dir(AccessLevel::ReadWrite);
    let other = project_dir(AccessLevel::ReadWrite);
    let mut a = client(&address, &project, AccessLevel::ReadOnly).await;
    let mut b = client(&address, &other, AccessLevel::ReadWrite).await;
    let (ra, rb) = tokio::join!(
        read(&mut a, STUDIO, ROUND_TRIP),
        read(&mut b, STUDIO, ROUND_TRIP)
    );
    // One adapter: both sessions see the same baseline and revision.
    assert_eq!(revision_of(&ra), revision_of(&rb));
    assert_eq!(log.count("started"), 1, "{:?}", log.lines());
}

#[tokio::test(flavor = "multi_thread")]
async fn lifecycle_shutdown_stops_the_server_and_exits_0() {
    let address = TestAddress::new();
    let log = FakeLog::new();
    let mut daemon = daemon(&address, "normal", &log).await;
    let project = project_dir(AccessLevel::ReadWrite);
    let mut c = client(&address, &project, AccessLevel::ReadOnly).await;
    let probe = call(&mut c, "studio.probe", json!({})).await;
    assert_eq!(probe.status, Status::Succeeded);
    let pids = log.pids();
    assert_eq!(pids.len(), 1);
    assert!(process_exists(pids[0]));
    shutdown(&address, &mut daemon).await;
    assert!(
        !process_exists(pids[0]),
        "the fake is gone when the daemon has exited"
    );
    let stderr = daemon.stderr();
    assert!(
        stderr.contains(&format!("Studio's MCP server (pid {}) exited", pids[0])),
        "{stderr}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn lifecycle_a_server_that_ignores_stdin_closing_is_killed() {
    let address = TestAddress::new();
    let log = FakeLog::new();
    let mut daemon = daemon(&address, "ignore_stdin_close", &log).await;
    let project = project_dir(AccessLevel::ReadWrite);
    let mut c = client(&address, &project, AccessLevel::ReadOnly).await;
    let probe = call(&mut c, "studio.probe", json!({})).await;
    assert_eq!(probe.status, Status::Succeeded);
    let pids = log.pids();
    let started = Instant::now();
    shutdown(&address, &mut daemon).await;
    assert!(started.elapsed() < TIMEOUT, "took {:?}", started.elapsed());
    assert!(!process_exists(pids[0]));
    let stderr = daemon.stderr();
    assert!(stderr.contains("killed"), "{stderr}");
}

// ---------------------------------------------------------------------------------------------
// End to end: §23's five failure kinds, and a write that works (roadmap 1.3's own test)
// ---------------------------------------------------------------------------------------------

/// Starts a daemon on the fake in `scenario` and opens one session with `access`.
async fn session(
    scenario: &str,
    access: AccessLevel,
) -> (TestAddress, FakeLog, Daemon, TempDir, Client) {
    let address = TestAddress::new();
    let log = FakeLog::new();
    let daemon = daemon(&address, scenario, &log).await;
    let project = project_dir(AccessLevel::ReadWrite);
    let c = client(&address, &project, access).await;
    (address, log, daemon, project, c)
}

/// Decision 0010 rule 17: the daemon's run is in the `welcome` and `daemon.status`, names every
/// Studio revision the daemon issues, and is new after a restart at the same address.
#[tokio::test(flavor = "multi_thread")]
async fn daemon_run_in_the_welcome_and_status_names_the_revisions_and_changes_on_restart() {
    let (address, log, mut first, project, mut c) = session("normal", AccessLevel::ReadWrite).await;
    let run = c
        .welcome()
        .daemon_run
        .clone()
        .expect("the welcome names the run");
    assert_eq!(run.len(), 32, "{run}");
    assert!(
        run.chars()
            .all(|ch| ch.is_ascii_digit() || ('a'..='f').contains(&ch)),
        "{run}"
    );
    let status = call(&mut c, "daemon.status", json!({})).await;
    assert_eq!(status.output.unwrap()["daemon_run"], json!(run));
    let revision = revision_of(&read(&mut c, STUDIO, ROUND_TRIP).await);
    assert_eq!(
        run_of(&revision),
        run,
        "a revision's run is the daemon's run"
    );
    // A second session on the same daemon: the same run.
    let other = client(&address, &project, AccessLevel::ReadOnly).await;
    assert_eq!(other.welcome().daemon_run.as_deref(), Some(run.as_str()));
    drop((c, other));

    first.kill();
    let _second = daemon(&address, "normal", &log).await;
    let mut c = client(&address, &project, AccessLevel::ReadWrite).await;
    let again = c
        .welcome()
        .daemon_run
        .clone()
        .expect("the welcome names the run");
    assert_ne!(again, run, "a restarted daemon has a new run");
    let revision = revision_of(&read(&mut c, STUDIO, ROUND_TRIP).await);
    assert_eq!(run_of(&revision), again);
}

async fn capability_unavailable() -> OperationResult {
    let (_a, log, _d, _p, mut c) = session("tool_missing", AccessLevel::ReadWrite).await;
    revision_of(&read(&mut c, STUDIO, ROUND_TRIP).await);
    let result = call_version(&mut c, "studio.set_properties", 2, transparency(0.5)).await;
    let details = result.errors[0].details.clone().unwrap();
    assert_eq!(details["reason"], "contract", "{result:#?}");
    assert_eq!(details["tools"][0]["tool"], "execute_luau");
    assert_eq!(log.count("luau set_properties"), 0);
    result
}

async fn permission_denied() -> OperationResult {
    let (_a, log, _d, _p, mut c) = session("normal", AccessLevel::ReadOnly).await;
    let result = call_version(&mut c, "studio.set_properties", 2, transparency(0.5)).await;
    assert!(!log.path().exists(), "refused before the adapter ran");
    result
}

async fn not_connected() -> OperationResult {
    let (_a, _log, _d, _p, mut c) = session("no_studios", AccessLevel::ReadOnly).await;
    read(&mut c, STUDIO, ROUND_TRIP).await
}

async fn stale_revision() -> OperationResult {
    let (_a, _log, _d, _p, mut c) = session("write_conflict", AccessLevel::ReadWrite).await;
    revision_of(&read(&mut c, STUDIO, ROUND_TRIP).await);
    let result = call_version(&mut c, "studio.set_properties", 2, transparency(0.5)).await;
    assert_eq!(states(&result), [ChangeState::Planned], "{result:#?}");
    result
}

async fn partially_applied() -> OperationResult {
    let (_a, _log, _d, _p, mut c) = session("write_partial", AccessLevel::ReadWrite).await;
    revision_of(&read(&mut c, STUDIO, ROUND_TRIP).await);
    let input = json!({
        "studio_id": STUDIO,
        "path": ROUND_TRIP,
        "properties": { "Anchored": false, "Reflectance": 0.25, "Transparency": 0.5 }
    });
    let result = call_version(&mut c, "studio.set_properties", 2, input).await;
    assert_eq!(
        states(&result),
        [
            ChangeState::Verified,
            ChangeState::Planned,
            ChangeState::Planned
        ],
        "{result:#?}"
    );
    assert_eq!(
        result.errors[0].details.as_ref().unwrap()["property"],
        "Reflectance"
    );
    assert!(result.revision_after.is_some());
    result
}

#[tokio::test(flavor = "multi_thread")]
async fn e2e_capability_unavailable() {
    let result = capability_unavailable().await;
    assert_eq!(
        kind(&result),
        (Status::Failed, ErrorCode::CapabilityUnavailable)
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn e2e_permission_denied() {
    let result = permission_denied().await;
    assert_eq!(kind(&result), (Status::Failed, ErrorCode::PermissionDenied));
}

#[tokio::test(flavor = "multi_thread")]
async fn e2e_not_connected() {
    let result = not_connected().await;
    assert_eq!(kind(&result), (Status::Failed, ErrorCode::NotConnected));
    // A studio_id the server doesn't know (0.2 case B and C's text) is the same kind.
    let (_a, _log, _d, _p, mut c) = session("normal", AccessLevel::ReadOnly).await;
    let stale = read(&mut c, "<studio-id-9>", ROUND_TRIP).await;
    assert_eq!(kind(&stale), (Status::Failed, ErrorCode::NotConnected));
    assert!(stale.errors[0].retriable);
}

#[tokio::test(flavor = "multi_thread")]
async fn e2e_stale_revision() {
    let result = stale_revision().await;
    assert_eq!(kind(&result), (Status::Failed, ErrorCode::StaleRevision));
    // A wrong expected_revision stops before anything is sent.
    let (_a, log, _d, _p, mut c) = session("normal", AccessLevel::ReadWrite).await;
    let current = revision_of(&read(&mut c, STUDIO, ROUND_TRIP).await);
    let mut request = c.request("studio.set_properties", 2, transparency(0.5));
    request.expected_revision = Some(Revision::parse(format!("{}0", current.as_str())).unwrap());
    let result = c.call(&request).await.unwrap();
    assert_eq!(kind(&result), (Status::Failed, ErrorCode::StaleRevision));
    assert_eq!(log.count("tools/call execute_luau"), 0, "nothing sent");
}

#[tokio::test(flavor = "multi_thread")]
async fn e2e_partially_applied() {
    let result = partially_applied().await;
    assert_eq!(
        kind(&result),
        (Status::PartiallyApplied, ErrorCode::InvalidRequest)
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn e2e_the_five_kinds_are_five_different_results() {
    let pairs = [
        kind(&capability_unavailable().await),
        kind(&permission_denied().await),
        kind(&not_connected().await),
        kind(&stale_revision().await),
        kind(&partially_applied().await),
    ];
    for (i, a) in pairs.iter().enumerate() {
        for b in &pairs[i + 1..] {
            assert_ne!(a, b, "{pairs:?}");
        }
    }
    eprintln!("five kinds: {pairs:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn e2e_read_then_write_succeeds_verified() {
    let (_a, log, _d, _p, mut c) = session("normal", AccessLevel::ReadWrite).await;
    let before = revision_of(&read(&mut c, STUDIO, ROUND_TRIP).await);
    let mut request = c.request("studio.set_properties", 2, transparency(0.5));
    request.expected_revision = Some(before.clone());
    let result = c.call(&request).await.unwrap();
    assert_eq!(result.status, Status::Succeeded, "{result:#?}");
    assert_eq!(states(&result), [ChangeState::Verified]);
    assert_eq!(result.revision_before, Some(before.clone()));
    let after = result.revision_after.clone().expect("a new revision");
    assert_ne!(after, before);
    // The next read sees the written value at the new revision.
    let again = read(&mut c, STUDIO, ROUND_TRIP).await;
    assert_eq!(revision_of(&again), after);
    assert_eq!(
        again.output.unwrap()["properties"]["Transparency"],
        json!(0.5)
    );
    assert_eq!(log.count("luau set_properties"), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn e2e_a_write_during_which_the_server_dies_is_unknown() {
    let (_a, _log, _d, _p, mut c) = session("write_dies", AccessLevel::ReadWrite).await;
    revision_of(&read(&mut c, STUDIO, ROUND_TRIP).await);
    let result = call_version(&mut c, "studio.set_properties", 2, transparency(0.5)).await;
    assert_eq!(kind(&result), (Status::Failed, ErrorCode::NotConnected));
    assert_eq!(states(&result), [ChangeState::Unknown]);
    assert_eq!(result.revision_after, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn e2e_an_idempotent_retry_returns_the_first_result_without_a_second_call() {
    let (_a, log, _d, _p, mut c) = session("normal", AccessLevel::ReadWrite).await;
    revision_of(&read(&mut c, STUDIO, ROUND_TRIP).await);
    let mut request = c.request("studio.set_properties", 2, transparency(0.5));
    request.idempotency_key =
        Some(betterstudio_protocol::IdempotencyKey::parse("write-1").unwrap());
    let first = c.call(&request).await.unwrap();
    assert_eq!(first.status, Status::Succeeded, "{first:#?}");
    let calls = log.count("tools/call execute_luau");
    let second = c.call(&request).await.unwrap();
    assert_eq!(second, first);
    assert_eq!(
        log.count("tools/call execute_luau"),
        calls,
        "no second write"
    );
    assert_eq!(log.count("luau set_properties"), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn e2e_no_fake_is_left_after_the_daemons_stop() {
    let address = TestAddress::new();
    let log = FakeLog::new();
    let mut daemon = daemon(&address, "normal", &log).await;
    let project = project_dir(AccessLevel::ReadWrite);
    let mut c = client(&address, &project, AccessLevel::ReadWrite).await;
    revision_of(&read(&mut c, STUDIO, ROUND_TRIP).await);
    drop(c);
    shutdown(&address, &mut daemon).await;
    all_fakes_gone(&log).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn e2e_a_write_naming_source_is_permission_denied_before_studio() {
    // Rik's call (2026-12-15): a script's Source is script sync's to write (roadmap 1.6).
    let (_a, log, _d, _p, mut c) = session("normal", AccessLevel::ReadWrite).await;
    revision_of(&read(&mut c, STUDIO, ROUND_TRIP).await);
    let sent = log.lines().len();
    let input = json!({
        "studio_id": STUDIO,
        "path": ROUND_TRIP,
        "properties": { "Source": "print('hi')", "Transparency": 0.5 }
    });
    for dry_run in [false, true] {
        let mut request = c.request("studio.set_properties", 2, input.clone());
        request.dry_run = dry_run;
        let result = c.call(&request).await.unwrap();
        assert_eq!(
            kind(&result),
            (Status::Failed, ErrorCode::PermissionDenied),
            "{result:#?}"
        );
        assert_eq!(result.dry_run, dry_run);
        let details = result.errors[0].details.as_ref().unwrap();
        assert_eq!(details["reason"], "script_source_until_1_6");
        assert_eq!(details["property"], "Source");
        assert_eq!(
            states(&result),
            [ChangeState::Planned, ChangeState::Planned]
        );
        OperationResult::from_json(&serde_json::to_string(&result).unwrap())
            .expect("the client's result is a valid envelope");
    }
    assert_eq!(log.lines().len(), sent, "nothing reached Studio's server");
}

// ---------------------------------------------------------------------------------------------
// sync.status (decision 0008 rules 10 and 11): reads the adapter's memory, never Studio
// ---------------------------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread")]
async fn e2e_sync_status_lists_nothing_before_any_read_and_starts_no_server() {
    let (_a, log, _d, project, mut c) = session("normal", AccessLevel::ReadOnly).await;
    let status = call_version(&mut c, "sync.status", 2, json!({ "studio_id": STUDIO })).await;
    assert_eq!(status.status, Status::Succeeded, "{status:#?}");
    let output = status.output.unwrap();
    assert_eq!(output["instances"], json!([]));
    assert_eq!(output["studio_id"], STUDIO);
    assert_eq!(output["scripts"]["state"], "not_available");
    assert_eq!(output["scripts"]["reason"], "no_sync_tool");
    assert_eq!(
        output["project"],
        json!(c.project()),
        "{project:?} is the session's project"
    );
    assert!(
        !log.path().exists(),
        "the fake never ran: {:?}",
        log.lines()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn e2e_sync_status_after_a_read_and_a_write_reports_the_writes_revision_without_calling_studio()
 {
    let (_a, log, _d, _p, mut c) = session("normal", AccessLevel::ReadWrite).await;
    let before = revision_of(&read(&mut c, STUDIO, ROUND_TRIP).await);
    let mut request = c.request("studio.set_properties", 2, transparency(0.5));
    request.expected_revision = Some(before.clone());
    let written = c.call(&request).await.unwrap();
    assert_eq!(written.status, Status::Succeeded, "{written:#?}");
    let after = written.revision_after.clone().expect("a new revision");

    let calls_before = log.lines();
    let status = call_version(&mut c, "sync.status", 2, json!({ "studio_id": STUDIO })).await;
    assert_eq!(
        log.lines(),
        calls_before,
        "sync.status made no call to Studio's server"
    );
    assert_eq!(status.status, Status::Succeeded, "{status:#?}");
    assert!(status.changes.is_empty());
    let output = status.output.unwrap();
    let instances = output["instances"].as_array().unwrap();
    assert_eq!(instances.len(), 1, "{output:#}");
    let instance = &instances[0];
    assert_eq!(instance["studio_id"], STUDIO);
    assert_eq!(instance["path"], ROUND_TRIP);
    assert_eq!(instance["revision"], json!(after.as_str()));
    assert_ne!(instance["revision"], json!(before.as_str()));
    assert_eq!(instance["resource"]["kind"], "studio_instance");
    assert!(
        instance["baseline_properties"]
            .as_array()
            .unwrap()
            .contains(&json!("Transparency")),
        "{instance:#}"
    );
    // Nothing in it claims a sync state (spec §23).
    let text = output.to_string();
    assert!(
        !text.contains("synced") && !text.contains("verified"),
        "{text}"
    );

    // Another Studio's list is empty; without a studio_id, every Studio's is listed.
    let other = call_version(
        &mut c,
        "sync.status",
        2,
        json!({ "studio_id": "<studio-id-9>" }),
    )
    .await;
    assert_eq!(other.output.unwrap()["instances"], json!([]));
    let all = call_version(&mut c, "sync.status", 2, json!({})).await;
    assert_eq!(
        all.output.unwrap()["instances"].as_array().unwrap().len(),
        1
    );
    assert_eq!(
        log.lines(),
        calls_before,
        "still no call to Studio's server"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn e2e_sync_status_is_refused_on_a_control_connection() {
    let address = TestAddress::new();
    let log = FakeLog::new();
    let _daemon = daemon(&address, "normal", &log).await;
    let mut control = control(&address).await;
    let request = control.request("sync.status", 2, json!({}));
    let result = control.call(&request).await.unwrap();
    assert_eq!(kind(&result), (Status::Failed, ErrorCode::PermissionDenied));
    assert!(!log.path().exists());
}

// ---------------------------------------------------------------------------------------------
// The conflict report (decision 0010 rules 1–5): one test per `stale_revision` path of
// `studio.set_properties`, through the daemon, whose dispatcher also refuses (in test builds) a
// `stale_revision` without a report.
// ---------------------------------------------------------------------------------------------

/// Writes Transparency 0.5 to `path` with `expected`, and checks it stopped with one
/// `stale_revision` whose `details` reads as a conflict report of `reason`, nothing applied or
/// sent, and `next` a `studio.read` of the same Studio and path. Returns the report.
async fn conflict_report_of(
    c: &mut Client,
    log: &FakeLog,
    path: &str,
    expected: Option<Revision>,
    reason: ConflictReason,
) -> ConflictReport {
    let calls = log.count("luau set_properties");
    let mut input = transparency(0.5);
    input["path"] = json!(path);
    let mut request = c.request("studio.set_properties", 2, input);
    request.expected_revision = expected;
    let result = c.call(&request).await.unwrap();
    assert_eq!(kind(&result), (Status::Failed, ErrorCode::StaleRevision));
    assert!(
        result
            .changes
            .iter()
            .all(|c| c.state == ChangeState::Planned),
        "{result:#?}"
    );
    assert_eq!(result.revision_after, None);
    let error = &result.errors[0];
    assert!(!error.retriable);
    let report = ConflictReport::from_details(error.details.as_ref().unwrap())
        .unwrap_or_else(|e| panic!("not a conflict report ({e}): {result:#?}"));
    assert_eq!(report.reason, reason, "{report:#?}");
    assert_eq!(error.resource.as_ref(), Some(&report.resource));
    assert_eq!(report.studio_id.as_deref(), Some(STUDIO));
    assert_eq!(report.path.as_deref(), Some(path));
    assert_eq!(report.next.operation, NextOperation::StudioRead);
    assert_eq!(report.next.input.studio_id.as_deref(), Some(STUDIO));
    assert_eq!(report.next.input.path, path);
    assert!(report.script.is_none());
    // `next` is a read that works: the agent can run it as it stands.
    let next = call_version(
        c,
        report.next.operation.as_str(),
        2,
        serde_json::to_value(&report.next.input).unwrap(),
    )
    .await;
    assert_eq!(next.status, Status::Succeeded, "{next:#?}");
    assert_eq!(log.count("luau set_properties"), calls, "nothing was sent");
    report
}

/// The run part of a `studio:<run>:<n>` revision.
fn run_of(revision: &Revision) -> String {
    revision.as_str().split(':').nth(1).unwrap().to_string()
}

#[tokio::test(flavor = "multi_thread")]
async fn conflict_report_no_baseline() {
    let (_a, log, _d, _p, mut c) = session("normal", AccessLevel::ReadWrite).await;
    let report =
        conflict_report_of(&mut c, &log, ROUND_TRIP, None, ConflictReason::NoBaseline).await;
    assert_eq!(report.resource.kind.as_str(), "studio_instance");
    assert_eq!(
        report.resource.id.as_str(),
        format!("{STUDIO}:path={ROUND_TRIP}")
    );
    assert_eq!(report.cause, None);
    assert_eq!(report.current_revision, None);
    // After the read `next` named, the same write goes through.
    let result = call_version(&mut c, "studio.set_properties", 2, transparency(0.5)).await;
    assert_eq!(result.status, Status::Succeeded, "{result:#?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn conflict_report_daemon_restarted() {
    let (_a, log, _d, _p, mut c) = session("normal", AccessLevel::ReadWrite).await;
    // A revision another daemon run issued, before this run read anything: daemon_restarted,
    // not no_baseline (decision 0010 rule 4 (b)).
    let earlier = Revision::parse(format!("studio:{}:3", "f".repeat(32))).unwrap();
    let report = conflict_report_of(
        &mut c,
        &log,
        ROUND_TRIP,
        Some(earlier.clone()),
        ConflictReason::DaemonRestarted,
    )
    .await;
    assert_eq!(report.expected_revision.as_ref(), Some(&earlier));
    assert_eq!(report.current_revision, None);
    // And after a read in this run: the report names the current revision.
    let current = revision_of(&read(&mut c, STUDIO, ROUND_TRIP).await);
    assert_ne!(run_of(&current), "f".repeat(32));
    let report = conflict_report_of(
        &mut c,
        &log,
        ROUND_TRIP,
        Some(earlier.clone()),
        ConflictReason::DaemonRestarted,
    )
    .await;
    assert_eq!(report.current_revision.as_ref(), Some(&current));
    assert_eq!(
        report.resource.id.as_str().split(':').next(),
        Some(STUDIO),
        "the instance by its uniqueId"
    );
    // Writing with the revision the read gave goes through.
    let mut request = c.request("studio.set_properties", 2, transparency(0.5));
    request.expected_revision = Some(current);
    let result = c.call(&request).await.unwrap();
    assert_eq!(result.status, Status::Succeeded, "{result:#?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn conflict_report_revision_moved() {
    let (_a, log, _d, _p, mut c) = session("normal", AccessLevel::ReadWrite).await;
    let current = revision_of(&read(&mut c, STUDIO, ROUND_TRIP).await);
    let moved = Revision::parse(format!("studio:{}:999", run_of(&current))).unwrap();
    let report = conflict_report_of(
        &mut c,
        &log,
        ROUND_TRIP,
        Some(moved.clone()),
        ConflictReason::RevisionMoved,
    )
    .await;
    // A revision this run never kept for the instance: what changed since can't be told
    // (decision 0011 rule 6).
    assert_eq!(report.cause.as_deref(), Some("history_gone"));
    assert_eq!(report.expected_revision, Some(moved.clone()));
    assert_eq!(report.current_revision.as_ref(), Some(&current));
    // With conflict_scope "instance", any other revision is revision_mismatch, as v1 did.
    let mut input = transparency(0.5);
    input["conflict_scope"] = json!("instance");
    let mut request = c.request("studio.set_properties", 2, input);
    request.expected_revision = Some(moved.clone());
    let result = c.call(&request).await.unwrap();
    assert_eq!(kind(&result), (Status::Failed, ErrorCode::StaleRevision));
    let strict = ConflictReport::of_error(&result.errors[0]).expect("a conflict report");
    assert_eq!(strict.reason, ConflictReason::RevisionMoved);
    assert_eq!(strict.cause.as_deref(), Some("revision_mismatch"));
    assert_eq!(strict.expected_revision, Some(moved));
    assert_eq!(strict.current_revision.as_ref(), Some(&current));
    assert_eq!(log.count("luau set_properties"), 0, "nothing sent");
    let mut request = c.request("studio.set_properties", 2, transparency(0.5));
    request.expected_revision = report.current_revision.clone();
    let result = c.call(&request).await.unwrap();
    assert_eq!(result.status, Status::Succeeded, "{result:#?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn conflict_report_values_changed_found_before_sending() {
    // The fake's Baseplate reads Transparency 0.5 from its second inspect on.
    const BASEPLATE: &str = "Workspace.Baseplate";
    let (_a, log, _d, _p, mut c) = session("changing_values", AccessLevel::ReadWrite).await;
    let first = read(&mut c, STUDIO, BASEPLATE).await;
    let baseline = first.output.as_ref().unwrap()["properties"]["Transparency"].clone();
    let report =
        conflict_report_of(&mut c, &log, BASEPLATE, None, ConflictReason::ValuesChanged).await;
    assert_eq!(report.cause.as_deref(), Some("inspect"));
    assert_eq!(
        report.properties.len(),
        1,
        "only the property the write named"
    );
    let p = &report.properties[0];
    assert_eq!(p.property, "Transparency");
    assert_eq!(p.baseline.as_ref(), Some(&baseline));
    assert_eq!(p.live, Some(json!(0.5)));
    assert_eq!(p.sent, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn conflict_report_values_changed_found_by_the_template() {
    let (_a, log, _d, _p, mut c) = session("write_conflict", AccessLevel::ReadWrite).await;
    let first = read(&mut c, STUDIO, ROUND_TRIP).await;
    let current = revision_of(&first);
    let baseline = first.output.as_ref().unwrap()["properties"]["Transparency"].clone();
    let calls = log.count("luau set_properties");
    let mut request = c.request("studio.set_properties", 2, transparency(0.5));
    request.expected_revision = Some(current.clone());
    let result = c.call(&request).await.unwrap();
    assert_eq!(
        log.count("luau set_properties"),
        calls + 1,
        "the template ran once"
    );
    assert_eq!(kind(&result), (Status::Failed, ErrorCode::StaleRevision));
    let report = ConflictReport::of_error(&result.errors[0]).expect("a conflict report");
    assert_eq!(report.reason, ConflictReason::ValuesChanged);
    assert_eq!(report.cause.as_deref(), Some("template"));
    assert_eq!(report.expected_revision.as_ref(), Some(&current));
    assert_eq!(report.current_revision.as_ref(), Some(&current));
    assert_eq!(report.properties[0].property, "Transparency");
    assert_eq!(report.properties[0].baseline.as_ref(), Some(&baseline));
    assert!(report.properties[0].live.is_some());
    assert_eq!(report.next.operation, NextOperation::StudioRead);
}

#[tokio::test(flavor = "multi_thread")]
async fn conflict_report_instance_replaced() {
    // Before sending: recreated, another class, deleted. In the template: not found, another
    // class, the path now naming several.
    for (scenario, cause, luau) in [
        ("write_recreated", "unique_id_changed", 0),
        ("write_class_changed", "class_changed", 0),
        ("write_instance_gone", "instance_gone", 0),
        ("write_refuses_not_found", "not_found", 1),
        ("write_refuses_class_mismatch", "class_mismatch", 1),
        ("write_refuses_ambiguous", "ambiguous", 1),
    ] {
        let (_a, log, _d, _p, mut c) = session(scenario, AccessLevel::ReadWrite).await;
        let current = revision_of(&read(&mut c, STUDIO, ROUND_TRIP).await);
        let mut request = c.request("studio.set_properties", 2, transparency(0.5));
        request.expected_revision = Some(current.clone());
        let result = c.call(&request).await.unwrap();
        assert_eq!(
            kind(&result),
            (Status::Failed, ErrorCode::StaleRevision),
            "{scenario}"
        );
        assert_eq!(states(&result), [ChangeState::Planned], "{scenario}");
        assert_eq!(log.count("luau set_properties"), luau, "{scenario}");
        let report = ConflictReport::of_error(&result.errors[0]).expect(scenario);
        assert_eq!(
            report.reason,
            ConflictReason::InstanceReplaced,
            "{scenario}"
        );
        assert_eq!(report.cause.as_deref(), Some(cause), "{scenario}");
        assert_eq!(
            report.current_revision.as_ref(),
            Some(&current),
            "{scenario}"
        );
        assert_eq!(
            report.next.operation,
            NextOperation::StudioRead,
            "{scenario}"
        );
        assert_eq!(report.next.input.path, ROUND_TRIP, "{scenario}");
    }
}

/// A test run or an import that is still being checked changes nothing in Studio (decision 0013 rule
/// 4). A daemon asked to stop while Studio's server starts for that doesn't wait for it, and the
/// caller gets its answer.
#[tokio::test(flavor = "multi_thread")]
async fn lifecycle_a_daemon_asked_to_stop_as_studios_server_starts_answers_the_caller() {
    let import = json!({ "studio_id": STUDIO, "file": "crate.glb", "name": "Crate" });
    for (operation, input, code, says) in [
        (
            "studio.run_tests",
            json!({ "studio_id": STUDIO }),
            ErrorCode::CapabilityUnavailable,
            "didn't start the tests",
        ),
        (
            "asset.import",
            import,
            ErrorCode::Cancelled,
            "Nothing was added to the place",
        ),
    ] {
        let address = TestAddress::new();
        let log = FakeLog::new();
        let holder = tempfile::tempdir().unwrap();
        let mut daemon = daemon_in_a_world(&address, "slow_start_ms=60000", &log, &holder).await;
        let project = project_dir(AccessLevel::ReadWrite);
        let glb = "/../fixtures/glb/multi_material_prop.glb";
        let glb = format!("{}{glb}", env!("CARGO_MANIFEST_DIR"));
        std::fs::copy(glb, project.path().join("crate.glb")).unwrap();
        let mut c = client(&address, &project, AccessLevel::ReadWrite).await;
        let mut control = control(&address).await;
        let run = async { (call(&mut c, operation, input).await, Instant::now()) };
        let stop = async {
            let deadline = Instant::now() + TIMEOUT;
            while log.count("initialize") == 0 {
                assert!(Instant::now() < deadline, "the server was never started");
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
            let asked = Instant::now();
            let request = control.request("daemon.shutdown", 1, json!({}));
            let result = control.call(&request).await.unwrap();
            assert_eq!(result.status, Status::Succeeded, "{result:?}");
            asked
        };
        let ((result, answered), asked) = tokio::join!(run, stop);
        let took = answered.saturating_duration_since(asked);
        assert!(took < Duration::from_secs(3), "{operation}: {took:?}");
        assert_eq!(first_error(&result), code, "{result:?}");
        let details = result.errors[0].details.as_ref().unwrap();
        assert_eq!(details["reason"], "daemon_stopping", "{result:?}");
        assert!(result.errors[0].message.contains(says), "{result:?}");
        assert_eq!(daemon.exited().await.code(), Some(0), "{}", daemon.stderr());
        let stderr = daemon.stderr();
        assert!(!stderr.contains("requests still running"), "{stderr}");
        assert_eq!(log.count("tools/call execute_luau"), 0);
        assert_eq!(log.count("asked to start"), 0);
        all_fakes_gone(&log).await;
    }
}

/// The answer of `operation`, in a daemon that is asked to stop once the fake has logged `line` `n`
/// times: it comes before the daemon gives up on its requests (decision 0006 rule 5). RoundTrip is
/// read first when `read_first`.
async fn stopped_during(
    scenario: &str,
    read_first: bool,
    (operation, version, input): (&str, u32, Value),
    (line, n): (&str, usize),
) -> (OperationResult, FakeLog) {
    let address = TestAddress::new();
    let log = FakeLog::new();
    let mut daemon = daemon(&address, scenario, &log).await;
    let project = project_dir(AccessLevel::ReadWrite);
    let mut c = connect_until_stopped(&address, &project).await;
    if read_first {
        revision_of(&read(&mut c, STUDIO, ROUND_TRIP).await);
    }
    let run = call_version(&mut c, operation, version, input);
    let stop = async {
        let deadline = Instant::now() + TIMEOUT;
        while log.count(line) < n {
            assert!(Instant::now() < deadline, "{scenario}: {:#?}", log.lines());
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        shutdown(&address, &mut daemon).await;
    };
    let (result, ()) = tokio::join!(run, stop);
    let stderr = daemon.stderr();
    assert!(!stderr.contains("requests still running"), "{stderr}");
    all_fakes_gone(&log).await;
    (result, log)
}

/// That `error` says the daemon is stopping, with `code`.
fn says_stopping(error: &Value, code: &str) {
    assert_eq!(error["code"], code, "{error:#}");
    assert_eq!(error["details"]["reason"], "daemon_stopping", "{error:#}");
}

fn error_value(result: &OperationResult) -> Value {
    serde_json::to_value(&result.errors[0]).unwrap()
}

/// A read that Studio doesn't answer, or whose server is still starting, when the daemon is asked
/// to stop: its caller is told so.
#[tokio::test(flavor = "multi_thread")]
async fn lifecycle_a_stopping_daemon_answers_reads_that_hang() {
    let instance = json!({ "studio_id": STUDIO, "path": ROUND_TRIP });
    let read = ("studio.read", 2, instance);
    let starting = ("slow_start_ms=60000", ("initialize", 1));
    let hung = "normal,never_answer=1:inspect_instance";
    let hung = (hung, ("tools/call inspect_instance", 1));
    let run = |(scenario, line), operation| stopped_during(scenario, false, operation, line);
    let (a, b) = tokio::join!(run(starting, read.clone()), run(hung, read));
    for (result, _) in [a, b] {
        assert_eq!(result.status, Status::Failed, "{result:#?}");
        says_stopping(&error_value(&result), "capability_unavailable");
    }
}

/// A Studio that is only slow is still waited for: an answer that comes 2 s after the daemon was
/// asked to stop is the result, as it is without a stop.
#[tokio::test(flavor = "multi_thread")]
async fn lifecycle_a_stopping_daemon_still_waits_for_studio() {
    let instance = json!({ "studio_id": STUDIO, "path": ROUND_TRIP });
    let edit = || ("studio.set_properties", 2, transparency(0.5));
    let (read, checked, sent) = tokio::join!(
        stopped_during(
            "normal,answer_late=1:inspect_instance:2000",
            false,
            ("studio.read", 2, instance),
            ("tools/call inspect_instance", 1)
        ),
        stopped_during(
            "normal,answer_late=2:inspect_instance:2000",
            true,
            edit(),
            ("tools/call inspect_instance", 2)
        ),
        stopped_during(
            "normal,answer_late=1:execute_luau:2000",
            true,
            edit(),
            ("luau set_properties", 1)
        ),
    );
    let (result, _) = read;
    assert_eq!(result.status, Status::Succeeded, "{result:#?}");
    for (result, _) in [checked, sent] {
        assert_eq!(result.status, Status::Succeeded, "{result:#?}");
        assert_eq!(states(&result), [ChangeState::Verified]);
    }
}

/// A probe that hangs gives the parts it had already, and says of the others that the daemon is
/// stopping.
#[tokio::test(flavor = "multi_thread")]
async fn lifecycle_a_stopping_daemon_answers_a_probe_with_what_it_had() {
    let probe = || ("studio.probe", 1, json!({ "studio_id": STUDIO }));
    let (starting, listing, details) = tokio::join!(
        stopped_during("slow_start_ms=60000", false, probe(), ("initialize", 1)),
        stopped_during(
            "normal,never_answer=1:list_roblox_studios",
            false,
            probe(),
            ("tools/call list_roblox_studios", 1)
        ),
        stopped_during(
            "normal,never_answer=1:execute_luau",
            false,
            probe(),
            ("tools/call execute_luau", 1)
        ),
    );
    for ((result, _), had) in [(starting, 0), (listing, 2), (details, 3)] {
        assert_eq!(result.status, Status::Succeeded, "{result:#?}");
        let output = result.output.unwrap();
        for (i, part) in ["server", "contract", "instances"].iter().enumerate() {
            if i < had {
                assert!(output[part]["value"].is_object() || output[part]["value"].is_array());
            } else {
                says_stopping(&output[part]["error"], "capability_unavailable");
            }
        }
        // After the list, the details' turn was refused, because the daemon is stopping.
        let (code, reason) = match had {
            2 => ("not_connected", "edit_turn"),
            _ => ("capability_unavailable", "daemon_stopping"),
        };
        let error = &output["studio"]["error"];
        assert_eq!(error["code"], code, "{output:#}");
        assert_eq!(error["details"]["reason"], reason, "{output:#}");
        let tests = output["operations"].as_array().unwrap().last().unwrap();
        assert_eq!(tests["operation"], "studio.run_tests");
        if had < 3 {
            assert_eq!(tests["reason"], "not_connected", "{output:#}");
        }
    }
}

/// An edit that hangs when the daemon is asked to stop says what is known of it: that it wasn't
/// sent, that nobody can tell whether it landed, or that it landed and wasn't read back.
#[tokio::test(flavor = "multi_thread")]
async fn lifecycle_a_stopping_daemon_says_what_became_of_an_edit() {
    let edit = || ("studio.set_properties", 2, transparency(0.5));
    let inspect = "tools/call inspect_instance";
    let (unsent, unknown, landed) = tokio::join!(
        // Too late for the edit, though a read would still wait for it.
        stopped_during(
            "normal,answer_late=2:inspect_instance:6500",
            true,
            edit(),
            (inspect, 2)
        ),
        stopped_during(
            "normal,never_answer=1:execute_luau",
            true,
            edit(),
            ("luau set_properties", 1)
        ),
        stopped_during(
            "normal,never_answer=3:inspect_instance",
            true,
            edit(),
            (inspect, 3)
        ),
    );

    let (result, log) = unsent;
    assert_eq!(result.status, Status::Failed, "{result:#?}");
    let error = error_value(&result);
    says_stopping(&error, "capability_unavailable");
    assert_eq!(error["retriable"], true);
    assert_eq!(states(&result), [ChangeState::Planned]);
    assert_eq!(log.count("luau set_properties"), 0, "never sent");

    let (result, log) = unknown;
    assert_eq!(states(&result), [ChangeState::Unknown], "{result:#?}");
    let error = error_value(&result);
    says_stopping(&error, "timeout");
    assert_eq!(error["retriable"], false);
    let recovery = &error["details"]["recovery"];
    assert_eq!(recovery["state"], "not_attempted", "{error:#}");
    assert_eq!(recovery["reason"], "deadline", "{error:#}");
    assert_eq!(log.count("luau set_properties"), 1, "sent once");

    let (result, _) = landed;
    assert_eq!(result.status, Status::Succeeded, "{result:#?}");
    assert_eq!(states(&result), [ChangeState::Synced]);
    let said = |w: &betterstudio_protocol::Warning| w.message.contains("daemon is stopping");
    assert!(result.warnings.iter().any(said), "{result:#?}");
}

/// So does a look at an edit's evidence: Studio couldn't be read, so nobody says it is current.
#[tokio::test(flavor = "multi_thread")]
async fn lifecycle_a_stopping_daemon_answers_a_look_at_evidence() {
    let address = TestAddress::new();
    let log = FakeLog::new();
    // The read's inspect, the edit's two, then the look's.
    let hung = "normal,never_answer=4:inspect_instance";
    let mut daemon = daemon(&address, hung, &log).await;
    let project = project_dir(AccessLevel::ReadWrite);
    let mut c = client(&address, &project, AccessLevel::ReadWrite).await;
    revision_of(&read(&mut c, STUDIO, ROUND_TRIP).await);
    let edited = call_version(&mut c, "studio.set_properties", 2, transparency(0.5)).await;
    assert_eq!(states(&edited), [ChangeState::Verified], "{edited:#?}");
    let look = call(
        &mut c,
        "evidence.inspect",
        json!({ "id": edited.evidence_ids[0] }),
    );
    let stop = async {
        let deadline = Instant::now() + TIMEOUT;
        while log.count("tools/call inspect_instance") < 4 {
            assert!(Instant::now() < deadline, "{:#?}", log.lines());
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        shutdown(&address, &mut daemon).await;
    };
    let (result, ()) = tokio::join!(look, stop);
    let stderr = daemon.stderr();
    assert!(!stderr.contains("requests still running"), "{stderr}");
    assert_eq!(result.status, Status::Succeeded, "{result:#?}");
    let freshness = &result.output.as_ref().unwrap()["freshness"];
    assert_eq!(freshness["state"], "unconfirmed", "{freshness:#}");
    assert!(
        freshness.to_string().contains("studio_unavailable"),
        "{freshness:#}"
    );
    all_fakes_gone(&log).await;
}

/// Decision 0013 rule 4: a daemon asked to stop while tests run ends them there and stops their
/// playtest before it closes Studio's server, because afterwards nothing could.
#[tokio::test(flavor = "multi_thread")]
async fn lifecycle_a_daemon_asked_to_stop_mid_run_stops_the_playtest_first() {
    let address = TestAddress::new();
    let log = FakeLog::new();
    let holder = tempfile::tempdir().unwrap();
    let mut daemon = daemon_in_a_world(&address, "normal,playtest=hang", &log, &holder).await;
    let project = project_dir(AccessLevel::ReadWrite);
    let mut c = client(&address, &project, AccessLevel::ReadWrite).await;
    let mut control = control(&address).await;
    let run = async { call(&mut c, "studio.run_tests", json!({ "studio_id": STUDIO })).await };
    let stop = async {
        let deadline = Instant::now() + TIMEOUT;
        while log.count("luau run_tests") == 0 {
            assert!(Instant::now() < deadline, "the tests never started");
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        let request = control.request("daemon.shutdown", 1, json!({}));
        let result = control.call(&request).await.unwrap();
        assert_eq!(result.status, Status::Succeeded, "{result:?}");
    };
    let (result, ()) = tokio::join!(run, stop);
    assert_eq!(first_error(&result), ErrorCode::CapabilityUnavailable);
    let error = &result.errors[0];
    let details = error.details.as_ref().unwrap();
    assert_eq!(details["reason"], "daemon_stopping", "{error:?}");
    let says = "ended the tests before they finished";
    assert!(error.message.contains(says), "{error:?}");
    assert!(details.get("playtest").is_none(), "it stopped: {details}");
    assert!(!error.retriable, "it did run");
    assert_eq!(daemon.exited().await.code(), Some(0), "{}", daemon.stderr());
    assert_eq!(log.count("play stopped"), 1);
    assert!(
        !daemon.stderr().contains("press Stop"),
        "{}",
        daemon.stderr()
    );
    all_fakes_gone(&log).await;
}

/// As above, with a Studio that won't stop: the daemon's log tells the person, because nobody else
/// may be left to.
#[tokio::test(flavor = "multi_thread")]
async fn lifecycle_a_daemon_that_leaves_a_playtest_says_so_in_its_log() {
    let address = TestAddress::new();
    let log = FakeLog::new();
    let holder = tempfile::tempdir().unwrap();
    let scenario = "normal,playtest=hang,playtest=stop_ignored";
    let mut daemon = daemon_in_a_world(&address, scenario, &log, &holder).await;
    let project = project_dir(AccessLevel::ReadWrite);
    let mut c = client(&address, &project, AccessLevel::ReadWrite).await;
    let mut control = control(&address).await;
    let request = c.request("studio.run_tests", 1, json!({ "studio_id": STUDIO }));
    let run = async {
        // Studio still plays when the time for requests in flight is over, so the answer is cut
        // off or says so; either way the daemon ends.
        let _ = c.call(&request).await;
    };
    let stop = async {
        let deadline = Instant::now() + TIMEOUT;
        while log.count("luau run_tests") == 0 {
            assert!(Instant::now() < deadline, "the tests never started");
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        let request = control.request("daemon.shutdown", 1, json!({}));
        control.call(&request).await.unwrap();
    };
    tokio::join!(run, stop);
    let deadline = Instant::now() + 2 * TIMEOUT;
    while daemon.is_running() {
        assert!(Instant::now() < deadline, "{}", daemon.stderr());
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    daemon.join_reader();
    let said = daemon.stderr();
    assert!(said.contains("press Stop in Studio"), "{said}");
    all_fakes_gone(&log).await;
}

/// Roadmap 1.9 (decision 0013): the fixture's unit tests, through the daemon.
#[tokio::test(flavor = "multi_thread")]
async fn run_tests_reports_the_fixtures_tests_and_changes_nothing() {
    let address = TestAddress::new();
    let log = FakeLog::new();
    let _daemon = daemon(&address, "normal", &log).await;
    let project = project_dir(AccessLevel::ReadWrite);
    let mut c = client(&address, &project, AccessLevel::ReadWrite).await;
    let input = json!({ "studio_id": STUDIO });
    let result = call(&mut c, "studio.run_tests", input.clone()).await;
    assert_eq!(result.status, Status::Succeeded, "{result:?}");
    let output = result.output.unwrap();
    assert_eq!(output["outcome"], "pass");
    assert_eq!(output["run"], 5);
    assert_eq!(output["cases"].as_array().unwrap().len(), 5);
    assert_eq!(output["playtest"], "stopped");
    // It says nothing was changed, synced or verified: it only tested.
    assert!(result.changes.is_empty());
    assert_eq!(result.acknowledgement, Acknowledgement::None);
    assert!(result.revision_after.is_none());
    assert_eq!(log.count("play stopped"), 1);
    // So a crash in the middle couldn't leave a note of a change either (decision 0012 rule 12).
    assert!(!project.path().join(".betterstudio/evidence.db").exists());

    // A dry run says what it is, and starts nothing.
    let mut request = c.request("studio.run_tests", 1, input);
    request.dry_run = true;
    let planned = c.call(&request).await.unwrap();
    assert_eq!(planned.status, Status::Succeeded, "{planned:?}");
    assert_eq!(planned.output.unwrap()["outcome"], "not_run");
    assert_eq!(log.count("play started"), 1);

    // It has no revision to compare, so it says so instead of leaving the one it got unread.
    let mut request = c.request("studio.run_tests", 1, json!({ "studio_id": STUDIO }));
    request.expected_revision = Some(Revision::parse("file:sha256:0").unwrap());
    let refused = c.call(&request).await.unwrap();
    assert_eq!(first_error(&refused), ErrorCode::InvalidRequest);
    assert!(refused.errors[0].message.contains("expected_revision"));
    assert_eq!(log.count("play started"), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn run_tests_is_refused_to_a_read_only_session_and_in_a_real_game() {
    let address = TestAddress::new();
    let log = FakeLog::new();
    let _daemon = daemon(&address, "not_fixture", &log).await;
    let project = project_dir(AccessLevel::ReadWrite);
    let input = json!({ "studio_id": STUDIO });
    let mut reader = client(&address, &project, AccessLevel::ReadOnly).await;
    let refused = call(&mut reader, "studio.run_tests", input.clone()).await;
    assert_eq!(first_error(&refused), ErrorCode::PermissionDenied);
    assert_eq!(log.count("started"), 0, "Studio wasn't even asked");
    let mut writer = client(&address, &project, AccessLevel::ReadWrite).await;
    let refused = call(&mut writer, "studio.run_tests", input).await;
    assert_eq!(first_error(&refused), ErrorCode::PermissionDenied);
    let details = refused.errors[0].details.as_ref().unwrap();
    assert_eq!(details["reason"], "not_a_fixture");
    assert_eq!(log.count("tools/call start_stop_play"), 0);
}
