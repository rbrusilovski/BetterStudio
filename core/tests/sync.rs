//! Script sync through the real `betterstudio-daemon` (roadmap 1.6, stage 5; decision 0009 rules
//! 8, 9 and 11): `sync.check` and `sync.write_script` over a real channel connection, against the
//! fake Studio MCP server acting as the project's sync tool (`FAKE_STUDIO_SYNC`).
//!
//! The fixture project mirrors what Script Sync wrote on Rik's Mac (1.6 diagnostic, D7):
//! `scripts/ServerScriptService/` holds `FixtureDoorLogic.luau` (a ModuleScript),
//! `FixtureDoor.legacy.luau` and the disabled `UnitTestRunner.legacy.luau`, declared in
//! `.betterstudio/sync.json`. A Rojo check and a Rojo write run over a copy of the filesystem
//! adapter's `rojo-basic` fixture.
//!
//! Every daemon is killed by its drop guard and every fake server by [`FakeLog`]'s. Every result
//! is read with `OperationResult::from_json`, which runs `validate()`.

mod support;

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use betterstudio_core::channel::DRAIN_TIMEOUT;
use betterstudio_protocol::{
    AccessLevel, Acknowledgement, ChangeKind, ChangeState, ConflictReason, ConflictReport,
    ErrorCode, IdempotencyKey, NextOperation, OperationResult, Revision, Status,
};
use betterstudio_sdk::client::Client;
use serde_json::{Value, json};
use support::*;
use tempfile::TempDir;

const STUDIO: &str = "<studio-id-1>";
const LOGIC: &str = "scripts/ServerScriptService/FixtureDoorLogic.luau";
const DOOR: &str = "scripts/ServerScriptService/FixtureDoor.legacy.luau";
const RUNNER: &str = "scripts/ServerScriptService/UnitTestRunner.legacy.luau";
/// In the mapping, but the fake sync tool doesn't deliver it: Studio never gets it.
const EXTRA: &str = "scripts/ServerScriptService/NotInStudio.luau";

const LOGIC_SOURCE: &str = "--!strict\nlocal Logic = {}\nLogic.Speed = 1\nreturn Logic\n";

/// A project folder, the fake sync tool's mapping beside it, and the daemon's environment.
struct Fixture {
    project: TempDir,
    _sync: TempDir,
    sync_file: PathBuf,
}

impl Fixture {
    fn path(&self, relative: &str) -> PathBuf {
        self.project.path().join(relative)
    }

    fn read(&self, relative: &str) -> Vec<u8> {
        std::fs::read(self.path(relative)).unwrap()
    }

    fn write(&self, relative: &str, text: &str) {
        let path = self.path(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
}

/// The Script Sync fixture: three scripts as the diagnostic found them, plus `NotInStudio.luau`
/// when `extra`.
fn script_sync_fixture(extra: bool) -> Fixture {
    let project = project_dir(AccessLevel::ReadWrite);
    let root = project.path();
    std::fs::write(
        root.join(".betterstudio/sync.json"),
        json!({
            "format_version": 1,
            "tool": "script_sync",
            "folders": [{ "dir": "scripts/ServerScriptService", "studio_path": "ServerScriptService" }]
        })
        .to_string(),
    )
    .unwrap();
    let fixture_files = [
        (LOGIC, LOGIC_SOURCE),
        (DOOR, "local door = script.Parent\nprint(door)\n"),
        (RUNNER, "print('tests')\n"),
    ];
    let sync = tempfile::tempdir().unwrap();
    let sync_file = sync.path().join("sync.json");
    let fx = Fixture {
        project,
        _sync: sync,
        sync_file,
    };
    for (path, text) in fixture_files {
        fx.write(path, text);
    }
    if extra {
        fx.write(EXTRA, "return 'never synced'\n");
    }
    let scripts = json!([
        { "studio_path": "ServerScriptService.FixtureDoorLogic", "file": LOGIC, "class_name": "ModuleScript" },
        { "studio_path": "ServerScriptService.FixtureDoor", "file": DOOR, "class_name": "Script", "run_context": "Legacy" },
        { "studio_path": "ServerScriptService.UnitTestRunner", "file": RUNNER, "class_name": "Script", "run_context": "Legacy", "enabled": false },
    ]);
    fx.sync_mapping(scripts);
    fx
}

impl Fixture {
    fn sync_mapping(&self, scripts: Value) {
        std::fs::write(
            &self.sync_file,
            json!({ "project": self.project.path(), "scripts": scripts }).to_string(),
        )
        .unwrap();
    }
}

/// A daemon whose Studio server is the fake in `scenario`, syncing `fx`.
async fn daemon(address: &TestAddress, scenario: &str, log: &FakeLog, fx: &Fixture) -> Daemon {
    daemon_with(address, scenario, log, fx, &[]).await
}

/// [`daemon`], with more environment for the daemon (the filesystem adapter's test failpoints).
async fn daemon_with(
    address: &TestAddress,
    scenario: &str,
    log: &FakeLog,
    fx: &Fixture,
    extra: &[(&str, &str)],
) -> Daemon {
    let fake = env!("CARGO_BIN_EXE_betterstudio-core-fake-studio-mcp");
    let mut env = vec![
        ("BETTERSTUDIO_STUDIO_MCP", OsString::from(fake)),
        ("BETTERSTUDIO_FAKE_SCENARIO", OsString::from(scenario)),
        ("BETTERSTUDIO_FAKE_LOG", log.path().into_os_string()),
        ("FAKE_STUDIO_SYNC", fx.sync_file.clone().into_os_string()),
    ];
    env.extend(extra.iter().map(|(k, v)| (*k, OsString::from(v))));
    Daemon::start_with_env(address, &env).await
}

async fn client(address: &TestAddress, fx: &Fixture, access: AccessLevel) -> Client {
    connect(address, &fx.project, access).await.unwrap()
}

/// `sync.check`, checked: `succeeded`, no changes, nothing to acknowledge.
async fn check(client: &mut Client, input: Value) -> (OperationResult, Value) {
    let result = call(client, "sync.check", input).await;
    assert_eq!(result.status, Status::Succeeded, "{result:#?}");
    assert!(result.changes.is_empty(), "sync.check changes nothing");
    assert_eq!(result.acknowledgement, Acknowledgement::None);
    assert!(result.revision_after.is_none());
    let output = result.output.clone().unwrap();
    (result, output)
}

/// The entry for `path` in a `sync.check` output.
fn file<'a>(output: &'a Value, path: &str) -> &'a Value {
    output["files"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["path"] == path)
        .unwrap_or_else(|| panic!("no {path} in {output:#}"))
}

fn state(output: &Value, path: &str) -> (String, Option<String>) {
    let f = file(output, path);
    (
        f["state"].as_str().unwrap().to_string(),
        f["reason"].as_str().map(str::to_string),
    )
}

fn st(state: &str, reason: Option<&str>) -> (String, Option<String>) {
    (state.to_string(), reason.map(str::to_string))
}

/// No `execute_luau` reached the fake: nothing BetterStudio did added an undo waypoint.
fn assert_no_luau(log: &FakeLog) {
    let lines = log.lines();
    assert!(
        !lines.iter().any(|l| l.contains("execute_luau")),
        "{lines:#?}"
    );
}

async fn stop(address: &TestAddress, daemon: &mut Daemon, log: &FakeLog) {
    let mut control = connect_control(address).await.unwrap();
    let request = control.request("daemon.shutdown", 1, json!({}));
    let result = control.call(&request).await.unwrap();
    assert_eq!(result.status, Status::Succeeded, "{result:?}");
    let status = daemon.exited_within(STOPPING).await;
    assert_eq!(status.code(), Some(0), "{}", daemon.stderr());
    all_fakes_gone(log).await;
}

