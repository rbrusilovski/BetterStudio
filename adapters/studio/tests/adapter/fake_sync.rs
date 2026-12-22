//! The fake sync tool (roadmap 1.6 plan, Phase 4.3): the fake Studio server acting as Script
//! Sync or Rojo, so later tests can run the whole file-to-Studio path without Studio. These test
//! the fake itself, through the adapter's own readback where they can.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use betterstudio_adapter_studio::ReadRequest;
use betterstudio_adapter_studio::scripts::{Integration, NotIntegrated, format_script_read};
use betterstudio_protocol::ErrorCode;
use rmcp::ServiceExt;
use rmcp::model::CallToolRequestParams;
use serde_json::{Value, json};

use crate::support::{LogDir, STUDIO, adapter_with_sync, fake_bin};

const DOOR_LOGIC: &str = "ServerScriptService.FixtureDoorLogic";
const NEW_SCRIPT: &str = "ServerScriptService.Server.Greeter";

/// A project folder with two mapped files, and the mapping the fake reads (outside the
/// project, as a test would keep it).
struct Project {
    _dir: tempfile::TempDir,
    root: PathBuf,
    mapping: PathBuf,
}

impl Project {
    fn new() -> Self {
        Self::with_scripts(json!([
            { "studio_path": DOOR_LOGIC, "file": "src/server/FixtureDoorLogic.luau",
              "class_name": "ModuleScript" },
            { "studio_path": NEW_SCRIPT, "file": "src/server/Server/Greeter.server.luau",
              "class_name": "Script", "run_context": "Server" },
        ]))
    }

    fn with_scripts(scripts: Value) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("project");
        std::fs::create_dir_all(root.join("src/server/Server")).unwrap();
        let mapping = dir.path().join("fake-sync.json");
        let doc = json!({ "project": root, "scripts": scripts });
        std::fs::write(&mapping, doc.to_string()).unwrap();
        Self {
            _dir: dir,
            root,
            mapping,
        }
    }

    fn write(&self, file: &str, text: &str) {
        std::fs::write(self.root.join(file), text).unwrap();
    }

    fn outside(&self) -> &Path {
        self.root.parent().unwrap()
    }
}

const LOGIC_FILE: &str = "src/server/FixtureDoorLogic.luau";
const GREETER_FILE: &str = "src/server/Server/Greeter.server.luau";

async fn source(a: &betterstudio_adapter_studio::StudioAdapter, path: &str) -> String {
    a.read_script_source(STUDIO, path)
        .await
        .unwrap_or_else(|e| panic!("{path}: {e:#?}"))
        .source
}

#[tokio::test]
async fn fake_sync_delivers_a_written_file_on_the_next_read() {
    let p = Project::new();
    p.write(LOGIC_FILE, "return 'v1'\n");
    let log = LogDir::new();
    let a = adapter_with_sync("normal", &log, &p.mapping);
    assert_eq!(source(&a, DOOR_LOGIC).await, "return 'v1'\n");
    // The new script's file doesn't exist yet: Studio has no such script.
    let e = a.read_script_source(STUDIO, NEW_SCRIPT).await.unwrap_err();
    assert_eq!(e.code, ErrorCode::InvalidRequest);
    assert_eq!(
        a.check_integration(STUDIO, NEW_SCRIPT, "Script", Some("Server"))
            .await
            .unwrap(),
        Integration::NotIntegrated {
            reason: NotIntegrated::Missing
        }
    );
    // Write both: the next read sees them, CRLF and all, and the new script is created with
    // the class and run context its mapping names, under a new Folder.
    p.write(LOGIC_FILE, "return 'v2'\r\n");
    p.write(GREETER_FILE, "print('hi')");
    assert_eq!(source(&a, DOOR_LOGIC).await, "return 'v2'\r\n");
    assert_eq!(source(&a, NEW_SCRIPT).await, "print('hi')");
    assert_eq!(
        a.check_integration(STUDIO, NEW_SCRIPT, "Script", Some("Server"))
            .await
            .unwrap(),
        Integration::Integrated
    );
    let folder = a
        .read(&ReadRequest {
            since_revision: None,
            studio_id: STUDIO.into(),
            path: "ServerScriptService.Server".into(),
            properties: None,
        })
        .await
        .unwrap();
    assert_eq!(folder.class_name, "Folder");
    assert!(log.count("sync started") == 1, "{:#?}", log.lines());
    assert!(log.count(&format!("sync delivered {NEW_SCRIPT}")) >= 1);
    // Never a source in the log.
    assert!(
        !log.lines()
            .iter()
            .any(|l| l.contains("'v2'") || l.contains("print("))
    );
    assert!(a.shutdown().await.exited);
}

