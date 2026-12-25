//! Running a program to its end or its time limit, and leaving nothing it started running.
//!
//! [`run`] puts the program in a group that holds everything it starts: a process group on macOS
//! and Linux, a job object on Windows. When the program ends, runs out of time, says too much, uses
//! too much memory or is [stopped](Stop), the whole group is killed. Nothing is asked to stop politely first: a tool's
//! program only reads, so it has nothing to finish, and one that ignores the request would only
//! cost time.
//!
//! The group also ends when this process does, even if it is killed outright: Windows closes the
//! job, and on macOS and Linux a small guard process in the group sees its pipe close.
//!
//! **What this can't promise.** On macOS and Linux a program can leave its group on purpose
//! (`setsid`, `setpgid`). The one that was run is still ended, but not one that it started and that left. The
//! programs run here are BetterStudio's own choice, and none of them does that. A Blender that a file has
//! taken over could, but in macOS's sandbox it can't start another. On Windows nothing can leave the job.

use std::ffi::OsString;
use std::io::{self, Read};
use std::path::PathBuf;
use std::process::{Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use memory::Watched;

mod memory;
#[cfg(unix)]
mod unix;
#[cfg(unix)]
use unix::Group;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows::Group;

/// What the system itself has to be asked for.
#[cfg_attr(target_os = "linux", path = "linux.rs")]
#[cfg_attr(target_os = "macos", path = "macos.rs")]
#[cfg(unix)]
mod system;
#[cfg(windows)]
use windows as system;

#[cfg(feature = "test-support")]
pub use memory::share_only;
pub use memory::{Over, shared_bytes};

/// The longest that a slow start keeps others waiting ([`one_at_a_time`]).
pub const LONGEST_TURN: Duration = Duration::from_millis(500);

/// Runs `opens`, which starts a program or takes a connection, while nothing else that comes through
/// here does.
///
/// macOS can't make a pipe, or take a connection, that is closed to other programs from the start: it
/// is made first and closed to them right after. A program that another thread starts in between
/// keeps a copy for as long as it runs, and then the end of the program the pipe belongs to isn't
/// noticed. So whatever BetterStudio starts next to something else comes through here, one program at
/// a time. Files don't have to: they are closed to other programs from the start. Nor do the sockets
/// that a program makes for itself before it starts anything.
///
/// A start can take long, as on a disk that has to wake up. Others wait for it only [`LONGEST_TURN`].
/// That is enough: its own pipes are made and closed to others first, and then macOS copies the open
/// files, before it looks at the program's file. What is opened later isn't among them. Only a start
/// that is held up for that long before the copy could still get another one's file.
///
/// On Windows it just runs `opens`: the standard library sees to it there.
pub fn one_at_a_time<T>(opens: impl FnOnce() -> T) -> T {
    #[cfg(unix)]
    let _turn = unix::Turn::take();
    opens()
}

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
    /// The most memory it and what it starts may use, in bytes. With a limit it also counts for what
    /// all programs with one may use [together](shared_bytes). More of either stops it. `None` isn't
    /// looked at.
    pub memory_bytes: Option<u64>,
}

/// Asks for a run to be stopped, from another thread. Its clones are one and the same, and the
/// first reason given stays.
#[derive(Debug, Clone, Default)]
pub struct Stop(Arc<OnceLock<(&'static str, Instant)>>);

impl Stop {
    /// Asks for the stop, saying why: a snake_case word for programs.
    pub fn ask(&self, why: &'static str) {
        let _ = self.0.set((why, Instant::now()));
    }

    /// Why it was asked for, once it was.
    pub fn asked(&self) -> Option<&'static str> {
        self.0.get().map(|(why, _)| *why)
    }

    /// When it was asked for, once it was.
    pub fn asked_at(&self) -> Option<Instant> {
        self.0.get().map(|(_, when)| *when)
    }
}

/// How a program ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ended {
    /// It exited by itself.
    Exited(ExitStatus),
    /// It was still running at its time limit, so it was stopped.
    TimedOut,
    /// [`Stop`] asked for it while it was running, so it was stopped.
    Stopped,
    /// It wrote more to stdout than it may, so it was stopped.
    TooMuchOutput,
    /// It used more memory than it may, so it was stopped.
    TooMuchMemory(Over),
    /// It ran, but how it ended or all it wrote to stdout couldn't be learned, so there is no
    /// result to rely on. Something that isn't in its group holds its stdout open: a program that
    /// left the group or, on macOS, one that this process started without [its turn](one_at_a_time).
    Lost,
}

