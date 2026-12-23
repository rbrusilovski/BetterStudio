//! How much memory programs may use: each its own [limit](super::Limits::memory_bytes), and all of
//! them together half of the computer's, so that they can't take it from the person's other programs
//! or from this process.
//!
//! What is counted is what the system would have to find room for: not the parts of a program's own
//! files that it can read again. It is looked at from outside every few milliseconds, so a program
//! can go a little over before it is stopped.

use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock, PoisonError};

/// The computer's memory, if it doesn't say.
const UNKNOWN: u64 = 8 << 30;

/// What each program that is watched uses.
static USED: Mutex<BTreeMap<u64, u64>> = Mutex::new(BTreeMap::new());

static SHARED: OnceLock<u64> = OnceLock::new();

/// Test-only: has all programs with a limit share this many bytes, if it comes before the first of them.
#[cfg(feature = "test-support")]
pub fn share_only(bytes: u64) {
    SHARED.set(bytes).expect("nothing asked before");
}

/// The most bytes all programs with a limit may use together.
pub fn shared_bytes() -> u64 {
    *SHARED.get_or_init(|| super::system::memory().unwrap_or(UNKNOWN) / 2)
}

/// Which limit a program went over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Over {
    /// Its own.
    Own,
    /// The one for all of them, and it was the one that used the most.
    Shared,
    /// The same, without any help from the others.
    Alone,
}

/// One program's place in [`USED`], until it is dropped.
pub(super) struct Watched {
    number: u64,
    most: u64,
}

impl Watched {
    pub(super) fn new(most: u64) -> Self {
        let mut used = USED.lock().unwrap_or_else(PoisonError::into_inner);
        let number = used.keys().next_back().map_or(0, |last| last + 1);
        used.insert(number, 0);
        Self { number, most }
    }

    /// Whether it has to stop, now that it uses this many bytes.
    pub(super) fn uses(&self, bytes: u64) -> Option<Over> {
        self.uses_of(bytes, shared_bytes())
    }

    fn uses_of(&self, bytes: u64, shared: u64) -> Option<Over> {
        let mut used = USED.lock().unwrap_or_else(PoisonError::into_inner);
        used.insert(self.number, bytes);
        if bytes > self.most {
            return Some(Over::Own);
        }
        // Only one is stopped at a time, and the rest may then fit.
        let together = used
            .values()
            .fold(0, |all: u64, one| all.saturating_add(*one));
        let biggest = used.iter().max_by_key(|(_, bytes)| **bytes);
        let is_biggest = biggest.is_some_and(|(number, _)| *number == self.number);
        (together > shared && is_biggest).then_some(if bytes > shared {
            Over::Alone
        } else {
            Over::Shared
        })
    }
}

impl Drop for Watched {
    fn drop(&mut self) {
        let mut used = USED.lock().unwrap_or_else(PoisonError::into_inner);
        used.remove(&self.number);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_one_that_uses_the_most_is_stopped_when_all_use_too_much() {
        // Far more than the programs of other tests use, which are in the same list.
        const TB: u64 = 1 << 40;
        let (small, big) = (Watched::new(10 * TB), Watched::new(10 * TB));
        assert_eq!(small.uses_of(2 * TB, 6 * TB), None);
        assert_eq!(big.uses_of(3 * TB, 6 * TB), None);
        assert_eq!(big.uses_of(5 * TB, 6 * TB), Some(Over::Shared));
        assert_eq!(small.uses_of(2 * TB, 6 * TB), None);
        assert_eq!(big.uses_of(7 * TB, 6 * TB), Some(Over::Alone));
        assert_eq!(big.uses_of(11 * TB, 60 * TB), Some(Over::Own));
        drop(big);
        assert_eq!(small.uses_of(5 * TB, 6 * TB), None);
    }

    #[test]
    fn the_computer_says_how_much_memory_it_has() {
        let memory = super::super::system::memory().expect("it says");
        assert!(memory > 1 << 28, "{memory}");
        // The programs of all tools together may have half of it.
        assert_eq!(shared_bytes(), memory / 2);
    }
}
