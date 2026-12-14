//! Phase 3.2: the capability probe against the fake server.

use betterstudio_adapter_studio::StudioAdapter;
use betterstudio_adapter_studio::connection::{ConnectionConfig, LaunchPlan};
use betterstudio_adapter_studio::probe::{
    InstanceState, ProbeReport, Readiness, UnavailableReason,
};
use betterstudio_protocol::ErrorCode;

use crate::support::{LogDir, STUDIO, adapter};

fn op(report: &ProbeReport, name: &str) -> (Readiness, Option<UnavailableReason>) {
    let s = report
        .operations
        .iter()
        .find(|o| o.operation == name)
        .unwrap();
    (s.status, s.reason)
}

#[tokio::test]
async fn without_a_studio_id_it_lists_and_sends_no_luau() {
    let log = LogDir::new();
    let a = adapter("normal", &log);
    let report = a.probe(None).await;
    let instances = report.instances.value.as_ref().unwrap();
    assert_eq!(instances.len(), 1);
    assert_eq!(instances[0].studio_id, STUDIO);
    assert_eq!(instances[0].state, InstanceState::Ready);
    assert_eq!(report.server.value.as_ref().unwrap().name, "RobloxStudio");
    assert!(report.contract.value.as_ref().unwrap().disabled.is_empty());
    for o in &report.operations {
        assert_eq!(o.status, Readiness::Ready, "{o:?}");
    }
    assert!(report.studio.is_none());
    assert_eq!(log.count("tools/call execute_luau"), 0, "no undo waypoint");
    a.shutdown().await;
}

#[tokio::test]
async fn with_a_studio_id_it_reads_the_build() {
    let log = LogDir::new();
    let a = adapter("normal", &log);
    let report = a.probe(Some(STUDIO)).await;
    println!(
        "probe with studio_id: {}",
        serde_json::to_string_pretty(&report).unwrap()
    );
    let studio = report.studio.as_ref().unwrap().value.as_ref().unwrap();
    assert_eq!(studio.build.as_deref(), Some("0.750.0.7502041"));
    assert_eq!(studio.place_name.as_deref(), Some("fixture-run-a.rbxlx"));
    assert_eq!(studio.is_edit, Some(true));
    assert_eq!(studio.fixture_version.as_deref(), Some("fixture-place/1"));
    assert_eq!(log.count("tools/call execute_luau"), 1);
    a.shutdown().await;
}

#[tokio::test]
async fn no_studios_is_a_good_probe_with_studio_operations_unavailable() {
    let log = LogDir::new();
    let a = adapter("no_studios", &log);
    let report = a.probe(None).await;
    assert_eq!(report.instances.value.as_deref(), Some(&[][..]));
    assert!(report.instances.error.is_none());
    assert_eq!(op(&report, "studio.probe"), (Readiness::Ready, None));
    for name in ["studio.read", "studio.set_properties"] {
        assert_eq!(
            op(&report, name),
            (Readiness::Unavailable, Some(UnavailableReason::NoStudio))
        );
    }
    // Naming a Studio that isn't listed: that part fails, the probe still answers.
    let report = a.probe(Some(STUDIO)).await;
    let part = report.studio.unwrap();
    assert_eq!(part.error.unwrap().code, ErrorCode::NotConnected);
    assert_eq!(log.count("tools/call execute_luau"), 0);
    a.shutdown().await;
}

#[tokio::test]
async fn a_missing_execute_luau_turns_off_writes_and_the_build_read() {
    let log = LogDir::new();
    let a = adapter("tool_missing", &log);
    let report = a.probe(Some(STUDIO)).await;
    assert_eq!(
        op(&report, "studio.set_properties"),
        (Readiness::Unavailable, Some(UnavailableReason::Contract))
    );
    assert_eq!(op(&report, "studio.read"), (Readiness::Ready, None));
    assert_eq!(op(&report, "studio.probe"), (Readiness::Ready, None));
    let err = report.studio.unwrap().error.unwrap();
    assert_eq!(err.code, ErrorCode::CapabilityUnavailable);
    assert_eq!(err.details.unwrap()["reason"], "contract");
    assert!(report.instances.value.is_some());
    a.shutdown().await;
}

#[tokio::test]
async fn an_unsupported_os_reports_everything_unavailable() {
    let a = StudioAdapter::new(ConnectionConfig::new(LaunchPlan::Unsupported));
    let report = a.probe(Some(STUDIO)).await;
    for o in &report.operations {
        assert_eq!(
            (o.status, o.reason),
            (Readiness::Unavailable, Some(UnavailableReason::Os)),
            "{o:?}"
        );
    }
    assert_eq!(
        report.server.error.unwrap().code,
        ErrorCode::CapabilityUnavailable
    );
    assert_eq!(a.connection().starts(), 0);
}

#[tokio::test]
async fn an_unreachable_server_still_answers() {
    let missing = std::env::temp_dir()
        .join("betterstudio-no-such-dir")
        .join("StudioMCP");
    let a = StudioAdapter::new(ConnectionConfig::new(LaunchPlan::Command(
        betterstudio_adapter_studio::connection::LaunchCommand::program(missing),
    )));
    let report = a.probe(None).await;
    assert_eq!(report.server.error.unwrap().code, ErrorCode::NotConnected);
    for o in &report.operations {
        assert_eq!(o.reason, Some(UnavailableReason::NotConnected), "{o:?}");
    }
}
