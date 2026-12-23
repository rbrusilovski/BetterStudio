//! Running a program to its end or its time limit, and leaving nothing it started running.
//!
//! [`run`] puts the program in a group that holds everything it starts: a process group on macOS
//! and Linux, a job object on Windows. When the program ends, runs out of time or says too much,
//! the whole group is killed. Nothing is asked to stop politely first: a tool's program only
//! reads, so it has nothing to finish, and one that ignores the request would only cost time.
//!
//! The group also ends when this process does, even if it is killed outright: Windows closes the
//! job, and on macOS and Linux a small guard process in the group sees its pipe close.
//!
//! **What this can't promise.** On macOS and Linux a program can leave its group on purpose
//! (`setsid`, `setpgid`), and then it isn't found. The programs run here are BetterStudio's own
//! choice, and none of them does that. On Windows nothing can leave the job.

use std::io::{self, Read};
use std::process::{Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

#[cfg(unix)]
mod unix;
#[cfg(unix)]
use unix::Group;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows::Group;

/// How long [`run`] may take past its time limit, at most: killing the group, seeing it gone and
/// reading what the program had already said.
pub const STOP_TIME: Duration = Duration::from_secs(4);

/// How long to wait for a killed group to be gone.
const GONE_WAIT: Duration = Duration::from_secs(2);

/// How long to wait for the end of a killed program's output.
const OUTPUT_WAIT: Duration = Duration::from_secs(1);

/// How often to look whether the program has ended.
const POLL: Duration = Duration::from_millis(10);

/// How much of the end of stderr is kept.
const STDERR_TAIL: usize = 8 * 1024;

/// How far a program may go.
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// When it is stopped.
    pub ends: Instant,
    /// The most it may write to stdout, in bytes. More stops it.
    pub stdout_bytes: usize,
}

/// How a program ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ended {
    /// It exited by itself.
    Exited(ExitStatus),
    /// It was still running at its time limit, so it was stopped.
    TimedOut,
    /// It wrote more to stdout than it may, so it was stopped.
    TooMuchOutput,
}

/// A program that has ended.
#[derive(Debug)]
pub struct Finished {
    /// How it ended.
    pub ended: Ended,
    /// What it wrote to stdout, up to the limit.
    pub stdout: Vec<u8>,
    /// The last 8 KiB of what it wrote to stderr.
    pub stderr: Vec<u8>,
    /// Whether the program and everything it started was seen to be gone. `false` means the OS
    /// didn't confirm it in time, so something may still be running.
    pub all_gone: bool,
}

/// Runs `command` until it exits or reaches a limit, then kills whatever it left running. Its
/// stdin is empty, and its stdout and stderr are captured. Returns by `limits.ends` plus
/// [`STOP_TIME`]. An error means the program never started.
pub fn run(mut command: Command, limits: Limits) -> io::Result<Finished> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut group = Group::start(command, limits.ends)?;
    let stdout = group.child().stdout.take().expect("stdout is piped");
    let stderr = group.child().stderr.take().expect("stderr is piped");
    let (stdout, too_much) = read_up_to(stdout, limits.stdout_bytes);
    let stderr = read_tail(stderr);

    let ended = loop {
        // The limits come first: at the time limit the guard may kill the program too, and that
        // must not read as a crash.
        if too_much.try_recv().is_ok() {
            break Ended::TooMuchOutput;
        }
        let status = group.child().try_wait()?;
        if Instant::now() >= limits.ends {
            break status
                .filter(ExitStatus::success)
                .map_or(Ended::TimedOut, Ended::Exited);
        }
        if let Some(status) = status {
            break Ended::Exited(status);
        }
        thread::sleep(POLL);
    };
    let all_gone = group.end();
    // Everything that held the pipes is dead, so both readers are at their end. Waiting a limited
    // time keeps a program that left its group from holding this up.
    let said = Instant::now() + OUTPUT_WAIT;
    let rest = |from: Receiver<Vec<u8>>| {
        from.recv_timeout(said.saturating_duration_since(Instant::now()))
            .ok()
    };
    let (stdout, stderr) = (rest(stdout), rest(stderr));
    // It may have exited between writing too much and being seen to.
    let ended = match ended {
        Ended::Exited(_) if too_much.try_recv().is_ok() => Ended::TooMuchOutput,
        ended => ended,
    };
    Ok(Finished {
        ended,
        all_gone: all_gone && stdout.is_some() && stderr.is_some(),
        stdout: stdout.unwrap_or_default(),
        stderr: stderr.unwrap_or_default(),
    })
}

/// Reads `from` to its end on a thread, keeping at most `most` bytes. The second channel hears
/// once there was more than that; the rest is read and dropped, so the program is never blocked.
fn read_up_to(
    mut from: impl Read + Send + 'static,
    most: usize,
) -> (Receiver<Vec<u8>>, Receiver<()>) {
    let (send, kept) = mpsc::channel();
    let (warn, too_much) = mpsc::channel();
    thread::spawn(move || {
        let mut bytes = Vec::new();
        let more = from
            .by_ref()
            .take(most as u64)
            .read_to_end(&mut bytes)
            .is_ok()
            && matches!(from.read(&mut [0]), Ok(1));
        if more {
            let _ = warn.send(());
            let _ = io::copy(&mut from, &mut io::sink());
        }
        let _ = send.send(bytes);
    });
    (kept, too_much)
}

/// Reads `from` to its end on a thread, keeping the last [`STDERR_TAIL`] bytes.
fn read_tail(mut from: impl Read + Send + 'static) -> Receiver<Vec<u8>> {
    let (send, kept) = mpsc::channel();
    thread::spawn(move || {
        let mut tail = Vec::new();
        let mut chunk = [0; 4096];
        while let Ok(n @ 1..) = from.read(&mut chunk) {
            tail.extend_from_slice(&chunk[..n]);
            let extra = tail.len().saturating_sub(STDERR_TAIL);
            tail.drain(..extra);
        }
        let _ = send.send(tail);
    });
    kept
}
