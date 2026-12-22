//! Script readback and the integration check against the fake server (roadmap 1.6 plan, Phases
//! 4.1 and 4.2; decision 0009 rules 7 and 8). The fake's scripts and replies are the ones the 1.6
//! diagnostic recorded.

use std::collections::BTreeMap;

use betterstudio_adapter_studio::luau::PropertyValue;
use betterstudio_adapter_studio::scripts::{Integration, NotIntegrated, format_script_read};
use betterstudio_adapter_studio::{ReadRequest, SetPropertiesRequest};
use betterstudio_protocol::{ErrorCode, OperationError, Status};
use serde_json::Value;

use crate::support::{LogDir, STUDIO, adapter, fixtures};

const DOOR_LOGIC: &str = "ServerScriptService.FixtureDoorLogic";
const DOOR: &str = "ServerScriptService.FixtureDoor";

/// The arguments line the fake logs for a `script_read` the adapter sends: exactly three
/// arguments, the whole-file flag true, and never a line range (D1).
const READ_ARGS: &str =
    "script_read args datamodel_type,should_read_entire_file,studio_id,target_file entire=true";

/// A recorded reply's text, by file and field.
fn recorded(file: &str, field: &str) -> String {
    let text = std::fs::read_to_string(fixtures().join("replies").join(file)).unwrap();
    let v: Value = serde_json::from_str(&text).unwrap();
    v["replies"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["field"] == field)
        .unwrap()["text"]
        .as_str()
        .unwrap()
        .to_string()
}

fn only_reads(log: &LogDir) {
    assert_eq!(log.count("tools/call execute_luau"), 0, "no undo waypoint");
    for line in log.lines() {
        if let Some(tool) = line.strip_prefix("tools/call ") {
            assert!(
                matches!(
                    tool,
                    "inspect_instance" | "search_game_tree" | "script_read"
                ),
                "sent {tool}"
            );
        }
    }
}

fn reason(e: &OperationError) -> String {
    e.details.as_ref().unwrap()["reason"]
        .as_str()
        .unwrap_or("")
        .to_string()
}

#[tokio::test]
async fn scripts_read_back_byte_for_byte() {
    let log = LogDir::new();
    let a = adapter("normal", &log);
    let s = a.read_script_source(STUDIO, DOOR_LOGIC).await.unwrap();
    assert_eq!(s.studio_id, STUDIO);
    assert_eq!(s.path, DOOR_LOGIC);
    assert_eq!(s.class_name, "ModuleScript");
    assert_eq!(
        s.unique_id.as_deref(),
        Some("54312ab6-a00e-6fc0-0b30-90f9000008f4")
    );
    // What the fake holds is what Studio held (D1): the recorded reply, line numbers stripped.
    let reply = recorded("script-read-entire-macos.json", "door_logic");
    assert_eq!(format_script_read(&s.source), reply);
    assert!(s.source.ends_with("return FixtureDoorLogic\n"));
    // One call of each read tool, and the script_read with exactly the whole-file arguments.
    assert_eq!(log.count("tools/call inspect_instance"), 1);
    assert_eq!(log.count("tools/call search_game_tree"), 1);
    assert_eq!(log.count("tools/call script_read"), 1);
    assert_eq!(log.count(READ_ARGS), 1, "{:#?}", log.lines());
    only_reads(&log);
    // The Script too, whose recorded inspect_instance Source Studio had cut.
    let door = a.read_script_source(STUDIO, DOOR).await.unwrap();
    assert_eq!(door.class_name, "Script");
    assert_eq!(
        format_script_read(&door.source),
        recorded("script-read-entire-macos.json", "door")
    );
    assert!(a.shutdown().await.exited);
}

#[tokio::test]
async fn scripts_keep_crlf_and_a_missing_final_newline() {
    let log = LogDir::new();
    let a = adapter("normal", &log);
    let crlf = a
        .read_script_source(STUDIO, "ServerScriptService.CrlfModule")
        .await
        .unwrap();
    assert_eq!(crlf.source, "local a = 1\r\nreturn a\r\n");
    let bare = a
        .read_script_source(STUDIO, "ServerScriptService.NoNewlineModule")
        .await
        .unwrap();
    assert_eq!(bare.source, "return 'no newline at the end'");
    assert_eq!(log.count(READ_ARGS), 2);
    assert!(a.shutdown().await.exited);
}

