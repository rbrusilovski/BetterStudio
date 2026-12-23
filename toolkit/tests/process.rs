//! A program run by the toolkit ends by its limit and leaves nothing running, whatever it does.
//! What happens when the daemon itself is killed is tested in `sdk/cli/tests/tools.rs`.

use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use betterstudio_toolkit::process::{
    Ended, Finished, Limits, Over, STOP_TIME, Stop, run, run_until, run_watched,
};

fn stubborn(args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_betterstudio-toolkit-stubborn"));
    command.args(args);
    command
}

fn within(limit: Duration, args: &[&str]) -> Finished {
    let limits = Limits {
        ends: Instant::now() + limit,
        stdout_bytes: 100_000,
        memory_bytes: None,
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
fn a_program_that_is_stopped_is_gone_with_the_second_one_it_started() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("pids");
    let stop = Stop::default();
    std::thread::scope(|scope| {
        let running = scope.spawn(|| {
            let limits = Limits {
                ends: Instant::now() + LONG,
                stdout_bytes: 100_000,
                memory_bytes: None,
            };
            run_until(stubborn(&["hang", file.to_str().unwrap()]), limits, &stop).unwrap()
        });
        let started = Instant::now();
        while !file.exists() {
            assert!(started.elapsed() < LONG, "the program never started");
            std::thread::sleep(Duration::from_millis(10));
        }
        let asked = Instant::now();
        stop.ask("no_longer_wanted");
        stop.ask("too_late");
        let finished = running.join().unwrap();
        assert!(asked.elapsed() < STOP_TIME, "{:?}", asked.elapsed());
        assert_eq!(finished.ended, Ended::Stopped);
        assert!(finished.all_gone);
    });
    assert_eq!(stop.asked(), Some("no_longer_wanted"));
    for pid in pids(&file) {
        assert!(!running(&pid), "{pid} is still running");
    }
}

#[test]
fn a_program_can_be_stopped_by_what_it_writes() {
    let limits = || Limits {
        ends: Instant::now() + LONG,
        stdout_bytes: 1 << 30,
        memory_bytes: None,
    };
    let stop = Stop::default();
    let seen = stop.clone();
    // It would write until its limit.
    let finished = run_watched(stubborn(&["flood"]), limits(), &stop, move |piece| {
        assert!(!piece.is_empty());
        seen.ask("seen");
    })
    .unwrap();
    assert_eq!(finished.ended, Ended::Stopped);
    // It is shown all that is kept.
    let (send, pieces) = std::sync::mpsc::channel();
    let say = stubborn(&["say", "50000"]);
    let finished = run_watched(say, limits(), &Stop::default(), move |piece| {
        send.send(piece.to_vec()).unwrap();
    })
    .unwrap();
    assert_eq!(finished.stdout.len(), 50_000);
    assert_eq!(
        pieces.iter().flatten().collect::<Vec<u8>>(),
        finished.stdout
    );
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
        memory_bytes: None,
    };
    let err = run(Command::new("betterstudio-no-such-program"), limits).unwrap_err();
    assert_eq!(err.kind(), std::io::ErrorKind::NotFound);
}

/// The answer must never be the half that came through, or nothing, and look whole.
#[cfg(unix)]
#[test]
fn output_that_isnt_read_to_its_end_is_not_a_result() {
    let started = Instant::now();
    let finished = within(LONG, &["escape"]);
    assert_eq!(finished.ended, Ended::Lost, "{finished:?}");
    assert!(!finished.all_gone, "what holds the output still runs");
    assert!(started.elapsed() < STOP_TIME, "{:?}", started.elapsed());
}

/// Each round kills a group in which something is just starting something else, at another moment.
/// A program that slipped through would go on adding to its file.
#[test]
fn programs_that_keep_starting_others_are_all_gone() {
    let dir = tempfile::tempdir().unwrap();
    let files: Vec<_> = (0..40)
        .map(|n| dir.path().join(format!("round-{n}")))
        .collect();
    for (n, file) in files.iter().enumerate() {
        let ms = (n * 3 + 20).to_string();
        let finished = within(LONG, &["relay", &ms, file.to_str().unwrap()]);
        assert!(
            matches!(finished.ended, Ended::Exited(status) if status.success()),
            "{finished:?}"
        );
        assert!(finished.all_gone, "round {n}");
    }
    let sizes = || -> Vec<u64> {
        let size = |file| std::fs::metadata(file).map_or(0, |found| found.len());
        files.iter().map(size).collect()
    };
    let before = sizes();
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(sizes(), before, "something still runs");
    assert!(
        before.iter().sum::<u64>() > 40,
        "the relays ran: {before:?}"
    );
}

#[test]
fn a_program_gets_no_secrets_and_no_folder_from_this_process() {
    // What cargo sets for this test stands in for a secret.
    assert!(std::env::var_os("CARGO_MANIFEST_DIR").is_some());
    let mut command = stubborn(&["env"]);
    command.env("GIVEN_BY_THE_TOOL", "1");
    let limits = Limits {
        ends: Instant::now() + LONG,
        stdout_bytes: 100_000,
        memory_bytes: None,
    };
    let finished = run(command, limits).unwrap();
    let said = String::from_utf8(finished.stdout).unwrap();
    let mut lines: Vec<&str> = said.lines().collect();
    let folder = lines.pop().unwrap();
    assert_ne!(Path::new(folder), std::env::current_dir().unwrap());
    let has = |name: &str| lines.iter().any(|line| line.eq_ignore_ascii_case(name));
    assert!(has("PATH") && has("GIVEN_BY_THE_TOOL"), "{lines:?}");
    assert!(!has("CARGO_MANIFEST_DIR"), "{lines:?}");
}

/// Not even as a dead entry, which would stay until the daemon exits, one for each run.
#[cfg(unix)]
#[test]
fn a_big_program_is_gone_altogether() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("pids");
    let finished = within(Duration::from_secs(3), &["big", file.to_str().unwrap()]);
    assert_eq!(finished.ended, Ended::TimedOut);
    assert!(finished.all_gone);
    let first = &pids(&file)[0];
    let out = Command::new("ps")
        .args(["-o", "stat=", "-p", first])
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "");
}

#[test]
fn a_program_that_uses_too_much_memory_is_stopped() {
    // By itself, and through one that it started.
    for mode in ["eat", "eat-second"] {
        let started = Instant::now();
        let limits = Limits {
            ends: started + LONG,
            stdout_bytes: 1000,
            memory_bytes: Some(200 << 20),
        };
        let finished = run(stubborn(&[mode]), limits).unwrap();
        assert_eq!(finished.ended, Ended::TooMuchMemory(Over::Own), "{mode}");
        assert!(finished.all_gone, "{mode}");
        assert!(started.elapsed() < LONG / 2, "{mode}");
    }
}

#[test]
fn a_program_within_its_memory_isnt_stopped() {
    let limits = Limits {
        ends: Instant::now() + LONG,
        stdout_bytes: 1000,
        memory_bytes: Some(200 << 20),
    };
    let finished = run(stubborn(&["say", "5"]), limits).unwrap();
    assert!(matches!(finished.ended, Ended::Exited(status) if status.success()));
}
