//! macOS and Linux: a process group with a guard in it.
//!
//! The guard is `/bin/sh`, reading a pipe that only this process can write to. It starts first and
//! leads the group, and the program joins it, which gives three things. When this process dies,
//! however it dies, the pipe closes and the guard kills the group. If the pipe stays open anyway,
//! the guard kills the group a little after the time limit. And because the guard isn't waited for
//! until the group has been killed, the group's ID can't have passed to another program.
//!
//! A second guard waits outside the group, for when this process dies in the very instant the
//! program starts another, and for a program that has left the group.
//!
//! No program gets the files and connections that this process was itself started with.

use std::fs;
use std::io::{self, Write};
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex, PoisonError};
use std::thread;
use std::time::Instant;

use rustix::io::Errno;
use rustix::process::{Pid, Signal, kill_process_group};

use super::{GONE_WAIT, LONGEST_TURN, POLL, one_at_a_time, system};

/// Waits for the pipe to close, or for `$1` seconds, and then kills its own group. It ignores the
/// polite signals, so a program that sends one to its group doesn't lose its guard.
const GUARD: &str = "trap '' HUP INT TERM
(/bin/sleep \"$1\"; kill -KILL 0) &
read -r line
kill -KILL 0";

/// Reads the number of the program, waits outside group `$1` for its own pipe to close, and then
/// kills the program, which may have left the group, and the group until nothing in it answers. The
/// guard inside can kill only once, since it dies of it too, and macOS can miss a program that is
/// just being started. The dead nobody waits for can answer for ever on Linux, so it stops trying
/// after some seconds. After `$2` seconds it gives up without killing anything but itself: by then
/// the first guard has ended the group, and its ID could pass to another program.
const SECOND_GUARD: &str = "trap '' HUP INT TERM
(/bin/sleep \"$2\"; kill -KILL 0) &
read -r program
read -r line
[ -z \"$program\" ] || kill -KILL \"$program\" 2>/dev/null
tries=0
while [ \"$tries\" -lt 100 ] && kill -KILL \"-$1\" 2>/dev/null; do
  tries=$((tries + 1))
  /bin/sleep 0.05
done
kill -KILL 0";

/// How long after the time limit the guard acts by itself, in seconds. [`super::run`] kills the
/// group at the limit, so this is only for when it can't.
const GUARD_LATER: u64 = 2;

/// How often a program's memory is looked at before that of what it started is again.
const LOOKS_BETWEEN: u32 = 20;

pub(super) struct Group {
    id: Pid,
    /// Taken when the group is ended.
    running: Option<Running>,
}

struct Running {
    /// What the rest of the group used when it was last looked at, and how often the program was
    /// looked at since.
    others: u64,
    looks: u32,
    /// Leads the group.
    guard: Child,
    second_guard: Child,
    child: Child,
}

/// Whose turn it is to start a program or take a connection ([`one_at_a_time`]).
struct Turns {
    /// The number of the last turn.
    last: u64,
    /// Since when that one goes on, unless it has ended.
    since: Option<Instant>,
}

static TURNS: Mutex<Turns> = Mutex::new(Turns {
    last: 0,
    since: None,
});
static ENDED: Condvar = Condvar::new();

/// One turn, with its number. It ends when this is dropped, or for the others after [`LONGEST_TURN`].
pub(super) struct Turn(u64);

impl Turn {
    /// Waits for the turn before to end.
    pub(super) fn take() -> Self {
        let mut turns = TURNS.lock().unwrap_or_else(PoisonError::into_inner);
        while let Some(left) = (turns.since).and_then(|s| LONGEST_TURN.checked_sub(s.elapsed())) {
            let woken = ENDED.wait_timeout(turns, left);
            (turns, _) = woken.unwrap_or_else(PoisonError::into_inner);
        }
        turns.last += 1;
        turns.since = Some(Instant::now());
        Self(turns.last)
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        let mut turns = TURNS.lock().unwrap_or_else(PoisonError::into_inner);
        // Unless it took so long that another turn has begun.
        if turns.last == self.0 {
            turns.since = None;
            ENDED.notify_one();
        }
    }
}

/// Closes to every program it starts what this process was itself started with, such as a connection that
/// belongs to whoever started it. A sandbox doesn't stop a program from using one it was given. What this
/// process opens itself is closed to them anyway, so once is enough.
fn keep_what_it_was_given() -> io::Result<()> {
    static DONE: AtomicBool = AtomicBool::new(false);
    if DONE.load(Ordering::Relaxed) {
        return Ok(());
    }
    for open in fs::read_dir("/dev/fd")? {
        let number = open?.file_name().to_str().and_then(|n| n.parse().ok());
        if let Some(number @ 3..) = number {
            // SAFETY: it takes and gives only numbers. One that isn't open any more is an error, and one
            // that now stands for another file of this process is for no other program either.
            unsafe { libc::fcntl(number, libc::F_SETFD, libc::FD_CLOEXEC) };
        }
    }
    DONE.store(true, Ordering::Relaxed);
    Ok(())
}

/// Starts one of the guards, in a new group that it leads.
fn start_guard(script: &str, values: &[&str]) -> io::Result<Child> {
    let mut guard = Command::new("/bin/sh");
    guard
        .args(["-c", script, "betterstudio-guard"])
        .args(values)
        .env_clear()
        .current_dir("/")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0);
    one_at_a_time(|| guard.spawn())
}

impl Group {
    /// Starts the guard, then `command` in its group.
    pub(super) fn start(mut command: Command, ends: Instant) -> io::Result<Self> {
        keep_what_it_was_given()?;
        let seconds = ends.saturating_duration_since(Instant::now()).as_secs() + 1 + GUARD_LATER;
        let seconds = seconds.to_string();
        let mut guard = start_guard(GUARD, &[&seconds])?;
        let id = Pid::from_child(&guard);
        let number = id.as_raw_nonzero();
        let mut second_guard = match start_guard(SECOND_GUARD, &[&number.to_string(), &seconds]) {
            Ok(second_guard) => second_guard,
            Err(err) => {
                let _ = kill_process_group(id, Signal::KILL);
                let _ = guard.wait();
                return Err(err);
            }
        };
        command.process_group(number.get());
        match one_at_a_time(|| command.spawn()) {
            Ok(child) => {
                // If the guard is gone already, the other one is left.
                if let Some(pipe) = &mut second_guard.stdin {
                    let _ = writeln!(pipe, "{}", child.id());
                }
                #[cfg(target_os = "linux")]
                system::choose_first(child.id());
                Ok(Self {
                    id,
                    running: Some(Running {
                        others: 0,
                        looks: 0,
                        guard,
                        second_guard,
                        child,
                    }),
                })
            }
            Err(err) => {
                stop(&mut second_guard);
                let _ = kill_process_group(id, Signal::KILL);
                let _ = guard.wait();
                Err(err)
            }
        }
    }

    pub(super) fn child(&mut self) -> &mut Child {
        let running = self.running.as_mut();
        &mut running.expect("the group hasn't ended").child
    }

    /// How much memory the group uses, in bytes, as far as the system says. The program itself is
    /// looked at each time, and what it started now and then, because finding that takes longer.
    pub(super) fn memory(&mut self) -> u64 {
        let Some(running) = &mut self.running else {
            return 0;
        };
        let program = running.child.id().cast_signed();
        if running.looks == 0 {
            let all = system::running(self.id.as_raw_nonzero().get()).unwrap_or_default();
            let others = all.into_iter().filter(|pid| *pid != program);
            running.others = others.filter_map(system::used).sum();
        }
        running.looks = (running.looks + 1) % LOOKS_BETWEEN;
        system::used(program).unwrap_or(0) + running.others
    }

    /// Kills everything in the group and waits until it is gone. `false` if that couldn't be
    /// confirmed in time.
    ///
    /// It kills again on every pass: macOS signals a copy of the group's list, so a program that is
    /// just then starting another can be missed. That is safe because the guard isn't waited for
    /// until the end: dead or not, it keeps the group's ID from passing to anyone else.
    pub(super) fn end(&mut self) -> bool {
        let Some(mut running) = self.running.take() else {
            return true;
        };
        let deadline = Instant::now() + GONE_WAIT;
        let gone = loop {
            let killed = kill_process_group(self.id, Signal::KILL);
            // It may have left the group. Nobody else can have its number before it is waited for.
            let _ = running.child.kill();
            // A big program takes a moment to die, and stays as a dead entry if nobody waits.
            let waited = matches!(running.child.try_wait(), Ok(Some(_)));
            if waited && all_dead(self.id, killed) {
                break true;
            }
            if Instant::now() >= deadline {
                break false;
            }
            thread::sleep(POLL);
        };
        // Before the guard, whose ID it would kill by.
        stop(&mut running.second_guard);
        if gone {
            let _ = running.guard.wait();
        } else {
            thread::spawn(move || {
                let _ = running.child.wait();
                let _ = running.guard.wait();
            });
        }
        gone
    }
}

/// Ends the second guard, with what it started, in the group it leads.
fn stop(guard: &mut Child) {
    let _ = kill_process_group(Pid::from_child(guard), Signal::KILL);
    let _ = guard.wait();
}

/// Whether nothing in the group runs any more.
#[cfg(target_os = "linux")]
fn all_dead(group: Pid, _killed: Result<(), Errno>) -> bool {
    system::running(group.as_raw_nonzero().get()).is_some_and(|running| running.is_empty())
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
    use rustix::process::{test_kill_process, test_kill_process_group};
    use std::time::Duration;

    /// A program that leaves its group on its own, and then waits for ever.
    fn that_leaves(says: &std::path::Path) -> Command {
        let mut program = Command::new("/usr/bin/perl");
        let leaves = "use POSIX; POSIX::setsid(); open(F, '>', $ARGV[0]); close F; sleep 60";
        program.args(["-e", leaves]).arg(says);
        program
    }

    fn wait_until(is_so: impl Fn() -> bool) {
        let started = Instant::now();
        while !is_so() {
            assert!(started.elapsed() < Duration::from_secs(10), "it never was");
            thread::sleep(POLL);
        }
    }

    #[test]
    fn a_program_that_leaves_its_group_is_ended_with_it() {
        let place = tempfile::tempdir().unwrap();
        let says = place.path().join("left");
        let ends = Instant::now() + Duration::from_secs(50);
        let mut group = Group::start(that_leaves(&says), ends).unwrap();
        let program = Pid::from_child(group.child());
        wait_until(|| says.exists());
        assert!(group.end());
        assert_eq!(test_kill_process(program), Err(Errno::SRCH));
    }

    /// As when this process is killed: only the pipes close.
    #[test]
    fn a_program_that_left_its_group_ends_when_this_process_does() {
        let place = tempfile::tempdir().unwrap();
        let says = place.path().join("left");
        let ends = Instant::now() + Duration::from_secs(50);
        let mut group = Group::start(that_leaves(&says), ends).unwrap();
        wait_until(|| says.exists());
        let running = group.running.as_mut().unwrap();
        drop(running.guard.stdin.take());
        drop(running.second_guard.stdin.take());
        let child = std::cell::RefCell::new(&mut running.child);
        wait_until(|| child.borrow_mut().try_wait().unwrap().is_some());
    }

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

    /// Its pipe can be held open by a program this process started elsewhere. It must not wait on
    /// and then kill by a number that has passed to someone else.
    #[test]
    fn the_second_guard_gives_up_a_little_after_the_limit() {
        let mut program = Command::new("/bin/sleep");
        program.arg("60");
        let started = Instant::now();
        let mut group = Group::start(program, started).unwrap();
        let second_guard = &mut group.running.as_mut().unwrap().second_guard;
        while second_guard.try_wait().unwrap().is_none() {
            assert!(started.elapsed() < Duration::from_secs(10), "still waiting");
            thread::sleep(POLL);
        }
        assert!(started.elapsed() >= Duration::from_secs(GUARD_LATER));
    }

    #[test]
    fn a_group_that_ends_leaves_no_guard_behind() {
        let mut program = Command::new("/bin/sleep");
        program.arg("60");
        let started = Instant::now();
        let mut group = Group::start(program, started + Duration::from_secs(50)).unwrap();
        // Time for the guards to start what they start.
        thread::sleep(Duration::from_millis(500));
        let second = Pid::from_child(&group.running.as_ref().unwrap().second_guard);
        assert!(group.end());
        // Only looks: a signal here would clear up the very thing this test is about.
        while !all_dead(second, test_kill_process_group(second)) {
            assert!(started.elapsed() < Duration::from_secs(10), "still running");
            thread::sleep(POLL);
        }
    }

    /// When this process dies, each guard sees its pipe close and is enough by itself. The second
    /// is there for what the first one's only kill can miss.
    #[test]
    fn either_guard_ends_the_group_when_its_pipe_closes() {
        for second in [false, true] {
            let mut program = Command::new("/bin/sleep");
            program.arg("60");
            let started = Instant::now();
            let mut group = Group::start(program, started + Duration::from_secs(50)).unwrap();
            let running = group.running.as_mut().unwrap();
            let (alone, other) = if second {
                (&mut running.second_guard, &mut running.guard)
            } else {
                (&mut running.guard, &mut running.second_guard)
            };
            other.kill().unwrap();
            drop(alone.stdin.take());
            while group.child().try_wait().unwrap().is_none() {
                assert!(started.elapsed() < Duration::from_secs(10), "still running");
                thread::sleep(POLL);
            }
            assert!(group.end());
        }
    }
}
