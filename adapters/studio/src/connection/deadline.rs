//! The time an operation has left (decision 0010 rule 16): each Studio call inside an operation
//! gets `min(cap, time left)`, where "time left" runs to the end of the phase the call belongs
//! to, and a call that can't start with at least `min_call_time` left isn't sent.
//!
//! The phase's end is task-local, so operations running side by side on one adapter each keep
//! their own. Outside any phase (a test calling the adapter directly, or a caller that set none)
//! only the caps apply.

use std::future::Future;
use std::time::{Duration, Instant};

tokio::task_local! {
    static PHASE_END: Instant;
}

/// The end of the current phase, if one was set.
pub fn phase_end() -> Option<Instant> {
    PHASE_END.try_with(|end| *end).ok()
}

/// Runs `f` with its phase ending at `end`, or at the current phase's end if that is sooner: an
/// inner phase never outlasts the one it runs in.
pub async fn within<F: Future>(end: Instant, f: F) -> F::Output {
    let end = match phase_end() {
        Some(outer) => outer.min(end),
        None => end,
    };
    PHASE_END.scope(end, f).await
}

/// The time left in the current phase, if one was set.
pub fn time_left() -> Option<Duration> {
    phase_end().map(|end| end.saturating_duration_since(Instant::now()))
}

/// The timeout a request capped at `cap` gets now: `min(cap, time left)`, or `None` when less
/// than `min` is left, so the request isn't sent.
pub fn cap(cap: Duration, min: Duration) -> Option<Duration> {
    match time_left() {
        None => Some(cap),
        Some(left) if left < min => None,
        Some(left) => Some(cap.min(left)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn without_a_phase_only_the_cap_applies() {
        assert_eq!(phase_end(), None);
        assert_eq!(
            cap(Duration::from_secs(30), Duration::from_secs(1)),
            Some(Duration::from_secs(30))
        );
    }

    #[tokio::test]
    async fn a_phase_caps_each_request_and_refuses_one_with_too_little_left() {
        let end = Instant::now() + Duration::from_secs(5);
        within(end, async {
            let got = cap(Duration::from_secs(30), Duration::from_secs(1)).unwrap();
            assert!(got <= Duration::from_secs(5) && got > Duration::from_secs(4));
            assert_eq!(
                cap(Duration::from_secs(2), Duration::from_secs(1)),
                Some(Duration::from_secs(2))
            );
            assert_eq!(cap(Duration::from_secs(30), Duration::from_secs(6)), None);
        })
        .await;
    }

    #[tokio::test]
    async fn an_inner_phase_never_outlasts_the_outer_one() {
        let outer = Instant::now() + Duration::from_secs(5);
        within(outer, async {
            within(outer + Duration::from_secs(60), async {
                assert_eq!(phase_end(), Some(outer));
            })
            .await;
            let inner = outer - Duration::from_secs(2);
            within(inner, async {
                assert_eq!(phase_end(), Some(inner));
            })
            .await;
        })
        .await;
    }
}
