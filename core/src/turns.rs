//! Turns: one holder at a time per key, first come first served (decision 0014 rules 4, 5 and 9).
//!
//! Live edits in one Studio take turns, and so do script writes to one file. A [`Turn`] is held
//! until it is dropped, also when its holder panics. Waiting for one ends when it comes, when the
//! time given runs out, or when the daemon starts to stop ([`Turns::close`]).
//!
//! Handlers run on blocking threads, one per request, so waiting is on a condition variable and
//! needs no async runtime.

use std::collections::{HashMap, VecDeque};
use std::hash::Hash;
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use betterstudio_toolkit::process::Stop;

/// How often a wait looks whether it was cancelled.
const LOOK: Duration = Duration::from_millis(50);

/// The lines of those who want a turn, one line per key.
#[derive(Debug)]
pub struct Turns<K> {
    lines: Mutex<Lines<K>>,
    moved: Condvar,
}

#[derive(Debug)]
struct Lines<K> {
    /// For each key with a turn taken, its holder's ticket, then those of the ones waiting, in the
    /// order they came. A line with nobody in it is removed.
    lines: HashMap<K, VecDeque<u64>>,
    next_ticket: u64,
    closed: bool,
}

/// Why a turn didn't come.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoTurn {
    /// The time given ran out first.
    TimedOut,
    /// The daemon is stopping.
    Closed,
    /// Whoever wanted it was cancelled.
    Cancelled,
}

/// A key's turn. Dropping it gives the turn to the next in line.
#[derive(Debug)]
pub struct Turn<'a, K: Eq + Hash> {
    turns: &'a Turns<K>,
    key: K,
}

impl<K> Default for Turns<K> {
    fn default() -> Self {
        Self {
            lines: Mutex::new(Lines {
                lines: HashMap::new(),
                next_ticket: 0,
                closed: false,
            }),
            moved: Condvar::new(),
        }
    }
}

impl<K: Eq + Hash> Turns<K> {
    fn lock(&self) -> MutexGuard<'_, Lines<K>> {
        self.lines.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Joins `key`'s line and waits for the turn, until `until` if given.
    pub fn take(&self, key: K, until: Option<Instant>) -> Result<Turn<'_, K>, NoTurn>
    where
        K: Clone,
    {
        self.take_unless(key, until, &Stop::default())
    }

    /// As [`Turns::take`], but `stop` ends the wait too.
    pub fn take_unless(
        &self,
        key: K,
        until: Option<Instant>,
        stop: &Stop,
    ) -> Result<Turn<'_, K>, NoTurn>
    where
        K: Clone,
    {
        let mut lines = self.lock();
        let ticket = lines.next_ticket;
        lines.next_ticket += 1;
        lines
            .lines
            .entry(key.clone())
            .or_default()
            .push_back(ticket);
        let why = loop {
            if lines.closed {
                break NoTurn::Closed;
            }
            if lines.lines[&key].front() == Some(&ticket) {
                return Ok(Turn { turns: self, key });
            }
            if stop.asked().is_some() {
                break NoTurn::Cancelled;
            }
            let left = until.map_or(LOOK, |t| t.saturating_duration_since(Instant::now()));
            if left.is_zero() {
                break NoTurn::TimedOut;
            }
            let waited = self.moved.wait_timeout(lines, left.min(LOOK));
            lines = waited.unwrap_or_else(|e| e.into_inner()).0;
        };
        self.leave(lines, &key, |t| t == ticket);
        Err(why)
    }

    /// How many are in `key`'s line, the one whose turn it is included.
    #[cfg(any(test, feature = "test-support"))]
    pub fn in_line(&self, key: &K) -> usize {
        self.lock().lines.get(key).map_or(0, VecDeque::len)
    }

    /// Ends every wait, now and from now on: no more turns are given. Turns already held stay.
    pub fn close(&self) {
        self.lock().closed = true;
        self.moved.notify_all();
    }

    /// Takes the tickets `gone` names out of `key`'s line and lets the others look again.
    fn leave(&self, mut lines: MutexGuard<'_, Lines<K>>, key: &K, gone: impl Fn(u64) -> bool) {
        if let Some(line) = lines.lines.get_mut(key) {
            line.retain(|t| !gone(*t));
            if line.is_empty() {
                lines.lines.remove(key);
            }
        }
        drop(lines);
        self.moved.notify_all();
    }
}

