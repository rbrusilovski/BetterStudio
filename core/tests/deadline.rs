//! Daemon-side deadlines (roadmap 1.7 plan, Phase 4.4; decision 0010 rule 16): the dispatcher
//! runs each operation under its deadline, and a hung or slow Studio ends in the daemon's own
//! answer by then. These run the dispatcher in this process, with the fake Studio server, short
//! deadlines (`Dispatcher::with_deadline`) and the adapter's default 30 s call cap, so each test
//! shows that the deadline, not the cap, bounds the answer. Each asserts the elapsed time against
//! the deadline the operation ran under and against its descriptor's `deadline_seconds`, and
//! that every fake it started has exited.
//!
//! Run them with `cargo test --workspace --locked deadline`.

mod support;

use std::sync::Arc;
use std::time::{Duration, Instant};

use betterstudio_adapter_studio::StudioAdapter;
use betterstudio_adapter_studio::connection::{ConnectionConfig, LaunchCommand, LaunchPlan};
use betterstudio_core::dispatch::{DEFAULT_IDEMPOTENCY_CAP, Dispatcher};
use betterstudio_core::ops::studio::StudioHost;
use betterstudio_core::project::Project;
use betterstudio_core::registry::Registry;
use betterstudio_core::session::{ClientInfo, Session, SessionTable};
use betterstudio_core::state::DaemonState;
use betterstudio_protocol::{AccessLevel, ChangeState, ErrorCode, OperationResult, Status};
use serde_json::{Value, json};
use support::{FakeLog, all_fakes_gone, project_dir};
use tempfile::TempDir;

const STUDIO: &str = "<studio-id-1>";
const ROUND_TRIP: &str = "Workspace.FixtureLab.RoundTrip";
const SCRIPT: &str = "scripts/ServerScriptService/FixtureDoorLogic.luau";

/// The time an answer may take past its deadline: building it once the last call ended.
const SLACK: Duration = Duration::from_secs(1);

struct Harness {
    runtime: tokio::runtime::Runtime,
    _project: TempDir,
    dispatcher: Dispatcher,
    session: Arc<Session>,
    log: FakeLog,
}

/// A dispatcher over the built-in operations whose Studio is the fake in `scenario`, with the
/// adapter's default caps (30 s per call) except a 1 s recovery budget and a 100 ms pause before
/// a second readback, and `deadlines` replacing the descriptors'.
fn harness(scenario: &str, deadlines: &[(&str, Duration)]) -> Harness {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap();
    let log = FakeLog::new();
    let fake = env!("CARGO_BIN_EXE_betterstudio-core-fake-studio-mcp");
    let mut config = ConnectionConfig::new(LaunchPlan::Command(
        LaunchCommand::program(fake).with_args([
            "--scenario".to_string(),
            scenario.to_string(),
            "--log".to_string(),
            log.path().to_string_lossy().into_owned(),
        ]),
    ));
    config.recovery_budget = Duration::from_secs(1);
    config.second_readback_after = Duration::from_millis(100);
    let host = {
        let _inside = runtime.enter();
        StudioHost::new(StudioAdapter::new(config))
    };
    let project = project_dir(AccessLevel::ReadWrite);
    std::fs::write(
        project.path().join(".betterstudio/sync.json"),
        json!({
            "format_version": 1,
            "tool": "script_sync",
            "folders": [{ "dir": "scripts/ServerScriptService", "studio_path": "ServerScriptService" }]
        })
        .to_string(),
    )
    .unwrap();
    let file = project.path().join(SCRIPT);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, "return {}\n").unwrap();
    let sessions = Arc::new(SessionTable::new());
    let opened = Arc::new(Project::open(project.path()).unwrap());
    let session = sessions
        .open(
            opened,
            AccessLevel::ReadWrite,
            vec![],
            ClientInfo {
                name: "deadline-test".into(),
                version: "0.0.0".into(),
            },
        )
        .unwrap();
    let state = DaemonState::with_studio(sessions, host);
    let mut dispatcher =
        Dispatcher::with_state(Registry::builtin(), state, DEFAULT_IDEMPOTENCY_CAP);
    for (name, deadline) in deadlines {
        dispatcher = dispatcher.with_deadline(name, *deadline);
    }
    Harness {
        runtime,
        _project: project,
        dispatcher,
        session,
        log,
    }
}

