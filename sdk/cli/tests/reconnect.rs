//! The front doors' half of Phase 1's "disconnect and conflict tests" (roadmap 1.7, stage 5;
//! decision 0010 rule 23, cases F1–F8): the real `betterstudio` binary, its MCP server driven by
//! `rmcp`'s own client, and test daemons on the fake Studio MCP server.
//!
//! - A connection is cut around one request with the daemon's test-only hook
//!   (`BETTERSTUDIO_TEST_CUT=<operation>:after|during`, compiled only with `test-support`).
//! - A daemon is killed by its handle ([`Foreground::kill`]) and a new one answers at the same
//!   address: one this test starts, or one the MCP server starts as it always does when none
//!   answers ([`Started`] stops it).
//!
//! Every test that breaks or restarts something checks that nothing was applied twice: the
//! fake's log holds one `luau set_properties` line per write, and a script file's bytes and
//! modification time show one write (decision 0010 rule 22). Tests named `never_applies_twice_*`
//! carry that assertion in their name.

mod support;

use std::path::Path;
use std::time::{Duration, Instant};

use betterstudio_protocol::time::has_rfc3339_shape;
use betterstudio_protocol::{ChangeState, ErrorCode, Status};
use serde_json::{Value, json};
use support::*;

fn read_args() -> Value {
    json!({ "operation": "studio.read", "input": { "path": ROUND_TRIP } })
}

fn set_args(transparency: f64) -> Value {
    json!({
        "operation": "studio.set_properties",
        "input": { "path": ROUND_TRIP, "properties": { "Transparency": transparency } }
    })
}

fn tests_args() -> Value {
    json!({ "operation": "studio.run_tests" })
}

/// RoundTrip's Transparency in a `studio.read` envelope's output.
fn transparency_in(read: &Value) -> f64 {
    read["output"]["properties"]["Transparency"]
        .as_f64()
        .or_else(|| read["output"]["properties"]["Transparency"]["value"].as_f64())
        .unwrap_or_else(|| panic!("no Transparency in {read}"))
}

/// A world file for the fake, so a fake the new daemon starts sees what the old one applied.
fn world(env: &mut Env, holder: &Path) {
    env.set("BETTERSTUDIO_FAKE_STATE", holder.join("world.json"));
}

/// The one record `evidence list --json` shows for `folder`, which must be the record of a change
/// of `operation` whose outcome was never saved, naming `resource` (`{kind, id}`).
fn the_cut_off_record(env: &Env, folder: &Path, operation: &str, resource: Value) -> Value {
    let run = env.cli(&["evidence", "list", "--json", "--project", &arg(folder)]);
    assert_eq!(run.code, 0, "{run:?}");
    let output = run.json()["output"].clone();
    assert_eq!(output["total"], 1, "exactly one record: {output:#}");
    let record = output["entries"][0]["record"].clone();
    assert_eq!(record["result"], "inconclusive", "{record:#}");
    assert_eq!(record["operation"]["name"], operation, "{record:#}");
    assert_eq!(record["change"]["state"], "unknown", "{record:#}");
    assert_eq!(record["change"]["resource"], resource, "{record:#}");
    assert_eq!(record["tested"][0]["resource"], resource, "{record:#}");
    // The note says when the change started (decision 0012 rule 12).
    let note = record["checks"][0]["note"].as_str().expect("a note");
    let started = note
        .strip_prefix("no outcome was saved for this change, started ")
        .and_then(|rest| rest.strip_suffix(": the daemon stopped, or couldn't save it"))
        .unwrap_or_else(|| panic!("{note}"));
    assert!(has_rfc3339_shape(started), "{note}");
    assert_eq!(
        record["checks"],
        json!([{ "name": "readback", "result": "inconclusive", "note": note }]),
        "{record:#}"
    );
    record
}

/// `daemon status --json`'s `daemon_run`.
fn cli_daemon_run(env: &Env) -> String {
    let run = env.cli(&["daemon", "status", "--json"]);
    assert_eq!(run.code, 0, "{run:?}");
    run.json()["status"]["daemon_run"]
        .as_str()
        .unwrap()
        .to_string()
}

// ----- F1: same daemon, the same key gets the first result -----

