//! `betterstudio daemon run|start|stop|status` and auto-start (roadmap 1.4, stage 3.4; decision
//! 0008 rules 2, 6 and 7). Each test uses its own address; every daemon a test starts is stopped
//! by the test and by a drop guard, and the test checks the address no longer answers.

mod support;

use std::process::{Command, Stdio};

use support::*;

#[test]
fn daemon_start_status_second_start_stop_status() {
    let env = Env::new();
    let mut guard = Started::new(&env);
    let run = env.cli(&["daemon", "start", "--json"]);
    assert_eq!(run.code, 0, "{run:?}");
    let report = run.json();
    assert_eq!(report["outcome"], "started");
    assert_eq!(report["side_effects"], "changes_daemon");
    let pid = report["pid"].as_u64().expect("the started daemon's pid") as u32;
    guard.pids.push(pid);
    assert!(process_exists(pid));

    let run = env.cli(&["daemon", "status", "--json"]);
    assert_eq!(run.code, 0, "{run:?}");
    let status = run.json();
    assert_eq!(status["outcome"], "running");
    assert_eq!(status["side_effects"], "read_only");
    assert_eq!(status["status"]["envelope_version"], 1);

    // A second start finds it running, starts nothing and exits 0.
    let run = env.cli(&["daemon", "start", "--json"]);
    assert_eq!(run.code, 0, "{run:?}");
    assert_eq!(run.json()["outcome"], "already_running");
    assert!(run.json().get("pid").is_none(), "nothing spawned");
    let run = env.cli(&["daemon", "start"]);
    assert_eq!(run.code, 0, "{run:?}");
    assert!(run.stdout.contains("already running"), "{run:?}");

    let run = env.cli(&["daemon", "stop", "--json"]);
    assert_eq!(run.code, 0, "{run:?}");
    assert_eq!(run.json()["outcome"], "stopped");
    wait_gone(pid);

    let run = env.cli(&["daemon", "status", "--json"]);
    assert_eq!(run.code, 3, "{run:?}");
    assert_eq!(run.json()["outcome"], "not_running");
    let run = env.cli(&["daemon", "stop"]);
    assert_eq!(run.code, 3, "nothing to stop: {run:?}");
}

#[test]
fn daemon_two_concurrent_starts_end_with_exactly_one_daemon() {
    let env = Env::new();
    let mut guard = Started::new(&env);
    let (a, b) = std::thread::scope(|scope| {
        let a = scope.spawn(|| env.cli(&["daemon", "start", "--json"]));
        let b = scope.spawn(|| env.cli(&["daemon", "start", "--json"]));
        (a.join().unwrap(), b.join().unwrap())
    });
    assert_eq!((a.code, b.code), (0, 0), "{a:?} {b:?}");
    let pids: Vec<u32> = [&a, &b]
        .iter()
        .filter_map(|run| run.json()["pid"].as_u64().map(|p| p as u32))
        .collect();
    guard.pids.extend(&pids);
    let outcomes = [a.json()["outcome"].clone(), b.json()["outcome"].clone()];
    assert!(
        outcomes.iter().filter(|o| *o == "started").count() == 1,
        "exactly one reports started: {outcomes:?}"
    );
    // A loser's own daemon exited 3 and is gone; exactly one started daemon runs.
    assert_eq!(pids.len(), 1, "{a:?} {b:?}");
    assert!(process_exists(pids[0]));
    env.stop_and_check();
    wait_gone(pids[0]);
}

/// The 1.8 live run on macOS (2026-12-21): `daemon stop` returns once the address stops answering,
/// while the daemon may still be closing Studio's MCP server, and on macOS and Linux it holds its
/// lock until that's done. Here the server ignores its closed stdin, so that takes 5 seconds.
#[test]
fn daemon_start_right_after_stop_waits_for_a_daemon_that_is_slow_to_shut_down() {
    let env = Env::with_scenario("ignore_stdin_close");
    let mut guard = Started::new(&env);
    let project = tempfile::tempdir().unwrap();
    let run = env.cli(&["daemon", "start", "--json"]);
    assert_eq!(run.code, 0, "{run:?}");
    let old = run.json()["pid"].as_u64().expect("the daemon's pid") as u32;
    guard.pids.push(old);
    // `connect` probes Studio, which starts the server.
    let run = env.cli_in(
        Some(project.path()),
        &["connect", "--init", "--studio", STUDIO, "--json"],
    );
    assert_eq!(run.code, 0, "{run:?}");
    assert_eq!(env.fake.pids().len(), 1, "one server runs");

    let run = env.cli(&["daemon", "stop", "--json"]);
    assert_eq!(run.code, 0, "{run:?}");
    assert!(process_exists(old), "the old daemon is still shutting down");

    let run = env.cli(&["daemon", "start", "--json"]);
    assert_eq!(run.code, 0, "{run:?}");
    assert_eq!(run.json()["outcome"], "started");
    let pid = run.json()["pid"].as_u64().expect("the new daemon's pid") as u32;
    guard.pids.push(pid);
    assert!(process_exists(pid));
    assert!(env.answers());
    env.stop_and_check();
    wait_gone(pid);
}

