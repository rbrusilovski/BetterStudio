//! Phase 2.4: the contract check on connect and on `notifications/tools/list_changed`.

use std::time::{Duration, Instant};

use betterstudio_adapter_studio::StudioTool;
use betterstudio_adapter_studio::contract::{Feature, ToolStatus};
use serde_json::Map;

use crate::connection::connection;
use crate::support::{LogDir, PATIENT};

fn status(
    report: &betterstudio_adapter_studio::contract::ContractReport,
    tool: &str,
) -> ToolStatus {
    report.tools.iter().find(|c| c.tool == tool).unwrap().status
}

#[tokio::test]
async fn normal_matches_the_snapshot_and_turns_nothing_off() {
    let log = LogDir::new();
    let c = connection("normal", &log);
    let report = c.contract().await.unwrap();
    assert_eq!(report.tools.len(), StudioTool::ALL.len());
    assert!(
        report.tools.iter().all(|t| t.status == ToolStatus::Matches),
        "{report:?}"
    );
    assert!(report.disabled.is_empty());
    c.shutdown().await;
}

#[tokio::test]
async fn a_changed_schema_turns_off_exactly_the_features_that_use_it() {
    let log = LogDir::new();
    let c = connection("tools_changed", &log);
    let report = c.contract().await.unwrap();
    println!(
        "tools_changed ContractReport: {}",
        serde_json::to_string_pretty(&report).unwrap()
    );
    assert_eq!(
        status(&report, "inspect_instance"),
        ToolStatus::SchemaChanged
    );
    for t in StudioTool::ALL {
        if t != StudioTool::InspectInstance {
            assert_eq!(status(&report, t.name()), ToolStatus::Matches, "{t}");
        }
    }
    // Script readback (0009 rule 7) needs inspect_instance too.
    assert_eq!(
        report.disabled,
        [
            Feature::Read,
            Feature::SetProperties,
            Feature::ScriptReadback
        ]
    );
    assert!(report.allows(Feature::ProbeInstances));
    assert!(report.allows(Feature::ProbeBuild));
    c.shutdown().await;
}

#[tokio::test]
async fn a_missing_execute_luau_turns_off_writes_and_the_build_read_only() {
    let log = LogDir::new();
    let c = connection("tool_missing", &log);
    let report = c.contract().await.unwrap();
    assert_eq!(status(&report, "execute_luau"), ToolStatus::Missing);
    assert_eq!(
        report.disabled,
        [
            Feature::ProbeBuild,
            Feature::SetProperties,
            Feature::RunTests,
            Feature::AssetImport,
            Feature::Capture,
            Feature::InspectRig
        ]
    );
    assert!(report.allows(Feature::Read));
    c.shutdown().await;
}

#[tokio::test]
async fn list_changed_updates_the_report_without_a_reconnect() {
    let log = LogDir::new();
    let c = connection("list_changed", &log);
    assert!(c.contract().await.unwrap().disabled.is_empty());
    // The fake sends notifications/tools/list_changed after its first answer.
    betterstudio_adapter_studio::test_support::call(&c, StudioTool::ListRobloxStudios, Map::new())
        .await
        .unwrap();
    let mut report = c.contract().await.unwrap();
    let until = Instant::now() + PATIENT;
    while report.disabled.is_empty() && Instant::now() < until {
        tokio::time::sleep(Duration::from_millis(20)).await;
        report = c.contract().await.unwrap();
    }
    assert_eq!(
        status(&report, "inspect_instance"),
        ToolStatus::SchemaChanged
    );
    // Script readback (0009 rule 7) needs inspect_instance too.
    assert_eq!(
        report.disabled,
        [
            Feature::Read,
            Feature::SetProperties,
            Feature::ScriptReadback
        ]
    );
    assert_eq!(log.count("initialize"), 1, "no reconnect");
    assert_eq!(
        log.count("tools/list"),
        2,
        "listed again after the notification"
    );
    c.shutdown().await;
}
