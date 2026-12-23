//! A program run by the toolkit ends by its limit and leaves nothing running, whatever it does.
//! What happens when the daemon itself is killed is tested in `sdk/cli/tests/tools.rs`.

use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use betterstudio_toolkit::process::{Ended, Finished, Limits, STOP_TIME, run};

fn stubborn(args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_betterstudio-toolkit-stubborn"));
    command.args(args);
    command
}

fn within(limit: Duration, args: &[&str]) -> Finished {
    let limits = Limits {
        ends: Instant::now() + limit,
        stdout_bytes: 100_000,
    };
    run(stubborn(args), limits).expect("the program starts")
}

const LONG: Duration = Duration::from_secs(20);

fn running(pid: &str) -> bool {
    if cfg!(windows) {
        let filter = format!("PID eq {pid}");
        let out = Command::new("tasklist")
            .args(["/FI", &filter, "/NH", "/FO", "CSV"])
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout).contains(&format!("\"{pid}\""))
    } else {
        // A dead process nobody has waited for yet (`Z`) isn't running.
        let out = Command::new("ps")
            .args(["-o", "stat=", "-p", pid])
            .stderr(Stdio::null())
            .output()
            .unwrap();
        let state = String::from_utf8_lossy(&out.stdout).trim().to_string();
        !state.is_empty() && !state.starts_with('Z')
    }
}

/// Both process IDs the program wrote, checked to be two.
fn pids(file: &Path) -> Vec<String> {
    let text = std::fs::read_to_string(file).expect("the program wrote its process IDs");
    let pids: Vec<String> = text.split(' ').map(str::to_string).collect();
    assert_eq!(pids.len(), 2, "{text}");
    pids
}

#[test]
fn a_program_that_hangs_is_gone_with_the_second_one_it_started() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("pids");
    let limit = Duration::from_secs(2);
    let started = Instant::now();
    let finished = within(limit, &["hang", file.to_str().unwrap()]);
    let took = started.elapsed();
    assert_eq!(finished.ended, Ended::TimedOut);
    assert!(finished.all_gone);
    assert!(took >= limit && took < limit + STOP_TIME, "{took:?}");
    for pid in pids(&file) {
        assert!(!running(&pid), "{pid} is still running");
    }
}

#[test]
fn a_program_that_exits_doesnt_leave_the_one_it_started() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("pids");
    let started = Instant::now();
    let finished = within(LONG, &["leave", file.to_str().unwrap()]);
    assert!(
        matches!(finished.ended, Ended::Exited(status) if status.success()),
        "{finished:?}"
    );
    // The one left behind held stdout open, and neither lost the answer nor held it up.
    assert_eq!(finished.stdout, b"left");
    assert!(finished.all_gone);
    assert!(started.elapsed() < LONG, "{:?}", started.elapsed());
    for pid in pids(&file) {
        assert!(!running(&pid), "{pid} is still running");
    }
}

#[test]
fn what_a_program_says_and_how_it_exits_are_kept() {
    let said = within(LONG, &["say", "100000"]);
    assert!(matches!(said.ended, Ended::Exited(status) if status.success()));
    assert_eq!(said.stdout.len(), 100_000, "exactly the limit is allowed");

    let crashed = within(LONG, &["crash"]);
    assert!(matches!(crashed.ended, Ended::Exited(status) if status.code() == Some(3)));
    assert_eq!(String::from_utf8_lossy(&crashed.stderr).trim(), "it broke");
}

#[test]
fn a_program_that_says_too_much_is_stopped() {
    let started = Instant::now();
    for args in [&["flood"][..], &["say", "100001"]] {
        let finished = within(LONG, args);
        assert_eq!(finished.ended, Ended::TooMuchOutput, "{args:?}");
        assert_eq!(finished.stdout.len(), 100_000);
        assert!(finished.all_gone);
    }
    assert!(started.elapsed() < LONG, "{:?}", started.elapsed());
}

#[test]
fn a_program_that_isnt_there_is_an_error() {
    let limits = Limits {
        ends: Instant::now() + LONG,
        stdout_bytes: 1,
    };
    let err = run(Command::new("betterstudio-no-such-program"), limits).unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::NotFound);
}