// ---------------------------------------------------------------------------------------------
// sync.check (Phase 5.1)
// ---------------------------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread")]
async fn sync_check_reports_integrated_synced_disabled_and_missing_in_studio() {
    let address = TestAddress::new();
    let log = FakeLog::new();
    let fx = script_sync_fixture(true);
    let mut daemon = daemon(&address, "normal", &log, &fx).await;
    let mut c = client(&address, &fx, AccessLevel::ReadOnly).await;

    let (result, output) = check(&mut c, json!({ "studio_id": STUDIO })).await;
    assert_eq!(output["tool"], "script_sync");
    assert_eq!(output["mapping_source"], ".betterstudio/sync.json");
    assert_eq!(output["studio_id"], STUDIO);
    let paths: Vec<&str> = output["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["path"].as_str().unwrap())
        .collect();
    assert_eq!(paths, [DOOR, LOGIC, EXTRA, RUNNER], "sorted by path");
    assert_eq!(state(&output, LOGIC), st("integrated", None));
    assert_eq!(state(&output, DOOR), st("integrated", None));
    assert_eq!(state(&output, RUNNER), st("synced", Some("disabled")));
    assert_eq!(
        state(&output, EXTRA),
        st("missing_in_studio", Some("instance_not_found"))
    );
    let logic = file(&output, LOGIC);
    assert_eq!(logic["studio_path"], "ServerScriptService.FixtureDoorLogic");
    assert_eq!(logic["class_name"], "ModuleScript");
    assert!(logic.get("run_context").is_none());
    assert_eq!(file(&output, DOOR)["run_context"], "Legacy");
    let expected = betterstudio_adapter_filesystem::file_revision(LOGIC_SOURCE.as_bytes());
    assert_eq!(logic["revision"], expected.as_str());
    // The temporary project isn't a Git repository.
    assert_eq!(logic["git_state"], "not_available");
    assert!(
        result.warnings.iter().any(|w| w.message.contains("Git")),
        "{result:#?}"
    );
    // Never verified, never through Luau.
    assert!(!output.to_string().contains("verified"));
    assert_no_luau(&log);
    assert!(log.count("tools/call script_read") >= 3);

    // One path at a time works too, and a path outside the project is refused.
    let (_, one) = check(&mut c, json!({ "studio_id": STUDIO, "paths": [RUNNER] })).await;
    assert_eq!(one["files"].as_array().unwrap().len(), 1);
    let outside = call(
        &mut c,
        "sync.check",
        json!({ "studio_id": STUDIO, "paths": ["../elsewhere.luau"] }),
    )
    .await;
    assert_eq!(first_error(&outside), ErrorCode::PathOutsideProject);
    stop(&address, &mut daemon, &log).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn sync_check_a_person_editing_in_studio_is_studio_differs() {
    let address = TestAddress::new();
    let log = FakeLog::new();
    let fx = script_sync_fixture(false);
    let scenario = "normal,studio_edit=ServerScriptService.FixtureDoorLogic";
    let mut daemon = daemon(&address, scenario, &log, &fx).await;
    let mut c = client(&address, &fx, AccessLevel::ReadOnly).await;
    let (_, output) = check(&mut c, json!({ "studio_id": STUDIO })).await;
    assert_eq!(
        state(&output, LOGIC),
        st("studio_differs", Some("content_differs"))
    );
    assert_eq!(state(&output, DOOR), st("integrated", None));
    assert_no_luau(&log);
    stop(&address, &mut daemon, &log).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn sync_check_without_a_studio_or_with_an_unreachable_one_is_not_checked() {
    let address = TestAddress::new();
    let log = FakeLog::new();
    let fx = script_sync_fixture(false);
    let mut daemon = daemon(&address, "normal", &log, &fx).await;
    let mut c = client(&address, &fx, AccessLevel::ReadOnly).await;

    // No Studio chosen: Studio isn't asked at all.
    let (result, output) = check(&mut c, json!({})).await;
    for path in [LOGIC, DOOR, RUNNER] {
        assert_eq!(
            state(&output, path),
            st("not_checked", Some("no_studio_chosen"))
        );
        assert!(file(&output, path)["revision"].is_string(), "{path}");
    }
    assert!(
        result
            .warnings
            .iter()
            .any(|w| w.message.contains("no Studio")),
        "{result:#?}"
    );
    assert!(
        log.lines().is_empty(),
        "Studio's server wasn't even started"
    );

    // A Studio that isn't there: every file not_checked with the error's code, still a
    // success with revisions (spec §13.6: reads keep working).
    let (result, output) = check(&mut c, json!({ "studio_id": "<no-such-studio>" })).await;
    for path in [LOGIC, DOOR, RUNNER] {
        assert_eq!(
            state(&output, path),
            st("not_checked", Some("not_connected"))
        );
        assert!(file(&output, path)["revision"].is_string(), "{path}");
    }
    assert!(
        result
            .warnings
            .iter()
            .any(|w| w.message.contains("Studio couldn't be read")),
        "{result:#?}"
    );
    assert_no_luau(&log);
    stop(&address, &mut daemon, &log).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn sync_check_without_script_read_is_not_checked_capability_unavailable() {
    let address = TestAddress::new();
    let log = FakeLog::new();
    let fx = script_sync_fixture(false);
    let mut daemon = daemon(&address, "script_read_missing", &log, &fx).await;
    let mut c = client(&address, &fx, AccessLevel::ReadOnly).await;
    let (_, output) = check(&mut c, json!({ "studio_id": STUDIO })).await;
    for path in [LOGIC, DOOR, RUNNER] {
        assert_eq!(
            state(&output, path),
            st("not_checked", Some("capability_unavailable"))
        );
    }
    stop(&address, &mut daemon, &log).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn sync_check_with_no_mapping_is_unmapped_with_a_warning() {
    let address = TestAddress::new();
    let log = FakeLog::new();
    let fx = script_sync_fixture(false);
    std::fs::remove_file(fx.path(".betterstudio/sync.json")).unwrap();
    let mut daemon = daemon(&address, "normal", &log, &fx).await;
    let mut c = client(&address, &fx, AccessLevel::ReadOnly).await;

    let (result, output) = check(&mut c, json!({ "studio_id": STUDIO })).await;
    assert_eq!(output["tool"], "none");
    assert_eq!(output["files"], json!([]));
    assert!(
        result
            .warnings
            .iter()
            .any(|w| w.message.contains("no sync tool")),
        "{result:#?}"
    );
    let (_, output) = check(
        &mut c,
        json!({ "studio_id": STUDIO, "paths": [LOGIC, DOOR] }),
    )
    .await;
    for path in [LOGIC, DOOR] {
        assert_eq!(state(&output, path), st("unmapped", Some("no_sync_tool")));
        assert!(file(&output, path)["revision"].is_string());
    }
    assert!(
        log.lines().is_empty(),
        "nothing mapped, so Studio isn't asked"
    );
    stop(&address, &mut daemon, &log).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn sync_check_over_a_rojo_project() {
    let address = TestAddress::new();
    let log = FakeLog::new();
    let fx = rojo_fixture();
    fx.sync_mapping(json!([
        { "studio_path": "ServerScriptService.Door", "file": "src/server/Door.server.luau", "class_name": "Script" },
        { "studio_path": "ReplicatedStorage.Shared.Config", "file": "src/shared/Config.luau", "class_name": "ModuleScript" },
        // A LocalScript delivered as a Script: synced, but the wrong class.
        { "studio_path": "StarterPlayer.StarterPlayerScripts.Input", "file": "src/client/Input.client.luau", "class_name": "Script" },
    ]));
    let mut daemon = daemon(&address, "normal", &log, &fx).await;
    let mut c = client(&address, &fx, AccessLevel::ReadOnly).await;
    let (_, output) = check(&mut c, json!({ "studio_id": STUDIO })).await;
    assert_eq!(output["tool"], "rojo");
    assert_eq!(output["mapping_source"], "default.project.json");
    assert_eq!(
        state(&output, "src/server/Door.server.luau"),
        st("integrated", None)
    );
    assert_eq!(
        state(&output, "src/shared/Config.luau"),
        st("integrated", None)
    );
    assert_eq!(
        state(&output, "src/client/Input.client.luau"),
        st("synced", Some("wrong_class"))
    );
    assert_eq!(
        state(&output, "src/shared/Util.lua"),
        st("missing_in_studio", Some("instance_not_found"))
    );
    assert!(
        output["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|w| w["reason"] == "ignored"),
        "$properties is ignored with a warning: {output:#}"
    );
    assert_no_luau(&log);
    stop(&address, &mut daemon, &log).await;
}

/// A copy of the filesystem adapter's `rojo-basic` fixture; the test writes the fake sync tool's
/// mapping.
fn rojo_fixture() -> Fixture {
    let project = project_dir(AccessLevel::ReadWrite);
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../adapters/filesystem/tests/fixtures/rojo-basic");
    copy_dir(&source, project.path());
    let sync = tempfile::tempdir().unwrap();
    Fixture {
        project,
        sync_file: sync.path().join("sync.json"),
        _sync: sync,
    }
}

/// Copies a fixture folder.
fn copy_dir(from: &Path, to: &Path) {
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            std::fs::create_dir_all(&target).unwrap();
            copy_dir(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), &target).unwrap();
        }
    }
}

// ---------------------------------------------------------------------------------------------
// sync.write_script (Phase 5.2)
// ---------------------------------------------------------------------------------------------

/// A `sync.write_script` request with the envelope's fields.
async fn write(
    client: &mut Client,
    input: Value,
    expected: Option<&str>,
    dry_run: bool,
    key: Option<&str>,
) -> OperationResult {
    let mut request = client.request("sync.write_script", 2, input);
    request.expected_revision = expected.map(|r| Revision::parse(r).unwrap());
    request.dry_run = dry_run;
    request.idempotency_key = key.map(|k| IdempotencyKey::parse(k).unwrap());
    let result = client.call(&request).await.unwrap();
    // 0009 rule 8: never verified.
    assert!(
        result
            .changes
            .iter()
            .all(|c| c.state != ChangeState::Verified),
        "{result:#?}"
    );
    result
}

fn edit(text: &str) -> String {
    format!("-- changed by sync.write_script\n{text}")
}

/// A write of `path`, waiting for `wait` seconds, to a daemon in `scenario` that is asked to stop
/// once `so`: the answer, which comes although the daemon is stopping, and the project.
async fn stopped_while_writing(
    scenario: &str,
    path: &str,
    wait: u32,
    so: impl Fn(&FakeLog, &Fixture) -> bool,
) -> (OperationResult, Fixture) {
    let address = TestAddress::new();
    let log = FakeLog::new();
    let fx = script_sync_fixture(true);
    let mut daemon = daemon(&address, scenario, &log, &fx).await;
    let mut c = connect_until_stopped(&address, &fx.project).await;
    let text = String::from_utf8(fx.read(path)).unwrap();
    let before = betterstudio_adapter_filesystem::file_revision(text.as_bytes());
    let input = json!({
        "studio_id": STUDIO, "path": path, "content": edit(&text), "wait_seconds": wait
    });
    let asked = async {
        let deadline = Instant::now() + TIMEOUT;
        while !so(&log, &fx) {
            assert!(Instant::now() < deadline, "{scenario}: {:#?}", log.lines());
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let asked = Instant::now();
        stop(&address, &mut daemon, &log).await;
        asked
    };
    let write = async {
        let result = write(&mut c, input, Some(before.as_str()), false, None).await;
        (result, Instant::now())
    };
    let ((mut result, answered), asked) = tokio::join!(write, asked);
    let stderr = daemon.stderr();
    assert!(!stderr.contains("requests still running"), "{stderr}");
    // A change has its evidence, unless the disk was too slow for the time a stopping daemon has.
    // Then the answer says so, and comes no sooner than it must. The tests look at the rest.
    if result.changes.iter().any(|c| c.state.is_applied()) && result.evidence_ids.is_empty() {
        let took = answered.saturating_duration_since(asked);
        assert!(took >= DRAIN_TIMEOUT, "{took:?}: {result:#?}");
        let unsaved = result.warnings.pop().expect("a warning");
        let said = "The evidence for this change couldn't be saved (not in the time";
        assert!(unsaved.message.starts_with(said), "{unsaved:?}");
    }
    (result, fx)
}

/// That `result`'s error is that the daemon is stopping.
#[track_caller]
fn assert_stopping(result: &OperationResult) {
    let error = &result.errors[0];
    assert_eq!(error.code, ErrorCode::CapabilityUnavailable, "{result:#?}");
    let details = error.details.as_ref().unwrap();
    assert_eq!(details["reason"], "daemon_stopping", "{result:#?}");
    assert!(error.retriable, "{result:#?}");
}

/// Whether the file at `path` has [`edit`]'s text.
fn is_written(fx: &Fixture, path: &str) -> bool {
    fx.read(path).starts_with(b"-- changed")
}

/// A check that Studio doesn't answer when the daemon is asked to stop still reports the files, and
/// says why Studio's side is missing.
#[tokio::test(flavor = "multi_thread")]
async fn sync_check_in_a_stopping_daemon_is_answered() {
    let address = TestAddress::new();
    let log = FakeLog::new();
    let fx = script_sync_fixture(false);
    let hung = "normal,never_answer=1:script_read";
    let mut daemon = daemon(&address, hung, &log, &fx).await;
    let mut c = client(&address, &fx, AccessLevel::ReadOnly).await;
    let asked = async {
        let deadline = Instant::now() + TIMEOUT;
        while log.count("tools/call script_read") == 0 {
            assert!(Instant::now() < deadline, "{:#?}", log.lines());
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        stop(&address, &mut daemon, &log).await;
    };
    let ((result, output), ()) = tokio::join!(check(&mut c, json!({ "studio_id": STUDIO })), asked);
    let stderr = daemon.stderr();
    assert!(!stderr.contains("requests still running"), "{stderr}");
    assert_eq!(output["files"].as_array().unwrap().len(), 3);
    let said = |w: &betterstudio_protocol::Warning| w.message.contains("daemon is stopping");
    assert!(result.warnings.iter().any(said), "{result:#?}");
}

/// A daemon asked to stop before Studio's copy could be checked writes nothing: a person may have
/// edited the script there. A Studio that can't be reached otherwise doesn't stop a write (0009
/// rule 9).
#[tokio::test(flavor = "multi_thread")]
async fn sync_write_a_stopping_daemon_never_writes_unchecked() {
    let read = "tools/call script_read";
    for (scenario, line, why) in [
        ("slow_start_ms=60000", "initialize", "hadn't answered yet"),
        (
            "normal,never_answer=1:script_read",
            read,
            "hadn't answered yet",
        ),
        // The check fails for a reason of its own.
        (
            "normal,script_read_fail_from=1,answer_late=1:script_read:1000",
            read,
            "something other than a line-numbered script",
        ),
    ] {
        let started = |log: &FakeLog, _: &Fixture| log.count(line) > 0;
        let (result, fx) = stopped_while_writing(scenario, LOGIC, 30, started).await;
        assert_stopping(&result);
        assert!(result.errors[0].message.contains(why), "{result:#?}");
        assert_eq!(result.status, Status::Failed, "{result:#?}");
        assert_eq!(result.changes[0].state, ChangeState::Planned);
        assert_eq!(fx.read(LOGIC), LOGIC_SOURCE.as_bytes(), "{scenario}");
    }
}

/// A stopping daemon that has no more time for a write whose text Studio doesn't have, or that
/// Studio doesn't answer, says that the file is written.
#[tokio::test(flavor = "multi_thread")]
async fn sync_write_a_stopping_daemon_says_the_file_is_written() {
    for (scenario, path) in [
        ("normal", EXTRA),
        ("normal,never_answer=2:script_read", LOGIC),
    ] {
        let waiting = |log: &FakeLog, fx: &Fixture| {
            is_written(fx, path) && (path == EXTRA || log.count("tools/call script_read") == 2)
        };
        let (result, fx) = stopped_while_writing(scenario, path, 30, waiting).await;
        assert_stopping(&result);
        assert_eq!(result.status, Status::PartiallyApplied, "{result:#?}");
        assert_eq!(result.changes[0].state, ChangeState::Written);
        let output = result.output.as_ref().unwrap();
        assert_eq!(output["reason"], "not_synced_yet", "{output:#}");
        assert_eq!(result.acknowledgement, Acknowledgement::Destination);
        assert_eq!(result.warnings.len(), 0, "{result:#?}");
        assert!(is_written(&fx, path), "{scenario}");
    }
}

/// A file that someone else replaced while a stopping daemon waited for Studio's answer is
/// reported as that, not as this write's.
#[tokio::test(flavor = "multi_thread")]
async fn sync_write_a_stopping_daemon_says_the_file_was_replaced() {
    let theirs = "-- somebody else's\n";
    let replaced = |log: &FakeLog, fx: &Fixture| {
        let reading = is_written(fx, LOGIC) && log.count("tools/call script_read") == 2;
        if reading {
            fx.write(LOGIC, theirs);
        }
        reading
    };
    let hangs = "normal,never_answer=2:script_read";
    let (result, fx) = stopped_while_writing(hangs, LOGIC, 30, replaced).await;
    assert_eq!(result.status, Status::PartiallyApplied, "{result:#?}");
    let error = &result.errors[0];
    assert_eq!(error.code, ErrorCode::StaleRevision, "{result:#?}");
    let details = error.details.as_ref().unwrap();
    assert_eq!(details["reason"], "file_changed", "{result:#?}");
    assert_eq!(details["cause"], "while_waiting", "{result:#?}");
    assert_eq!(fx.read(LOGIC), theirs.as_bytes());
}

/// A daemon asked to stop after the write still waits for Studio (decision 0006 rule 5): whatever
/// Studio shows in the time left is the answer, as it is without a stop.
#[tokio::test(flavor = "multi_thread")]
async fn sync_write_a_stopping_daemon_still_waits_for_studio() {
    let written = |_: &FakeLog, fx: &Fixture| is_written(fx, LOGIC);
    let arrives = "normal,sync_delay_ms=1500";
    let (result, _) = stopped_while_writing(arrives, LOGIC, 30, written).await;
    assert_eq!(result.status, Status::Succeeded, "{result:#?}");
    assert_eq!(result.changes[0].state, ChangeState::Integrated);

    // Reads 2 to 5 of the script find the old text, for a second after the write.
    for (scenario, wait, code, reason) in [
        (
            "normal,sync_never,script_read_fail_from=6",
            30,
            ErrorCode::CapabilityUnavailable,
            "unexpected_reply",
        ),
        (
            "normal,sync_never,studio_edit_at=6:ServerScriptService.FixtureDoorLogic",
            30,
            ErrorCode::StaleRevision,
            "studio_differs",
        ),
        ("normal,sync_never", 0, ErrorCode::Timeout, "not_synced"),
        ("normal,sync_never", 2, ErrorCode::Timeout, "not_synced"),
    ] {
        let (result, _) = stopped_while_writing(scenario, LOGIC, wait, written).await;
        assert_eq!(result.status, Status::PartiallyApplied, "{result:#?}");
        let error = &result.errors[0];
        assert_eq!(error.code, code, "{scenario}: {result:#?}");
        let details = error.details.clone().unwrap_or_default();
        assert_eq!(
            details["reason"].as_str().unwrap_or(""),
            reason,
            "{error:#?}"
        );
    }
}

/// A stopping daemon that could still save a change's evidence tells its client that the file is
/// written once the 10 s are up, also if it exits right after that, and then goes on saving for a
/// second. The client keeps its connection open, as the MCP server does.
#[tokio::test(flavor = "multi_thread")]
async fn sync_write_a_stopping_daemon_answers_and_goes_on_saving() {
    // Whether the daemon still gets to save the evidence `after` ms after the stop.
    let saves = |after: u64| async move {
        let address = TestAddress::new();
        let log = FakeLog::new();
        let fx = script_sync_fixture(true);
        let ms = after.to_string();
        let slow = [("BETTERSTUDIO_TEST_SAVES_AFTER_STOP_MS", ms.as_str())];
        let mut daemon = daemon_with(&address, "normal", &log, &fx, &slow).await;
        let mut c = connect_until_stopped(&address, &fx.project).await;
        let text = String::from_utf8(fx.read(EXTRA)).unwrap();
        let before = betterstudio_adapter_filesystem::file_revision(text.as_bytes());
        let input = json!({
            "studio_id": STUDIO, "path": EXTRA, "content": edit(&text), "wait_seconds": 0
        });
        let write = write(&mut c, input, Some(before.as_str()), false, None);
        let stopped = async {
            let deadline = Instant::now() + TIMEOUT;
            while !is_written(&fx, EXTRA) {
                assert!(Instant::now() < deadline, "{:#?}", log.lines());
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            stop(&address, &mut daemon, &log).await;
        };
        let (result, ()) = tokio::join!(write, stopped);
        assert_eq!(result.changes[0].state, ChangeState::Written);
        assert_eq!(result.evidence_ids, [], "{result:#?}");
        let said = "The evidence for this change couldn't be saved (not in the time";
        let unsaved = |w: &betterstudio_protocol::Warning| w.message.starts_with(said);
        assert!(result.warnings.iter().any(unsaved), "{result:#?}");
        daemon.stderr().contains("test slow disk: saves now")
    };
    // The first exits as soon as the client was told. The second only gets to save if the whole
    // second is left. A machine that stands still can take that away once, but not three times.
    for _ in 0..3 {
        let (_, saved) = tokio::join!(saves(10_020), saves(10_750));
        if saved {
            return;
        }
    }
    panic!("a stopping daemon doesn't go on saving for a second");
}

/// The revision `sync.check` reports for `path`.
async fn current(client: &mut Client, path: &str) -> String {
    let (_, output) = check(client, json!({ "studio_id": STUDIO, "paths": [path] })).await;
    file(&output, path)["revision"]
        .as_str()
        .unwrap()
        .to_string()
}

#[tokio::test(flavor = "multi_thread")]
async fn sync_write_happy_path_reaches_integrated_with_a_readback() {
    let address = TestAddress::new();
    let log = FakeLog::new();
    let fx = script_sync_fixture(false);
    let mut daemon = daemon(&address, "normal", &log, &fx).await;
    let mut c = client(&address, &fx, AccessLevel::ReadWrite).await;
    let before = current(&mut c, LOGIC).await;
    let content = edit(LOGIC_SOURCE);
    let result = write(
        &mut c,
        json!({ "studio_id": STUDIO, "path": LOGIC, "content": content }),
        Some(&before),
        false,
        None,
    )
    .await;
    assert_eq!(result.status, Status::Succeeded, "{result:#?}");
    assert_eq!(result.acknowledgement, Acknowledgement::Readback);
    assert_eq!(result.changes.len(), 1);
    let change = &result.changes[0];
    assert_eq!(change.resource.kind.as_str(), "file");
    assert_eq!(change.resource.id.as_str(), LOGIC);
    assert_eq!(change.kind, ChangeKind::Modified);
    assert_eq!(change.state, ChangeState::Integrated);
    let after = betterstudio_adapter_filesystem::file_revision(content.as_bytes());
    assert_eq!(result.revision_before.as_ref().unwrap().as_str(), before);
    assert_eq!(result.revision_after.as_ref(), Some(&after));
    let output = result.output.unwrap();
    assert_eq!(output["state"], "integrated");
    assert_eq!(output["studio_checked"], true);
    assert_eq!(
        output["studio_path"],
        "ServerScriptService.FixtureDoorLogic"
    );
    assert_eq!(output["revision"], after.as_str());
    assert_eq!(fx.read(LOGIC), content.as_bytes());
    assert!(result.warnings.is_empty(), "{:#?}", result.warnings);
    // sync.check agrees afterwards.
    let (_, output) = check(&mut c, json!({ "studio_id": STUDIO })).await;
    assert_eq!(state(&output, LOGIC), st("integrated", None));
    assert_no_luau(&log);
    stop(&address, &mut daemon, &log).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn sync_write_over_a_rojo_project_reaches_integrated_for_a_file_and_an_init_script() {
    const DOOR_FILE: &str = "src/server/Door.server.luau";
    const LIGHTS_INIT: &str = "src/server/Lights/init.server.luau";
    let address = TestAddress::new();
    let log = FakeLog::new();
    let fx = rojo_fixture();
    // Rojo's default naming (emitLegacyScripts true): `.server.luau` is a `Script`, and
    // `Lights/init.server.luau` is the `Lights` script itself, with `Helper` as its child.
    fx.sync_mapping(json!([
        { "studio_path": "ServerScriptService.Door", "file": DOOR_FILE, "class_name": "Script" },
        { "studio_path": "ServerScriptService.Lights", "file": LIGHTS_INIT, "class_name": "Script" },
        { "studio_path": "ServerScriptService.Lights.Helper", "file": "src/server/Lights/Helper.luau", "class_name": "ModuleScript" },
    ]));
    let mut daemon = daemon(&address, "normal", &log, &fx).await;
    let mut c = client(&address, &fx, AccessLevel::ReadWrite).await;

    for (path, studio_path, content) in [
        (
            DOOR_FILE,
            "ServerScriptService.Door",
            "-- changed by sync.write_script\nprint(\"door v2\")\n",
        ),
        (
            LIGHTS_INIT,
            "ServerScriptService.Lights",
            "-- changed by sync.write_script\nprint(\"lights v2\")\n",
        ),
    ] {
        let before = current(&mut c, path).await;
        let result = write(
            &mut c,
            json!({ "studio_id": STUDIO, "path": path, "content": content }),
            Some(&before),
            false,
            None,
        )
        .await;
        assert_eq!(result.status, Status::Succeeded, "{path}: {result:#?}");
        assert_eq!(result.acknowledgement, Acknowledgement::Readback);
        assert_eq!(result.changes.len(), 1);
        let change = &result.changes[0];
        assert_eq!(change.resource.kind.as_str(), "file");
        assert_eq!(change.resource.id.as_str(), path);
        assert_eq!(change.kind, ChangeKind::Modified);
        assert_eq!(change.state, ChangeState::Integrated, "{path}");
        let after = betterstudio_adapter_filesystem::file_revision(content.as_bytes());
        assert_eq!(result.revision_before.as_ref().unwrap().as_str(), before);
        assert_eq!(result.revision_after.as_ref(), Some(&after));
        let output = result.output.unwrap();
        assert_eq!(output["state"], "integrated", "{path}");
        assert_eq!(output["studio_checked"], true);
        assert_eq!(output["studio_path"], studio_path);
        assert_eq!(output["class_name"], "Script");
        assert_eq!(output["revision"], after.as_str());
        assert_eq!(fx.read(path), content.as_bytes());
        assert!(result.warnings.is_empty(), "{path}: {:#?}", result.warnings);
    }

    // sync.check agrees afterwards, and the init script's child is untouched.
    let (_, output) = check(&mut c, json!({ "studio_id": STUDIO })).await;
    assert_eq!(output["tool"], "rojo");
    assert_eq!(state(&output, DOOR_FILE), st("integrated", None));
    assert_eq!(state(&output, LIGHTS_INIT), st("integrated", None));
    assert_eq!(
        state(&output, "src/server/Lights/Helper.luau"),
        st("integrated", None)
    );
    assert_no_luau(&log);
    stop(&address, &mut daemon, &log).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn sync_write_waits_for_a_slow_sync_tool() {
    let address = TestAddress::new();
    let log = FakeLog::new();
    let fx = script_sync_fixture(false);
    let mut daemon = daemon(&address, "normal,sync_delay_ms=1200", &log, &fx).await;
    let mut c = client(&address, &fx, AccessLevel::ReadWrite).await;
    let before = current(&mut c, DOOR).await;
    let started = std::time::Instant::now();
    let result = write(
        &mut c,
        json!({ "studio_id": STUDIO, "path": DOOR, "content": "print('door v2')\n" }),
        Some(&before),
        false,
        None,
    )
    .await;
    assert_eq!(result.status, Status::Succeeded, "{result:#?}");
    assert_eq!(result.changes[0].state, ChangeState::Integrated);
    assert!(started.elapsed() >= std::time::Duration::from_millis(1000));
    assert!(log.count("tools/call script_read") >= 3, "it polled");
    stop(&address, &mut daemon, &log).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn sync_write_without_a_sync_is_partially_applied_timeout_and_check_says_written() {
    let address = TestAddress::new();
    let log = FakeLog::new();
    let fx = script_sync_fixture(false);
    let mut daemon = daemon(&address, "normal,sync_never", &log, &fx).await;
    let mut c = client(&address, &fx, AccessLevel::ReadWrite).await;
    let before = current(&mut c, LOGIC).await;
    let content = edit(LOGIC_SOURCE);
    let result = write(
        &mut c,
        json!({ "studio_id": STUDIO, "path": LOGIC, "content": content, "wait_seconds": 1 }),
        Some(&before),
        false,
        None,
    )
    .await;
    assert_eq!(result.status, Status::PartiallyApplied, "{result:#?}");
    assert_eq!(result.errors[0].code, ErrorCode::Timeout);
    assert!(result.errors[0].retriable);
    assert_eq!(result.changes[0].state, ChangeState::Written);
    assert_eq!(result.acknowledgement, Acknowledgement::Destination);
    assert!(result.revision_after.is_some());
    assert_eq!(result.output.as_ref().unwrap()["reason"], "not_synced_yet");
    assert_eq!(fx.read(LOGIC), content.as_bytes(), "the file is written");

    // Studio still holds the text the write replaced: behind, so written, not a conflict.
    let (_, output) = check(&mut c, json!({ "studio_id": STUDIO })).await;
    assert_eq!(state(&output, LOGIC), st("written", Some("not_synced_yet")));
    assert_no_luau(&log);
    stop(&address, &mut daemon, &log).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn sync_write_refusals_leave_the_file_untouched() {
    let address = TestAddress::new();
    let log = FakeLog::new();
    let fx = script_sync_fixture(false);
    let mut daemon = daemon(&address, "normal", &log, &fx).await;
    let mut c = client(&address, &fx, AccessLevel::ReadWrite).await;
    let before = current(&mut c, LOGIC).await;
    let original = fx.read(LOGIC);
    let input = json!({ "studio_id": STUDIO, "path": LOGIC, "content": edit(LOGIC_SOURCE) });

    // A wrong expected revision.
    let wrong = betterstudio_adapter_filesystem::file_revision(b"something else");
    let result = write(&mut c, input.clone(), Some(wrong.as_str()), false, None).await;
    assert_eq!(first_error(&result), ErrorCode::StaleRevision);
    assert_eq!(result.changes[0].state, ChangeState::Planned);
    assert_eq!(
        result.errors[0].details.as_ref().unwrap()["reason"],
        "file_changed"
    );
    assert_eq!(fx.read(LOGIC), original);

    // No expected revision for a file that exists: never overwritten blind.
    let result = write(&mut c, input.clone(), None, false, None).await;
    assert_eq!(first_error(&result), ErrorCode::StaleRevision);
    assert_eq!(fx.read(LOGIC), original);

    // A dry run: planned, nothing written, nothing acknowledged.
    let result = write(&mut c, input.clone(), Some(&before), true, None).await;
    assert_eq!(result.status, Status::Succeeded, "{result:#?}");
    assert!(result.dry_run);
    assert_eq!(result.changes[0].state, ChangeState::Planned);
    assert_eq!(result.acknowledgement, Acknowledgement::None);
    assert!(result.revision_after.is_none());
    assert_eq!(result.output.as_ref().unwrap()["studio_checked"], true);
    assert_eq!(fx.read(LOGIC), original);

    // wait_seconds over 30.
    let mut long = input.clone();
    long["wait_seconds"] = json!(31);
    let result = write(&mut c, long, Some(&before), false, None).await;
    assert_eq!(first_error(&result), ErrorCode::InvalidRequest);
    assert_eq!(fx.read(LOGIC), original);

    // A file no mapping covers, and a path outside the project.
    fx.write("notes/readme.luau", "-- not mapped\n");
    let unmapped = json!({ "studio_id": STUDIO, "path": "notes/readme.luau", "content": "x" });
    let expected = betterstudio_adapter_filesystem::file_revision(b"-- not mapped\n");
    let result = write(&mut c, unmapped, Some(expected.as_str()), false, None).await;
    assert_eq!(first_error(&result), ErrorCode::InvalidRequest);
    assert_eq!(fx.read("notes/readme.luau"), b"-- not mapped\n");
    let outside = json!({ "studio_id": STUDIO, "path": "../outside.luau", "content": "x" });
    let result = write(&mut c, outside, None, false, None).await;
    assert_eq!(first_error(&result), ErrorCode::PathOutsideProject);

    // A read-only session: refused before anything.
    let mut ro = client(&address, &fx, AccessLevel::ReadOnly).await;
    let result = write(&mut ro, input, Some(&before), false, None).await;
    assert_eq!(first_error(&result), ErrorCode::PermissionDenied);
    assert_eq!(fx.read(LOGIC), original);
    assert_no_luau(&log);
    stop(&address, &mut daemon, &log).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn sync_write_after_a_person_edits_studio_is_stale_and_writes_nothing() {
    let address = TestAddress::new();
    let log = FakeLog::new();
    let fx = script_sync_fixture(false);
    let scenario = "normal,studio_edit=ServerScriptService.FixtureDoorLogic";
    let mut daemon = daemon(&address, scenario, &log, &fx).await;
    let mut c = client(&address, &fx, AccessLevel::ReadWrite).await;
    let before = current(&mut c, LOGIC).await;
    let original = fx.read(LOGIC);
    let result = write(
        &mut c,
        json!({ "studio_id": STUDIO, "path": LOGIC, "content": edit(LOGIC_SOURCE) }),
        Some(&before),
        false,
        None,
    )
    .await;
    assert_eq!(first_error(&result), ErrorCode::StaleRevision);
    assert_eq!(
        result.errors[0].details.as_ref().unwrap()["reason"],
        "studio_differs"
    );
    assert_eq!(result.changes[0].state, ChangeState::Planned);
    assert_eq!(fx.read(LOGIC), original, "the file is unchanged");
    assert_no_luau(&log);
    stop(&address, &mut daemon, &log).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn sync_write_creates_a_new_script_and_a_disabled_one_is_synced_with_a_warning() {
    let address = TestAddress::new();
    let log = FakeLog::new();
    let fx = script_sync_fixture(false);
    const NEW: &str = "scripts/ServerScriptService/NewModule.luau";
    fx.sync_mapping(json!([
        { "studio_path": "ServerScriptService.FixtureDoorLogic", "file": LOGIC, "class_name": "ModuleScript" },
        { "studio_path": "ServerScriptService.UnitTestRunner", "file": RUNNER, "class_name": "Script", "run_context": "Legacy", "enabled": false },
        { "studio_path": "ServerScriptService.NewModule", "file": NEW, "class_name": "ModuleScript" },
    ]));
    let mut daemon = daemon(&address, "normal", &log, &fx).await;
    let mut c = client(&address, &fx, AccessLevel::ReadWrite).await;

    let result = write(
        &mut c,
        json!({ "studio_id": STUDIO, "path": NEW, "content": "return 42\n" }),
        None,
        false,
        None,
    )
    .await;
    assert_eq!(result.status, Status::Succeeded, "{result:#?}");
    assert_eq!(result.changes[0].kind, ChangeKind::Created);
    assert_eq!(result.changes[0].state, ChangeState::Integrated);
    assert!(result.revision_before.is_none());
    assert_eq!(fx.read(NEW), b"return 42\n");

    let before = current(&mut c, RUNNER).await;
    let result = write(
        &mut c,
        json!({ "studio_id": STUDIO, "path": RUNNER, "content": "print('tests v2')\n" }),
        Some(&before),
        false,
        None,
    )
    .await;
    assert_eq!(result.status, Status::Succeeded, "{result:#?}");
    assert_eq!(result.changes[0].state, ChangeState::Synced);
    assert_eq!(result.acknowledgement, Acknowledgement::Readback);
    assert_eq!(result.output.as_ref().unwrap()["reason"], "disabled");
    assert!(
        result
            .warnings
            .iter()
            .any(|w| w.message.contains("disabled")),
        "{result:#?}"
    );
    assert_no_luau(&log);
    stop(&address, &mut daemon, &log).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn sync_write_an_empty_script_is_integrated_and_check_agrees() {
    // Rik's live run, macOS, 2026-12-16, Q2: Studio's `script_read` answers an empty script with
    // no output at all, which once ended `partially_applied` / `capability_unavailable` here.
    // Both shapes of "no output" (an empty text item, no content item) read as an empty source.
    const EMPTY: &str = "scripts/ServerScriptService/LiveEmpty.luau";
    for scenario in ["normal", "normal,script_read_no_content"] {
        let address = TestAddress::new();
        let log = FakeLog::new();
        let fx = script_sync_fixture(false);
        fx.sync_mapping(json!([
            { "studio_path": "ServerScriptService.FixtureDoorLogic", "file": LOGIC, "class_name": "ModuleScript" },
            { "studio_path": "ServerScriptService.LiveEmpty", "file": EMPTY, "class_name": "ModuleScript" },
        ]));
        let mut daemon = daemon(&address, scenario, &log, &fx).await;
        let mut c = client(&address, &fx, AccessLevel::ReadWrite).await;

        let result = write(
            &mut c,
            json!({ "studio_id": STUDIO, "path": EMPTY, "content": "" }),
            None,
            false,
            None,
        )
        .await;
        assert_eq!(result.status, Status::Succeeded, "{scenario}: {result:#?}");
        assert!(result.errors.is_empty(), "{scenario}: {result:#?}");
        assert_eq!(result.acknowledgement, Acknowledgement::Readback);
        assert_eq!(result.changes[0].kind, ChangeKind::Created);
        assert_eq!(result.changes[0].state, ChangeState::Integrated);
        let output = result.output.as_ref().unwrap();
        assert_eq!(output["state"], "integrated", "{scenario}");
        assert_eq!(output["studio_checked"], true);
        assert_eq!(fx.read(EMPTY), b"");

        let (_, output) = check(&mut c, json!({ "studio_id": STUDIO })).await;
        assert_eq!(state(&output, EMPTY), st("integrated", None), "{scenario}");
        assert_eq!(state(&output, LOGIC), st("integrated", None), "{scenario}");

        // Emptying a script that had text reaches Studio the same way.
        let before = current(&mut c, LOGIC).await;
        let result = write(
            &mut c,
            json!({ "studio_id": STUDIO, "path": LOGIC, "content": "" }),
            Some(&before),
            false,
            None,
        )
        .await;
        assert_eq!(result.status, Status::Succeeded, "{scenario}: {result:#?}");
        assert_eq!(result.changes[0].state, ChangeState::Integrated);
        let (_, output) = check(&mut c, json!({ "studio_id": STUDIO, "paths": [LOGIC] })).await;
        assert_eq!(state(&output, LOGIC), st("integrated", None), "{scenario}");
        assert_no_luau(&log);
        stop(&address, &mut daemon, &log).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn sync_write_without_studio_is_written_and_partially_applied() {
    let address = TestAddress::new();
    let log = FakeLog::new();
    let fx = script_sync_fixture(false);
    let mut daemon = daemon(&address, "normal", &log, &fx).await;
    let mut c = client(&address, &fx, AccessLevel::ReadWrite).await;
    let before = betterstudio_adapter_filesystem::file_revision(&fx.read(LOGIC));

    // No Studio chosen.
    let content = edit(LOGIC_SOURCE);
    let result = write(
        &mut c,
        json!({ "path": LOGIC, "content": content }),
        Some(before.as_str()),
        false,
        None,
    )
    .await;
    assert_eq!(result.status, Status::PartiallyApplied, "{result:#?}");
    assert_eq!(result.errors[0].code, ErrorCode::NotConnected);
    assert_eq!(
        result.errors[0].details.as_ref().unwrap()["reason"],
        "no_studio_chosen"
    );
    assert!(!result.errors[0].retriable);
    assert_eq!(result.changes[0].state, ChangeState::Written);
    assert_eq!(result.acknowledgement, Acknowledgement::Destination);
    assert_eq!(result.output.as_ref().unwrap()["studio_checked"], false);
    assert_eq!(fx.read(LOGIC), content.as_bytes());

    // A Studio that can't be reached: the write still happens, with a warning that Studio
    // wasn't checked, then not_connected.
    let before = betterstudio_adapter_filesystem::file_revision(&fx.read(LOGIC));
    let again = edit(&content);
    let result = write(
        &mut c,
        json!({ "studio_id": "<no-such-studio>", "path": LOGIC, "content": again }),
        Some(before.as_str()),
        false,
        None,
    )
    .await;
    assert_eq!(result.status, Status::PartiallyApplied, "{result:#?}");
    assert_eq!(result.errors[0].code, ErrorCode::NotConnected);
    assert_eq!(result.changes[0].state, ChangeState::Written);
    assert!(
        result
            .warnings
            .iter()
            .any(|w| w.message.contains("wasn't checked")),
        "{result:#?}"
    );
    assert_eq!(fx.read(LOGIC), again.as_bytes());
    assert_no_luau(&log);
    stop(&address, &mut daemon, &log).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn sync_write_an_idempotent_repeat_answers_the_first_result() {
    let address = TestAddress::new();
    let log = FakeLog::new();
    let fx = script_sync_fixture(false);
    let mut daemon = daemon(&address, "normal", &log, &fx).await;
    let mut c = client(&address, &fx, AccessLevel::ReadWrite).await;
    let before = current(&mut c, LOGIC).await;
    let input = json!({ "studio_id": STUDIO, "path": LOGIC, "content": edit(LOGIC_SOURCE) });
    let first = write(&mut c, input.clone(), Some(&before), false, Some("k-1")).await;
    assert_eq!(first.status, Status::Succeeded, "{first:#?}");
    let reads = log.count("tools/call script_read");
    // The same request again: the first result, without running (a second run would be stale).
    let second = write(&mut c, input, Some(&before), false, Some("k-1")).await;
    assert_eq!(second, first);
    assert_eq!(
        log.count("tools/call script_read"),
        reads,
        "nothing ran again"
    );
    stop(&address, &mut daemon, &log).await;
}

/// The revision of `text` as a file.
fn rev(text: &str) -> String {
    betterstudio_adapter_filesystem::file_revision(text.as_bytes())
        .as_str()
        .to_string()
}

/// A write that ended `partially_applied` with `timeout`, the change `written` and the file
/// holding `content`.
fn assert_timed_out(result: &OperationResult, fx: &Fixture, path: &str, content: &str) {
    assert_eq!(result.status, Status::PartiallyApplied, "{result:#?}");
    assert_eq!(result.errors.len(), 1, "{result:#?}");
    assert_eq!(result.errors[0].code, ErrorCode::Timeout, "{result:#?}");
    assert_eq!(result.changes[0].state, ChangeState::Written);
    assert_eq!(result.output.as_ref().unwrap()["reason"], "not_synced_yet");
    assert_eq!(fx.read(path), content.as_bytes());
}

// PR 16 review, must-fix 1: a second write while Studio still lags the first is lag, not a
// person's edit, and doesn't block later writes.
#[tokio::test(flavor = "multi_thread")]
async fn sync_write_twice_while_studio_lags_is_still_written_and_a_third_write_is_accepted() {
    let address = TestAddress::new();
    let log = FakeLog::new();
    let fx = script_sync_fixture(false);
    let mut daemon = daemon(&address, "normal,sync_never", &log, &fx).await;
    let mut c = client(&address, &fx, AccessLevel::ReadWrite).await;
    let before = current(&mut c, LOGIC).await;

    // Write 1 times out (Studio still holds the original text).
    let v1 = edit(LOGIC_SOURCE);
    let input = json!({ "studio_id": STUDIO, "path": LOGIC, "content": v1, "wait_seconds": 1 });
    let result = write(&mut c, input, Some(&before), false, None).await;
    assert_timed_out(&result, &fx, LOGIC, &v1);

    // Write 2, after the timed-out write 1, with wait_seconds 0: Studio is behind both.
    let v2 = edit(&v1);
    let input = json!({ "studio_id": STUDIO, "path": LOGIC, "content": v2, "wait_seconds": 0 });
    let result = write(&mut c, input, Some(&rev(&v1)), false, None).await;
    assert_timed_out(&result, &fx, LOGIC, &v2);
    assert_eq!(result.output.as_ref().unwrap()["studio_checked"], true);

    let (_, output) = check(&mut c, json!({ "studio_id": STUDIO })).await;
    assert_eq!(state(&output, LOGIC), st("written", Some("not_synced_yet")));

    // Write 3 is accepted too.
    let v3 = edit(&v2);
    let input = json!({ "studio_id": STUDIO, "path": LOGIC, "content": v3, "wait_seconds": 0 });
    let result = write(&mut c, input, Some(&rev(&v2)), false, None).await;
    assert_timed_out(&result, &fx, LOGIC, &v3);
    let (_, output) = check(&mut c, json!({ "studio_id": STUDIO })).await;
    assert_eq!(state(&output, LOGIC), st("written", Some("not_synced_yet")));
    assert_no_luau(&log);
    stop(&address, &mut daemon, &log).await;
}

// ... and a person's edit in Studio between the two writes is still caught.
#[tokio::test(flavor = "multi_thread")]
async fn sync_write_a_studio_edit_after_a_lagging_write_is_still_stale() {
    let address = TestAddress::new();
    let log = FakeLog::new();
    let fx = script_sync_fixture(false);
    // script_read 1: sync.check; 2: write 1's Studio check; 3: its one readback; 4: write 2's
    // Studio check, just before which the person types in Studio.
    let scenario = "normal,sync_never,studio_edit_at=4:ServerScriptService.FixtureDoorLogic";
    let mut daemon = daemon(&address, scenario, &log, &fx).await;
    let mut c = client(&address, &fx, AccessLevel::ReadWrite).await;
    let before = current(&mut c, LOGIC).await;
    let v1 = edit(LOGIC_SOURCE);
    let input = json!({ "studio_id": STUDIO, "path": LOGIC, "content": v1, "wait_seconds": 0 });
    let result = write(&mut c, input, Some(&before), false, None).await;
    assert_timed_out(&result, &fx, LOGIC, &v1);

    let input =
        json!({ "studio_id": STUDIO, "path": LOGIC, "content": edit(&v1), "wait_seconds": 0 });
    let result = write(&mut c, input, Some(&rev(&v1)), false, None).await;
    assert_eq!(
        log.count("studio edited ServerScriptService.FixtureDoorLogic"),
        1
    );
    assert_eq!(first_error(&result), ErrorCode::StaleRevision);
    assert_eq!(
        result.errors[0].details.as_ref().unwrap()["reason"],
        "studio_differs"
    );
    assert_eq!(result.changes[0].state, ChangeState::Planned);
    assert_eq!(fx.read(LOGIC), v1.as_bytes(), "nothing written");
    assert_no_luau(&log);
    stop(&address, &mut daemon, &log).await;
}

// PR 16 review, should-fix 4: a person's edit landing in Studio while the write waits.
#[tokio::test(flavor = "multi_thread")]
async fn sync_write_a_studio_edit_during_the_wait_is_partially_applied_stale() {
    let address = TestAddress::new();
    let log = FakeLog::new();
    let fx = script_sync_fixture(false);
    // script_read 1: sync.check; 2: the write's Studio check; 3: the first readback of the wait
    // (Studio behind); 4: the second, just before which the person types in Studio.
    let scenario = "normal,sync_never,studio_edit_at=4:ServerScriptService.FixtureDoorLogic";
    let mut daemon = daemon(&address, scenario, &log, &fx).await;
    let mut c = client(&address, &fx, AccessLevel::ReadWrite).await;
    let before = current(&mut c, LOGIC).await;
    let content = edit(LOGIC_SOURCE);
    // It stops at the edit: the client gives up after 10 s, long before a wait of 30 s ends. Less
    // than that can be a slow disk.
    let input =
        json!({ "studio_id": STUDIO, "path": LOGIC, "content": content, "wait_seconds": 30 });
    let result = write(&mut c, input, Some(&before), false, None).await;
    assert_eq!(result.status, Status::PartiallyApplied, "{result:#?}");
    assert_eq!(result.errors[0].code, ErrorCode::StaleRevision);
    assert_eq!(
        result.errors[0].details.as_ref().unwrap()["reason"],
        "studio_differs"
    );
    assert!(!result.errors[0].retriable);
    assert_eq!(result.changes[0].state, ChangeState::Written);
    assert_eq!(result.acknowledgement, Acknowledgement::Destination);
    assert!(result.revision_after.is_some());
    assert_eq!(fx.read(LOGIC), content.as_bytes(), "the file is written");
    assert_eq!(log.count("tools/call script_read"), 4);

    let (_, output) = check(&mut c, json!({ "studio_id": STUDIO })).await;
    assert_eq!(
        state(&output, LOGIC),
        st("studio_differs", Some("content_differs"))
    );
    assert_no_luau(&log);
    stop(&address, &mut daemon, &log).await;
}

// A readback that fails while waiting: the file stays written, with that error.
#[tokio::test(flavor = "multi_thread")]
async fn sync_write_a_readback_failing_during_the_wait_is_partially_applied_with_its_error() {
    let address = TestAddress::new();
    let log = FakeLog::new();
    let fx = script_sync_fixture(false);
    // script_read 1: sync.check; 2: the write's Studio check; 3 on: no line numbers.
    let mut daemon = daemon(
        &address,
        "normal,sync_never,script_read_fail_from=3",
        &log,
        &fx,
    )
    .await;
    let mut c = client(&address, &fx, AccessLevel::ReadWrite).await;
    let before = current(&mut c, LOGIC).await;
    let content = edit(LOGIC_SOURCE);
    let input =
        json!({ "studio_id": STUDIO, "path": LOGIC, "content": content, "wait_seconds": 5 });
    let result = write(&mut c, input, Some(&before), false, None).await;
    assert_eq!(result.status, Status::PartiallyApplied, "{result:#?}");
    assert_eq!(result.errors[0].code, ErrorCode::CapabilityUnavailable);
    assert_eq!(result.changes[0].state, ChangeState::Written);
    assert_eq!(result.acknowledgement, Acknowledgement::Destination);
    assert_eq!(
        result.output.as_ref().unwrap()["reason"],
        "capability_unavailable"
    );
    assert_eq!(fx.read(LOGIC), content.as_bytes());
    assert_eq!(
        log.count("tools/call script_read"),
        3,
        "it stopped at the failure"
    );
    assert_no_luau(&log);
    stop(&address, &mut daemon, &log).await;
}

// Roadmap 1.7, decision 0010 rule 15: a server that dies during the wait doesn't end it; the
// next poll starts a new one, and the change still reaches Studio. The file is written once.
#[tokio::test(flavor = "multi_thread")]
async fn sync_write_recovery_a_server_dying_mid_wait_reconnects_and_syncs() {
    let address = TestAddress::new();
    let log = FakeLog::new();
    let fx = script_sync_fixture(false);
    // tools/call 1-3: the write's Studio check; 4 on: the wait's polls. The 5th dies.
    let mut daemon = daemon(
        &address,
        "normal,sync_delay_ms=1200,die_on_call=5",
        &log,
        &fx,
    )
    .await;
    let mut c = client(&address, &fx, AccessLevel::ReadWrite).await;
    let content = edit(LOGIC_SOURCE);
    let input =
        json!({ "studio_id": STUDIO, "path": LOGIC, "content": content, "wait_seconds": 10 });
    let result = write(&mut c, input, Some(&rev(LOGIC_SOURCE)), false, None).await;
    assert_eq!(result.status, Status::Succeeded, "{result:#?}");
    assert_eq!(result.changes[0].state, ChangeState::Integrated);
    assert_eq!(
        result.revision_after.as_ref().unwrap().as_str(),
        rev(&content)
    );
    assert_eq!(fx.read(LOGIC), content.as_bytes());
    let lines = log.lines();
    let died = lines
        .iter()
        .position(|l| l == "died")
        .expect("the fake died mid-wait");
    assert!(
        lines[died..].iter().any(|l| l == "started"),
        "a new server started for the next poll: {lines:#?}"
    );
    assert_no_luau(&log);
    stop(&address, &mut daemon, &log).await;
}

// PR 16 review, should-fix 4: a new file where Studio already has a script with other text.
#[tokio::test(flavor = "multi_thread")]
async fn sync_write_a_new_file_where_studio_has_another_script_is_stale_and_writes_nothing() {
    let address = TestAddress::new();
    let log = FakeLog::new();
    let fx = script_sync_fixture(false);
    const NEW: &str = "scripts/ServerScriptService/NewModule.luau";
    fx.sync_mapping(json!([
        { "studio_path": "ServerScriptService.FixtureDoorLogic", "file": LOGIC, "class_name": "ModuleScript" },
        { "studio_path": "ServerScriptService.NewModule", "file": NEW, "class_name": "ModuleScript" },
    ]));
    // The fake sync tool's start (at the first Studio call) puts NewModule into Studio; then
    // the file goes, and Studio keeps its script (a missing file leaves Studio as it was).
    fx.write(NEW, "return 'made in Studio'\n");
    let mut daemon = daemon(&address, "normal", &log, &fx).await;
    let mut c = client(&address, &fx, AccessLevel::ReadWrite).await;
    let (_, output) = check(&mut c, json!({ "studio_id": STUDIO, "paths": [NEW] })).await;
    assert_eq!(file(&output, NEW)["state"], "integrated");
    std::fs::remove_file(fx.path(NEW)).unwrap();

    let input = json!({ "studio_id": STUDIO, "path": NEW, "content": "return 'mine'\n" });
    let result = write(&mut c, input, None, false, None).await;
    assert_eq!(first_error(&result), ErrorCode::StaleRevision);
    assert_eq!(
        result.errors[0].details.as_ref().unwrap()["reason"],
        "studio_has_script"
    );
    assert_eq!(result.changes[0].state, ChangeState::Planned);
    assert_eq!(result.changes[0].kind, ChangeKind::Created);
    assert!(!fx.path(NEW).exists(), "nothing written");
    assert_no_luau(&log);
    stop(&address, &mut daemon, &log).await;
}

// PR 16 review, should-fix 5: two writes from the same revision at once; the project's write
// lock lets exactly one through. The daemon holds each write for HOLD between its file re-check
// and its rename (the filesystem adapter's test failpoint), so without the lock both writes
// would pass both checks and both rename: this fails then, instead of passing by luck (PR 16
// re-review nit). With the lock the second write waits out the first's hold and then finds the
// file at the winner's revision.
#[tokio::test(flavor = "multi_thread")]
async fn sync_write_two_writes_at_once_from_one_revision_one_wins_one_is_stale() {
    use betterstudio_adapter_filesystem::write::test_support::WRITE_HOLD_MS_ENV;
    const HOLD: Duration = Duration::from_millis(1500);
    let address = TestAddress::new();
    let log = FakeLog::new();
    let fx = script_sync_fixture(false);
    let hold = HOLD.as_millis().to_string();
    let mut daemon =
        daemon_with(&address, "normal", &log, &fx, &[(WRITE_HOLD_MS_ENV, &hold)]).await;
    let mut a = client(&address, &fx, AccessLevel::ReadWrite).await;
    let mut b = client(&address, &fx, AccessLevel::ReadWrite).await;
    let before = current(&mut a, LOGIC).await;
    let text_a = format!("-- from A\n{LOGIC_SOURCE}");
    let text_b = format!("-- from B\n{LOGIC_SOURCE}");
    let input_a = json!({ "studio_id": STUDIO, "path": LOGIC, "content": text_a });
    let input_b = json!({ "studio_id": STUDIO, "path": LOGIC, "content": text_b });
    let start = Instant::now();
    let timed = |result: OperationResult| (result, start.elapsed());
    let ((ra, ta), (rb, tb)) = tokio::join!(
        async { timed(write(&mut a, input_a, Some(&before), false, None).await) },
        async { timed(write(&mut b, input_b, Some(&before), false, None).await) },
    );
    let (winner, (loser, loser_took), text) = match (ra.status, rb.status) {
        (Status::Succeeded, Status::Failed) => (ra, (rb, tb), text_a),
        (Status::Failed, Status::Succeeded) => (rb, (ra, ta), text_b),
        _ => panic!("exactly one write wins: {ra:#?} {rb:#?}"),
    };
    assert_eq!(winner.changes[0].state, ChangeState::Integrated);
    assert_eq!(loser.errors[0].code, ErrorCode::StaleRevision, "{loser:#?}");
    assert_eq!(loser.changes[0].state, ChangeState::Planned);
    assert!(loser.revision_after.is_none());
    assert_eq!(
        fx.read(LOGIC),
        text.as_bytes(),
        "the file holds the winner's bytes"
    );
    let won = winner.revision_after.as_ref().unwrap();
    assert_eq!(won.as_str(), rev(&text));
    // The loser was checked only after the winner's rename: it waited for the lock through the
    // hold (which also shows the failpoint is compiled in), and saw the winner's revision.
    assert!(
        loser_took >= HOLD - Duration::from_millis(250),
        "the second write waited for the first's hold: {loser_took:?}"
    );
    assert_eq!(
        loser.errors[0].details.as_ref().unwrap()["current_revision"],
        json!(won.as_str()),
        "{loser:#?}"
    );
    assert_no_luau(&log);
    stop(&address, &mut daemon, &log).await;
}

// PR 16 review nit: the rename happened, but reading the file back doesn't confirm it (the
// filesystem adapter's test failpoint), so the change is `unknown`, never `written`: the file may
// hold either text, and the agent is told to read it before writing again.
#[tokio::test(flavor = "multi_thread")]
async fn sync_write_an_unconfirmed_read_back_is_unknown() {
    use betterstudio_adapter_filesystem::write::test_support::WRITE_READ_BACK_ENV;
    let address = TestAddress::new();
    let log = FakeLog::new();
    let fx = script_sync_fixture(false);
    let mut daemon = daemon_with(
        &address,
        "normal",
        &log,
        &fx,
        &[(WRITE_READ_BACK_ENV, "differs")],
    )
    .await;
    let mut c = client(&address, &fx, AccessLevel::ReadWrite).await;
    let before = current(&mut c, LOGIC).await;
    let text = edit(LOGIC_SOURCE);
    let input = json!({ "studio_id": STUDIO, "path": LOGIC, "content": text });
    let result = write(&mut c, input, Some(&before), false, None).await;
    // An `unknown` change isn't applied, so 0005's status rule makes it `failed`, and the
    // change's state says the file may have changed.
    assert_eq!(result.status, Status::Failed, "{result:#?}");
    assert_eq!(result.changes.len(), 1, "{result:#?}");
    assert_eq!(result.changes[0].state, ChangeState::Unknown, "{result:#?}");
    assert_eq!(result.changes[0].kind, ChangeKind::Modified);
    assert_eq!(
        result.revision_before.as_ref().map(Revision::as_str),
        Some(before.as_str())
    );
    assert!(result.revision_after.is_none(), "{result:#?}");
    assert_eq!(first_error(&result), ErrorCode::Internal);
    assert_eq!(
        result.errors[0].details.as_ref().unwrap()["reason"],
        "write_unconfirmed"
    );
    assert!(
        result.errors[0].message.contains("sync.check"),
        "{result:#?}"
    );
    let output = result.output.as_ref().unwrap();
    assert_eq!(output["state"], "unknown");
    assert_eq!(
        output["revision"],
        json!(before),
        "the last confirmed revision"
    );
    // The failpoint only touches the read-back: the rename did happen.
    assert_eq!(fx.read(LOGIC), text.as_bytes());
    assert_no_luau(&log);
    stop(&address, &mut daemon, &log).await;
}

// ---------------------------------------------------------------------------------------------
// sync.status v2 (Phase 5.3): the scripts section, instant, never calls Studio
// ---------------------------------------------------------------------------------------------

/// The entry for `path` in a `sync.status` output's scripts section.
fn status_file<'a>(output: &'a Value, path: &str) -> &'a Value {
    output["scripts"]["files"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["path"] == path)
        .unwrap_or_else(|| panic!("no {path} in {output:#}"))
}

#[tokio::test(flavor = "multi_thread")]
async fn sync_status_lists_mapped_scripts_and_remembers_the_last_check_without_calling_studio() {
    let address = TestAddress::new();
    let log = FakeLog::new();
    let fx = script_sync_fixture(false);
    let mut daemon = daemon(&address, "normal", &log, &fx).await;
    let mut c = client(&address, &fx, AccessLevel::ReadOnly).await;

    // Before any check: every mapped file with its revision, no remembered state.
    let calls = log.lines();
    let status = call_version(&mut c, "sync.status", 2, json!({ "studio_id": STUDIO })).await;
    assert_eq!(status.status, Status::Succeeded, "{status:#?}");
    assert!(status.changes.is_empty());
    assert_eq!(log.lines(), calls, "sync.status made no call to Studio");
    let output = status.output.unwrap();
    let scripts = &output["scripts"];
    assert_eq!(scripts["state"], "available");
    assert_eq!(scripts["tool"], "script_sync");
    assert_eq!(scripts["mapping_source"], ".betterstudio/sync.json");
    assert_eq!(scripts["files"].as_array().unwrap().len(), 3, "{output:#}");
    let logic = status_file(&output, LOGIC);
    assert_eq!(logic["studio_path"], "ServerScriptService.FixtureDoorLogic");
    assert_eq!(logic["class_name"], "ModuleScript");
    let revision = logic["revision"].as_str().unwrap().to_string();
    assert!(revision.starts_with("file:sha256:"), "{revision}");
    assert!(logic.get("last_state").is_none(), "{logic:#}");
    assert!(logic.get("last_checked").is_none(), "{logic:#}");
    assert!(logic.get("changed_since_last_check").is_none(), "{logic:#}");
    assert!(!output.to_string().contains("verified"), "{output:#}");

    // After a check: the states it found, while each file is unchanged.
    check(&mut c, json!({ "studio_id": STUDIO })).await;
    let calls = log.lines();
    let status = call_version(&mut c, "sync.status", 2, json!({ "studio_id": STUDIO })).await;
    assert_eq!(log.lines(), calls, "sync.status made no call to Studio");
    let output = status.output.unwrap();
    let logic = status_file(&output, LOGIC);
    assert_eq!(logic["revision"], json!(revision));
    assert_eq!(logic["last_state"], "integrated");
    assert!(logic["last_checked"].as_str().unwrap().ends_with('Z'));
    let runner = status_file(&output, RUNNER);
    assert_eq!(runner["last_state"], "synced");
    assert_eq!(runner["last_reason"], "disabled");

    // A file edited on disk since: no remembered state, and it says so.
    fx.write(LOGIC, "return 'edited on disk'\n");
    let status = call_version(&mut c, "sync.status", 2, json!({ "studio_id": STUDIO })).await;
    let output = status.output.unwrap();
    let logic = status_file(&output, LOGIC);
    assert_ne!(logic["revision"], json!(revision));
    assert!(logic.get("last_state").is_none(), "{logic:#}");
    assert_eq!(logic["changed_since_last_check"], true);
    assert_eq!(status_file(&output, DOOR)["last_state"], "integrated");
    assert_eq!(log.lines(), calls, "still no call to Studio");
    assert_no_luau(&log);
    stop(&address, &mut daemon, &log).await;
}

// ---------------------------------------------------------------------------------------------
// The conflict report (decision 0010 rules 1–5): one test per `stale_revision` path of
// `sync.write_script`, through the daemon.
// ---------------------------------------------------------------------------------------------

/// The conflict report of `result`'s first error, checked: `stale_revision`, the file as the
/// resource, `reason`, the mapped script, `next` a `sync.read_script` of `path` in [`STUDIO`],
/// and no script text anywhere in it (`texts` are the texts either side could hold).
fn script_report(
    result: &OperationResult,
    path: &str,
    studio_path: &str,
    reason: ConflictReason,
    texts: &[&str],
) -> ConflictReport {
    let error = &result.errors[0];
    assert_eq!(error.code, ErrorCode::StaleRevision, "{result:#?}");
    assert!(!error.retriable);
    let details = error.details.as_ref().unwrap();
    let report = ConflictReport::from_details(details)
        .unwrap_or_else(|e| panic!("not a conflict report ({e}): {result:#?}"));
    assert_eq!(report.reason, reason, "{report:#?}");
    assert_eq!(report.resource.kind.as_str(), "file");
    assert_eq!(report.resource.id.as_str(), path);
    assert_eq!(error.resource.as_ref(), Some(&report.resource));
    let script = report.script.as_ref().expect("the mapped script");
    assert_eq!(script.path, path);
    assert_eq!(script.studio_path, studio_path);
    assert_eq!(report.next.operation, NextOperation::SyncReadScript);
    assert_eq!(report.next.input.path, path);
    assert_eq!(report.next.input.studio_id.as_deref(), Some(STUDIO));
    assert!(report.properties.is_empty());
    // Never any script text (decision 0010 rule 2): not a line of either side.
    let serialised = details.to_string();
    for text in texts {
        for line in text.lines().filter(|l| !l.trim().is_empty()) {
            assert!(
                !serialised.contains(line),
                "the report holds the line {line:?}: {serialised}"
            );
        }
    }
    report
}

const LOGIC_STUDIO: &str = "ServerScriptService.FixtureDoorLogic";
/// What the fake's person types at the top of a script (`studio_edit`).
const PERSON_LINE: &str = "-- edited in Studio by a person";

#[tokio::test(flavor = "multi_thread")]
async fn conflict_report_file_changed() {
    let address = TestAddress::new();
    let log = FakeLog::new();
    let fx = script_sync_fixture(false);
    let mut daemon = daemon(&address, "normal", &log, &fx).await;
    let mut c = client(&address, &fx, AccessLevel::ReadWrite).await;
    let before = current(&mut c, LOGIC).await;
    let original = fx.read(LOGIC);
    let input = json!({ "studio_id": STUDIO, "path": LOGIC, "content": edit(LOGIC_SOURCE) });

    // A wrong expected revision.
    let wrong = betterstudio_adapter_filesystem::file_revision(b"something else");
    let result = write(&mut c, input.clone(), Some(wrong.as_str()), false, None).await;
    assert_eq!(first_error(&result), ErrorCode::StaleRevision);
    let report = script_report(
        &result,
        LOGIC,
        LOGIC_STUDIO,
        ConflictReason::FileChanged,
        &[LOGIC_SOURCE],
    );
    assert_eq!(report.expected_revision.as_ref(), Some(&wrong));
    assert_eq!(report.current_revision.as_ref().unwrap().as_str(), before);
    assert_eq!(
        report.script.unwrap().studio_revision,
        None,
        "Studio isn't read"
    );

    // No expected revision for a file that exists.
    let result = write(&mut c, input.clone(), None, false, None).await;
    let report = script_report(
        &result,
        LOGIC,
        LOGIC_STUDIO,
        ConflictReason::FileChanged,
        &[LOGIC_SOURCE],
    );
    assert_eq!(report.expected_revision, None);
    assert_eq!(report.current_revision.as_ref().unwrap().as_str(), before);
    assert_eq!(fx.read(LOGIC), original, "nothing written");

    // Writing with the current revision the report gave goes through.
    let current = report.current_revision.unwrap();
    let result = write(&mut c, input, Some(current.as_str()), false, None).await;
    assert_eq!(result.status, Status::Succeeded, "{result:#?}");
    assert_no_luau(&log);
    stop(&address, &mut daemon, &log).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn conflict_report_studio_differs() {
    let address = TestAddress::new();
    let log = FakeLog::new();
    let fx = script_sync_fixture(false);
    let scenario = format!("normal,studio_edit={LOGIC_STUDIO}");
    let mut daemon = daemon(&address, &scenario, &log, &fx).await;
    let mut c = client(&address, &fx, AccessLevel::ReadWrite).await;
    let before = current(&mut c, LOGIC).await;
    let original = fx.read(LOGIC);
    let mine = edit(LOGIC_SOURCE);
    let input = json!({ "studio_id": STUDIO, "path": LOGIC, "content": mine });
    let result = write(&mut c, input, Some(&before), false, None).await;
    assert_eq!(first_error(&result), ErrorCode::StaleRevision);
    let report = script_report(
        &result,
        LOGIC,
        LOGIC_STUDIO,
        ConflictReason::StudioDiffers,
        &[LOGIC_SOURCE, PERSON_LINE, &mine],
    );
    assert_eq!(report.cause, None);
    assert_eq!(report.expected_revision.as_ref().unwrap().as_str(), before);
    assert_eq!(report.current_revision.as_ref().unwrap().as_str(), before);
    let studio = report
        .script
        .unwrap()
        .studio_revision
        .expect("Studio was read");
    assert!(studio.as_str().starts_with("studio:sha256:"), "{studio:?}");
    assert_ne!(
        studio,
        betterstudio_adapter_filesystem::studio_text_revision(LOGIC_SOURCE),
        "Studio holds the person's text, not the file's"
    );
    assert_eq!(fx.read(LOGIC), original, "nothing written");
    assert_no_luau(&log);
    stop(&address, &mut daemon, &log).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn conflict_report_studio_differs_while_waiting() {
    let address = TestAddress::new();
    let log = FakeLog::new();
    let fx = script_sync_fixture(false);
    // script_read 1: sync.check; 2: the write's Studio check; 3: the wait's first readback
    // (Studio behind); 4: the second, just before which the person types in Studio.
    let scenario = format!("normal,sync_never,studio_edit_at=4:{LOGIC_STUDIO}");
    let mut daemon = daemon(&address, &scenario, &log, &fx).await;
    let mut c = client(&address, &fx, AccessLevel::ReadWrite).await;
    let before = current(&mut c, LOGIC).await;
    let mine = edit(LOGIC_SOURCE);
    let input = json!({ "studio_id": STUDIO, "path": LOGIC, "content": mine, "wait_seconds": 5 });
    let result = write(&mut c, input, Some(&before), false, None).await;
    assert_eq!(result.status, Status::PartiallyApplied, "{result:#?}");
    assert_eq!(result.changes[0].state, ChangeState::Written);
    let report = script_report(
        &result,
        LOGIC,
        LOGIC_STUDIO,
        ConflictReason::StudioDiffers,
        &[LOGIC_SOURCE, PERSON_LINE, &mine],
    );
    assert_eq!(report.cause.as_deref(), Some("while_waiting"));
    assert_eq!(report.expected_revision, None);
    assert_eq!(
        report.current_revision,
        Some(Revision::parse(rev(&mine)).unwrap())
    );
    assert!(report.script.unwrap().studio_revision.is_some());
    assert_eq!(fx.read(LOGIC), mine.as_bytes(), "the file is written once");
    assert_no_luau(&log);
    stop(&address, &mut daemon, &log).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn conflict_report_studio_has_script() {
    let address = TestAddress::new();
    let log = FakeLog::new();
    let fx = script_sync_fixture(false);
    const NEW: &str = "scripts/ServerScriptService/NewModule.luau";
    const MADE: &str = "return 'made in Studio'\n";
    fx.sync_mapping(json!([
        { "studio_path": LOGIC_STUDIO, "file": LOGIC, "class_name": "ModuleScript" },
        { "studio_path": "ServerScriptService.NewModule", "file": NEW, "class_name": "ModuleScript" },
    ]));
    fx.write(NEW, MADE);
    let mut daemon = daemon(&address, "normal", &log, &fx).await;
    let mut c = client(&address, &fx, AccessLevel::ReadWrite).await;
    let (_, output) = check(&mut c, json!({ "studio_id": STUDIO, "paths": [NEW] })).await;
    assert_eq!(file(&output, NEW)["state"], "integrated");
    std::fs::remove_file(fx.path(NEW)).unwrap();
    let mine = "return 'mine'\n";
    let input = json!({ "studio_id": STUDIO, "path": NEW, "content": mine });
    let result = write(&mut c, input, None, false, None).await;
    assert_eq!(first_error(&result), ErrorCode::StaleRevision);
    let report = script_report(
        &result,
        NEW,
        "ServerScriptService.NewModule",
        ConflictReason::StudioHasScript,
        &[MADE, mine],
    );
    assert_eq!(report.expected_revision, None);
    assert_eq!(report.current_revision, None, "the file doesn't exist");
    assert_eq!(
        report.script.unwrap().studio_revision,
        Some(betterstudio_adapter_filesystem::studio_text_revision(MADE))
    );
    assert!(!fx.path(NEW).exists(), "nothing written");
    assert_no_luau(&log);
    stop(&address, &mut daemon, &log).await;
}

// ---------------------------------------------------------------------------------------------
// Resolving a script conflict (Phase 3.3; decision 0010 rules 6–8): sync.read_script shows both
// sides, and sync.write_script v2 writes past Studio's copy only with the revision it showed.
// ---------------------------------------------------------------------------------------------

/// The SHA-256 of `bytes`, for comparing a file before and after by digest.
fn digest(bytes: &[u8]) -> String {
    betterstudio_protocol::digest::sha256_hex(bytes)
}

/// `sync.read_script` of `path` in [`STUDIO`], checked: `succeeded`, read-only.
async fn read_script(c: &mut Client, path: &str) -> Value {
    let result = call(
        c,
        "sync.read_script",
        json!({ "studio_id": STUDIO, "path": path }),
    )
    .await;
    assert_eq!(result.status, Status::Succeeded, "{result:#?}");
    assert!(result.changes.is_empty());
    assert!(result.revision_after.is_none());
    result.output.unwrap()
}

/// A person's Studio edit stops a write (`studio_differs`, `next` `sync.read_script`): read
/// both sides, write a choice with both revisions.
async fn studio_edit_conflict(c: &mut Client, mine: &str) -> (String, ConflictReport) {
    let before = current(c, LOGIC).await;
    let input = json!({ "studio_id": STUDIO, "path": LOGIC, "content": mine, "wait_seconds": 0 });
    let result = write(c, input, Some(&before), false, None).await;
    assert_eq!(first_error(&result), ErrorCode::StaleRevision);
    let report = script_report(
        &result,
        LOGIC,
        LOGIC_STUDIO,
        ConflictReason::StudioDiffers,
        &[LOGIC_SOURCE, PERSON_LINE, mine],
    );
    (before, report)
}

// (a) A person's Studio edit, kept: the agent reads both sides and writes Studio's text to the
// file with both revisions; it reaches integrated, and Studio is never written by BetterStudio.
#[tokio::test(flavor = "multi_thread")]
async fn resolve_a_studio_edit_by_keeping_it_reaches_integrated() {
    let address = TestAddress::new();
    let log = FakeLog::new();
    let fx = script_sync_fixture(false);
    let scenario = format!("normal,studio_edit={LOGIC_STUDIO}");
    let mut daemon = daemon(&address, &scenario, &log, &fx).await;
    let mut c = client(&address, &fx, AccessLevel::ReadWrite).await;
    let mine = edit(LOGIC_SOURCE);
    let (before, report) = studio_edit_conflict(&mut c, &mine).await;
    assert_eq!(report.next.operation, NextOperation::SyncReadScript);

    // The read the report names, with its input as it stands.
    let result = call(
        &mut c,
        report.next.operation.as_str(),
        serde_json::to_value(&report.next.input).unwrap(),
    )
    .await;
    assert_eq!(result.status, Status::Succeeded, "{result:#?}");
    let both = result.output.unwrap();
    assert_eq!(both["comparison"], "differs", "{both:#}");
    assert_eq!(both["path"], LOGIC);
    assert_eq!(both["studio_path"], LOGIC_STUDIO);
    assert_eq!(both["class_name"], "ModuleScript");
    assert_eq!(both["file"]["exists"], true);
    assert_eq!(both["file"]["revision"], before);
    assert_eq!(both["file"]["text"], LOGIC_SOURCE);
    assert_eq!(both["studio"]["state"], "read");
    let studio_text = both["studio"]["text"].as_str().unwrap().to_string();
    assert!(studio_text.starts_with(PERSON_LINE), "{studio_text:?}");
    let studio_revision = both["studio"]["revision"].as_str().unwrap().to_string();
    assert_eq!(
        Some(studio_revision.as_str()),
        report
            .script
            .as_ref()
            .and_then(|s| s.studio_revision.as_ref())
            .map(|r| r.as_str()),
        "the report and the read name the same Studio text"
    );
    assert_eq!(
        studio_revision,
        betterstudio_adapter_filesystem::studio_text_revision(&studio_text).as_str()
    );
    // sync.check names the same Studio text revision.
    let (_, output) = check(&mut c, json!({ "studio_id": STUDIO, "paths": [LOGIC] })).await;
    assert_eq!(file(&output, LOGIC)["studio_revision"], studio_revision);

    // Keep the person's edit: write Studio's text, with both revisions.
    let input = json!({
        "studio_id": STUDIO,
        "path": LOGIC,
        "content": studio_text,
        "expected_studio_revision": studio_revision,
    });
    let result = write(&mut c, input, Some(&before), false, None).await;
    assert_eq!(result.status, Status::Succeeded, "{result:#?}");
    assert_eq!(result.changes[0].state, ChangeState::Integrated);
    assert_eq!(result.operation.version.get(), 2);
    assert_eq!(fx.read(LOGIC), studio_text.as_bytes());
    let again = read_script(&mut c, LOGIC).await;
    assert_eq!(again["comparison"], "equal", "{again:#}");
    assert_no_luau(&log);
    stop(&address, &mut daemon, &log).await;

    // The daemon's log never shows script text, either side's.
    let stderr = daemon.stderr();
    for line in [LOGIC_SOURCE.lines().next().unwrap(), PERSON_LINE] {
        assert!(!stderr.contains(line), "the log shows {line:?}: {stderr}");
    }
}

// (a') Keeping the agent's own text over the person's edit works the same way, and while the
// sync tool hasn't delivered yet, Studio still showing the person's text is behind, not a new
// conflict (decision 0010 rule 8, last bullet).
#[tokio::test(flavor = "multi_thread")]
async fn resolve_a_studio_edit_by_overwriting_it_on_purpose_is_written_and_behind() {
    let address = TestAddress::new();
    let log = FakeLog::new();
    let fx = script_sync_fixture(false);
    // The person's edit stops the fake's sync of this script, so Studio keeps their text.
    let scenario = format!("normal,studio_edit={LOGIC_STUDIO}");
    let mut daemon = daemon(&address, &scenario, &log, &fx).await;
    let mut c = client(&address, &fx, AccessLevel::ReadWrite).await;
    let mine = edit(LOGIC_SOURCE);
    let (before, _) = studio_edit_conflict(&mut c, &mine).await;
    let both = read_script(&mut c, LOGIC).await;
    let studio_revision = both["studio"]["revision"].as_str().unwrap();
    let input = json!({
        "studio_id": STUDIO,
        "path": LOGIC,
        "content": mine,
        "wait_seconds": 0,
        "expected_studio_revision": studio_revision,
    });
    let result = write(&mut c, input, Some(&before), false, None).await;
    assert_timed_out(&result, &fx, LOGIC, &mine);
    let (_, output) = check(&mut c, json!({ "studio_id": STUDIO, "paths": [LOGIC] })).await;
    assert_eq!(state(&output, LOGIC), st("written", Some("not_synced_yet")));
    let again = read_script(&mut c, LOGIC).await;
    assert_eq!(again["comparison"], "behind", "{again:#}");
    assert_no_luau(&log);
    stop(&address, &mut daemon, &log).await;
}

// (b) The person edits Studio again between the read and the write: refused, studio_differs with
// Studio's new text revision, the file unchanged.
#[tokio::test(flavor = "multi_thread")]
async fn resolve_refuses_when_studio_moved_again_after_the_read() {
    let address = TestAddress::new();
    let log = FakeLog::new();
    let fx = script_sync_fixture(false);
    // script_read 1: sync.check; 2: the write's Studio check (the first edit just before it);
    // 3: sync.read_script; 4: the resolving write's Studio check (the second edit before it).
    let scenario =
        format!("normal,studio_edit_at=2:{LOGIC_STUDIO},studio_edit_at=4:{LOGIC_STUDIO}");
    let mut daemon = daemon(&address, &scenario, &log, &fx).await;
    let mut c = client(&address, &fx, AccessLevel::ReadWrite).await;
    let mine = edit(LOGIC_SOURCE);
    let (before, _) = studio_edit_conflict(&mut c, &mine).await;
    let both = read_script(&mut c, LOGIC).await;
    assert_eq!(both["comparison"], "differs");
    let seen = both["studio"]["revision"].as_str().unwrap().to_string();
    let original = digest(&fx.read(LOGIC));

    let input = json!({
        "studio_id": STUDIO,
        "path": LOGIC,
        "content": both["studio"]["text"],
        "expected_studio_revision": seen,
    });
    let result = write(&mut c, input, Some(&before), false, None).await;
    assert_eq!(log.count(&format!("studio edited {LOGIC_STUDIO}")), 2);
    assert_eq!(first_error(&result), ErrorCode::StaleRevision);
    let report = script_report(
        &result,
        LOGIC,
        LOGIC_STUDIO,
        ConflictReason::StudioDiffers,
        &[LOGIC_SOURCE, PERSON_LINE, &mine],
    );
    let now = report
        .script
        .unwrap()
        .studio_revision
        .expect("Studio's new revision");
    assert_ne!(now.as_str(), seen, "Studio moved again");
    assert_eq!(result.changes[0].state, ChangeState::Planned);
    assert_eq!(digest(&fx.read(LOGIC)), original, "the file is unchanged");
    assert_no_luau(&log);
    stop(&address, &mut daemon, &log).await;
}

// (c) The file changes between the read and the write: refused, file_changed, the file left as
// the other writer left it.
#[tokio::test(flavor = "multi_thread")]
async fn resolve_refuses_when_the_file_moved_after_the_read() {
    let address = TestAddress::new();
    let log = FakeLog::new();
    let fx = script_sync_fixture(false);
    let scenario = format!("normal,studio_edit={LOGIC_STUDIO}");
    let mut daemon = daemon(&address, &scenario, &log, &fx).await;
    let mut c = client(&address, &fx, AccessLevel::ReadWrite).await;
    let mine = edit(LOGIC_SOURCE);
    let (before, _) = studio_edit_conflict(&mut c, &mine).await;
    let both = read_script(&mut c, LOGIC).await;
    let seen = both["studio"]["revision"].as_str().unwrap().to_string();

    // Someone else changes the file after the read.
    fx.write(LOGIC, "-- changed by someone else\nreturn {}\n");
    let moved = digest(&fx.read(LOGIC));
    let input = json!({
        "studio_id": STUDIO,
        "path": LOGIC,
        "content": both["studio"]["text"],
        "expected_studio_revision": seen,
    });
    let result = write(&mut c, input, Some(&before), false, None).await;
    assert_eq!(first_error(&result), ErrorCode::StaleRevision);
    let report = script_report(
        &result,
        LOGIC,
        LOGIC_STUDIO,
        ConflictReason::FileChanged,
        &[LOGIC_SOURCE, PERSON_LINE, "return {}"],
    );
    assert_eq!(report.expected_revision.as_ref().unwrap().as_str(), before);
    assert_eq!(
        report.current_revision.as_ref().unwrap().as_str(),
        rev("-- changed by someone else\nreturn {}\n")
    );
    assert_eq!(result.changes[0].state, ChangeState::Planned);
    assert_eq!(digest(&fx.read(LOGIC)), moved, "the file is unchanged");
    assert_no_luau(&log);
    stop(&address, &mut daemon, &log).await;
}

// expected_studio_revision needs Studio: without a Studio, or with a missing script, nothing is
// written; and sync.read_script still answers without a Studio.
#[tokio::test(flavor = "multi_thread")]
async fn resolve_without_studio_writes_nothing_and_read_script_reports_not_checked() {
    let address = TestAddress::new();
    let log = FakeLog::new();
    let fx = script_sync_fixture(true);
    let mut daemon = daemon(&address, "normal", &log, &fx).await;
    let mut c = client(&address, &fx, AccessLevel::ReadWrite).await;
    let before = current(&mut c, LOGIC).await;
    let original = digest(&fx.read(LOGIC));
    let any = betterstudio_adapter_filesystem::studio_text_revision(LOGIC_SOURCE);

    let input = json!({ "path": LOGIC, "content": "x", "expected_studio_revision": any.as_str() });
    let result = write(&mut c, input, Some(&before), false, None).await;
    assert_eq!(first_error(&result), ErrorCode::NotConnected);
    assert_eq!(result.changes[0].state, ChangeState::Planned);
    assert_eq!(digest(&fx.read(LOGIC)), original);

    // A script Studio doesn't have can't be at any Studio revision.
    let extra_before = rev("return 'never synced'\n");
    let input = json!({
        "studio_id": STUDIO,
        "path": EXTRA,
        "content": "x",
        "expected_studio_revision": any.as_str(),
    });
    let result = write(&mut c, input, Some(&extra_before), false, None).await;
    let report = script_report(
        &result,
        EXTRA,
        "ServerScriptService.NotInStudio",
        ConflictReason::StudioDiffers,
        &["never synced"],
    );
    assert_eq!(report.script.unwrap().studio_revision, None);
    assert_eq!(fx.read(EXTRA), b"return 'never synced'\n");

    let result = call(&mut c, "sync.read_script", json!({ "path": LOGIC })).await;
    assert_eq!(result.status, Status::Succeeded, "{result:#?}");
    let out = result.output.unwrap();
    assert_eq!(out["studio"]["state"], "not_checked");
    assert_eq!(out["studio"]["reason"], "no_studio_chosen");
    assert_eq!(out["comparison"], "not_checked");
    assert_eq!(out["file"]["text"], LOGIC_SOURCE);
    let missing = read_script(&mut c, EXTRA).await;
    assert_eq!(missing["studio"]["state"], "missing");
    assert_eq!(missing["comparison"], "studio_missing");

    // An unmapped file is refused.
    fx.write("notes/readme.luau", "-- not mapped\n");
    let result = call(
        &mut c,
        "sync.read_script",
        json!({ "studio_id": STUDIO, "path": "notes/readme.luau" }),
    )
    .await;
    assert_eq!(first_error(&result), ErrorCode::InvalidRequest);
    assert_no_luau(&log);
    stop(&address, &mut daemon, &log).await;
}

// sync.read_script's file side with no text (decision 0010 rule 7): a file that isn't there
// (`file_missing`), one that isn't UTF-8 (`not_utf8`, still with its revision), and one over
// the 4 MiB cap (`too_large`, still with its revision, never a cut text).
#[tokio::test(flavor = "multi_thread")]
async fn read_script_says_why_the_files_side_has_no_text() {
    let address = TestAddress::new();
    let log = FakeLog::new();
    let fx = script_sync_fixture(false);
    std::fs::remove_file(fx.path(LOGIC)).unwrap();
    let not_utf8: &[u8] = b"local door = \xff\xfe script.Parent\n";
    std::fs::write(fx.path(DOOR), not_utf8).unwrap();
    // 4 MiB and one byte of ASCII, in lines a script can hold.
    let cap = betterstudio_core::ops::sync::read::MAX_TEXT_BYTES;
    let line = format!("-- {}\n", "a".repeat(1020));
    let mut large = line.repeat(cap / line.len());
    large.push_str(&"-".repeat(cap + 1 - large.len()));
    assert_eq!(large.len(), cap + 1);
    fx.write(RUNNER, &large);
    let mut daemon = daemon(&address, "normal", &log, &fx).await;
    let mut c = client(&address, &fx, AccessLevel::ReadOnly).await;

    let missing = read_script(&mut c, LOGIC).await;
    assert_eq!(missing["comparison"], "file_missing", "{missing:#}");
    assert_eq!(missing["file"]["exists"], false);
    for field in ["revision", "text", "reason"] {
        assert!(missing["file"].get(field).is_none(), "{missing:#}");
    }

    let binary = read_script(&mut c, DOOR).await;
    assert_eq!(binary["file"]["exists"], true, "{binary:#}");
    assert_eq!(binary["file"]["reason"], "not_utf8");
    assert_eq!(
        binary["file"]["revision"],
        betterstudio_adapter_filesystem::file_revision(not_utf8).as_str()
    );
    assert!(binary["file"].get("text").is_none(), "{binary:#}");

    let big = read_script(&mut c, RUNNER).await;
    let file = &big["file"];
    assert_eq!(file["exists"], true);
    assert_eq!(file["reason"], "too_large", "{}", file["reason"]);
    assert_eq!(
        file["revision"],
        betterstudio_adapter_filesystem::file_revision(large.as_bytes()).as_str()
    );
    assert!(file.get("text").is_none(), "no cut text");
    assert_no_luau(&log);
    stop(&address, &mut daemon, &log).await;
}