impl Harness {
    /// Runs `name` with `input` and returns its result (checked by `validate()`) and how long it
    /// took.
    fn run(&self, name: &str, input: Value) -> (OperationResult, Duration) {
        self.run_with(name, json!({ "input": input }))
    }

    /// [`Harness::run`], with `extra` envelope fields (`input` among them).
    fn run_with(&self, name: &str, extra: Value) -> (OperationResult, Duration) {
        let mut request = json!({
            "envelope_version": 1,
            "project": self.session.project_id(),
            "session": self.session.id(),
            "operation": { "name": name, "version": self.version(name) },
        });
        if let (Value::Object(fields), Value::Object(extra)) = (&mut request, extra) {
            fields.extend(extra);
        }
        let started = Instant::now();
        let result = self
            .dispatcher
            .handle(&self.session, request.to_string().as_bytes());
        let took = started.elapsed();
        if let Err(violations) = result.validate() {
            panic!("invalid result {violations:?}: {result:#?}");
        }
        (result, took)
    }

    fn version(&self, name: &str) -> u32 {
        self.dispatcher
            .registry()
            .list()
            .iter()
            .filter(|d| d.name.as_str() == name)
            .map(|d| d.version.get())
            .max()
            .unwrap()
    }

    /// The descriptor's `deadline_seconds`.
    fn declared(&self, name: &str) -> Duration {
        let d = self
            .dispatcher
            .registry()
            .list()
            .into_iter()
            .find(|d| d.name.as_str() == name)
            .unwrap();
        Duration::from_secs(u64::from(d.deadline_seconds.expect("a deadline")))
    }

    /// Checks that `took` is inside `deadline` and the descriptor's.
    fn in_time(&self, name: &str, took: Duration, deadline: Duration) {
        assert!(
            took <= deadline + SLACK,
            "{name} took {took:?}, past its {deadline:?} deadline"
        );
        assert!(took <= self.declared(name) + SLACK, "{name} took {took:?}");
    }

    fn finish(self) {
        let adapter = self.dispatcher.state().studio().adapter();
        self.runtime.block_on(adapter.shutdown());
        self.runtime.block_on(all_fakes_gone(&self.log));
    }
}

fn read_input() -> Value {
    json!({ "studio_id": STUDIO, "path": ROUND_TRIP })
}

#[test]
fn deadline_studio_read_against_a_hung_studio_is_the_daemons_answer() {
    let deadline = Duration::from_secs(2);
    let h = harness("hang", &[("studio.read", deadline)]);
    let (result, took) = h.run("studio.read", read_input());
    assert_eq!(result.status, Status::Failed, "{result:#?}");
    assert_eq!(result.errors[0].code, ErrorCode::Timeout);
    assert!(result.errors[0].retriable);
    h.in_time("studio.read", took, deadline);
    assert!(
        took >= Duration::from_millis(1500),
        "the call ran to the deadline: {took:?}"
    );
    h.finish();
}

#[test]
fn deadline_studio_read_with_slow_replies_is_the_daemons_answer() {
    // Each call waits 800 ms, so the read's two calls need 1.6 s; under a 1.2 s deadline the
    // second call isn't sent (less than 1 s left), and the read says so instead of running on.
    let h = harness(
        "normal,slow_reply_ms=800",
        &[("studio.read", Duration::from_millis(1200))],
    );
    let (result, took) = h.run("studio.read", read_input());
    assert_eq!(result.errors[0].code, ErrorCode::Timeout, "{result:#?}");
    h.in_time("studio.read", took, Duration::from_millis(1200));
    h.finish();
}

