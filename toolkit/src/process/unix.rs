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
use rustix::process::{Pid, Signal, kill_process_group};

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
    ///
    /// It kills again on every pass: macOS signals a copy of the group's list, so a program that is
    /// just then starting another can be missed. That is safe because the guard isn't waited for
    /// until the end: dead or not, it keeps the group's ID from passing to anyone else.
    pub(super) fn end(&mut self) -> bool {
        if self.ended {
            return true;
        }
        self.ended = true;
        let deadline = Instant::now() + GONE_WAIT;
        let gone = loop {
            let killed = kill_process_group(self.id, Signal::KILL);
            if all_dead(self.id, killed) {
                break true;
            }
            if Instant::now() >= deadline {
                break false;
            }
            thread::sleep(POLL);
        };
        for child in [&mut self.child, &mut self.guard] {
            let _ = child.try_wait();
        }
        gone
    }
}

/// Whether nothing in the group runs any more. The dead nobody has waited for yet still belong to
/// it: the guard always, and whatever a program left behind until the system gets to it, which in
/// some containers is seconds later or never.
#[cfg(target_os = "linux")]
fn all_dead(group: Pid, _killed: Result<(), Errno>) -> bool {
    let Ok(processes) = std::fs::read_dir("/proc") else {
        return false;
    };
    let group = group.as_raw_nonzero().to_string();
    !processes.flatten().any(|process| {
        let is_process = process.file_name().as_encoded_bytes()[0].is_ascii_digit();
        // "<pid> (<name>) <state> <parent> <group> …", where the name can hold anything.
        let stat = is_process.then(|| std::fs::read(process.path().join("stat")));
        let Some(Ok(stat)) = stat else { return false };
        let stat = String::from_utf8_lossy(&stat);
        let mut fields = stat.rsplit(')').next().unwrap_or_default().split(' ');
        let state = fields.nth(1).unwrap_or_default();
        fields.nth(1) == Some(&group) && !matches!(state, "Z" | "X")
    })
}

/// Whether nothing in the group runs any more: macOS answers "not permitted" when all that is left
/// is dead and waits for its parent.
#[cfg(not(target_os = "linux"))]
fn all_dead(_group: Pid, killed: Result<(), Errno>) -> bool {
    matches!(killed, Err(Errno::PERM | Errno::SRCH))
}

impl Drop for Group {
    fn drop(&mut self) {
        self.end();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    /// The guard's second half: the pipe is still open, but nobody ends the group at its limit.
    #[test]
    fn the_guard_ends_the_group_by_itself_a_little_after_the_limit() {
        let mut program = Command::new("/bin/sleep");
        program.arg("60");
        let started = Instant::now();
        let mut group = Group::start(program, started).unwrap();
        while group.child().try_wait().unwrap().is_none() {
            assert!(started.elapsed() < Duration::from_secs(10), "still running");
            thread::sleep(POLL);
        }
        assert!(started.elapsed() >= Duration::from_secs(GUARD_LATER));
        assert!(group.end());
    }
}