#[test]
fn daemon_status_and_stop_with_nothing_running_exit_3_and_start_nothing() {
    let env = Env::new();
    for args in [["daemon", "status"], ["daemon", "stop"]] {
        let run = env.cli(&args);
        assert_eq!(run.code, 3, "{args:?}: {run:?}");
        assert!(run.stdout.contains("isn't running"), "{run:?}");
    }
    let run = env.cli(&["daemon", "status", "--json"]);
    assert_eq!(run.code, 3);
    assert_eq!(run.json()["outcome"], "not_running");
    assert!(!env.answers());
    assert!(!env.log_file().exists(), "no daemon was spawned");
}

#[test]
fn daemon_run_is_the_daemon_with_its_own_exit_codes() {
    let env = Env::new();
    let daemon = Foreground::start(&env);
    // A second `daemon run` on the same address exits 3: already running (its own meaning).
    let second = Command::new(env!("CARGO_BIN_EXE_betterstudio"))
        .args(["daemon", "run"])
        .envs(env.vars())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .unwrap();
    assert_eq!(second.status.code(), Some(3), "{second:?}");
    daemon.stop();
}

#[test]
fn daemon_the_log_is_user_only_and_holds_no_inputs_or_home_paths() {
    let mut env = Env::new();
    let home = tempfile::tempdir().unwrap();
    env.set("HOME", home.path().as_os_str());
    env.set("USERPROFILE", home.path().as_os_str());
    let mut guard = Started::new(&env);
    let run = env.cli(&["daemon", "start", "--json"]);
    assert_eq!(run.code, 0, "{run:?}");
    guard
        .pids
        .extend(run.json()["pid"].as_u64().map(|p| p as u32));
    let project = connected_project();
    let marker = "input-marker-7f3a";
    let input = format!(r#"{{"path":"Workspace.{marker}"}}"#);
    let run = env.cli(&[
        "op",
        "run",
        "studio.read",
        "--json",
        "--input",
        &input,
        "--project",
        &arg(project.path()),
    ]);
    assert_eq!(run.code, 2, "the fake has no such instance: {run:?}");
    assert!(
        run.stdout.contains("Could not find"),
        "Studio's reply text is in the result: {run:?}"
    );
    env.stop_and_check();

    let log = std::fs::read_to_string(env.log_file()).unwrap();
    assert!(log.contains("betterstudio-daemon: stopped"), "{log}");
    assert!(!log.contains(marker), "no request input in the log: {log}");
    assert!(
        !log.contains("Could not find"),
        "no Studio reply text in the log: {log}"
    );
    let home = home.path().to_string_lossy().into_owned();
    assert!(!log.contains(&home), "no home path in the log: {log}");
    let project = project.path().to_string_lossy().into_owned();
    assert!(!log.contains(&project), "no project path in the log: {log}");

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let file = std::fs::metadata(env.log_file())
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(file & 0o777, 0o600);
        let folder = std::fs::metadata(env.log_folder())
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(folder & 0o777, 0o700);
    }
}

#[test]
fn daemon_start_that_cannot_make_its_log_folder_exits_1_and_starts_nothing() {
    let mut env = Env::new();
    // Something that isn't a folder where the log's folder must go.
    #[cfg(unix)]
    {
        let parent = std::path::Path::new(&env.address)
            .parent()
            .unwrap()
            .to_path_buf();
        let blocker = parent.parent().unwrap().join("blocker");
        std::fs::write(&blocker, "").unwrap();
        env.address = blocker.join("d").join("s.sock").into_os_string();
    }
    #[cfg(windows)]
    {
        let blocker = env.base().join("blocker");
        std::fs::write(&blocker, "").unwrap();
        env.set("LOCALAPPDATA", blocker.as_os_str());
    }
    let run = env.cli(&["daemon", "start", "--json"]);
    assert_eq!(run.code, 1, "{run:?}");
    assert_eq!(run.json()["outcome"], "failed");
    assert_eq!(run.json()["error"]["code"], "internal");
    assert!(!env.answers(), "nothing was started");
}

/// Windows soon gives a finished process's ID to a new one, so a finished fake's ID in one test's
/// log can be another test's `betterstudio` by the time that log's guard runs.
#[test]
fn a_fakes_guard_leaves_another_process_with_the_same_id_running() {
    let env = Env::new();
    let mut guard = Started::new(&env);
    let run = env.cli(&["daemon", "start", "--json"]);
    assert_eq!(run.code, 0, "{run:?}");
    let pid = run.json()["pid"].as_u64().expect("the daemon's pid") as u32;
    guard.pids.push(pid);

    // Another test's fake had this ID and has exited: its `.alive` file is there, unlocked.
    let other = Env::new();
    let log = other.fake.path();
    std::fs::write(format!("{}.{pid}.alive", log.display()), "").unwrap();
    std::fs::write(&log, format!("started\npid {pid}\n")).unwrap();
    drop(other);

    assert!(process_exists(pid), "the guard killed another process");
    assert!(env.answers());
    env.stop_and_check();
}
