//! `betterstudio op list|describe|run` against a test daemon on the fake Studio MCP server
//! (roadmap 1.4, stage 3.3; decision 0008 rules 3–6). Each exit code is asserted by number.
//! Every daemon is stopped by the test and by a drop guard, and the test checks the address no
//! longer answers.

mod support;

use betterstudio_protocol::channel::{ClientName, Hello};
use betterstudio_protocol::{AccessLevel, ChangeState, ErrorCode, OperationResult, Status};
use betterstudio_sdk::client::Client;
use serde_json::{Value, json};
use support::*;

fn read_input() -> String {
    json!({ "path": ROUND_TRIP }).to_string()
}

fn transparency(t: f64) -> String {
    json!({ "path": ROUND_TRIP, "properties": { "Transparency": t } }).to_string()
}

fn first_error(result: &OperationResult) -> ErrorCode {
    assert_eq!(result.status, Status::Failed, "{result:#?}");
    result.errors[0].code
}

/// The same request through the sdk's own client, in a session of its own, for comparing with
/// what the CLI printed.
fn sdk_call(env: &Env, folder: &std::path::Path, name: &str, version: u32, input: Value) -> Value {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let address = match () {
            #[cfg(unix)]
            () => betterstudio_protocol::channel::Address::Socket(env.address.clone()),
            #[cfg(windows)]
            () => betterstudio_protocol::channel::Address::Pipe(
                env.address.to_str().unwrap().to_string(),
            ),
        };
        let client = ClientName {
            name: "cli-test".into(),
            version: "0.0.0".into(),
        };
        let hello = Hello::new(client, folder.to_str().unwrap(), AccessLevel::ReadOnly);
        let mut c = Client::connect(&address, &hello, TIMEOUT).await.unwrap();
        let request = c.request(name, version, input);
        let raw = c.call_raw(&request).await.unwrap();
        serde_json::from_str(&raw.text).unwrap()
    })
}

#[test]
fn op_run_project_info_json_prints_one_envelope_and_exits_0() {
    let env = Env::new();
    let daemon = Foreground::start(&env);
    let project = connected_project();
    let run = env.cli(&[
        "op",
        "run",
        "project.info",
        "--json",
        "--project",
        &arg(project.path()),
    ]);
    assert_eq!(run.code, 0, "{run:?}");
    let result = run.envelope();
    assert_eq!(result.status, Status::Succeeded);
    assert_eq!(result.output.as_ref().unwrap()["access"], "read_only");
    // The printed JSON is the envelope as sent: re-serialising the parsed result changes nothing.
    assert_eq!(run.json(), serde_json::to_value(&result).unwrap());
    // Without --project, the current folder is the project.
    let run = env.cli_in(
        Some(project.path()),
        &["op", "run", "project.info", "--json"],
    );
    assert_eq!(run.code, 0, "{run:?}");
    daemon.stop();
}

