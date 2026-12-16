//! `betterstudio sync status` (roadmap 1.4, stage 4.3; decision 0008 rule 10), and the stage's
//! end-to-end walk through spec §13.2's onboarding order.

mod support;

use betterstudio_protocol::{ChangeState, Status};
use serde_json::json;
use support::*;

#[test]
fn sync_status_with_no_daemon_exits_3_and_starts_nothing() {
    let env = Env::new();
    let project = connected_project();
    let run = env.cli(&[
        "sync",
        "status",
        "--json",
        "--project",
        &arg(project.path()),
    ]);
    assert_eq!(run.code, 3, "{run:?}");
    assert_eq!(run.json()["error"]["code"], "not_connected");
    let run = env.cli(&["sync", "status", "--project", &arg(project.path())]);
    assert_eq!(run.code, 3, "{run:?}");
    assert!(!env.answers());
    assert!(!env.log_file().exists());
}

#[test]
fn sync_status_on_a_fresh_daemon_lists_nothing_and_scripts_not_available() {
    let env = Env::new();
    let daemon = Foreground::start(&env);
    let project = connected_project();
    let run = env.cli(&[
        "sync",
        "status",
        "--json",
        "--project",
        &arg(project.path()),
    ]);
    assert_eq!(run.code, 0, "{run:?}");
    let result = run.envelope();
    assert_eq!(result.status, Status::Succeeded);
    let output = result.output.unwrap();
    assert_eq!(
        output["studio_id"], STUDIO,
        "the remembered Studio was passed"
    );
    assert_eq!(output["instances"], json!([]));
    assert_eq!(output["scripts"]["state"], "not_available");
    let run = env.cli(&["sync", "status", "--project", &arg(project.path())]);
    assert_eq!(run.code, 0, "{run:?}");
    assert!(
        run.stdout
            .contains("Script sync: not available yet (roadmap 1.6)"),
        "{run:?}"
    );
    assert!(run.stdout.contains("none yet"), "{run:?}");
    assert!(
        !run.stdout.contains("synced") && !run.stdout.contains("verified"),
        "{run:?}"
    );
    assert!(
        env.fake.lines().is_empty(),
        "sync status never starts Studio's server"
    );
    daemon.stop();
}

#[test]
fn sync_status_after_a_read_and_a_write_lists_the_writes_revision() {
    let env = Env::new();
    let daemon = Foreground::start(&env);
    let project = connected_project();
    let p = arg(project.path());
    let read = env.cli(&[
        "op",
        "run",
        "studio.read",
        "--json",
        "--input",
        &json!({ "path": ROUND_TRIP }).to_string(),
        "--project",
        &p,
    ]);
    assert_eq!(read.code, 0, "{read:?}");
    let input = json!({ "path": ROUND_TRIP, "properties": { "Transparency": 0.5 } }).to_string();
    let write = env.cli(&[
        "op",
        "run",
        "studio.set_properties",
        "--write",
        "--json",
        "--input",
        &input,
        "--project",
        &p,
    ]);
    assert_eq!(write.code, 0, "{write:?}");
    let after = write.envelope().revision_after.expect("a new revision");

    let calls = env.fake.lines();
    let run = env.cli(&["sync", "status", "--json", "--project", &p]);
    assert_eq!(run.code, 0, "{run:?}");
    let output = run.envelope().output.unwrap();
    let instances = output["instances"].as_array().unwrap();
    assert_eq!(instances.len(), 1, "{output:#}");
    assert_eq!(instances[0]["path"], ROUND_TRIP);
    assert_eq!(instances[0]["revision"], json!(after.as_str()));
    let run = env.cli(&["sync", "status", "--project", &p]);
    assert!(run.stdout.contains(ROUND_TRIP), "{run:?}");
    assert!(run.stdout.contains(after.as_str()), "{run:?}");
    assert!(
        !run.stdout.contains("synced") && !run.stdout.contains("verified"),
        "{run:?}"
    );
    assert_eq!(
        env.fake.lines(),
        calls,
        "sync status made no call to Studio"
    );
    daemon.stop();
}

#[test]
fn sync_status_without_a_chosen_studio_lists_every_studio() {
    let env = Env::new();
    let daemon = Foreground::start(&env);
    let project = project(betterstudio_protocol::AccessLevel::ReadWrite);
    let run = env.cli(&["sync", "status", "--project", &arg(project.path())]);
    assert_eq!(run.code, 0, "{run:?}");
    assert!(run.stdout.contains("none chosen"), "{run:?}");
    daemon.stop();
}

/// Spec §13.2's order on a fresh folder: doctor (daemon not running, not initialised) →
/// connect --init --studio → doctor (all ready) → a read and a write → sync status.
#[test]
fn onboarding_end_to_end() {
    let env = Env::new();
    let _guard = Started::new(&env);
    let folder = tempfile::tempdir().unwrap();
    let p = arg(folder.path());

    let run = env.cli(&["doctor", "--json", "--project", &p]);
    assert_eq!(run.code, 8, "{run:?}");
    let report = run.json();
    let state = |name: &str| {
        report["checks"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["name"] == name)
            .unwrap()["state"]
            .clone()
    };
    assert_eq!(state("daemon"), "not_ready");
    assert_eq!(state("project"), "failed");
    assert!(listing(folder.path()).is_empty());
    assert!(!env.answers());

    let run = env.cli(&[
        "connect",
        "--init",
        "--studio",
        STUDIO,
        "--json",
        "--project",
        &p,
    ]);
    assert_eq!(run.code, 0, "{run:?}");

    let run = env.cli(&["doctor", "--json", "--project", &p]);
    assert_eq!(run.code, 0, "{run:?}");

    let read = env.cli(&[
        "op",
        "run",
        "studio.read",
        "--json",
        "--input",
        &json!({ "path": ROUND_TRIP }).to_string(),
        "--project",
        &p,
    ]);
    assert_eq!(read.code, 0, "{read:?}");
    let revision = read.envelope().output.unwrap()["revision"]
        .as_str()
        .unwrap()
        .to_string();
    let input = json!({ "path": ROUND_TRIP, "properties": { "Transparency": 0.25 } }).to_string();
    let write = env.cli(&[
        "op",
        "run",
        "studio.set_properties",
        "--write",
        "--json",
        "--input",
        &input,
        "--expected-revision",
        &revision,
        "--project",
        &p,
    ]);
    assert_eq!(write.code, 0, "{write:?}");
    let written = write.envelope();
    assert_eq!(written.changes[0].state, ChangeState::Verified);
    let after = written.revision_after.unwrap();

    let run = env.cli(&["sync", "status", "--json", "--project", &p]);
    assert_eq!(run.code, 0, "{run:?}");
    let output = run.envelope().output.unwrap();
    assert_eq!(output["instances"][0]["path"], ROUND_TRIP);
    assert_eq!(output["instances"][0]["revision"], json!(after.as_str()));

    env.stop_and_check();
}
