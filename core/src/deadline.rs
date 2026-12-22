//! Daemon-side deadlines (decision 0010 rule 16): every operation runs under its descriptor's
//! `deadline_seconds`, measured from when its handler starts, and every Studio call inside it is
//! capped by the time left (the Studio adapter's `connection::deadline`).
//!
//! Handlers run synchronously on one thread of the blocking pool, so the end of the current
//! phase is thread-local here; `StudioHost::run` hands it to the adapter's task-local phase for
//! each future it runs. A handler may narrow it for one part of its work with [`within`].

use std::cell::Cell;
use std::time::{Duration, Instant};

thread_local! {
    static END: Cell<Option<Instant>> = const { Cell::new(None) };
}

/// The end of the current phase on this thread, if one is set.
pub fn current() -> Option<Instant> {
    END.with(Cell::get)
}

/// When a third of the time left is used up: how long an operation waits for its turn at most, so
/// that what remains is enough to run in (decision 0014 rules 5 and 9). `None` outside any phase.
pub fn turn_ends() -> Option<Instant> {
    let now = Instant::now();
    current().map(|end| now + end.saturating_duration_since(now) / 3)
}

/// [`turn_ends`], and no more than `most` from now.
pub fn turn_ends_within(most: Duration) -> Instant {
    let latest = Instant::now() + most;
    turn_ends().map_or(latest, |end| end.min(latest))
}

/// Runs `f` with its phase ending at `end`, or at the current phase's end if that is sooner,
/// and restores the current phase afterwards (even if `f` panics).
pub fn within<R>(end: Instant, f: impl FnOnce() -> R) -> R {
    struct Restore(Option<Instant>);
    impl Drop for Restore {
        fn drop(&mut self) {
            END.with(|e| e.set(self.0));
        }
    }
    let previous = current();
    let end = previous.map_or(end, |p| p.min(end));
    let _restore = Restore(previous);
    END.with(|e| e.set(Some(end)));
    f()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phases_nest_and_are_restored() {
        assert_eq!(current(), None);
        assert_eq!(turn_ends(), None);
        let outer = Instant::now() + Duration::from_secs(9);
        within(outer, || {
            assert_eq!(current(), Some(outer));
            let left = outer - turn_ends().unwrap();
            assert!(left <= Duration::from_secs(6), "{left:?}");
            assert!(left > Duration::from_secs(4), "{left:?}");
            within(outer + Duration::from_secs(5), || {
                assert_eq!(current(), Some(outer), "never outlasts the outer phase");
            });
            // A third of what is left, but no more than asked.
            let most = |secs| turn_ends_within(Duration::from_secs(secs)) - Instant::now();
            assert!(most(60) <= Duration::from_secs(3), "{:?}", most(60));
            assert!(most(1) <= Duration::from_secs(1), "{:?}", most(1));
            let inner = outer - Duration::from_secs(5);
            within(inner, || assert_eq!(current(), Some(inner)));
            assert_eq!(current(), Some(outer));
        });
        assert_eq!(current(), None);
    }
}