/// Decision 0010 rule 8 (Rik's call, 2026-12-17): without `--version`, `op run` speaks the newest
/// version the daemon lists, as `op describe` does, so a plain `op run sync.write_script` reaches
/// v2 now that v1 is removed; `--version` still picks one, and one the daemon doesn't list is
/// the daemon's `unsupported_version`.
#[test]
fn op_run_without_version_runs_the_newest_version_the_daemon_lists() {
    let env = Env::new();
    let daemon = Foreground::start(&env);
    let project = connected_project();
    let p = arg(project.path());
    let newest = env.cli(&["op", "describe", "sync.write_script", "--json"]);
    assert_eq!(newest.code, 0, "{newest:?}");
    let newest = newest.json()["version"].as_u64().unwrap();
    assert!(newest >= 2, "sync.write_script v{newest}");
    // A dry run with input the daemon refuses: nothing is written either way, and the envelope
    // names the version the request spoke.
    let input = json!({ "path": "nowhere.txt", "content": "" }).to_string();
    let plain = env.cli(&[
        "op",
        "run",
        "sync.write_script",
        "--write",
        "--dry-run",
        "--json",
        "--input",
        &input,
        "--project",
        &p,
    ]);
    let result = plain.envelope();
    assert_eq!(
        u64::from(result.operation.version.get()),
        newest,
        "{plain:?}"
    );
    assert_ne!(
        first_error(&result),
        ErrorCode::UnknownOperation,
        "{plain:?}"
    );
    let old = env.cli(&[
        "op",
        "run",
        "sync.write_script",
        "--version",
        "1",
        "--write",
        "--dry-run",
        "--json",
        "--input",
        &input,
        "--project",
        &p,
    ]);
    assert_eq!(old.code, 2, "{old:?}");
    assert_eq!(first_error(&old.envelope()), ErrorCode::UnsupportedVersion);
    // A daemon operation too: daemon.status has one version.
    let status = env.cli(&["op", "run", "daemon.status", "--json"]);
    assert_eq!(status.code, 0, "{status:?}");
    assert_eq!(status.envelope().operation.version.get(), 1);
    daemon.stop();
}

#[test]
fn op_run_json_equals_the_envelope_the_daemon_sends() {
    let env = Env::new();
    let daemon = Foreground::start(&env);
    let project = connected_project();
    let input = json!({ "path": ROUND_TRIP, "studio_id": STUDIO });
    let run = env.cli(&[
        "op",
        "run",
        "studio.read",
        "--json",
        "--input",
        &input.to_string(),
        "--project",
        &arg(project.path()),
    ]);
    assert_eq!(run.code, 0, "{run:?}");
    // A second read of the unchanged instance gets the same revision, so the two envelopes are
    // equal field for field.
    let direct = sdk_call(&env, project.path(), "studio.read", 2, input);
    assert_eq!(run.json(), direct);
    daemon.stop();
}

#[test]
fn op_changing_operation_without_write_exits_5_permission_denied() {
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
        &read_input(),
        "--project",
        &p,
    ]);
    assert_eq!(read.code, 0, "{read:?}");
    let run = env.cli(&[
        "op",
        "run",
        "studio.set_properties",
        "--json",
        "--input",
        &transparency(0.5),
        "--project",
        &p,
    ]);
    assert_eq!(run.code, 5, "{run:?}");
    assert_eq!(first_error(&run.envelope()), ErrorCode::PermissionDenied);
    assert_eq!(
        env.fake.count("luau set_properties"),
        0,
        "nothing reached Studio"
    );
    // Without --json too.
    let run = env.cli(&[
        "op",
        "run",
        "studio.set_properties",
        "--input",
        &transparency(0.5),
        "--project",
        &p,
    ]);
    assert_eq!(run.code, 5, "{run:?}");
    assert!(run.stdout.contains("session: read_only"), "{run:?}");
    assert!(run.stdout.contains("permission_denied"), "{run:?}");
    daemon.stop();
}

#[test]
fn op_write_after_read_exits_0_verified_with_the_remembered_studio() {
    let env = Env::new();
    let daemon = Foreground::start(&env);
    let project = connected_project();
    let p = arg(project.path());
    // studio_id is left out of both inputs: it comes from .betterstudio/studio.json.
    let read = env.cli(&[
        "op",
        "run",
        "studio.read",
        "--json",
        "--input",
        &read_input(),
        "--project",
        &p,
    ]);
    assert_eq!(read.code, 0, "{read:?}");
    let revision = read.envelope().output.unwrap()["revision"]
        .as_str()
        .unwrap()
        .to_string();
    let run = env.cli(&[
        "op",
        "run",
        "studio.set_properties",
        "--write",
        "--json",
        "--input",
        &transparency(0.5),
        "--expected-revision",
        &revision,
        "--project",
        &p,
    ]);
    assert_eq!(run.code, 0, "{run:?}");
    let result = run.envelope();
    assert_eq!(result.status, Status::Succeeded);
    let states: Vec<ChangeState> = result.changes.iter().map(|c| c.state).collect();
    assert_eq!(states, [ChangeState::Verified]);
    assert_eq!(env.fake.count("luau set_properties"), 1);
    daemon.stop();
}

