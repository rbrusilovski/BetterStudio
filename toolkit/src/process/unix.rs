//! macOS and Linux: a process group with a guard in it.
//!
//! The guard is `/bin/sh`, reading a pipe that only this process can write to. It starts first and
//! leads the group, and the program joins it, which gives three things. When this process dies,
//! however it dies, the pipe closes and the guard kills the group. If the pipe stays open anyway,
//! the guard kills the group a little after the time limit. And because the guard isn't waited for
//! until the group has been killed, the group's ID can't have passed to another program.

use std::io;
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::thread;
use std::time::Instant;

use rustix::io::Errno;
use rustix::process::{Pid, Signal, kill_process_group, test_kill_process_group};

use super::{GONE_WAIT, POLL};

/// Waits for the pipe to close, or for `$1` seconds, and then kills its own group. It ignores the
/// polite signals, so a program that sends one to its group doesn't lose its guard.
const GUARD: &str = "trap '' HUP INT TERM
(/bin/sleep \"$1\"; kill -KILL 0) &
read -r line
kill -KILL 0";

/// How long after the time limit the guard acts by itself, in seconds. [`super::run`] kills the
/// group at the limit, so this is only for when it can't.
const GUARD_LATER: u64 = 2;

pub(super) struct Group {
    id: Pid,
    guard: Child,
    child: Child,
    ended: bool,
}

impl Group {
    /// Starts the guard, then `command` in its group.
    pub(super) fn start(mut command: Command, ends: Instant) -> io::Result<Self> {
        // On macOS a new pipe can be inherited by a program another thread starts at that moment,
        // which would keep a guard's pipe open. One start at a time keeps that from happening
        // between two tools; the guard's own time limit covers the rest.
        static STARTS: Mutex<()> = Mutex::new(());
        let _one = STARTS
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());

        let seconds = ends.saturating_duration_since(Instant::now()).as_secs() + 1 + GUARD_LATER;
        let mut guard = Command::new("/bin/sh")
            .args(["-c", GUARD, "betterstudio-guard", &seconds.to_string()])
            .env_clear()
            .current_dir("/")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0)
            .spawn()?;
        let id = Pid::from_child(&guard);
        match command.process_group(id.as_raw_nonzero().get()).spawn() {
            Ok(child) => Ok(Self {
                id,
                guard,
                child,
                ended: false,
            }),
            Err(err) => {
                let _ = kill_process_group(id, Signal::KILL);
                let _ = guard.wait();
                Err(err)
            }
        }
    }

    pub(super) fn child(&mut self) -> &mut Child {
        &mut self.child
    }

    /// Kills everything in the group and waits until it is gone. `false` if that couldn't be
    /// confirmed in time.
    pub(super) fn end(&mut self) -> bool {
        if self.ended {
            return true;
        }
        self.ended = true;
        let _ = kill_process_group(self.id, Signal::KILL);
        let deadline = Instant::now() + GONE_WAIT;
        loop {
            let reaped = [&mut self.child, &mut self.guard]
                .into_iter()
                .all(|child| matches!(child.try_wait(), Ok(Some(_))));
            let group = test_kill_process_group(self.id);
            if reaped && group == Err(Errno::SRCH) {
                return true;
            }
            if Instant::now() >= deadline {
                // macOS answers "not permitted" for a group of only dead processes nobody has
                // waited for yet.
                return reaped && group == Err(Errno::PERM);
            }
            thread::sleep(POLL);
        }
    }
}

impl Drop for Group {
    fn drop(&mut self) {
        self.end();
    }
}