#[tokio::test]
async fn scripts_read_issues_no_revision_or_baseline() {
    let log = LogDir::new();
    let a = adapter("normal", &log);
    a.read_script_source(STUDIO, DOOR_LOGIC).await.unwrap();
    assert!(
        a.revisions().find_path(STUDIO, DOOR_LOGIC).is_none(),
        "script readback is tracked by file revision, not a Studio baseline (0009 rule 7)"
    );
    assert!(a.shutdown().await.exited);
}

#[tokio::test]
async fn scripts_missing_path_is_invalid_request_before_script_read() {
    let log = LogDir::new();
    let a = adapter("normal", &log);
    let e = a
        .read_script_source(STUDIO, "ServerScriptService.NoSuchScript")
        .await
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::InvalidRequest);
    assert!(!e.retriable);
    let d = e.details.unwrap();
    assert_eq!(d["reply"], "instance_not_found");
    assert_eq!(d["path"], "ServerScriptService.NoSuchScript");
    assert_eq!(log.count("tools/call script_read"), 0);
    assert!(a.shutdown().await.exited);
}

#[tokio::test]
async fn scripts_non_script_is_invalid_request_from_script_read() {
    // The path names one Folder: inspect and the tree search pass, script_read refuses with
    // the recorded text (D2).
    let log = LogDir::new();
    let a = adapter("normal", &log);
    let e = a
        .read_script_source(STUDIO, "Workspace.FixtureLab")
        .await
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::InvalidRequest);
    assert!(!e.retriable);
    assert!(!e.message.contains("ReadFileTool"), "{}", e.message);
    let d = e.details.unwrap();
    assert_eq!(d["reply"], "not_a_script");
    assert_eq!(
        d["studio_text"],
        recorded("script-read-not-a-script-macos.json", "folder")
    );
    assert_eq!(log.count("tools/call script_read"), 1);
    assert!(a.shutdown().await.exited);
}

#[tokio::test]
async fn scripts_ambiguous_path_is_refused_before_script_read() {
    // script_read would silently read one of them (D2); the adapter refuses first, whether
    // inspect_instance lists every match (as Studio does, `twins_matches`) or only the tree
    // search finds the second (`normal`).
    for scenario in ["twins_matches", "normal"] {
        for path in [
            "ServerScriptService.TwinModule",
            "Workspace.FixtureLab.Twins.Twin",
        ] {
            let log = LogDir::new();
            let a = adapter(scenario, &log);
            let e = a.read_script_source(STUDIO, path).await.unwrap_err();
            assert_eq!(e.code, ErrorCode::InvalidRequest, "{scenario} {path}");
            assert_eq!(reason(&e), "ambiguous_path", "{scenario} {path}");
            assert_eq!(
                e.details.as_ref().unwrap()["matches"]
                    .as_array()
                    .unwrap()
                    .len(),
                2,
                "{scenario} {path}"
            );
            assert_eq!(log.count("tools/call script_read"), 0, "{scenario} {path}");
            assert!(a.shutdown().await.exited);
        }
    }
}

#[tokio::test]
async fn scripts_unknown_studio_is_not_connected() {
    let log = LogDir::new();
    let a = adapter("normal", &log);
    let e = a
        .read_script_source("<studio-id-9>", DOOR_LOGIC)
        .await
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::NotConnected);
    assert!(e.retriable);
    assert!(e.details.unwrap()["studio_text"].is_string());
    assert!(a.shutdown().await.exited);
}

#[tokio::test]
async fn scripts_unnumbered_reply_is_unexpected_reply() {
    // A format change (no line numbers) is refused as a whole, never compared.
    let log = LogDir::new();
    let a = adapter("script_read_unnumbered", &log);
    let e = a.read_script_source(STUDIO, DOOR_LOGIC).await.unwrap_err();
    assert_eq!(e.code, ErrorCode::CapabilityUnavailable);
    assert!(!e.retriable);
    assert_eq!(reason(&e), "unexpected_reply");
    let d = e.details.unwrap();
    assert_eq!(d["tool"], "script_read");
    assert!(
        d["studio_text"]
            .as_str()
            .unwrap()
            .starts_with("--!strict\n")
    );
    assert!(!e.message.contains("strict"));
    assert!(a.shutdown().await.exited);
}