/// A program that has ended.
#[derive(Debug)]
pub struct Finished {
    /// How it ended.
    pub ended: Ended,
    /// What it wrote to stdout, up to the limit. All of it when it [exited](Ended::Exited); it can
    /// be empty when it was stopped or its output was lost.
    pub stdout: Vec<u8>,
    /// The last 8 KiB of what it wrote to stderr.
    pub stderr: Vec<u8>,
    /// Whether the program and everything it started was seen to be gone. `false` means the OS
    /// didn't confirm it in time, so something may still be running.
    pub all_gone: bool,
}

/// Runs `command` until it exits or reaches a limit, then kills whatever it left running. Its
/// stdin is empty, and its stdout and stderr are captured. Returns by `limits.ends` plus
/// [`STOP_TIME`], unless starting it takes longer than that: a start can't be cut short, and it may
/// first wait for others ([`one_at_a_time`]). An error means the program never started.
///
/// Of this process's environment it gets only the variables in [`PASSED_ON`], because the rest can
/// hold secrets such as tokens. `command`'s own `env` calls count on top of that. Unless `command`
/// sets one, it runs in the system's folder, not in whatever folder this process was started in.
pub fn run(command: Command, limits: Limits) -> io::Result<Finished> {
    run_until(command, limits, &Stop::default())
}

/// As [`run`], but `stop` can end it early, just as its time limit does. Then it returns within
/// [`STOP_TIME`] of being asked, once it has started.
pub fn run_until(command: Command, limits: Limits, stop: &Stop) -> io::Result<Finished> {
    run_watched(command, limits, stop, |_| {})
}

/// As [`run_until`], and `watch` gets what the program writes to stdout as it comes, in pieces of
/// any size, so it can ask for the stop when it sees something. It must be quick and not panic: the
/// output is lost if it does, or if it is still busy a moment after the program has ended.
pub fn run_watched(
    mut command: Command,
    limits: Limits,
    stop: &Stop,
    watch: impl FnMut(&[u8]) + Send + 'static,
) -> io::Result<Finished> {
    clean_start(&mut command);
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    let mut group = Group::start(command, limits.ends)?;
    #[cfg(windows)]
    let mut group = Group::start(command, limits.ends, limits.memory_bytes)?;
    let watched = limits.memory_bytes.map(Watched::new);
    let stdout = group.child().stdout.take().expect("stdout is piped");
    let stderr = group.child().stderr.take().expect("stderr is piped");
    let (stdout, too_much) = read_up_to(stdout, limits.stdout_bytes, watch);
    let stderr = read_tail(stderr);

    let ended = loop {
        // The limits come first: at the time limit the guard may kill the program too, and that
        // must not read as a crash.
        if too_much.try_recv().is_ok() {
            break Ended::TooMuchOutput;
        }
        let Ok(status) = group.child().try_wait() else {
            break Ended::Lost;
        };
        if Instant::now() >= limits.ends {
            break status
                .filter(ExitStatus::success)
                .map_or(Ended::TimedOut, Ended::Exited);
        }
        // One that was refused more memory may have failed because of it.
        if !status.is_some_and(|status| status.success())
            && let Some(over) = watched.as_ref().and_then(|w| w.uses(group.memory()))
        {
            break Ended::TooMuchMemory(over);
        }
        if let Some(status) = status {
            break Ended::Exited(status);
        }
        if stop.asked().is_some() {
            break Ended::Stopped;
        }
        thread::sleep(POLL);
    };
    let all_gone = group.end();
    drop(watched);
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
        Ended::Exited(status) if status.success() && stdout.is_none() => Ended::Lost,
        ended => ended,
    };
    Ok(Finished {
        ended,
        all_gone: all_gone && stdout.is_some() && stderr.is_some(),
        stdout: stdout.unwrap_or_default(),
        stderr: stderr.unwrap_or_default(),
    })
}

