//! Script sync through the real `betterstudio-daemon` (roadmap 1.6, stage 5; decision 0009 rules
//! 8, 9 and 11): `sync.check` and `sync.write_script` over a real channel connection, against the
//! fake Studio MCP server acting as the project's sync tool (`FAKE_STUDIO_SYNC`).
//!
//! The fixture project mirrors what Script Sync wrote on Rik's Mac (1.6 diagnostic, D7):
//! `scripts/ServerScriptService/` holds `FixtureDoorLogic.luau` (a ModuleScript),
//! `FixtureDoor.legacy.luau` and the disabled `UnitTestRunner.legacy.luau`, declared in
//! `.betterstudio/sync.json`. A Rojo case runs over a copy of the filesystem adapter's
//! `rojo-basic` fixture.
//!
//! Every daemon is killed by its drop guard and every fake server by [`FakeLog`]'s. Every result
//! is read with `OperationResult::from_json`, which runs `validate()`.

mod support;

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use betterstudio_protocol::{AccessLevel, Acknowledgement, ErrorCode, OperationResult, Status};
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
    let fake = env!("CARGO_BIN_EXE_betterstudio-core-fake-studio-mcp");
    Daemon::start_with_env(
        address,
        &[
            ("BETTERSTUDIO_STUDIO_MCP", OsString::from(fake)),
            ("BETTERSTUDIO_FAKE_SCENARIO", OsString::from(scenario)),
            ("BETTERSTUDIO_FAKE_LOG", log.path().into_os_string()),
            ("FAKE_STUDIO_SYNC", fx.sync_file.clone().into_os_string()),
        ],
    )
    .await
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
    let status = daemon.exited().await;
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
    let project = project_dir(AccessLevel::ReadWrite);
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../adapters/filesystem/tests/fixtures/rojo-basic");
    copy_dir(&source, project.path());
    let sync = tempfile::tempdir().unwrap();
    let fx = Fixture {
        project,
        sync_file: sync.path().join("sync.json"),
        _sync: sync,
    };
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
