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
    AccessLevel, ChangeState, ErrorCode, OperationResult, Revision, Status,
};
use betterstudio_sdk::client::{Client, ControlClient};
use serde_json::{Value, json};
use support::*;
use tempfile::TempDir;

/// The fake's one Studio and the fixture part the tests write.
const STUDIO: &str = "<studio-id-1>";
const ROUND_TRIP: &str = "Workspace.FixtureLab.RoundTrip";

/// The fake server's request log, in a temporary folder. Kills every fake it lists that is still
/// running when dropped.
struct FakeLog {
    dir: TempDir,
}

impl FakeLog {
    fn new() -> Self {
        Self {
            dir: tempfile::tempdir().unwrap(),
        }
    }

    fn path(&self) -> std::path::PathBuf {
        self.dir.path().join("requests.log")
    }

    fn lines(&self) -> Vec<String> {
        std::fs::read_to_string(self.path())
            .unwrap_or_default()
            .lines()
            .map(str::to_string)
            .collect()
    }

    fn count(&self, line: &str) -> usize {
        self.lines().iter().filter(|l| *l == line).count()
    }

    /// The process IDs of every fake started so far.
    fn pids(&self) -> Vec<u32> {
        self.lines()
            .iter()
            .filter_map(|l| l.strip_prefix("pid ")?.parse().ok())
            .collect()
    }
}

impl Drop for FakeLog {
    fn drop(&mut self) {
        for pid in self.pids() {
            if process_exists(pid) {
                kill(pid);
            }
        }
    }
}

/// Whether a process with this ID exists, asked of the OS.
fn process_exists(pid: u32) -> bool {
    if cfg!(windows) {
        let out = std::process::Command::new("tasklist")
            .args(["/FI", &format!("PID eq {pid}"), "/NH", "/FO", "CSV"])
            .output()
            .expect("run tasklist");
        String::from_utf8_lossy(&out.stdout).contains(&format!("\"{pid}\""))
    } else {
        std::process::Command::new("kill")
            .args(["-0", &pid.to_string()])
            .stderr(std::process::Stdio::null())
            .status()
            .expect("run kill -0")
            .success()
    }
}

fn kill(pid: u32) {
    let _ = if cfg!(windows) {
        std::process::Command::new("taskkill")
            .args(["/F", "/PID", &pid.to_string()])
            .output()
    } else {
        std::process::Command::new("kill")
            .args(["-9", &pid.to_string()])
            .output()
    };
}

/// Waits, at most [`TIMEOUT`], until no fake this log lists is running.
async fn all_fakes_gone(log: &FakeLog) {
    let deadline = Instant::now() + TIMEOUT;
    loop {
        let running: Vec<u32> = log
            .pids()
            .into_iter()
            .filter(|p| process_exists(*p))
            .collect();
        if running.is_empty() {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "fake servers still running: {running:?}"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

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

async fn client(address: &TestAddress, project: &TempDir, access: AccessLevel) -> Client {
    connect(address, project, access).await.unwrap()
}

async fn control(address: &TestAddress) -> ControlClient {
    connect_control(address).await.unwrap()
}

async fn read(client: &mut Client, studio_id: &str, path: &str) -> OperationResult {
    call(
        client,
        "studio.read",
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
    let status = daemon.exited().await;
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
        ["studio.probe", "studio.read", "studio.set_properties"]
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

async fn capability_unavailable() -> OperationResult {
    let (_a, log, _d, _p, mut c) = session("tool_missing", AccessLevel::ReadWrite).await;
    revision_of(&read(&mut c, STUDIO, ROUND_TRIP).await);
    let result = call(&mut c, "studio.set_properties", transparency(0.5)).await;
    let details = result.errors[0].details.clone().unwrap();
    assert_eq!(details["reason"], "contract", "{result:#?}");
    assert_eq!(details["tools"][0]["tool"], "execute_luau");
    assert_eq!(log.count("luau set_properties"), 0);
    result
}

async fn permission_denied() -> OperationResult {
    let (_a, log, _d, _p, mut c) = session("normal", AccessLevel::ReadOnly).await;
    let result = call(&mut c, "studio.set_properties", transparency(0.5)).await;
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
    let result = call(&mut c, "studio.set_properties", transparency(0.5)).await;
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
    let result = call(&mut c, "studio.set_properties", input).await;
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
    let mut request = c.request("studio.set_properties", 1, transparency(0.5));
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
    let mut request = c.request("studio.set_properties", 1, transparency(0.5));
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
    let result = call(&mut c, "studio.set_properties", transparency(0.5)).await;
    assert_eq!(kind(&result), (Status::Failed, ErrorCode::NotConnected));
    assert_eq!(states(&result), [ChangeState::Unknown]);
    assert_eq!(result.revision_after, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn e2e_an_idempotent_retry_returns_the_first_result_without_a_second_call() {
    let (_a, log, _d, _p, mut c) = session("normal", AccessLevel::ReadWrite).await;
    revision_of(&read(&mut c, STUDIO, ROUND_TRIP).await);
    let mut request = c.request("studio.set_properties", 1, transparency(0.5));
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
        let mut request = c.request("studio.set_properties", 1, input.clone());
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
    let status = call(&mut c, "sync.status", json!({ "studio_id": STUDIO })).await;
    assert_eq!(status.status, Status::Succeeded, "{status:#?}");
    let output = status.output.unwrap();
    assert_eq!(output["instances"], json!([]));
    assert_eq!(output["studio_id"], STUDIO);
    assert_eq!(output["scripts"]["state"], "not_available");
    assert_eq!(
        output["scripts"]["reason"],
        "script sync arrives in roadmap 1.6"
    );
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
    let mut request = c.request("studio.set_properties", 1, transparency(0.5));
    request.expected_revision = Some(before.clone());
    let written = c.call(&request).await.unwrap();
    assert_eq!(written.status, Status::Succeeded, "{written:#?}");
    let after = written.revision_after.clone().expect("a new revision");

    let calls_before = log.lines();
    let status = call(&mut c, "sync.status", json!({ "studio_id": STUDIO })).await;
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
    let other = call(
        &mut c,
        "sync.status",
        json!({ "studio_id": "<studio-id-9>" }),
    )
    .await;
    assert_eq!(other.output.unwrap()["instances"], json!([]));
    let all = call(&mut c, "sync.status", json!({})).await;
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
    let request = control.request("sync.status", 1, json!({}));
    let result = control.call(&request).await.unwrap();
    assert_eq!(kind(&result), (Status::Failed, ErrorCode::PermissionDenied));
    assert!(!log.path().exists());
}