/// F1 (decision 0010 rule 19, same `daemon_run`): the MCP server's connection breaks after a
/// changing call was sent and ran, or while it runs; it opens a new session, finds the same run,
/// sends the same request with the same key (waiting while the daemon says it is still running),
/// and returns the first result. One write in the log each time.
#[test]
fn f1_never_applies_twice_mcp_resends_to_the_same_daemon_run_with_the_same_key() {
    let mut env = Env::new();
    env.set("BETTERSTUDIO_TEST_CUT", "studio.set_properties:after");
    let daemon = Foreground::start(&env);
    let project = connected_project();
    let run = cli_daemon_run(&env);
    runtime().block_on(async {
        let mcp = env.mcp(project.path(), &[]).await;
        let read = mcp.call("scene_read", read_args()).await;
        assert_eq!(read.is_error, Some(false), "{read:?}");
        let result = mcp.call("scene_change", set_args(0.5)).await;
        assert_eq!(result.is_error, Some(false), "{result:?}");
        let envelope = structured(&result);
        assert_eq!(envelope["status"], "succeeded", "{envelope}");
        assert_eq!(envelope["changes"][0]["state"], "verified", "{envelope}");
        assert_eq!(env.fake.count("luau set_properties"), 1, "applied once");
        // The answer came from the same daemon run, on a new session.
        assert_eq!(cli_daemon_run(&env), run);
        let read = mcp.call("scene_read", read_args()).await;
        assert_eq!(transparency_in(&structured(&read)), 0.5);
        mcp.close().await;
    });
    assert_eq!(env.fake.count("luau set_properties"), 1, "applied once");
    daemon.stop();

    // While the first send is still running: the daemon answers the same key with a retriable
    // `invalid_request`, and the MCP server waits and asks again until the first result is
    // there. The agent's own key is the one used.
    let mut env = Env::with_scenario("normal,slow_reply_ms=700");
    env.set("BETTERSTUDIO_TEST_CUT", "studio.set_properties:during");
    let daemon = Foreground::start(&env);
    let project = connected_project();
    runtime().block_on(async {
        let mcp = env.mcp(project.path(), &[]).await;
        let read = mcp
            .try_call_within(LONG_TIMEOUT, "scene_read", read_args())
            .await
            .unwrap();
        assert_eq!(read.is_error, Some(false), "{read:?}");
        let mut change = set_args(0.25);
        change["idempotency_key"] = json!("agent-key-1");
        let started = Instant::now();
        let result = mcp
            .try_call_within(LONG_TIMEOUT, "scene_change", change.clone())
            .await
            .unwrap();
        assert_eq!(result.is_error, Some(false), "{result:?}");
        let envelope = structured(&result);
        assert_eq!(envelope["status"], "succeeded", "{envelope}");
        assert!(started.elapsed() >= Duration::from_secs(1), "it waited");
        assert_eq!(env.fake.count("luau set_properties"), 1, "applied once");
        // The agent's key holds that result: sending the same call again answers it again.
        let again = mcp
            .try_call_within(LONG_TIMEOUT, "scene_change", change)
            .await
            .unwrap();
        assert_eq!(structured(&again), envelope);
        assert_eq!(env.fake.count("luau set_properties"), 1, "applied once");
        mcp.close().await;
    });
    daemon.stop();
}

/// F1 for a test run (decision 0013 rule 5): the connection breaks once the tests ran. The MCP
/// server asks the same daemon by the run's own key and gets the first answer, also when that is a
/// failure: a playtest a person stopped doesn't come back.
#[test]
fn f1_never_runs_the_tests_twice_mcp_asks_the_same_daemon_for_the_first_answer() {
    for (scenario, reason) in [
        ("normal", None),
        ("normal,playtest=person_stops", Some("playtest_ended")),
    ] {
        let mut env = Env::with_scenario(scenario);
        env.set("BETTERSTUDIO_TEST_CUT", "studio.run_tests:after");
        let daemon = Foreground::start(&env);
        let project = connected_project();
        runtime().block_on(async {
            let mcp = env.mcp(project.path(), &[]).await;
            let result = mcp.call("test_run", tests_args()).await;
            let envelope = structured(&result);
            match reason {
                None => assert_eq!(envelope["output"]["outcome"], "pass", "{envelope}"),
                Some(reason) => {
                    let details = &envelope["errors"][0]["details"];
                    assert_eq!(details["reason"], reason, "{envelope}");
                }
            }
            mcp.close().await;
        });
        assert_eq!(env.fake.count("play started"), 1, "{scenario}");
        assert_eq!(env.fake.count("luau run_tests"), 1, "{scenario}");
        daemon.stop();
    }
}

// ----- F2: a restarted daemon is never sent the change; a readback is attached -----