#[test]
fn op_stale_expected_revision_exits_6() {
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
        &read_input(),
        "--project",
        &p,
    ]);
    let revision = read.envelope().output.unwrap()["revision"]
        .as_str()
        .unwrap()
        .to_string();
    let stale = format!("{revision}0");
    let run = env.cli(&[
        "op",
        "run",
        "studio.set_properties",
        "--write",
        "--json",
        "--input",
        &transparency(0.5),
        "--expected-revision",
        &stale,
        "--project",
        &p,
    ]);
    assert_eq!(run.code, 6, "{run:?}");
    assert_eq!(first_error(&run.envelope()), ErrorCode::StaleRevision);
    assert_eq!(env.fake.count("luau set_properties"), 0, "nothing sent");
    daemon.stop();
}

#[test]
fn op_malformed_input_exits_2_with_one_json_error() {
    let env = Env::new();
    let daemon = Foreground::start(&env);
    let project = connected_project();
    let p = arg(project.path());
    for input in ["{not json", "[1, 2]", "@does-not-exist.json"] {
        let run = env.cli(&[
            "op",
            "run",
            "studio.read",
            "--json",
            "--input",
            input,
            "--project",
            &p,
        ]);
        assert_eq!(run.code, 2, "{input}: {run:?}");
        assert_eq!(run.json()["error"]["code"], "invalid_request", "{run:?}");
    }
    // A usage error with --json is one JSON error too.
    let run = env.cli(&["op", "run", "--json", "--no-such-flag", "x"]);
    assert_eq!(run.code, 2, "{run:?}");
    assert_eq!(run.json()["error"]["code"], "invalid_request");
    // An input the daemon refuses (unknown field) is exit 2 from its invalid_request.
    let run = env.cli(&[
        "op",
        "run",
        "studio.read",
        "--json",
        "--input",
        r#"{"path":"Workspace","colour":1}"#,
        "--project",
        &p,
    ]);
    assert_eq!(run.code, 2, "{run:?}");
    assert_eq!(first_error(&run.envelope()), ErrorCode::InvalidRequest);
    // So is an unknown operation.
    let run = env.cli(&["op", "run", "studio.nothing", "--json", "--project", &p]);
    assert_eq!(run.code, 2, "{run:?}");
    assert_eq!(first_error(&run.envelope()), ErrorCode::UnknownOperation);
    daemon.stop();
}

#[test]
fn op_input_from_a_file_works() {
    let env = Env::new();
    let daemon = Foreground::start(&env);
    let project = connected_project();
    let file = project.path().join("input.json");
    // The second as Windows PowerShell 5.1 writes UTF-8: with a byte-order mark.
    for text in [read_input(), format!("\u{feff}{}", read_input())] {
        std::fs::write(&file, text).unwrap();
        let run = env.cli(&[
            "op",
            "run",
            "studio.read",
            "--json",
            "--input",
            &format!("@{}", arg(&file)),
            "--project",
            &arg(project.path()),
        ]);
        assert_eq!(run.code, 0, "{run:?}");
    }
    daemon.stop();
}

#[test]
fn op_a_folder_that_is_not_a_project_exits_2() {
    let env = Env::new();
    let daemon = Foreground::start(&env);
    let folder = tempfile::tempdir().unwrap();
    let run = env.cli(&[
        "op",
        "run",
        "project.info",
        "--json",
        "--project",
        &arg(folder.path()),
    ]);
    assert_eq!(run.code, 2, "{run:?}");
    let message = run.json()["error"]["message"].as_str().unwrap().to_string();
    assert!(message.contains("betterstudio doctor"), "{message}");
    assert!(listing(folder.path()).is_empty(), "nothing written");
    daemon.stop();
}