#[tokio::test]
async fn scripts_bad_input_is_refused_before_anything_starts() {
    let log = LogDir::new();
    let a = adapter("normal", &log);
    for (sid, path) in [("", DOOR_LOGIC), (STUDIO, ""), (STUDIO, "A\nB")] {
        let e = a.read_script_source(sid, path).await.unwrap_err();
        assert_eq!(e.code, ErrorCode::InvalidRequest);
    }
    assert_eq!(a.server_starts(), 0);
    assert!(a.shutdown().await.exited);
}

#[tokio::test]
async fn scripts_without_script_read_turn_off_only_script_readback() {
    // 0007 rule 5, 0009 rule 7: a missing script_read turns off script readback alone.
    let log = LogDir::new();
    let a = adapter("script_read_missing", &log);
    let e = a.read_script_source(STUDIO, DOOR_LOGIC).await.unwrap_err();
    assert_eq!(e.code, ErrorCode::CapabilityUnavailable);
    assert!(!e.retriable);
    assert_eq!(reason(&e), "contract");
    let d = e.details.unwrap();
    assert_eq!(d["feature"], "sync/script_readback");
    assert_eq!(d["tools"][0]["tool"], "script_read");
    assert_eq!(d["tools"][0]["status"], "missing");
    assert_eq!(log.count("tools/call script_read"), 0);
    // studio.read still works, on scripts too.
    let read = a
        .read(&ReadRequest {
            since_revision: None,
            studio_id: STUDIO.into(),
            path: DOOR_LOGIC.into(),
            properties: None,
        })
        .await
        .unwrap();
    assert_eq!(read.class_name, "ModuleScript");
    // So does studio.set_properties.
    let part = "Workspace.FixtureLab.RoundTrip";
    let current = a
        .read(&ReadRequest {
            since_revision: None,
            studio_id: STUDIO.into(),
            path: part.into(),
            properties: None,
        })
        .await
        .unwrap()
        .revision;
    let write = SetPropertiesRequest {
        studio_id: STUDIO.into(),
        path: part.into(),
        properties: BTreeMap::from([("Transparency".to_string(), PropertyValue::Number(0.5))]),
        conflict_scope: None,
    };
    let outcome = a.set_properties(&write, Some(&current), false).await;
    assert_eq!(outcome.status(), Status::Succeeded, "{:#?}", outcome.errors);
    assert!(a.shutdown().await.exited);
}

// Phase 4.2: the integration check (decision 0009 rule 8).

async fn integration(
    scenario: &str,
    path: &str,
    class: &str,
    run_context: Option<&str>,
) -> (Integration, LogDir) {
    let log = LogDir::new();
    let a = adapter(scenario, &log);
    let got = a
        .check_integration(STUDIO, path, class, run_context)
        .await
        .unwrap_or_else(|e| panic!("{path}: {e:#?}"));
    assert!(a.shutdown().await.exited);
    (got, log)
}

fn not(reason: NotIntegrated) -> Integration {
    Integration::NotIntegrated { reason }
}

#[tokio::test]
async fn integration_of_an_enabled_script_is_integrated() {
    let (got, log) = integration("normal", DOOR, "Script", Some("Legacy")).await;
    assert_eq!(got, Integration::Integrated);
    assert_eq!(log.count("tools/call inspect_instance"), 1);
    assert_eq!(log.count("tools/call search_game_tree"), 1);
    assert_eq!(log.count("tools/call script_read"), 0);
    only_reads(&log);
}

#[tokio::test]
async fn integration_of_a_disabled_script_is_disabled() {
    let (got, _) = integration(
        "normal",
        "ServerScriptService.UnitTestRunner",
        "Script",
        Some("Legacy"),
    )
    .await;
    assert_eq!(got, not(NotIntegrated::Disabled));
}