/// What to say of a program that a signal ended, if one did that others send: the system when memory runs
/// out, or a person. BetterStudio's own kills don't end up as an exit, and a program that breaks down ends
/// by other signals than these. But a program can also send them to itself, so this says nothing of who did
/// it, nor of what the program was given.
pub fn ended_by_a_signal(status: ExitStatus) -> Option<&'static str> {
    #[cfg(unix)]
    {
        const SIGHUP: i32 = 1;
        const SIGINT: i32 = 2;
        const SIGQUIT: i32 = 3;
        const SIGKILL: i32 = 9;
        const SIGTERM: i32 = 15;
        match std::os::unix::process::ExitStatusExt::signal(&status)? {
            SIGKILL => Some(
                "was killed, and nothing shows by what. This computer does that when its memory runs \
                 out: if it may have, close other programs before trying again",
            ),
            SIGHUP | SIGINT | SIGQUIT | SIGTERM => {
                Some("was told to stop by a signal, and nothing shows what sent it")
            }
            _ => None,
        }
    }
    #[cfg(windows)]
    {
        let _ = status;
        None
    }
}

/// The program this process runs, however it was started: for work that is to be held to limits from
/// outside, by [`run`]ning this one again.
pub fn this_program() -> io::Result<PathBuf> {
    if cfg!(target_os = "linux") {
        // Also right after an update has put another one in its place.
        Ok("/proc/self/exe".into())
    } else {
        std::env::current_exe()
    }
}

/// The environment variables a program gets from this process: what programs need to find their own
/// files and folders and to show text. Compared without case on Windows.
pub const PASSED_ON: &[&str] = &[
    "PATH",
    "HOME",
    "USER",
    "LOGNAME",
    "LANG",
    "LC_ALL",
    "LC_CTYPE",
    "TZ",
    "TMPDIR",
    "TEMP",
    "TMP",
    // Windows.
    "SystemRoot",
    "SystemDrive",
    "windir",
    "ComSpec",
    "PATHEXT",
    "USERNAME",
    "USERPROFILE",
    "HOMEDRIVE",
    "HOMEPATH",
    "APPDATA",
    "LOCALAPPDATA",
    "ProgramData",
    "ProgramFiles",
    "ProgramFiles(x86)",
    "CommonProgramFiles",
    "NUMBER_OF_PROCESSORS",
    "PROCESSOR_ARCHITECTURE",
];

fn clean_start(command: &mut Command) {
    let own = command.get_envs();
    let own: Vec<(OsString, Option<OsString>)> = own
        .map(|(name, value)| (name.to_owned(), value.map(ToOwned::to_owned)))
        .collect();
    command.env_clear();
    command.envs(std::env::vars_os().filter(|(name, _)| {
        PASSED_ON.iter().any(|passed| {
            if cfg!(windows) {
                name.eq_ignore_ascii_case(passed)
            } else {
                name == passed
            }
        })
    }));
    for (name, value) in own {
        match value {
            Some(value) => command.env(name, value),
            None => command.env_remove(name),
        };
    }
    if command.get_current_dir().is_none() {
        if cfg!(windows) {
            if let Some(system) = std::env::var_os("SystemRoot") {
                command.current_dir(system);
            }
        } else {
            command.current_dir("/");
        }
    }
}

/// Reads `from` to its end on a thread, keeping at most `most` bytes. The second channel hears
/// once there was more than that; the rest is read and dropped, so the program is never blocked.
fn read_up_to(
    mut from: impl Read + Send + 'static,
    most: usize,
    mut watch: impl FnMut(&[u8]) + Send + 'static,
) -> (Receiver<Vec<u8>>, Receiver<()>) {
    let (send, kept) = mpsc::channel();
    let (warn, too_much) = mpsc::channel();
    thread::spawn(move || {
        let mut bytes = Vec::new();
        let mut chunk = [0; 8192];
        let ended_well = loop {
            let room = chunk.len().min(most - bytes.len());
            if room == 0 {
                break true;
            }
            match from.read(&mut chunk[..room]) {
                Ok(0) => break true,
                Ok(n) => {
                    bytes.extend_from_slice(&chunk[..n]);
                    watch(&chunk[..n]);
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(_) => break false,
            }
        };
        let more = ended_well && matches!(from.read(&mut [0]), Ok(1));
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
