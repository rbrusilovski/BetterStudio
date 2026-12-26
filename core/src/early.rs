//! The answer a stopping daemon gives when the disk is too slow for the request's own to come in
//! time (decision 0006 rule 5).
//!
//! A change is surrounded by forced writes to the evidence store: its running note before, its
//! records after (decision 0012 rules 4 and 12). On a slow disk they take seconds, which nothing
//! else counts. So the dispatcher offers here what is true of the request while it writes: before,
//! that nothing was changed, and after, the finished result without its evidence. While the
//! operation itself works, nobody can say what became of it, and nothing is on offer.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use betterstudio_protocol::OperationResult;

/// What can be said of one request right now, if its own answer doesn't come in time. Its clones
/// are the same one: the run offers, and the channel takes.
#[derive(Debug, Clone, Default)]
pub(crate) struct EarlyAnswer(Arc<Mutex<State>>);

#[derive(Debug, Default)]
struct State {
    offer: Option<OperationResult>,
    taken: bool,
}

impl EarlyAnswer {
    /// Puts `result` on offer, in place of what was.
    pub(crate) fn offer(&self, result: OperationResult) {
        self.state().offer = Some(result);
    }

    /// Takes the offer back, because the operation starts now. `false` if it was given already:
    /// the client was told that nothing was changed, so the operation may not start.
    pub(crate) fn start(&self) -> bool {
        let mut state = self.state();
        state.offer = None;
        !state.taken
    }

    /// What is on offer now, to be given to the client.
    pub(crate) fn take(&self) -> Option<OperationResult> {
        let mut state = self.state();
        let offer = state.offer.take();
        state.taken |= offer.is_some();
        offer
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