impl<K: Eq + Hash> Drop for Turn<'_, K> {
    fn drop(&mut self) {
        let lines = self.turns.lock();
        // The holder is always first in its line.
        let holder = lines.lines[&self.key].front().copied();
        self.turns.leave(lines, &self.key, |t| Some(t) == holder);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    /// Waits until `n` are in `key`'s line, its holder included.
    fn in_line(turns: &Turns<&'static str>, key: &'static str, n: usize) {
        let until = Instant::now() + Duration::from_secs(5);
        while turns.in_line(&key) != n {
            assert!(Instant::now() < until, "never {n} in line");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn turns_come_one_at_a_time_in_the_order_asked() {
        let turns = Turns::default();
        let (tell, heard) = mpsc::channel();
        std::thread::scope(|s| {
            let first = turns.take("a", None).unwrap();
            for n in 0..5 {
                let (turns, tell) = (&turns, tell.clone());
                s.spawn(move || {
                    let _turn = turns.take("a", None).unwrap();
                    tell.send((n, "in")).unwrap();
                    std::thread::sleep(Duration::from_millis(5));
                    tell.send((n, "out")).unwrap();
                });
                in_line(turns, "a", n + 2);
            }
            assert!(heard.try_recv().is_err(), "nobody before the first is done");
            drop(first);
        });
        let heard: Vec<_> = heard.try_iter().collect();
        let expected: Vec<_> = (0..5).flat_map(|n| [(n, "in"), (n, "out")]).collect();
        assert_eq!(heard, expected);
        assert!(turns.lock().lines.is_empty(), "no line is left behind");
    }

    #[test]
    fn turns_for_different_keys_dont_wait_for_each_other() {
        let turns = Turns::default();
        let _a = turns.take("a", None).unwrap();
        let _b = turns.take("b", Some(Instant::now())).unwrap();
    }

    #[test]
    fn a_wait_that_runs_out_leaves_the_line() {
        let turns = Turns::default();
        let held = turns.take("a", None).unwrap();
        let started = Instant::now();
        let until = started + Duration::from_millis(80);
        assert_eq!(turns.take("a", Some(until)).unwrap_err(), NoTurn::TimedOut);
        assert!(started.elapsed() >= Duration::from_millis(80));
        in_line(&turns, "a", 1);
        // The next in line isn't held up by the one that gave up.
        drop(held);
        drop(turns.take("a", Some(Instant::now())).unwrap());
        assert!(turns.lock().lines.is_empty());
    }

    #[test]
    fn closing_ends_every_wait_and_leaves_the_holder_its_turn() {
        let turns = Turns::default();
        std::thread::scope(|s| {
            let held = turns.take("a", None).unwrap();
            let waiting = [0, 1].map(|n| {
                let waiting = s.spawn(|| turns.take("a", None).map(drop));
                in_line(&turns, "a", n + 2);
                waiting
            });
            turns.close();
            for waiting in waiting {
                assert_eq!(waiting.join().unwrap(), Err(NoTurn::Closed));
            }
            in_line(&turns, "a", 1);
            drop(held);
        });
        assert_eq!(turns.take("b", None).unwrap_err(), NoTurn::Closed);
        assert!(turns.lock().lines.is_empty());
    }

    #[test]
    fn a_cancelled_wait_ends_and_leaves_the_line() {
        let turns = Turns::default();
        let stop = Stop::default();
        let held = turns.take("a", None).unwrap();
        std::thread::scope(|s| {
            let waiting = s.spawn(|| turns.take_unless("a", None, &stop).map(drop));
            in_line(&turns, "a", 2);
            stop.ask("cancel_requested");
            assert_eq!(waiting.join().unwrap(), Err(NoTurn::Cancelled));
        });
        in_line(&turns, "a", 1);
        drop(held);
        assert!(turns.lock().lines.is_empty());
    }

    #[test]
    fn a_holder_that_panics_passes_the_turn_on() {
        let turns = Turns::default();
        let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _turn = turns.take("a", None).unwrap();
            panic!("the edit stopped unexpectedly");
        }));
        assert!(panicked.is_err());
        turns.take("a", Some(Instant::now())).unwrap();
    }
}