#[tokio::test]
async fn integration_of_a_module_script_has_no_enabled_to_check() {
    let (got, _) = integration("normal", DOOR_LOGIC, "ModuleScript", None).await;
    assert_eq!(got, Integration::Integrated);
}

#[tokio::test]
async fn integration_of_a_local_script_where_a_script_belongs_is_wrong_class() {
    let path = "StarterPlayer.StarterPlayerScripts.FixtureClient";
    let (got, _) = integration("normal", path, "Script", None).await;
    assert_eq!(
        got,
        not(NotIntegrated::WrongClass {
            found: "LocalScript".into()
        })
    );
    let (got, _) = integration("normal", path, "LocalScript", None).await;
    assert_eq!(got, Integration::Integrated);
}

#[tokio::test]
async fn integration_of_another_run_context_is_wrong_run_context() {
    let (got, _) = integration("normal", DOOR, "Script", Some("Server")).await;
    assert_eq!(
        got,
        not(NotIntegrated::WrongRunContext {
            found: "Legacy".into()
        })
    );
}

#[tokio::test]
async fn integration_of_a_missing_path_is_missing_not_an_error() {
    for path in [
        "ServerScriptService.NoSuchScript",
        "NoSuchService.NoSuchScript",
    ] {
        let (got, log) = integration("normal", path, "Script", Some("Server")).await;
        assert_eq!(got, not(NotIntegrated::Missing), "{path}");
        assert_eq!(log.count("tools/call search_game_tree"), 0, "{path}");
    }
}

#[tokio::test]
async fn integration_of_an_ambiguous_path_is_an_error() {
    for scenario in ["twins_matches", "normal"] {
        let log = LogDir::new();
        let a = adapter(scenario, &log);
        let e = a
            .check_integration(
                STUDIO,
                "ServerScriptService.TwinModule",
                "ModuleScript",
                None,
            )
            .await
            .unwrap_err();
        assert_eq!(e.code, ErrorCode::InvalidRequest, "{scenario}");
        assert_eq!(reason(&e), "ambiguous_path", "{scenario}");
        assert!(a.shutdown().await.exited);
    }
}

#[tokio::test]
async fn integration_errors_are_not_connected_and_contract() {
    let log = LogDir::new();
    let a = adapter("normal", &log);
    let e = a
        .check_integration("<studio-id-9>", DOOR, "Script", None)
        .await
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::NotConnected);
    assert!(a.shutdown().await.exited);
    let log = LogDir::new();
    let a = adapter("script_read_missing", &log);
    let e = a
        .check_integration(STUDIO, DOOR, "Script", None)
        .await
        .unwrap_err();
    assert_eq!(e.code, ErrorCode::CapabilityUnavailable);
    assert_eq!(reason(&e), "contract");
    assert!(a.shutdown().await.exited);
}

#[tokio::test]
async fn integration_from_a_readback_needs_no_second_call() {
    // sync.check's cost (0009 rule 11): one inspect_instance per script, used for both the
    // readback's ambiguity check and the integration check.
    let log = LogDir::new();
    let a = adapter("normal", &log);
    let door = a.read_script_source(STUDIO, DOOR).await.unwrap();
    assert_eq!(
        door.integration("Script", Some("Legacy")).unwrap(),
        Integration::Integrated
    );
    assert_eq!(
        door.integration("Script", Some("Client")).unwrap(),
        not(NotIntegrated::WrongRunContext {
            found: "Legacy".into()
        })
    );
    let runner = a
        .read_script_source(STUDIO, "ServerScriptService.UnitTestRunner")
        .await
        .unwrap();
    assert_eq!(
        runner.integration("Script", None).unwrap(),
        not(NotIntegrated::Disabled)
    );
    let logic = a.read_script_source(STUDIO, DOOR_LOGIC).await.unwrap();
    assert_eq!(
        logic.integration("ModuleScript", None).unwrap(),
        Integration::Integrated
    );
    assert_eq!(
        logic.integration("Script", Some("Server")).unwrap(),
        not(NotIntegrated::WrongClass {
            found: "ModuleScript".into()
        })
    );
    assert_eq!(log.count("tools/call inspect_instance"), 3);
    assert!(a.shutdown().await.exited);
}
