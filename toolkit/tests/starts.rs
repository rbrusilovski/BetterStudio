//! No program keeps files that belong to another one started at the same moment. On macOS a new pipe
//! is open to other programs until it is marked. Linux makes it closed to them at once, so here the
//! first test makes such a file itself, and the second can only fail on macOS.
//!
//! Alone in its own program, because each child lists what it got: any other test that starts one
//! without taking its turn would show up here too.
#![cfg(unix)]

use std::fs::File;
use std::os::fd::AsRawFd;
use std::process::{Command, Stdio};
use std::sync::{Mutex, PoisonError, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use betterstudio_toolkit::process::{Ended, LONGEST_TURN, Limits, one_at_a_time, run};
use rustix::io::{FdFlags, fcntl_dupfd_cloexec, fcntl_setfd};

/// Held by each test: the first one's file would show up in the second.
static ALONE: Mutex<()> = Mutex::new(());

/// How many files `ls` said it has open.
fn listed(said: &[u8]) -> usize {
    let files = String::from_utf8_lossy(said).split_whitespace().count();
    assert!(files > 0, "it lists at least its own");
    files
}

/// How many files a tool's program has open.
fn open_in_a_tool() -> usize {
    listed(&said_by_a_tool())
}

/// The numbers of the files that a tool's program has open.
fn said_by_a_tool() -> Vec<u8> {
    let mut command = Command::new("/bin/ls");
    command.arg("/dev/fd/");
    let limits = Limits {
        ends: Instant::now() + Duration::from_secs(60),
        stdout_bytes: 64 * 1024,
        memory_bytes: None,
    };
    let ran = run(command, limits).expect("run ls");
    assert!(
        matches!(ran.ended, Ended::Exited(status) if status.success()),
        "{ran:?}"
    );
    ran.stdout
}

/// The same for a program started as the adapters start theirs.
fn open_in_a_server() -> usize {
    let mut command = Command::new("/bin/ls");
    command
        .arg("/dev/fd/")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let child = one_at_a_time(|| command.spawn()).expect("start ls");
    listed(&child.wait_with_output().expect("run ls").stdout)
}

/// What happens by chance on macOS, made to happen: a file that isn't closed to other programs yet
/// when a tool starts.
#[test]
fn a_tool_gets_nothing_that_another_start_is_just_opening() {
    let _alone = ALONE.lock().unwrap_or_else(PoisonError::into_inner);
    let alone = open_in_a_tool();
    let (opened, wait) = mpsc::channel();
    let other = thread::spawn(move || {
        let since = Instant::now();
        one_at_a_time(|| {
            let pipe = File::open("/dev/null").unwrap();
            fcntl_setfd(&pipe, FdFlags::empty()).unwrap();
            opened.send(()).unwrap();
            thread::sleep(LONGEST_TURN / 4);
            fcntl_setfd(&pipe, FdFlags::CLOEXEC).unwrap();
            // Whether this thread was held up for so long that its turn was over.
            (pipe, since.elapsed() >= LONGEST_TURN)
        })
    });
    wait.recv().unwrap();
    let got = open_in_a_tool();
    let (_pipe, held_up) = other.join().unwrap();
    assert!(got == alone || held_up, "it got the other one's file");
}

const GIVEN: &str = "BETTERSTUDIO_TEST_GIVEN";

/// Not a test: what [`a_tool_gets_nothing_that_this_process_was_started_with`] starts.
#[test]
fn started_with_a_file() {
    let Ok(number) = std::env::var(GIVEN) else {
        return;
    };
    let is_there = |said: &[u8]| {
        String::from_utf8_lossy(said)
            .split_whitespace()
            .any(|open| open == number)
    };
    let mut command = Command::new("/bin/ls");
    let without_the_toolkit = command.arg("/dev/fd/").output().unwrap();
    assert!(is_there(&without_the_toolkit.stdout), "it was given");
    let said = said_by_a_tool();
    assert!(!is_there(&said), "{}", String::from_utf8_lossy(&said));
}

/// Whoever starts BetterStudio may leave a connection of its own open to it. A program in a sandbox could
/// use that too.
#[test]
fn a_tool_gets_nothing_that_this_process_was_started_with() {
    let _alone = ALONE.lock().unwrap_or_else(PoisonError::into_inner);
    let file = fcntl_dupfd_cloexec(File::open("/dev/null").unwrap(), 140).unwrap();
    fcntl_setfd(&file, FdFlags::empty()).unwrap();
    let mut again = Command::new(std::env::current_exe().unwrap());
    again.args(["--exact", "started_with_a_file"]);
    again.env(GIVEN, file.as_raw_fd().to_string());
    let ran = one_at_a_time(|| again.stdout(Stdio::piped()).spawn()).unwrap();
    let ran = ran.wait_with_output().unwrap();
    let said = String::from_utf8_lossy(&ran.stdout);
    assert!(ran.status.success() && said.contains("1 passed"), "{said}");
}

/// A start can take long, as on a disk that has to wake up. This one goes on until the tool has run.
#[test]
fn a_tool_doesnt_wait_for_a_slow_start_to_end() {
    let _alone = ALONE.lock().unwrap_or_else(PoisonError::into_inner);
    let (begun, wait) = mpsc::channel();
    let (ran, done) = mpsc::channel();
    let slow = thread::spawn(move || {
        one_at_a_time(|| {
            begun.send(()).unwrap();
            done.recv_timeout(Duration::from_secs(30)).is_ok()
        })
    });
    wait.recv().unwrap();
    open_in_a_tool();
    // Fails if the slow one has given up.
    let _ = ran.send(());
    assert!(slow.join().unwrap(), "the tool waited for it to end");
}

/// The real thing, on macOS: without turns, 1 of 760 programs got another one's pipe on GitHub's Mac.
/// It takes the 3,640 here to see it nearly every time.
#[test]
fn programs_started_side_by_side_get_nothing_of_each_other() {
    let _alone = ALONE.lock().unwrap_or_else(PoisonError::into_inner);
    let ways: [(fn() -> usize, usize); 2] = [(open_in_a_server, 300), (open_in_a_tool, 10)];
    let ways = ways.map(|(open, times)| (open, times, open()));
    let got: usize = thread::scope(|scope| {
        let threads: Vec<_> = (0..16)
            .map(|at| {
                let (open, times, alone) = ways[usize::from(at % 4 == 0)];
                scope.spawn(move || (0..times).filter(|_| open() != alone).count())
            })
            .collect();
        threads.into_iter().map(|all| all.join().unwrap()).sum()
    });
    assert_eq!(got, 0, "of 3,640 programs that got another one's files");
}