#[test]
fn deadline_set_properties_against_a_hung_template_is_the_daemons_answer() {
    // The template hangs: it gets the time until the deadline less the recovery budget, then
    // the recovery reads back within the budget, and the answer comes by the deadline.
    let deadline = Duration::from_secs(3);
    let h = harness("write_hang", &[("studio.set_properties", deadline)]);
    let (read, _) = h.run("studio.read", read_input());
    assert_eq!(read.status, Status::Succeeded, "{read:#?}");
    let (result, took) = h.run(
        "studio.set_properties",
        json!({ "studio_id": STUDIO, "path": ROUND_TRIP, "properties": { "Transparency": 0.5 } }),
    );
    assert_eq!(result.status, Status::Failed, "{result:#?}");
    assert_eq!(result.changes[0].state, ChangeState::Unknown);
    let error = &result.errors[0];
    assert_eq!(error.code, ErrorCode::Timeout);
    assert!(!error.retriable);
    let recovery = &error.details.as_ref().unwrap()["recovery"];
    assert!(recovery["state"].is_string(), "{recovery}");
    h.in_time("studio.set_properties", took, deadline);
    assert!(
        took >= Duration::from_millis(1500),
        "the template ran to the deadline less the budget: {took:?}"
    );
    assert_eq!(h.log.count("luau set_properties"), 1, "never sent twice");
    h.finish();
}

#[test]
fn deadline_set_properties_with_no_time_left_to_send_sends_nothing() {
    // Each call waits 700 ms. Under a 2 s deadline with a 1 s recovery budget, the calls before
    // the template have until 1 s: the check before sending takes 700 ms, so the template, with
    // less than 1 s left, isn't sent: failed, timeout, retriable, the change planned.
    let deadline = Duration::from_secs(2);
    let h = harness(
        "normal,slow_reply_ms=700",
        &[("studio.set_properties", deadline)],
    );
    let (read, _) = h.run("studio.read", read_input());
    assert_eq!(read.status, Status::Succeeded, "{read:#?}");
    let (result, took) = h.run(
        "studio.set_properties",
        json!({ "studio_id": STUDIO, "path": ROUND_TRIP, "properties": { "Transparency": 0.5 } }),
    );
    assert_eq!(result.status, Status::Failed, "{result:#?}");
    assert_eq!(result.changes[0].state, ChangeState::Planned);
    let error = &result.errors[0];
    assert_eq!(error.code, ErrorCode::Timeout);
    assert!(error.retriable);
    assert_eq!(error.details.as_ref().unwrap()["reason"], "deadline");
    assert_eq!(h.log.count("luau set_properties"), 0, "nothing sent");
    h.in_time("studio.set_properties", took, deadline);
    h.finish();
}

#[test]
fn deadline_sync_write_script_against_a_hung_studio_is_the_daemons_answer() {
    // Studio hangs for the check before the write and for every poll: the file is written, and
    // the answer, partially_applied with timeout, comes by the deadline.
    let deadline = Duration::from_secs(3);
    let h = harness("hang", &[("sync.write_script", deadline)]);
    let expected = betterstudio_adapter_filesystem::file_revision(b"return {}\n");
    let (result, took) = h.run_with(
        "sync.write_script",
        json!({
            "expected_revision": expected.as_str(),
            "input": {
                "studio_id": STUDIO,
                "path": SCRIPT,
                "content": "return { changed = true }\n",
                "wait_seconds": 30
            }
        }),
    );
    h.in_time("sync.write_script", took, deadline);
    assert_eq!(result.status, Status::PartiallyApplied, "{result:#?}");
    assert_eq!(result.changes[0].state, ChangeState::Written);
    assert_eq!(result.errors[0].code, ErrorCode::Timeout);
    h.finish();
}

#[test]
fn deadline_every_builtin_operation_declares_one() {
    // Decision 0010 rule 16 asks it of every changing operation; 1.7 gives every operation one,
    // so a front door never has to guess.
    for d in Registry::builtin().list() {
        assert!(
            d.deadline_seconds.is_some_and(|s| s > 0),
            "{} has no deadline",
            d.name.as_str()
        );
    }
    let declared = |name: &str| {
        Registry::builtin()
            .list()
            .into_iter()
            .find(|d| d.name.as_str() == name)
            .and_then(|d| d.deadline_seconds)
    };
    assert_eq!(declared("studio.set_properties"), Some(60));
    assert_eq!(declared("sync.write_script"), Some(55));
    assert_eq!(declared("daemon.shutdown"), Some(15));
}
