//! Phase 3.2: the capability probe against the fake server.

use std::time::{Duration, Instant};

use betterstudio_adapter_studio::connection::{ConnectionConfig, LaunchPlan, deadline};
use betterstudio_adapter_studio::probe::{
    InstanceState, ProbeReport, Readiness, UnavailableReason,
};
use betterstudio_adapter_studio::{RunTestsRequest, StudioAdapter};
use betterstudio_protocol::ErrorCode;

use crate::support::{LogDir, STUDIO, adapter, patient_config};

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

/// A frozen Studio is still listed, without what only Studio itself can say. It is never called
/// ready, and what it leaves out is never taken for a no: the place may well be a fixture copy.
#[tokio::test]
async fn a_studio_that_doesnt_answer_is_never_ready_and_never_called_no_fixture_copy() {
    let busy = (Readiness::Unavailable, Some(UnavailableReason::Busy));
    // `silent`: the list says that it doesn't answer. `frozen`: it only leaves its mode out.
    for scenario in ["normal,playtest=silent", "normal,playtest=frozen"] {
        for named in [None, Some(STUDIO)] {
            let log = LogDir::new();
            let mut config = patient_config(scenario, &log);
            config.attach_wait = Duration::from_secs(1);
            let a = StudioAdapter::new(config);
            let report = a.probe(named).await;
            let case = format!("{scenario} {named:?}: {report:?}");
            let studio = &report.instances.value.as_ref().unwrap()[0];
            assert_eq!(studio.state, InstanceState::NotAnswering, "{case}");
            assert_eq!(studio.mode, None, "{case}");
            for name in ["studio.read", "studio.set_properties", "studio.run_tests"] {
                assert_eq!(op(&report, name), busy, "{name}, {case}");
            }
            assert_eq!(op(&report, "studio.probe"), (Readiness::Ready, None));
            // Its details aren't asked for: that Luau would only wait in it.
            let why = report.studio.as_ref().map(|part| {
                let error = part.error.as_ref().unwrap();
                error.details.as_ref().unwrap()["reason"].clone()
            });
            assert_eq!(why, named.map(|_| "studio_busy".into()), "{case}");
            assert_eq!(log.count("tools/call execute_luau"), 0, "{case}");
            a.shutdown().await;
        }
    }
}

/// The list still had its mode, but the probe's own Luau got no answer: it froze in between. Only
/// that counts. A probe that ran out of time before it asked knows nothing new.
#[tokio::test]
async fn a_studio_that_freezes_just_after_it_was_listed_is_not_called_ready() {
    let busy = (Readiness::Unavailable, Some(UnavailableReason::Busy));
    let ready = (Readiness::Ready, None);
    for (time, asked, state, expected) in [
        (Duration::from_secs(3), 1, InstanceState::NotAnswering, busy),
        (Duration::ZERO, 0, InstanceState::Ready, ready),
    ] {
        let log = LogDir::new();
        let a = adapter("normal,two_studios,never_answer=1:execute_luau", &log);
        let mut report = a.probe_without_luau(Some(STUDIO)).await;
        assert_eq!(op(&report, "studio.run_tests"), ready);
        let until = Instant::now() + time;
        let details = deadline::within(until, a.studio_details(STUDIO)).await;
        assert_eq!(details.error.as_ref().unwrap().code, ErrorCode::Timeout);
        report.add_studio(STUDIO, details);
        assert_eq!(log.count("tools/call execute_luau"), asked);
        for name in ["studio.read", "studio.set_properties", "studio.run_tests"] {
            assert_eq!(op(&report, name), expected, "{name}, {time:?}");
        }
        assert_eq!(op(&report, "studio.probe"), ready);
        let listed = report.instances.value.unwrap();
        assert_eq!(listed[0].state, state, "{time:?}");
        assert_eq!(listed[1].state, InstanceState::Ready, "nobody asked it");
        a.shutdown().await;
    }
}

/// A tool that changed stays the reason: waiting for that Studio doesn't bring it back.
#[tokio::test]
async fn an_operation_that_is_off_for_its_tools_stays_so_when_its_studio_freezes() {
    let log = LogDir::new();
    let a = adapter("tools_changed,never_answer=1:execute_luau", &log);
    let mut report = a.probe_without_luau(Some(STUDIO)).await;
    let until = Instant::now() + Duration::from_secs(3);
    let details = deadline::within(until, a.studio_details(STUDIO)).await;
    report.add_studio(STUDIO, details);
    for (name, reason) in [
        ("studio.read", UnavailableReason::Contract),
        ("studio.set_properties", UnavailableReason::Contract),
        ("studio.run_tests", UnavailableReason::Busy),
    ] {
        let off = (Readiness::Unavailable, Some(reason));
        assert_eq!(op(&report, name), off, "{name}");
    }
    a.shutdown().await;
}