#[tokio::test]
async fn fake_sync_keeps_studio_as_it_was_for_a_missing_file() {
    // FixtureDoorLogic's file was never written: Studio keeps the fixture's recorded source.
    let p = Project::new();
    let log = LogDir::new();
    let a = adapter_with_sync("normal", &log, &p.mapping);
    let s = source(&a, DOOR_LOGIC).await;
    assert!(s.starts_with("--!strict\n"), "{s}");
    assert!(a.shutdown().await.exited);
}

#[tokio::test]
async fn fake_sync_delay_shows_the_old_bytes_first() {
    let p = Project::new();
    p.write(LOGIC_FILE, "return 'old'\n");
    let log = LogDir::new();
    let a = adapter_with_sync("sync_delay_ms=500", &log, &p.mapping);
    // The start syncs at once, delay or not.
    assert_eq!(source(&a, DOOR_LOGIC).await, "return 'old'\n");
    p.write(LOGIC_FILE, "return 'new'\n");
    let written = Instant::now();
    let mut old_reads = 0;
    let new_at = loop {
        let s = source(&a, DOOR_LOGIC).await;
        let done = written.elapsed();
        if s == "return 'new'\n" {
            break done;
        }
        assert_eq!(s, "return 'old'\n");
        old_reads += 1;
        assert!(done < Duration::from_secs(2), "the new bytes never arrived");
        tokio::time::sleep(Duration::from_millis(25)).await;
    };
    // A read finished before 400 ms saw the old bytes; the new ones came by 2 s.
    assert!(old_reads > 0);
    assert!(new_at >= Duration::from_millis(400), "new after {new_at:?}");
    assert!(new_at < Duration::from_secs(2), "new after {new_at:?}");
    assert!(a.shutdown().await.exited);
}