#[test]
fn op_run_with_no_daemon_exits_3_and_starts_nothing() {
    let env = Env::new();
    let project = connected_project();
    let p = arg(project.path());
    for args in [
        vec!["op", "run", "project.info", "--json", "--project", &p],
        vec![
            "op",
            "run",
            "studio.set_properties",
            "--write",
            "--json",
            "--input",
            "{}",
            "--project",
            &p,
        ],
        vec!["op", "run", "daemon.status", "--json"],
        vec!["op", "list", "--json"],
        vec!["op", "describe", "studio.read", "--json"],
    ] {
        let run = env.cli(&args);
        assert_eq!(run.code, 3, "{args:?}: {run:?}");
        assert_eq!(run.json()["error"]["code"], "not_connected", "{run:?}");
    }
    let run = env.cli(&["op", "run", "project.info", "--project", &p]);
    assert_eq!(run.code, 3, "{run:?}");
    assert!(run.stderr.contains("isn't running"), "{run:?}");
    assert!(!env.answers(), "nothing was started");
    assert!(!env.log_file().exists(), "no daemon was spawned");
    assert!(env.fake.lines().is_empty(), "no Studio server ran");
}

#[test]
fn op_studio_not_connected_exits_7_and_says_to_choose_again() {
    let env = Env::with_scenario("no_studios");
    let daemon = Foreground::start(&env);
    let project = connected_project();
    let p = arg(project.path());
    let run = env.cli(&[
        "op",
        "run",
        "studio.read",
        "--json",
        "--input",
        &read_input(),
        "--project",
        &p,
    ]);
    assert_eq!(run.code, 7, "{run:?}");
    assert_eq!(first_error(&run.envelope()), ErrorCode::NotConnected);
    assert!(run.stderr.contains("betterstudio connect"), "{run:?}");
    daemon.stop();
}

/// The Studio is there, but the call to it broke off: choosing again wouldn't help.
#[test]
fn op_a_broken_call_doesnt_say_to_choose_a_studio_again() {
    let env = Env::with_scenario("normal,die_on_call=1");
    let daemon = Foreground::start(&env);
    let project = connected_project();
    let p = arg(project.path());
    let input = read_input();
    let run = env.cli(&[
        "op",
        "run",
        "studio.read",
        "--input",
        &input,
        "--project",
        &p,
    ]);
    assert_eq!(run.code, 7, "{run:?}");
    assert!(run.stdout.contains("not_connected"), "{run:?}");
    assert!(!run.stderr.contains("betterstudio connect"), "{run:?}");
    daemon.stop();
}