/// Until its place is open, nobody can say that it is no fixture copy either.
#[tokio::test]
async fn a_named_studio_whose_place_is_still_opening_is_busy() {
    let log = LogDir::new();
    let a = adapter("normal,playtest=loading", &log);
    let report = a.probe(Some(STUDIO)).await;
    let state = report.instances.value.as_ref().unwrap()[0].state;
    assert_eq!(state, InstanceState::Starting);
    for name in ["studio.read", "studio.set_properties", "studio.run_tests"] {
        let busy = (Readiness::Unavailable, Some(UnavailableReason::Busy));
        assert_eq!(op(&report, name), busy, "{name}");
    }
    a.shutdown().await;
}

/// Beside one that answers, a Studio that doesn't takes nothing away. Only where no copy is known
/// to be open does it matter that it may have one.
#[tokio::test]
async fn one_studio_that_answers_is_enough_unless_only_the_other_may_have_a_copy() {
    let ready = (Readiness::Ready, None);
    let busy = (Readiness::Unavailable, Some(UnavailableReason::Busy));
    let no_copy = (Readiness::Unavailable, Some(UnavailableReason::NotAFixture));
    for (scenario, tests) in [
        ("normal,two_studios,playtest=other_silent", ready),
        ("not_fixture,two_studios,playtest=other_silent", busy),
        // Nothing is open there yet, so no fixture copy is.
        ("not_fixture,two_studios,playtest=other_loading", no_copy),
    ] {
        let log = LogDir::new();
        let a = adapter(scenario, &log);
        let report = a.probe(None).await;
        assert_eq!(op(&report, "studio.read"), ready, "{scenario}");
        assert_eq!(op(&report, "studio.run_tests"), tests, "{scenario}");
        let states = report.instances.value.unwrap();
        assert_eq!(states[0].state, InstanceState::Ready);
        let loading = scenario.contains("other_loading");
        let other = match loading {
            true => InstanceState::Starting,
            false => InstanceState::NotAnswering,
        };
        assert_eq!(states[1].state, other);
        a.shutdown().await;
    }
}

/// With no Studio named, the best that holds for any of them counts: a copy in Edit mode, then one in
/// a playtest, then one that may be a copy, and only then a Studio that may have one open.
#[tokio::test]
async fn with_several_studios_open_the_best_of_them_counts_for_test_runs() {
    let not = |why| (Readiness::Unavailable, Some(why));
    for (playtest, expected) in [
        ("playtest=other_unsaid", (Readiness::Ready, None)),
        (
            "playtest=already,playtest=other_unsaid",
            not(UnavailableReason::Playing),
        ),
        (
            "playtest=already,playtest=other_in_edit",
            (Readiness::Ready, None),
        ),
        (
            "playtest=unsaid,playtest=other_silent",
            not(UnavailableReason::NotKnown),
        ),
    ] {
        let log = LogDir::new();
        let a = adapter(&format!("normal,two_studios,{playtest}"), &log);
        let report = a.probe(None).await;
        assert_eq!(report.instances.value.as_ref().unwrap().len(), 2);
        assert_eq!(op(&report, "studio.run_tests"), expected, "{playtest}");
        a.shutdown().await;
    }
}

/// Studio leaving out whether a place is stored on Roblox is no answer. Tests are refused there
/// (decision 0013 rule 3), and the probe says that it isn't known, unless something else settles it.
#[tokio::test]
async fn a_place_that_may_be_a_copy_is_not_called_none() {
    let not = |why| (Readiness::Unavailable, Some(why));
    for (scenario, unnamed, named) in [
        (
            "normal,playtest=unsaid",
            UnavailableReason::NotKnown,
            UnavailableReason::NotKnown,
        ),
        (
            "normal,playtest=unsaid,marker=my-game/1",
            UnavailableReason::NotKnown,
            UnavailableReason::NotAFixture,
        ),
        (
            "not_fixture,playtest=unsaid",
            UnavailableReason::NotAFixture,
            UnavailableReason::NotAFixture,
        ),
    ] {
        let log = LogDir::new();
        let a = adapter(scenario, &log);
        let report = a.probe(None).await;
        assert_eq!(op(&report, "studio.run_tests"), not(unnamed), "{scenario}");
        assert_eq!(op(&report, "studio.read"), (Readiness::Ready, None));
        let report = a.probe(Some(STUDIO)).await;
        assert_eq!(op(&report, "studio.run_tests"), not(named), "{scenario}");
        let request = RunTestsRequest {
            studio_id: STUDIO.into(),
        };
        let refused = a.refuse_tests_early(&request).await.unwrap_err();
        assert_eq!(refused.code, ErrorCode::PermissionDenied, "{scenario}");
        a.shutdown().await;
    }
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
    assert_eq!(a.server_starts(), 0);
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