#[tokio::test]
async fn fake_sync_never_delivers_after_the_start() {
    let p = Project::new();
    p.write(LOGIC_FILE, "return 'old'\n");
    let log = LogDir::new();
    let a = adapter_with_sync("sync_never", &log, &p.mapping);
    assert_eq!(source(&a, DOOR_LOGIC).await, "return 'old'\n");
    p.write(LOGIC_FILE, "return 'new'\n");
    p.write(GREETER_FILE, "print('hi')\n");
    let start = Instant::now();
    while start.elapsed() < Duration::from_millis(700) {
        assert_eq!(source(&a, DOOR_LOGIC).await, "return 'old'\n");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    // A new file never becomes a script.
    assert_eq!(
        a.check_integration(STUDIO, NEW_SCRIPT, "Script", Some("Server"))
            .await
            .unwrap(),
        Integration::NotIntegrated {
            reason: NotIntegrated::Missing
        }
    );
    assert!(a.shutdown().await.exited);
}

#[tokio::test]
async fn fake_sync_studio_edit_differs_from_the_file() {
    let p = Project::new();
    p.write(LOGIC_FILE, "return 'disk'\n");
    let log = LogDir::new();
    let scenario = format!("studio_edit={DOOR_LOGIC}");
    let a = adapter_with_sync(&scenario, &log, &p.mapping);
    let edited = "-- edited in Studio by a person\nreturn 'disk'\n";
    assert_eq!(source(&a, DOOR_LOGIC).await, edited);
    // The edited script no longer follows its file.
    p.write(LOGIC_FILE, "return 'disk v2'\n");
    assert_eq!(source(&a, DOOR_LOGIC).await, edited);
    assert!(a.shutdown().await.exited);
}

#[tokio::test]
async fn fake_sync_options_combine_with_other_scenarios() {
    let p = Project::new();
    p.write(LOGIC_FILE, "return 'old'\n");
    let log = LogDir::new();
    let a = adapter_with_sync(
        "twins_matches,sync_never,script_read_missing",
        &log,
        &p.mapping,
    );
    // script_read is gone from the tool list: script readback is off, reads still work.
    let e = a.read_script_source(STUDIO, DOOR_LOGIC).await.unwrap_err();
    assert_eq!(e.code, ErrorCode::CapabilityUnavailable);
    assert_eq!(e.details.unwrap()["reason"], "contract");
    // twins_matches still applies: inspect_instance lists both Twins.
    let e = a
        .read(&ReadRequest {
            since_revision: None,
            studio_id: STUDIO.into(),
            path: "Workspace.FixtureLab.Twins.Twin".into(),
            properties: None,
        })
        .await
        .unwrap_err();
    assert_eq!(e.details.unwrap()["reason"], "ambiguous_path");
    assert_eq!(
        log.count("tools/call search_game_tree"),
        0,
        "refused by inspect"
    );
    assert!(a.shutdown().await.exited);
}

#[tokio::test]
async fn fake_sync_never_reads_a_file_outside_the_project() {
    // Secrets outside the project folder, named by `..`, an absolute path and (on Unix) a link.
    let p = Project::with_scripts(json!([
        { "studio_path": "ServerScriptService.Dots", "file": "../secret.luau",
          "class_name": "ModuleScript" },
        { "studio_path": "ServerScriptService.Absolute", "file": "ABSOLUTE",
          "class_name": "ModuleScript" },
        { "studio_path": DOOR_LOGIC, "file": "src/link.luau", "class_name": "ModuleScript" },
    ]));
    let secret = p.outside().join("secret.luau");
    std::fs::write(&secret, "return 'secret'\n").unwrap();
    let text = std::fs::read_to_string(&p.mapping).unwrap();
    let absolute = serde_json::to_string(&secret.to_string_lossy()).unwrap();
    std::fs::write(&p.mapping, text.replace("\"ABSOLUTE\"", &absolute)).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&secret, p.root.join("src/link.luau")).unwrap();
    let log = LogDir::new();
    let a = adapter_with_sync("normal", &log, &p.mapping);
    for path in ["ServerScriptService.Dots", "ServerScriptService.Absolute"] {
        let e = a.read_script_source(STUDIO, path).await.unwrap_err();
        assert_eq!(e.code, ErrorCode::InvalidRequest, "{path}");
    }
    // The link's target is outside: FixtureDoorLogic keeps its own source.
    let s = source(&a, DOOR_LOGIC).await;
    assert!(s.starts_with("--!strict\n"), "{s}");
    assert!(
        log.count("sync refused ../secret.luau") >= 1,
        "{:#?}",
        log.lines()
    );
    #[cfg(unix)]
    assert!(
        log.count("sync refused src/link.luau") >= 1,
        "{:#?}",
        log.lines()
    );
    assert!(a.shutdown().await.exited);
}

#[tokio::test]
async fn fake_sync_an_unreadable_mapping_runs_without_sync() {
    let dir = tempfile::tempdir().unwrap();
    let mapping = dir.path().join("fake-sync.json");
    std::fs::write(&mapping, "{ not json").unwrap();
    let log = LogDir::new();
    let a = adapter_with_sync("normal", &log, &mapping);
    let s = source(&a, DOOR_LOGIC).await;
    assert!(s.starts_with("--!strict\n"));
    assert!(
        log.lines()
            .iter()
            .any(|l| l.starts_with("sync mapping unreadable: not JSON")),
        "{:#?}",
        log.lines()
    );
    assert!(a.shutdown().await.exited);
}

#[tokio::test]
async fn fake_sync_reads_its_mapping_from_the_environment() {
    // How core's and the CLI's tests reach it: the daemon starts the fake with no arguments, and
    // the fake reads FAKE_STUDIO_SYNC (set here on the child only).
    let p = Project::new();
    p.write(LOGIC_FILE, "return 'from env'\n");
    let log = LogDir::new();
    let mut child = tokio::process::Command::new(fake_bin())
        .env("FAKE_STUDIO_SYNC", &p.mapping)
        .env("BETTERSTUDIO_FAKE_LOG", log.path())
        .env_remove("BETTERSTUDIO_FAKE_SCENARIO")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let io = (child.stdout.take().unwrap(), child.stdin.take().unwrap());
    let client = tokio::time::timeout(Duration::from_secs(10), ().serve(io))
        .await
        .unwrap()
        .unwrap();
    let args = json!({
        "studio_id": STUDIO,
        "datamodel_type": "Edit",
        "target_file": DOOR_LOGIC,
        "should_read_entire_file": true,
    });
    let reply = client
        .call_tool(
            CallToolRequestParams::new("script_read")
                .with_arguments(args.as_object().unwrap().clone()),
        )
        .await
        .unwrap();
    assert_eq!(reply.is_error, Some(false));
    let text = reply.content[0].as_text().unwrap().text.clone();
    assert_eq!(text, format_script_read("return 'from env'\n"));
    client.cancel().await.unwrap();
    tokio::time::timeout(Duration::from_secs(5), child.wait())
        .await
        .expect("the fake exits when its stdin closes")
        .unwrap();
    assert_eq!(log.count("sync started"), 1);
}