#[test]
fn op_a_partial_write_exits_4() {
    let env = Env::with_scenario("write_partial");
    let daemon = Foreground::start(&env);
    let project = connected_project();
    let p = arg(project.path());
    let read = env.cli(&[
        "op",
        "run",
        "studio.read",
        "--json",
        "--input",
        &read_input(),
        "--project",
        &p,
    ]);
    assert_eq!(read.code, 0, "{read:?}");
    let input = json!({
        "path": ROUND_TRIP,
        "properties": { "Anchored": false, "Reflectance": 0.25, "Transparency": 0.5 }
    })
    .to_string();
    let run = env.cli(&[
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
    assert_eq!(run.code, 4, "{run:?}");
    assert_eq!(run.envelope().status, Status::PartiallyApplied);
    let run = env.cli(&[
        "op",
        "run",
        "studio.set_properties",
        "--write",
        "--input",
        &input,
        "--project",
        &p,
    ]);
    assert!(
        run.stdout.contains("read the current state back"),
        "{run:?}"
    );
    daemon.stop();
}

#[test]
fn op_missing_studio_choice_is_left_to_the_daemon_with_a_hint() {
    let env = Env::new();
    let daemon = Foreground::start(&env);
    let project = project(AccessLevel::ReadWrite);
    let run = env.cli(&[
        "op",
        "run",
        "studio.read",
        "--json",
        "--input",
        &read_input(),
        "--project",
        &arg(project.path()),
    ]);
    assert_eq!(run.code, 2, "{run:?}");
    assert_eq!(first_error(&run.envelope()), ErrorCode::InvalidRequest);
    assert!(run.stderr.contains("no Studio is chosen"), "{run:?}");
    // The probe's studio_id is optional and never filled, so it adds no undo waypoint.
    let project = connected_project();
    let run = env.cli(&[
        "op",
        "run",
        "studio.probe",
        "--json",
        "--project",
        &arg(project.path()),
    ]);
    assert_eq!(run.code, 0, "{run:?}");
    assert!(
        run.envelope().output.unwrap().get("studio").is_none(),
        "{run:?}"
    );
    assert_eq!(env.fake.count("tools/call execute_luau"), 0);
    daemon.stop();
}

#[test]
fn op_list_and_describe_need_no_project_and_separate_reads_from_changes() {
    let env = Env::new();
    let daemon = Foreground::start(&env);
    let elsewhere = tempfile::tempdir().unwrap();
    let run = env.cli_in(Some(elsewhere.path()), &["op", "list", "--json"]);
    assert_eq!(run.code, 0, "{run:?}");
    let names: Vec<String> = run.json()["operations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["name"].as_str().unwrap().to_string())
        .collect();
    assert!(
        names.contains(&"studio.set_properties".to_string()),
        "{names:?}"
    );
    let run = env.cli_in(Some(elsewhere.path()), &["op", "list"]);
    assert_eq!(run.code, 0, "{run:?}");
    let (reads, changes) = run.stdout.split_once("Changes something").unwrap();
    assert!(reads.contains("studio.read v2"), "{run:?}");
    assert!(changes.contains("studio.set_properties v2"), "{run:?}");
    assert!(changes.contains("daemon.shutdown v1"), "{run:?}");
    assert!(!reads.contains("set_properties"), "{run:?}");

    let run = env.cli(&["op", "describe", "studio.set_properties", "--json"]);
    assert_eq!(run.code, 0, "{run:?}");
    let d = run.json();
    assert_eq!(d["side_effects"], "changes_project");
    assert!(
        d["input_schema"]["properties"]["studio_id"].is_object(),
        "{d:#}"
    );
    let run = env.cli(&["op", "describe", "studio.nothing", "--json"]);
    assert_eq!(run.code, 2, "{run:?}");
    assert_eq!(run.json()["error"]["code"], "unknown_operation");
    daemon.stop();
}

#[test]
fn op_daemon_operations_run_without_a_project_and_changes_are_refused() {
    let env = Env::new();
    let daemon = Foreground::start(&env);
    let elsewhere = tempfile::tempdir().unwrap();
    let run = env.cli_in(
        Some(elsewhere.path()),
        &["op", "run", "daemon.status", "--json"],
    );
    assert_eq!(run.code, 0, "{run:?}");
    assert_eq!(run.envelope().status, Status::Succeeded);
    for args in [
        &["op", "run", "daemon.shutdown", "--json"][..],
        &[
            "op",
            "run",
            "daemon.shutdown",
            "--dry-run",
            "--write",
            "--json",
        ][..],
        // One the daemon doesn't list is refused too, never sent.
        &["op", "run", "daemon.nothing", "--write", "--json"][..],
    ] {
        let run = env.cli(args);
        assert_eq!(run.code, 5, "{args:?}: {run:?}");
        assert_eq!(run.json()["error"]["code"], "permission_denied", "{run:?}");
        assert!(
            run.json()["error"]["message"]
                .as_str()
                .unwrap()
                .contains("betterstudio daemon stop"),
            "{run:?}"
        );
        assert!(env.answers(), "{args:?} left it running");
    }
    daemon.stop();
}

/// `op run daemon.shutdown --write` would reach the daemon over a control connection, which
/// skips 0006 rule 5's "only session open" check, so `op run` refuses it and only
/// `daemon stop` stops the daemon.
#[test]
fn op_run_daemon_shutdown_with_write_is_refused_and_the_daemon_keeps_running() {
    let env = Env::new();
    let mut guard = Started::new(&env);
    let run = env.cli(&["daemon", "start", "--json"]);
    assert_eq!(run.code, 0, "{run:?}");
    let pid = run.json()["pid"]
        .as_u64()
        .expect("the started daemon's pid") as u32;
    guard.pids.push(pid);

    // Human output: the refusal on stderr, exit 5.
    let run = env.cli(&["op", "run", "daemon.shutdown", "--write"]);
    assert_eq!(run.code, 5, "{run:?}");
    assert!(run.stdout.is_empty(), "{run:?}");
    assert!(run.stderr.contains("daemon.shutdown"), "{run:?}");
    assert!(run.stderr.contains("betterstudio daemon stop"), "{run:?}");

    // --json: exactly one JSON value on stdout.
    let run = env.cli(&["op", "run", "daemon.shutdown", "--write", "--json"]);
    assert_eq!(run.code, 5, "{run:?}");
    let value: Value = serde_json::from_str(run.stdout.trim()).expect("one JSON value");
    assert_eq!(value["error"]["code"], "permission_denied", "{run:?}");
    assert_eq!(run.stdout.trim().lines().count(), 1, "{run:?}");

    // The same daemon still runs.
    let run = env.cli(&["daemon", "status", "--json"]);
    assert_eq!(run.code, 0, "{run:?}");
    assert_eq!(run.json()["outcome"], "running");
    assert!(process_exists(pid), "the daemon's process is gone");
    let run = env.cli(&["daemon", "start", "--json"]);
    assert_eq!(run.json()["outcome"], "already_running", "{run:?}");

    let run = env.cli(&["daemon", "stop", "--json"]);
    assert_eq!(run.code, 0, "{run:?}");
    assert!(!env.answers(), "daemon stop stopped it");
}

/// Waits until the fake Studio server has logged `line`, so the daemon is inside that call.
fn wait_logged(env: &Env, line: &str) {
    let deadline = std::time::Instant::now() + TIMEOUT;
    while !env.fake.lines().iter().any(|l| l.as_str() == line) {
        assert!(
            std::time::Instant::now() < deadline,
            "the fake never logged {line:?}: {:?}",
            env.fake.lines()
        );
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
}

/// Rik's call (2026-12-16): a change whose daemon connection breaks after it was sent may have
/// applied, so it exits 4 (the outcome needs a readback), not 3, and says to read back.
#[test]
fn op_a_change_whose_daemon_dies_mid_request_exits_4_and_says_to_read_back() {
    let env = Env::with_scenario("write_hang");
    let daemon = Foreground::start(&env);
    let project = connected_project();
    let p = arg(project.path());
    let read = env.cli(&[
        "op",
        "run",
        "studio.read",
        "--json",
        "--input",
        &read_input(),
        "--project",
        &p,
    ]);
    assert_eq!(read.code, 0, "{read:?}");
    let input = transparency(0.5);
    let run = std::thread::scope(|scope| {
        let cli = scope.spawn(|| {
            env.cli(&[
                "op",
                "run",
                "studio.set_properties",
                "--write",
                "--json",
                "--input",
                &input,
                "--project",
                &p,
            ])
        });
        // The write reached Studio and hangs there; the daemon dies before it answers.
        wait_logged(&env, "luau set_properties");
        daemon.kill();
        cli.join().unwrap()
    });
    assert_eq!(run.code, 4, "{run:?}");
    let error = &run.json()["error"];
    assert_eq!(error["code"], "not_connected", "{run:?}");
    let message = error["message"].as_str().unwrap();
    assert!(message.contains("outcome is unknown"), "{run:?}");
    assert!(message.contains("studio.read"), "{run:?}");
    assert!(!env.answers(), "the killed daemon still answers");
}

/// The read-only counterpart: a read whose daemon dies mid-request changed nothing, so it stays
/// exit 3.
#[test]
fn op_a_read_whose_daemon_dies_mid_request_exits_3() {
    let env = Env::with_scenario("hang");
    let daemon = Foreground::start(&env);
    let project = connected_project();
    let p = arg(project.path());
    let input = read_input();
    let run = std::thread::scope(|scope| {
        let cli = scope.spawn(|| {
            env.cli(&[
                "op",
                "run",
                "studio.read",
                "--write",
                "--json",
                "--input",
                &input,
                "--project",
                &p,
            ])
        });
        let deadline = std::time::Instant::now() + TIMEOUT;
        while !env
            .fake
            .lines()
            .iter()
            .any(|l| l.starts_with("tools/call "))
        {
            assert!(
                std::time::Instant::now() < deadline,
                "the read never reached the fake: {:?}",
                env.fake.lines()
            );
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        daemon.kill();
        cli.join().unwrap()
    });
    assert_eq!(run.code, 3, "{run:?}");
    assert_eq!(run.json()["error"]["code"], "not_connected", "{run:?}");
    assert!(!env.answers(), "the killed daemon still answers");
}

/// Roadmap 1.9 (decision 0013 rule 7): what a script sees when it runs the place's tests.
#[test]
fn op_run_tests_exits_9_unless_the_tests_passed() {
    let run = |scenario: &str, extra: &[&str]| {
        let env = Env::with_scenario(scenario);
        let daemon = Foreground::start(&env);
        let project = connected_project();
        let folder = arg(project.path());
        let mut args = vec!["op", "run", "studio.run_tests", "--project", &folder];
        args.extend(extra);
        // studio_id is left out: filled from studio.json, as for every operation that needs one.
        let run = env.cli(&args);
        daemon.stop();
        run
    };
    let pass = run("normal", &["--write", "--json"]);
    assert_eq!(pass.code, 0, "{pass:?}");
    assert_eq!(pass.json()["output"]["outcome"], "pass");
    let none = run("normal,playtest=none", &["--write", "--json"]);
    assert_eq!(none.code, 9, "{none:?}");
    assert_eq!(none.json()["output"]["outcome"], "not_run");
    let dry = run("normal", &["--write", "--dry-run", "--json"]);
    assert_eq!(dry.code, 0, "{dry:?}");
    // Refused: without --write (5), in a real game (5), and while someone is playing (7).
    assert_eq!(run("normal", &["--json"]).code, 5);
    assert_eq!(run("not_fixture", &["--write", "--json"]).code, 5);
    let busy = run("normal,playtest=already", &["--write", "--json"]);
    assert_eq!(busy.code, 7, "{busy:?}");
    assert_eq!(
        busy.json()["errors"][0]["details"]["reason"],
        "playtest_running"
    );
    // A runner that broke is neither a pass nor a fail.
    let broken = run("normal,playtest=runner_errors", &["--write", "--json"]);
    assert_eq!(broken.code, 7, "{broken:?}");
    // In a terminal, a warning says why that isn't a pass.
    let failed = run("normal,playtest=none", &["--write"]);
    assert_eq!(failed.code, 9, "{failed:?}");
    assert!(failed.stdout.contains("No test ran"), "{failed:?}");
    // Rule 5: neither option means anything here, so neither is taken and left unread.
    for (option, value) in [
        ("--idempotency-key", "again"),
        ("--expected-revision", "file:sha256:0"),
    ] {
        let refused = run("normal", &["--write", "--json", option, value]);
        assert_eq!(refused.code, 2, "{refused:?}");
        let said = refused.json()["error"]["message"].to_string();
        assert!(said.contains("studio.run_tests takes no"), "{said}");
    }
}