/// F2 for a test run (decision 0013 rule 5): the daemon is killed while the tests hang. The MCP
/// server starts a new one, never runs the tests again, and attaches a `studio.probe` of that
/// Studio, which shows the playtest still going. Studio attaches late to the new daemon's server,
/// as to a restarted one in the macOS live run (decision 0010 rule 11), and the probe waits for it.
#[test]
fn f2_never_runs_the_tests_twice_mcp_daemon_killed_mid_run_gets_a_probe() {
    let holder = tempfile::tempdir().unwrap();
    let mut env = Env::with_scenario("normal,playtest=hang,attach_after_ms=1500");
    world(&mut env, holder.path());
    let _started = Started::new(&env);
    let daemon = Foreground::start(&env);
    let project = connected_project();
    runtime().block_on(async {
        let mcp = env.mcp(project.path(), &[]).await;
        let kill = async {
            let deadline = Instant::now() + TIMEOUT;
            while env.fake.count("luau run_tests") == 0 {
                assert!(Instant::now() < deadline, "the tests never started");
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
            daemon.kill();
        };
        let (result, ()) = tokio::join!(
            mcp.try_call_within(LONG_TIMEOUT, "test_run", tests_args()),
            kill
        );
        let result = result.unwrap();
        assert_eq!(result.is_error, Some(true), "{result:?}");
        let error = &structured(&result)["error"];
        assert_eq!(error["code"], "not_connected", "{result:?}");
        let message = error["message"].as_str().unwrap();
        assert!(
            message.contains("the playtest may still be running in Studio"),
            "{message}"
        );
        assert!(message.contains("not started again"), "{message}");
        let readback = &error["details"]["readback"];
        assert_eq!(readback["operation"]["name"], "studio.probe", "{readback}");
        let studios = &readback["output"]["instances"]["value"];
        assert_eq!(studios[0]["studio_id"], STUDIO, "{readback}");
        assert_eq!(studios[0]["mode"], "Play", "{readback}");
        assert!(text(&result).contains("\"mode\":\"Play\""), "{result:?}");
        mcp.close().await;
    });
    assert_eq!(env.fake.count("play started"), 1, "never started again");
    assert_eq!(env.fake.count("luau run_tests"), 1, "never run again");
    env.stop_and_check();
}

/// F2 (decision 0010 rule 19, another `daemon_run`): the daemon is killed while a write it sent
/// hangs in Studio (after Studio applied it). The MCP server opens a new session (starting a
/// daemon, as it does when none answers), finds a new run, never sends the write again, and
/// answers `not_connected`, outcome unknown, with a `studio.read` of the written property in
/// `details.readback`. One write in the log. The same for a script write, with a `sync.check`.
/// Each time, `evidence list` then shows one `inconclusive` record of the write the killed
/// daemon started, naming the instance or the file (decision 0012 rule 12).
#[test]
fn f2_never_applies_twice_mcp_daemon_killed_mid_write_gets_a_readback_not_a_resend() {
    let holder = tempfile::tempdir().unwrap();
    let mut env = Env::with_scenario("write_applies_then_hangs");
    world(&mut env, holder.path());
    let _started = Started::new(&env);
    let daemon = Foreground::start(&env);
    let project = connected_project();
    let before = cli_daemon_run(&env);
    runtime().block_on(async {
        let mcp = env.mcp(project.path(), &[]).await;
        let read = mcp.call("scene_read", read_args()).await;
        assert_eq!(read.is_error, Some(false), "{read:?}");
        let kill = async {
            // The write reached Studio, applied, and hangs; the daemon dies before it answers.
            let deadline = Instant::now() + TIMEOUT;
            while env.fake.count("luau set_properties") == 0 {
                assert!(
                    Instant::now() < deadline,
                    "the write never reached the fake"
                );
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
            daemon.kill();
        };
        let (result, ()) = tokio::join!(
            mcp.try_call_within(LONG_TIMEOUT, "scene_change", set_args(0.5)),
            kill
        );
        let result = result.unwrap();
        assert_eq!(result.is_error, Some(true), "{result:?}");
        let error = &structured(&result)["error"];
        assert_eq!(error["code"], "not_connected", "{result:?}");
        let message = error["message"].as_str().unwrap();
        assert!(
            message.contains("outcome of studio.set_properties is unknown"),
            "{message}"
        );
        assert!(message.contains("restarted"), "{message}");
        assert!(message.contains("not sent again"), "{message}");
        let readback = &error["details"]["readback"];
        assert_eq!(readback["operation"]["name"], "studio.read", "{readback}");
        assert_eq!(readback["status"], "succeeded", "{readback}");
        assert_eq!(
            transparency_in(readback),
            0.5,
            "the readback shows what is there now"
        );
        // A client that shows only an error's text (Claude Code) still gets the code and the
        // readback (Rik's macOS run, step 6c).
        let shown = text(&result);
        assert!(shown.starts_with("error (not_connected): "), "{shown}");
        assert!(shown.contains("details.readback: {"), "{shown}");
        assert!(shown.contains("\"Transparency\":0.5"), "{shown}");
        assert!(shown.contains("\"name\":\"studio.read\""), "{shown}");
        assert_eq!(env.fake.count("luau set_properties"), 1, "never sent again");
        mcp.close().await;
    });
    let after = cli_daemon_run(&env);
    assert_ne!(after, before, "the MCP server started a new daemon run");
    assert_eq!(env.fake.count("luau set_properties"), 1, "never sent again");
    // The write the killed daemon started is kept as one inconclusive record of the instance.
    let record = the_cut_off_record(
        &env,
        project.path(),
        "studio.set_properties",
        json!({ "kind": "studio_instance", "id": format!("{STUDIO}:path={ROUND_TRIP}") }),
    );
    assert_eq!(record["tested"][0]["studio_id"], STUDIO, "{record:#}");
    assert_eq!(record["tested"][0]["path"], ROUND_TRIP, "{record:#}");
    assert_eq!(
        record["environment"]["daemon_run"], after,
        "made by the new run"
    );
    assert_eq!(env.fake.count("luau set_properties"), 1, "never sent again");
    env.stop_and_check();
    drop(_started);

    // A script write: the daemon is killed while `sync.write_script` waits for a sync tool that
    // never delivers. No resend (the file's bytes and modification time show one write), and a
    // `sync.check` of the file in `details.readback`.
    let mut env = Env::with_scenario("normal,sync_never");
    let project = connected_project();
    let folder = project.path();
    let holder = tempfile::tempdir().unwrap();
    map_logic_script(&mut env, folder, holder.path());
    let _started = Started::new(&env);
    let daemon = Foreground::start(&env);
    let content = format!("-- written once\n{LOGIC_SCRIPT_SOURCE}");
    let file = folder.join(LOGIC_SCRIPT);
    runtime().block_on(async {
        let mcp = env.mcp(folder, &[]).await;
        let change = json!({
            "operation": "sync.write_script",
            "input": { "path": LOGIC_SCRIPT, "content": content, "wait_seconds": 30 },
            "expected_revision": file_revision_of(LOGIC_SCRIPT_SOURCE.as_bytes()),
        });
        let kill = async {
            let deadline = Instant::now() + TIMEOUT;
            while std::fs::read(&file).unwrap() != content.as_bytes() {
                assert!(Instant::now() < deadline, "the file was never written");
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
            let written = std::fs::metadata(&file).unwrap().modified().unwrap();
            daemon.kill();
            written
        };
        let (result, written) = tokio::join!(
            mcp.try_call_within(LONG_TIMEOUT, "script_change", change),
            kill
        );
        let result = result.unwrap();
        assert_eq!(result.is_error, Some(true), "{result:?}");
        let error = &structured(&result)["error"];
        assert_eq!(error["code"], "not_connected", "{result:?}");
        let message = error["message"].as_str().unwrap();
        assert!(
            message.contains("sync.write_script is unknown"),
            "{message}"
        );
        assert!(message.contains("sync.check"), "{message}");
        let readback = &error["details"]["readback"];
        assert_eq!(readback["operation"]["name"], "sync.check", "{readback}");
        assert_eq!(readback["status"], "succeeded", "{readback}");
        assert_eq!(readback["output"]["files"][0]["path"], LOGIC_SCRIPT);
        assert!(
            !readback.to_string().contains("written once"),
            "the readback carries no script text"
        );
        let shown = text(&result);
        assert!(shown.starts_with("error (not_connected): "), "{shown}");
        assert!(shown.contains("details.readback: {"), "{shown}");
        assert!(shown.contains("\"name\":\"sync.check\""), "{shown}");
        assert!(shown.contains(LOGIC_SCRIPT), "{shown}");
        assert!(
            !shown.contains("written once"),
            "no script text in the text"
        );
        assert_eq!(std::fs::read(&file).unwrap(), content.as_bytes());
        assert_eq!(
            std::fs::metadata(&file).unwrap().modified().unwrap(),
            written,
            "the file was written once"
        );
        mcp.close().await;
        // The write the killed daemon started is kept as one inconclusive record of the file,
        // and the file is still the one write.
        let record = the_cut_off_record(
            &env,
            folder,
            "sync.write_script",
            json!({ "kind": "file", "id": LOGIC_SCRIPT }),
        );
        assert_eq!(record["tested"][0]["path"], LOGIC_SCRIPT, "{record:#}");
        assert!(
            !record.to_string().contains("written once"),
            "no script text in the record"
        );
        assert_eq!(std::fs::read(&file).unwrap(), content.as_bytes());
        assert_eq!(
            std::fs::metadata(&file).unwrap().modified().unwrap(),
            written,
            "the file was written once"
        );
    });
    env.stop_and_check();
}

// ----- F3: a read is sent once more -----

/// F3 (0008 rule 12, kept by decision 0010 rule 19): a read-only call whose connection broke
/// before its answer is sent once more on a new session, and the agent gets its result.
#[test]
fn f3_a_read_only_call_whose_connection_broke_is_sent_once_more() {
    let mut env = Env::new();
    env.set("BETTERSTUDIO_TEST_CUT", "studio.read:after");
    let daemon = Foreground::start(&env);
    let project = connected_project();
    runtime().block_on(async {
        let mcp = env.mcp(project.path(), &[]).await;
        let inspects = || env.fake.count("tools/call inspect_instance");
        let result = mcp.call("scene_read", read_args()).await;
        assert_eq!(result.is_error, Some(false), "{result:?}");
        assert_eq!(structured(&result)["status"], "succeeded");
        let both = inspects();
        let one = mcp.call("scene_read", read_args()).await;
        assert_eq!(one.is_error, Some(false), "{one:?}");
        assert_eq!(both, 2 * (inspects() - both), "the cut read ran twice");
        mcp.close().await;
    });
    daemon.stop();
}

// ----- F4: the CLI never resends; exit 4 names the read -----

/// F4 (decision 0010 rule 20): a changing `op run` whose connection broke after it was sent
/// exits 4, says its outcome is unknown, and names the read that settles it with the request's
/// own input: `studio.read` for a property write, `sync.check` for a script write, `studio.probe`
/// for a test run (decision 0013 rule 5). It is never sent again: one write in the log, the file
/// written once, one playtest.
#[test]
fn f4_never_applies_twice_cli_broken_change_exits_4_and_names_the_read() {
    // A property write.
    let mut env = Env::new();
    env.set("BETTERSTUDIO_TEST_CUT", "studio.set_properties:after");
    let daemon = Foreground::start(&env);
    let project = connected_project();
    let p = arg(project.path());
    let read_input = json!({ "path": ROUND_TRIP }).to_string();
    let read = env.cli(&[
        "op",
        "run",
        "studio.read",
        "--json",
        "--input",
        &read_input,
        "--project",
        &p,
    ]);
    assert_eq!(read.code, 0, "{read:?}");
    let input = json!({ "path": ROUND_TRIP, "properties": { "Transparency": 0.5 } }).to_string();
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
    let error = &run.json()["error"];
    assert_eq!(error["code"], "not_connected", "{run:?}");
    let message = error["message"].as_str().unwrap();
    assert!(message.contains("outcome is unknown"), "{message}");
    assert!(message.contains("not sent again"), "{message}");
    let settle = json!({ "studio_id": STUDIO, "path": ROUND_TRIP });
    assert!(
        message.contains(&format!(
            "betterstudio op run studio.read --input '{settle}'"
        )),
        "{message}"
    );
    assert_eq!(
        env.fake.count("luau set_properties"),
        1,
        "applied once, never resent"
    );
    daemon.stop();

    // A script write.
    let mut env = Env::new();
    env.set("BETTERSTUDIO_TEST_CUT", "sync.write_script:after");
    let project = connected_project();
    let folder = project.path();
    let holder = tempfile::tempdir().unwrap();
    map_logic_script(&mut env, folder, holder.path());
    let daemon = Foreground::start(&env);
    let p = arg(folder);
    let content = format!("-- written once\n{LOGIC_SCRIPT_SOURCE}");
    let input = json!({ "path": LOGIC_SCRIPT, "content": content }).to_string();
    let expected = file_revision_of(LOGIC_SCRIPT_SOURCE.as_bytes());
    let run = env.cli(&[
        "op",
        "run",
        "sync.write_script",
        "--write",
        "--json",
        "--input",
        &input,
        "--expected-revision",
        &expected,
        "--project",
        &p,
    ]);
    assert_eq!(run.code, 4, "{run:?}");
    let message = run.json()["error"]["message"].as_str().unwrap().to_string();
    let settle = json!({ "paths": [LOGIC_SCRIPT] });
    assert!(
        message.contains(&format!(
            "betterstudio op run sync.check --input '{settle}'"
        )),
        "{message}"
    );
    assert!(
        !message.contains("written once"),
        "no script text in the hint"
    );
    let written = std::fs::metadata(folder.join(LOGIC_SCRIPT))
        .unwrap()
        .modified()
        .unwrap();
    assert_eq!(
        std::fs::read(folder.join(LOGIC_SCRIPT)).unwrap(),
        content.as_bytes()
    );
    // The read the hint names answers, and the file is still the one write.
    let check = env.cli(&[
        "op",
        "run",
        "sync.check",
        "--json",
        "--input",
        &settle.to_string(),
        "--project",
        &p,
    ]);
    assert_eq!(check.code, 0, "{check:?}");
    assert_eq!(
        std::fs::metadata(folder.join(LOGIC_SCRIPT))
            .unwrap()
            .modified()
            .unwrap(),
        written,
        "written once"
    );
    daemon.stop();

    // A test run: nothing changed, but a playtest may be left, and the read shows the mode.
    let mut env = Env::new();
    env.set("BETTERSTUDIO_TEST_CUT", "studio.run_tests:after");
    let daemon = Foreground::start(&env);
    let project = connected_project();
    let p = arg(project.path());
    let run = env.cli(&[
        "op",
        "run",
        "studio.run_tests",
        "--write",
        "--json",
        "--project",
        &p,
    ]);
    assert_eq!(run.code, 4, "{run:?}");
    let message = run.json()["error"]["message"].as_str().unwrap().to_string();
    assert!(
        message.contains("the playtest may still be running in Studio"),
        "{message}"
    );
    assert!(!message.contains("change may have applied"), "{message}");
    let settle = json!({ "studio_id": STUDIO });
    assert!(
        message.contains(&format!(
            "betterstudio op run studio.probe --input '{settle}'"
        )),
        "{message}"
    );
    assert_eq!(env.fake.count("play started"), 1, "never started again");
    daemon.stop();
}

// ----- F5: daemon_run -----

/// F5 (decision 0010 rule 17): `daemon_run` is the same across a new session to the same daemon
/// (the MCP server's read after a broken connection) and new after a restart, through both
/// front doors.
#[test]
fn f5_daemon_run_is_the_same_across_a_reconnect_and_new_after_a_restart() {
    let mut env = Env::new();
    env.set("BETTERSTUDIO_TEST_CUT", "daemon.status:after");
    let project = connected_project();
    let first = Foreground::start(&env);
    let status = json!({ "operation": "daemon.status" });
    let run_of = |result: &rmcp::model::CallToolResult| {
        structured(result)["output"]["daemon_run"]
            .as_str()
            .unwrap()
            .to_string()
    };
    runtime().block_on(async {
        let mcp = env.mcp(project.path(), &[]).await;
        // The first daemon.status is cut: the MCP server reads it again on a new session.
        let a = mcp.call("project", status.clone()).await;
        assert_eq!(a.is_error, Some(false), "{a:?}");
        let b = mcp.call("project", status.clone()).await;
        assert_eq!(run_of(&a), run_of(&b), "the same run across a reconnect");
        assert_eq!(
            cli_daemon_run(&env),
            run_of(&a),
            "the CLI sees the same run"
        );

        first.kill();
        // The new daemon cuts nothing.
        let second = Foreground::start_with(&env, &[("BETTERSTUDIO_TEST_CUT", "")]);
        let c = mcp.call("project", status.clone()).await;
        assert_eq!(c.is_error, Some(false), "{c:?}");
        assert_ne!(run_of(&c), run_of(&a), "a new run after a restart");
        assert_eq!(cli_daemon_run(&env), run_of(&c));
        mcp.close().await;
        second.stop();
    });
}

// ----- F6: the daemon answers a long script wait, not the client -----

/// F6 (decision 0010 rules 16 and 18): a `sync.write_script` with `wait_seconds` 30 against a
/// Studio that never syncs answers `partially_applied` with `timeout` from the daemon, through
/// both front doors, instead of a front door's "outcome unknown" (they wait the operation's
/// 55 s deadline plus 10 s). Only a wait of 30 s proves it, since a shorter one ends inside the
/// usual 30 s client timeout too.
#[test]
fn f6_a_script_write_at_the_longest_wait_is_the_daemons_partially_applied_timeout() {
    const NEW_SCRIPT: &str = "scripts/ServerScriptService/LongWait.luau";
    let mut env = Env::with_scenario("normal,sync_never");
    let project = connected_project();
    let folder = project.path();
    let holder = tempfile::tempdir().unwrap();
    map_logic_script(&mut env, folder, holder.path());
    let daemon = Foreground::start(&env);
    let p = arg(folder);
    let cli_content = format!("-- edited\n{LOGIC_SCRIPT_SOURCE}");
    let cli_input =
        json!({ "path": LOGIC_SCRIPT, "content": cli_content, "wait_seconds": 30 }).to_string();
    let expected = file_revision_of(LOGIC_SCRIPT_SOURCE.as_bytes());
    let mcp_content = "return 'long wait'\n";
    let (cli, mcp_took) = std::thread::scope(|scope| {
        let cli = scope.spawn(|| {
            let started = Instant::now();
            // No --version: the newest the daemon lists (decision 0010 rule 8).
            let run = env.cli_within(
                LONG_TIMEOUT,
                &[
                    "op",
                    "run",
                    "sync.write_script",
                    "--write",
                    "--json",
                    "--input",
                    &cli_input,
                    "--expected-revision",
                    &expected,
                    "--project",
                    &p,
                ],
            );
            (run, started.elapsed())
        });
        let mcp_took = runtime().block_on(async {
            let mcp = env.mcp(folder, &[]).await;
            let change = json!({
                "operation": "sync.write_script",
                "input": { "path": NEW_SCRIPT, "content": mcp_content, "wait_seconds": 30 },
            });
            let started = Instant::now();
            let result = mcp
                .try_call_within(LONG_TIMEOUT, "script_change", change)
                .await
                .expect("script_change answered");
            let took = started.elapsed();
            assert_eq!(result.is_error, Some(false), "{result:?}");
            let envelope = structured(&result);
            assert_eq!(envelope["status"], "partially_applied", "{result:?}");
            assert_eq!(envelope["errors"][0]["code"], "timeout");
            assert_eq!(envelope["changes"][0]["state"], "written");
            assert_eq!(envelope["changes"][0]["kind"], "created");
            mcp.close().await;
            took
        });
        (cli.join().unwrap(), mcp_took)
    });
    assert!(mcp_took >= Duration::from_secs(30), "{mcp_took:?}");
    assert_eq!(
        std::fs::read(folder.join(NEW_SCRIPT)).unwrap(),
        mcp_content.as_bytes()
    );

    let (run, cli_took) = cli;
    assert_eq!(run.code, 4, "{run:?}");
    let envelope = run.envelope();
    assert_eq!(envelope.status, Status::PartiallyApplied, "{run:?}");
    assert_eq!(envelope.errors[0].code, ErrorCode::Timeout);
    assert_eq!(envelope.changes[0].state, ChangeState::Written);
    assert!(cli_took >= Duration::from_secs(30), "{cli_took:?}");
    assert_eq!(
        std::fs::read(folder.join(LOGIC_SCRIPT)).unwrap(),
        cli_content.as_bytes()
    );
    daemon.stop();
}

// ----- F7: sync status in doubt and lost, and after a restart neither -----

/// F7 (decision 0010 rule 21): after a write whose outcome stays unknown, `sync status` shows the
/// instance in doubt; a later write to it is refused `in_doubt`; after a daemon restart nothing
/// is in doubt or lost, and the text says those lists cover this daemon run only. No Studio
/// call from `sync status`, and the write was sent once. The write's `inconclusive` record
/// survives the restart: `sync status` counts it in `unknown_outcomes` and its text names
/// `evidence list`, until the instance is written again (decision 0012 rule 12).
#[test]
fn f7_sync_status_shows_in_doubt_and_after_a_restart_neither_and_says_so() {
    let holder = tempfile::tempdir().unwrap();
    let mut env = Env::with_scenario("write_dies_before_apply");
    world(&mut env, holder.path());
    let first = Foreground::start(&env);
    let project = connected_project();
    let p = arg(project.path());
    let status = |env: &Env| {
        let run = env.cli(&["sync", "status", "--json", "--project", &p]);
        assert_eq!(run.code, 0, "{run:?}");
        run.envelope().output.unwrap()
    };
    let read_input = json!({ "path": ROUND_TRIP }).to_string();
    let read = env.cli(&[
        "op",
        "run",
        "studio.read",
        "--json",
        "--input",
        &read_input,
        "--project",
        &p,
    ]);
    assert_eq!(read.code, 0, "{read:?}");
    let input = json!({ "path": ROUND_TRIP, "properties": { "Transparency": 0.5 } }).to_string();
    let write = || {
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
    };
    let cut = write();
    assert_eq!(cut.code, 4, "{cut:?}");
    let cut_evidence = cut.envelope().evidence_ids;
    assert_eq!(cut_evidence.len(), 1, "{cut:?}");
    let calls = env.fake.lines();
    let before = status(&env);
    assert_eq!(
        before["in_doubt"].as_array().unwrap().len(),
        1,
        "{before:#}"
    );
    let unconfirmed = json!({ "count": 1, "newest": [cut_evidence[0]] });
    assert_eq!(before["unknown_outcomes"], unconfirmed, "{before:#}");
    assert_eq!(env.fake.lines(), calls, "sync status called Studio");
    // A write to an instance in doubt is refused before anything is sent.
    let refused = write();
    assert_eq!(refused.code, 6, "{refused:?}");
    let error = &refused.envelope().errors[0];
    assert_eq!(error.code, ErrorCode::StaleRevision);
    assert_eq!(error.details.as_ref().unwrap()["reason"], "in_doubt");
    assert_eq!(env.fake.count("luau set_properties"), 1, "sent once");

    first.kill();
    let second = Foreground::start(&env);
    let after = status(&env);
    assert_ne!(after["daemon_run"], before["daemon_run"]);
    assert_eq!(after["in_doubt"], json!([]), "{after:#}");
    assert_eq!(after["lost"], json!([]), "{after:#}");
    assert_eq!(after["instances"], json!([]), "{after:#}");
    // The cut-off write's record outlives the run: still never confirmed.
    assert_eq!(after["unknown_outcomes"], unconfirmed, "{after:#}");
    let never_confirmed =
        "1 change(s) never confirmed: run \"betterstudio evidence list --result inconclusive\"";
    let text = env.cli(&["sync", "status", "--project", &p]);
    assert!(
        text.stdout
            .contains("In doubt and lost: this daemon run only"),
        "{text:?}"
    );
    assert!(
        !text.stdout.contains("nothing from before it is known"),
        "the record from before is known: {text:?}"
    );
    assert!(text.stdout.contains(never_confirmed), "{text:?}");
    assert!(text.stdout.contains("nothing in doubt or lost"), "{text:?}");
    assert_eq!(env.fake.count("luau set_properties"), 1, "never sent again");

    // Writing the instance again marks that record stale, so it is no longer counted.
    let read = env.cli(&[
        "op",
        "run",
        "studio.read",
        "--json",
        "--input",
        &read_input,
        "--project",
        &p,
    ]);
    assert_eq!(read.code, 0, "{read:?}");
    let again = write();
    assert_eq!(again.code, 0, "{again:?}");
    assert_eq!(
        env.fake.count("luau set_properties"),
        2,
        "the new write, once"
    );
    let cleared = status(&env);
    assert_eq!(
        cleared["unknown_outcomes"],
        json!({ "count": 0, "newest": [] }),
        "{cleared:#}"
    );
    let text = env.cli(&["sync", "status", "--project", &p]);
    assert!(!text.stdout.contains("never confirmed"), "{text:?}");
    second.stop();
}

// ----- F8: equal envelopes for sync.read_script and a conflict -----

/// F8 (0008 rule 14): the CLI and the MCP server give equal envelopes, ignoring only rule 14's
/// fields, for `sync.read_script` showing a person's Studio edit, the `stale_revision` conflict
/// a script write gets from it, and a property write's conflict. Each conflict's details is a
/// conflict report, and the CLI's summary names the report's `next`. A person's edit between a
/// read and a write reaches an MCP client whole: the envelope as `structuredContent`, and the
/// code, the property's baseline and live values and the `next` read in the text a client that
/// shows only an error's text (Claude Code) reads.
#[test]
fn f8_the_cli_and_the_mcp_server_give_equal_envelopes_for_read_script_and_conflicts() {
    let mut env = Env::with_scenario("normal,studio_edit=ServerScriptService.FixtureDoorLogic");
    let project = connected_project();
    let folder = project.path();
    let holder = tempfile::tempdir().unwrap();
    map_logic_script(&mut env, folder, holder.path());
    let daemon = Foreground::start(&env);
    let p = arg(folder);
    let cli = |args: &[&str]| {
        let mut all = vec!["op", "run"];
        all.extend_from_slice(args);
        all.extend(["--json", "--project", &p]);
        env.cli(&all)
    };
    runtime().block_on(async {
        let mcp = env.mcp(folder, &[]).await;
        let compare = |operation: &str, from_cli: Value, from_mcp: Value| {
            assert_eq!(
                normalize_envelope(operation, from_cli.clone()),
                normalize_envelope(operation, from_mcp.clone()),
                "{operation}: the CLI's envelope and the MCP tool's differ\nCLI: \
                 {from_cli}\nMCP: {from_mcp}"
            );
        };

        // sync.read_script: both sides, the person's line in Studio's text.
        let input = json!({ "path": LOGIC_SCRIPT });
        let from_cli = cli(&["sync.read_script", "--input", &input.to_string()]);
        assert_eq!(from_cli.code, 0, "{from_cli:?}");
        let from_mcp = mcp
            .call(
                "project",
                json!({ "operation": "sync.read_script", "input": input }),
            )
            .await;
        let read = structured(&from_mcp);
        assert_eq!(read["output"]["comparison"], "differs", "{read}");
        compare("sync.read_script", from_cli.json(), read.clone());

        // A script write over the person's edit: studio_differs, both ways.
        let expected = file_revision_of(LOGIC_SCRIPT_SOURCE.as_bytes());
        let write = json!({ "path": LOGIC_SCRIPT, "content": "return 1\n", "wait_seconds": 0 });
        let from_cli = cli(&[
            "sync.write_script",
            "--write",
            "--input",
            &write.to_string(),
            "--expected-revision",
            &expected,
        ]);
        assert_eq!(from_cli.code, 6, "{from_cli:?}");
        let from_mcp = mcp
            .call(
                "script_change",
                json!({ "operation": "sync.write_script", "input": write,
                        "expected_revision": expected }),
            )
            .await;
        let conflict = structured(&from_mcp);
        assert_eq!(
            conflict["errors"][0]["code"], "stale_revision",
            "{conflict}"
        );
        assert_eq!(conflict["errors"][0]["details"]["reason"], "studio_differs");
        assert_eq!(
            conflict["errors"][0]["details"]["next"]["operation"],
            "sync.read_script"
        );
        compare("sync.write_script", from_cli.json(), conflict);
        assert_eq!(
            std::fs::read(folder.join(LOGIC_SCRIPT)).unwrap(),
            LOGIC_SCRIPT_SOURCE.as_bytes(),
            "nothing written"
        );

        // A property write with a moved revision: revision_moved, both ways.
        let read = cli(&[
            "studio.read",
            "--input",
            &json!({ "path": ROUND_TRIP }).to_string(),
        ]);
        let revision = read.json()["output"]["revision"]
            .as_str()
            .unwrap()
            .to_string();
        let moved = format!("{}:999", revision.rsplit_once(':').unwrap().0);
        let set = json!({ "path": ROUND_TRIP, "properties": { "Transparency": 0.5 } });
        let from_cli = cli(&[
            "studio.set_properties",
            "--write",
            "--input",
            &set.to_string(),
            "--expected-revision",
            &moved,
        ]);
        assert_eq!(from_cli.code, 6, "{from_cli:?}");
        let from_mcp = mcp
            .call(
                "scene_change",
                json!({ "operation": "studio.set_properties", "input": set,
                        "expected_revision": moved }),
            )
            .await;
        let conflict = structured(&from_mcp);
        assert_eq!(
            conflict["errors"][0]["details"]["reason"], "revision_moved",
            "{conflict}"
        );
        compare("studio.set_properties", from_cli.json(), conflict);
        assert_eq!(env.fake.count("luau set_properties"), 0, "nothing sent");
        mcp.close().await;
    });
    // The human summary names the read the report says settles it.
    let human = env.cli(&[
        "op",
        "run",
        "studio.set_properties",
        "--write",
        "--input",
        &json!({ "path": ROUND_TRIP, "properties": { "Transparency": 0.5 } }).to_string(),
        "--expected-revision",
        &format!("studio:{}:1", "f".repeat(32)),
        "--project",
        &p,
    ]);
    assert_eq!(human.code, 6, "{human:?}");
    assert!(
        human.stdout.contains("conflict (daemon_restarted): to see what is there now, run `betterstudio op run studio.read --input"),
        "{human:?}"
    );
    daemon.stop();

    // values_changed through the MCP server: the fake's Baseplate reads Transparency 0.5 from
    // its second inspect on, as if a person had set it after the agent's read.
    let env = Env::with_scenario("changing_values");
    let project = connected_project();
    let daemon = Foreground::start(&env);
    runtime().block_on(async {
        let mcp = env.mcp(project.path(), &[]).await;
        let baseplate = "Workspace.Baseplate";
        let read = mcp
            .call(
                "scene_read",
                json!({ "operation": "studio.read", "input": { "path": baseplate } }),
            )
            .await;
        assert_eq!(read.is_error, Some(false), "{read:?}");
        let revision = structured(&read)["output"]["revision"].clone();
        let result = mcp
            .call(
                "scene_change",
                json!({ "operation": "studio.set_properties",
                        "input": { "path": baseplate, "properties": { "Transparency": 0.25 } },
                        "expected_revision": revision }),
            )
            .await;
        assert_eq!(result.is_error, Some(true), "{result:?}");
        let envelope = structured(&result);
        let details = &envelope["errors"][0]["details"];
        assert_eq!(details["reason"], "values_changed", "{envelope}");
        assert_eq!(details["properties"][0]["live"], 0.5, "{envelope}");
        let shown = text(&result);
        assert!(shown.contains("error (stale_revision): "), "{shown}");
        assert!(
            shown.contains("conflict (values_changed): to see what is there now, run `betterstudio op run studio.read"),
            "{shown}"
        );
        let baseline = &details["properties"][0]["baseline"];
        assert!(
            shown.contains(&format!("  Transparency: baseline {baseline}, live 0.5")),
            "{shown}"
        );
        assert_eq!(env.fake.count("luau set_properties"), 0, "nothing sent");
        mcp.close().await;
    });
    daemon.stop();
}