const EMPTY_SCRIPT: &str = "ServerScriptService.LiveEmpty";
const EMPTY_FILE: &str = "src/server/LiveEmpty.luau";

/// A project whose one mapped file is an empty ModuleScript, as in Rik's live run (Q2).
fn empty_project() -> Project {
    let p = Project::with_scripts(json!([
        { "studio_path": EMPTY_SCRIPT, "file": EMPTY_FILE, "class_name": "ModuleScript" },
    ]));
    p.write(EMPTY_FILE, "");
    p
}

/// `script_read` of `path`, sent straight to the fake (no adapter), to see the reply's shape.
async fn raw_script_read(scenario: &str, mapping: &Path, path: &str) -> Value {
    let log = LogDir::new();
    let mut child = tokio::process::Command::new(fake_bin())
        .args(["--scenario", scenario, "--sync"])
        .arg(mapping)
        .env("BETTERSTUDIO_FAKE_LOG", log.path())
        .env_remove("BETTERSTUDIO_FAKE_SCENARIO")
        .env_remove("FAKE_STUDIO_SYNC")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let io = (child.stdout.take().unwrap(), child.stdin.take().unwrap());
    let client = tokio::time::timeout(Duration::from_secs(10), ().serve(io))
        .await
        .unwrap()
        .unwrap();
    let args = json!({
        "studio_id": STUDIO,
        "datamodel_type": "Edit",
        "target_file": path,
        "should_read_entire_file": true,
    });
    let reply = client
        .call_tool(
            CallToolRequestParams::new("script_read")
                .with_arguments(args.as_object().unwrap().clone()),
        )
        .await
        .unwrap();
    client.cancel().await.unwrap();
    tokio::time::timeout(Duration::from_secs(5), child.wait())
        .await
        .expect("the fake exits when its stdin closes")
        .unwrap();
    serde_json::to_value(reply).unwrap()
}

#[tokio::test]
async fn fake_sync_empty_script_replies_with_no_output() {
    // Rik's live run, macOS, 2026-12-16, Q2: no output at all, not an error. By default one
    // empty text item; under `script_read_no_content`, no content item.
    let p = empty_project();
    let reply = raw_script_read("normal", &p.mapping, EMPTY_SCRIPT).await;
    assert_eq!(reply["isError"], json!(false), "{reply}");
    assert_eq!(
        reply["content"],
        json!([{ "type": "text", "text": "" }]),
        "{reply}"
    );
    let reply = raw_script_read("script_read_no_content", &p.mapping, EMPTY_SCRIPT).await;
    assert_eq!(reply["isError"], json!(false), "{reply}");
    assert_eq!(reply["content"], json!([]), "{reply}");
}

#[tokio::test]
async fn fake_sync_empty_script_reads_back_as_an_empty_source() {
    for scenario in ["normal", "script_read_no_content"] {
        let p = empty_project();
        let log = LogDir::new();
        let a = adapter_with_sync(scenario, &log, &p.mapping);
        assert_eq!(source(&a, EMPTY_SCRIPT).await, "", "{scenario}");
        assert_eq!(
            a.check_integration(STUDIO, EMPTY_SCRIPT, "ModuleScript", None)
                .await
                .unwrap(),
            Integration::Integrated,
            "{scenario}"
        );
        // Text written later still arrives, and emptying it again reads back as empty.
        p.write(EMPTY_FILE, "return {}\n");
        assert_eq!(source(&a, EMPTY_SCRIPT).await, "return {}\n", "{scenario}");
        p.write(EMPTY_FILE, "");
        assert_eq!(source(&a, EMPTY_SCRIPT).await, "", "{scenario}");
        assert!(a.shutdown().await.exited);
    }
}
